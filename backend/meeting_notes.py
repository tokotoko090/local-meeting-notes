from __future__ import annotations

import argparse
import math
from array import array
import json
import os
import queue
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
import wave
from dataclasses import dataclass
from datetime import datetime, timezone
from pathlib import Path
import site
from typing import Any

if not __package__:
    sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from backend.version import product_version

APP_VERSION = product_version()
IS_FROZEN = bool(getattr(sys, "frozen", False))
RESOURCE_ROOT = Path(getattr(sys, "_MEIPASS", Path(__file__).resolve().parents[1]))
DEFAULT_APP_DATA_ROOT = Path(os.environ.get("LOCALAPPDATA", str(Path.home()))) / "LocalMeetingNotes"
GPU_RUNTIME_ROOT = Path(os.environ.get("LOCAL_MEETING_NOTES_GPU_RUNTIME", str(DEFAULT_APP_DATA_ROOT / "gpu-runtime")))
SAMPLE_RATE = 48_000
CHANNELS = 2
FRAMES_PER_BUFFER = 2048
CUDA_DISABLED = False


def configure_standard_streams() -> None:
    for stream_name in ("stdout", "stderr"):
        stream = getattr(sys, stream_name, None)
        if hasattr(stream, "reconfigure"):
            try:
                stream.reconfigure(encoding="utf-8", errors="replace")
            except Exception:
                pass

MOJIBAKE_REPLACEMENTS = {
    "�T�E���h �}�b�p�[": "サウンド マッパー",
    "�}�C�N": "マイク",
    "�w�b�h�Z�b�g": "ヘッドセット",
    "�w�b�h�z��": "ヘッドホン",
    "�X�s�[�J�[": "スピーカー",
    "�C���t�H��": "イヤフォン",
    "�C���^�t�F�[�X": "インターフェース",
    "�f�o�C�X": "デバイス",
}


class UserFacingError(RuntimeError):
    pass


_CUDA_DLL_HANDLES: list[Any] = []


def configure_cuda_dll_paths() -> list[str]:
    paths: list[str] = []
    nvidia_roots = [
        *(Path(site_path) / "nvidia" for site_path in site.getsitepackages()),
        GPU_RUNTIME_ROOT / "nvidia",
        RESOURCE_ROOT / "nvidia",
        Path(sys.executable).resolve().parent / "nvidia",
    ]
    for nvidia_root in nvidia_roots:
        for relative in ("cublas/bin", "cudnn/bin", "cuda_nvrtc/bin"):
            candidate = nvidia_root / relative
            if candidate.exists() and str(candidate) not in paths:
                paths.append(str(candidate))

    if not paths:
        return []

    current_path = os.environ.get("PATH", "")
    existing = {part.lower() for part in current_path.split(os.pathsep) if part}
    missing = [path for path in paths if path.lower() not in existing]
    if missing:
        os.environ["PATH"] = os.pathsep.join([*missing, current_path])

    if hasattr(os, "add_dll_directory"):
        for path in paths:
            try:
                _CUDA_DLL_HANDLES.append(os.add_dll_directory(path))
            except OSError:
                pass
    return paths


def classify_cuda_error(error: Exception) -> tuple[str, str]:
    detail = str(error)
    lowered = detail.lower()
    if "cublas64_12.dll" in lowered or "cudnn" in lowered or "nvrtc" in lowered:
        return (
            "gpu_runtime_missing",
            "GPU(CUDA)対応コンポーネントが未導入です。CPUで続行します。画面上部のGPU(CUDA)セットアップから、このアプリ専用に追加インストールできます。",
        )
    if "cuda driver" in lowered or "driver" in lowered or "cuda_error_no_device" in lowered:
        return ("gpu_driver_missing", "NVIDIAドライバーが古い、または見つかりません。CPUで続行します。")
    if "no cuda" in lowered or "device not found" in lowered or "cuda failed" in lowered:
        return ("gpu_not_found", "NVIDIA GPUが見つかりません。CPUで実行します。")
    return ("gpu_initialization_failed", f"GPU初期化に失敗しました。CPUで続行します。詳細: {detail}")


def configure_binary_paths() -> None:
    candidates = [
        RESOURCE_ROOT / "vendor",
        RESOURCE_ROOT / "ffmpeg",
        Path(sys.executable).resolve().parent / "vendor",
    ]
    existing = {part.lower() for part in os.environ.get("PATH", "").split(os.pathsep) if part}
    additions = [str(path) for path in candidates if path.exists() and str(path).lower() not in existing]
    if additions:
        os.environ["PATH"] = os.pathsep.join([*additions, os.environ.get("PATH", "")])


def resolve_ffmpeg() -> str | None:
    # Installed builds use an independently validated executable, never a PATH
    # shim or an old executable extracted from the PyInstaller archive.
    vendor = Path(sys.executable).resolve().parent / "vendor"
    bundled = vendor / "lmn-ffmpeg" / "ffmpeg.exe" if IS_FROZEN else RESOURCE_ROOT / "vendor" / "ffmpeg-windows-x64" / "ffmpeg.exe"
    if bundled.is_file():
        return str(bundled)
    candidates = [vendor / "ffmpeg.exe"]
    component_root = Path(os.environ.get("LOCAL_MEETING_NOTES_DATA_ROOT", str(DEFAULT_APP_DATA_ROOT))) / "components" / "ffmpeg"
    try:
        metadata = json.loads((component_root / "current.json").read_text(encoding="utf-8"))
        managed = Path(metadata["path"]).resolve()
        managed.relative_to(component_root.resolve())
        if managed.name.lower() == "ffmpeg.exe":
            candidates.insert(0, managed)
    except (OSError, ValueError, KeyError, TypeError):
        pass
    if not IS_FROZEN:
        candidates.insert(0, RESOURCE_ROOT / "vendor" / "ffmpeg.exe")
    for candidate in candidates:
        if candidate.is_file():
            return str(candidate)
    if IS_FROZEN:
        return None
    configure_binary_paths()
    found = shutil.which("ffmpeg.exe") or shutil.which("ffmpeg")
    return found


def normalize_device_name(name: str) -> str:
    normalized = " ".join(str(name or "Unknown").replace("\x00", "").split())
    for source, target in MOJIBAKE_REPLACEMENTS.items():
        normalized = normalized.replace(source, target)
    normalized = re.sub(r"�+", "", normalized)
    return normalized.strip() or "Unknown"


def backend_command_args(*args: str) -> list[str]:
    if IS_FROZEN:
        return [sys.executable, "--backend", *args]
    return [sys.executable, str(Path(__file__).resolve()), *args]


@dataclass(frozen=True)
class AudioDevice:
    index: int
    name: str
    channels: int
    sample_rate: int
    is_loopback: bool
    is_input: bool


def device_from_info(info: dict[str, Any]) -> AudioDevice:
    max_input = int(info.get("maxInputChannels", 0))
    return AudioDevice(
        index=int(info.get("index", -1)),
        name=normalize_device_name(str(info.get("name", "Unknown"))),
        channels=max_input,
        sample_rate=int(info.get("defaultSampleRate", SAMPLE_RATE)),
        is_loopback=bool(info.get("isLoopbackDevice", False)),
        is_input=max_input > 0,
    )


EVENT_WRITE_LOCK = threading.Lock()


def emit(event: str, **payload: Any) -> None:
    with EVENT_WRITE_LOCK:
        print(json.dumps({"event": event, **payload}, ensure_ascii=False), flush=True)


def now_iso() -> str:
    return datetime.now(timezone.utc).astimezone().isoformat(timespec="seconds")


def timestamp_dir(base: Path) -> Path:
    return base / datetime.now().strftime("%Y-%m-%d_%H-%M-%S")


def import_audio() -> Any:
    try:
        import pyaudiowpatch as pyaudio
    except ImportError as exc:
        raise UserFacingError(
            "pyaudiowpatch is not installed. Run: python -m pip install -r backend\\requirements.txt"
        ) from exc
    return pyaudio


def read_devices() -> list[AudioDevice]:
    pyaudio = import_audio()
    pa = pyaudio.PyAudio()
    try:
        devices: list[AudioDevice] = []
        for index in range(pa.get_device_count()):
            info = pa.get_device_info_by_index(index)
            devices.append(device_from_info(info))
        return devices
    finally:
        pa.terminate()


def choose_microphone(devices: list[AudioDevice], requested_index: int | None) -> AudioDevice:
    if requested_index is not None:
        for device in devices:
            if device.index == requested_index and device.is_input and not device.is_loopback:
                return device
        raise UserFacingError(f"Requested microphone device index {requested_index} is not a microphone input.")

    pyaudio = import_audio()
    pa = pyaudio.PyAudio()
    try:
        wasapi_device = device_from_info(pa.get_default_wasapi_device())
        if wasapi_device.is_input and not wasapi_device.is_loopback:
            return wasapi_device
    except Exception:
        pass
    try:
        default_device = device_from_info(pa.get_default_input_device_info())
        if default_device.is_input and not default_device.is_loopback:
            return default_device
    except Exception:
        pass
    finally:
        pa.terminate()

    for device in devices:
        if device.is_input and not device.is_loopback:
            return device
    raise UserFacingError("No microphone input device found. Enable a microphone and retry.")


def can_open_input_device(device: AudioDevice) -> bool:
    pyaudio = import_audio()
    pa = pyaudio.PyAudio()
    stream = None
    try:
        stream = pa.open(
            format=pyaudio.paInt16,
            channels=max(1, device.channels),
            rate=device.sample_rate or SAMPLE_RATE,
            input=True,
            input_device_index=device.index,
            frames_per_buffer=FRAMES_PER_BUFFER,
        )
        return True
    except Exception:
        return False
    finally:
        if stream is not None:
            stream.close()
        pa.terminate()


def choose_loopback(devices: list[AudioDevice], requested_index: int | None) -> AudioDevice:
    if requested_index is not None:
        for device in devices:
            if device.index == requested_index and device.is_loopback:
                if not can_open_input_device(device):
                    raise UserFacingError(f"Requested system device index {requested_index} could not be opened.")
                return device
        raise UserFacingError(f"Requested system device index {requested_index} is not a WASAPI loopback device.")

    candidates: list[AudioDevice] = []
    pyaudio = import_audio()
    pa = pyaudio.PyAudio()
    try:
        candidates.append(device_from_info(pa.get_default_wasapi_loopback()))
    except Exception:
        pass
    finally:
        pa.terminate()

    for device in devices:
        if device.is_loopback and device.is_input:
            if all(candidate.index != device.index for candidate in candidates):
                candidates.append(device)
    for device in devices:
        if device.is_loopback:
            if all(candidate.index != device.index for candidate in candidates):
                candidates.append(device)
    for device in candidates:
        if can_open_input_device(device):
            return device
    raise UserFacingError("No WASAPI loopback device found. Confirm a playback device is active, then retry.")


def write_log(output_dir: Path, message: str) -> None:
    with (output_dir / "app.log").open("a", encoding="utf-8") as log:
        log.write(f"{now_iso()} {message}\n")


def create_wave(path: Path, channels: int, sample_rate: int) -> wave.Wave_write:
    wav = wave.open(str(path), "wb")
    wav.setnchannels(channels)
    wav.setsampwidth(2)
    wav.setframerate(sample_rate)
    return wav


def measure_audio(data: bytes) -> dict[str, Any]:
    samples = array("h")
    samples.frombytes(data)
    if sys.byteorder != "little":
        samples.byteswap()
    peak = max((abs(int(sample)) for sample in samples), default=0)
    rms = math.sqrt(sum(int(sample) ** 2 for sample in samples) / len(samples)) if samples else 0
    db = lambda value: round(max(-60.0, 20 * math.log10(value / 32768)), 2) if value else -60.0
    return {"rms_dbfs": db(rms), "peak_dbfs": db(peak), "clipping": db(peak) >= -1.0}


def record_device(
    *,
    stop_event: threading.Event,
    error_queue: queue.Queue[str],
    output_dir: Path | None,
    file_name: str,
    device: AudioDevice,
    source: str = "mic",
) -> None:
    pyaudio = import_audio()
    pa = pyaudio.PyAudio()
    channels = max(1, device.channels)
    sample_rate = device.sample_rate or SAMPLE_RATE
    wav = create_wave(output_dir / file_name, channels, sample_rate) if output_dir is not None else None
    last_level_emit = 0.0
    stream = None
    finished = threading.Event()
    stop_waiter = None
    try:
        if output_dir is not None:
            write_log(output_dir, f"opening {file_name} on device {device.index}: {device.name}")
        stream = pa.open(
            format=pyaudio.paInt16,
            channels=channels,
            rate=sample_rate,
            input=True,
            input_device_index=device.index,
            frames_per_buffer=FRAMES_PER_BUFFER,
        )
        def interrupt_blocking_read() -> None:
            # Silent WASAPI loopback can wait indefinitely inside read().
            while not finished.is_set():
                if stop_event.wait(0.1):
                    if not finished.is_set():
                        try:
                            stream.stop_stream()
                        except Exception:
                            pass
                    return

        stop_waiter = threading.Thread(target=interrupt_blocking_read, daemon=True)
        stop_waiter.start()
        if output_dir is not None:
            write_log(output_dir, f"started {file_name} on device {device.index}: {device.name}")
        while not stop_event.is_set():
            try:
                data = stream.read(FRAMES_PER_BUFFER, exception_on_overflow=False)
            except OSError:
                if stop_event.is_set():
                    break
                raise
            if wav is not None:
                wav.writeframes(data)
            now = time.monotonic()
            if now - last_level_emit >= 0.1:
                emit("audio_level", source=source, active=True, **measure_audio(data))
                last_level_emit = now
    except Exception as exc:  # noqa: BLE001
        error_queue.put(f"{file_name}: {exc}")
    finally:
        finished.set()
        if stop_waiter is not None:
            stop_waiter.join()
        if stream is not None:
            if stream.is_active():
                stream.stop_stream()
            stream.close()
        if wav is not None:
            wav.close()
        emit("audio_level", source=source, rms_dbfs=-60.0, peak_dbfs=-60.0, clipping=False, active=False)
        pa.terminate()
        if output_dir is not None:
            write_log(output_dir, f"stopped {file_name}")


def run_record_one(args: argparse.Namespace) -> int:
    if args.monitor_only and sys.platform != "win32":
        raise UserFacingError("Audio monitoring is Windows-only.")
    output_dir = None if args.monitor_only else Path(args.output_dir)
    if output_dir is not None:
        output_dir.mkdir(parents=True, exist_ok=True)
    devices = read_devices()
    if args.monitor_only:
        if args.source not in {"mic", "system"}:
            raise UserFacingError("Audio monitoring requires a mic or system source.")
        chooser = choose_microphone if args.source == "mic" else choose_loopback
        device = chooser(devices, args.device_index)
    else:
        device = next((candidate for candidate in devices if candidate.index == args.device_index), None)
    if device is None:
        raise UserFacingError(f"Device index {args.device_index} was not found.")

    stop_event = threading.Event()
    errors: queue.Queue[str] = queue.Queue()

    def stdin_stop() -> None:
        for line in sys.stdin:
            if line.strip().lower() in {"stop", "quit", "exit"}:
                stop_event.set()
                return
        stop_event.set()

    threading.Thread(target=stdin_stop, daemon=True).start()
    if args.duration is not None:
        threading.Timer(args.duration, stop_event.set).start()

    record_device(
        stop_event=stop_event,
        error_queue=errors,
        output_dir=output_dir,
        file_name=args.file_name,
        device=device,
        source=args.source or Path(args.file_name).stem,
    )
    if not errors.empty():
        raise UserFacingError(errors.get())
    if not args.monitor_only:
        emit("record_one_complete", file=args.file_name)
    return 0


def wait_for_stop(stop_event: threading.Event, duration: int | None) -> None:
    if duration is not None:
        stop_event.wait(duration)
        stop_event.set()
        return

    def handle_signal(signum: int, _frame: Any) -> None:
        emit("status", message=f"Received signal {signum}; stopping recording.")
        stop_event.set()

    signal.signal(signal.SIGINT, handle_signal)
    signal.signal(signal.SIGTERM, handle_signal)
    for line in sys.stdin:
        if line.strip().lower() in {"stop", "quit", "exit"}:
            stop_event.set()
            return


def has_audio_frames(path: Path) -> bool:
    return path.exists() and path.stat().st_size > 44


def has_non_silent_samples(path: Path) -> bool:
    try:
        if path.stat().st_size == 0:
            return False
        with wave.open(str(path), "rb") as track:
            sample_width = track.getsampwidth()
            frame_width = sample_width * track.getnchannels()
            silence = b"\x80" if sample_width == 1 else b"\x00"
            frames_remaining = track.getnframes()
            while frames_remaining:
                count = min(frames_remaining, 65536)
                samples = track.readframes(count)
                if len(samples) != count * frame_width:
                    raise wave.Error("truncated PCM data")
                if samples.strip(silence):
                    track.setpos(track.getnframes() - 1)
                    if len(track.readframes(1)) != frame_width:
                        raise wave.Error("truncated PCM data")
                    return True
                frames_remaining -= count
    except FileNotFoundError:
        return False
    except (EOFError, wave.Error) as exc:
        raise UserFacingError(f"{path.name}: WAV の読み取りに失敗しました ({exc or 'invalid WAV header'})") from exc
    return False


def run_record(args: argparse.Namespace) -> int:
    if sys.platform == "darwin":
        return run_record_macos(args)
    configure_binary_paths()

    output_dir = Path(args.output_dir) if args.output_dir else timestamp_dir(Path("output"))
    output_dir.mkdir(parents=True, exist_ok=True)
    write_log(output_dir, "record command started")

    devices = read_devices()
    mic_device = choose_microphone(devices, args.mic_device_index)
    system_device = choose_loopback(devices, args.system_device_index)
    started = now_iso()
    started_monotonic = time.monotonic()

    metadata: dict[str, Any] = {
        "recording_started_at": started,
        "recording_stopped_at": None,
        "duration_seconds": None,
        "mic_device_name": mic_device.name,
        "system_device_name": system_device.name,
        "whisper_model": args.model,
        "app_version": APP_VERSION,
    }
    (output_dir / "metadata.json").write_text(json.dumps(metadata, ensure_ascii=False, indent=2), encoding="utf-8")

    emit("recording_started", output_dir=str(output_dir.resolve()), mic_device=mic_device.name, system_device=system_device.name)

    child_env = os.environ.copy()
    child_env["PYTHONUTF8"] = "1"
    child_env["PYTHONIOENCODING"] = "utf-8"
    child_specs = [
        ("mic.wav", mic_device.index),
        ("system.wav", system_device.index),
    ]
    children: list[tuple[str, subprocess.Popen[str]]] = []
    readers: list[threading.Thread] = []
    def drain_child(child, file_name, stream_name):
        stream = getattr(child, stream_name)
        try:
            for line in stream:
                try:
                    payload = json.loads(line)
                except ValueError:
                    payload = {}
                if payload.get("event") == "audio_level":
                    emit("audio_level", **{key: value for key, value in payload.items() if key != "event"})
                else:
                    write_log(output_dir, f"{file_name} {stream_name} {line.strip()}")
        finally:
            stream.close()

    try:
        for file_name, device_index in child_specs:
            child_args = [
                *backend_command_args(
                "record-one",
                "--output-dir",
                str(output_dir),
                "--file-name",
                file_name,
                "--device-index",
                str(device_index),
                )
            ]
            child = subprocess.Popen(
                child_args,
                cwd=Path.cwd(),
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
                encoding="utf-8",
                errors="replace",
                env=child_env,
                creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
            )
            children.append((file_name, child))
            for stream_name in ("stdout", "stderr"):
                reader = threading.Thread(target=drain_child, args=(child, file_name, stream_name), daemon=True)
                readers.append(reader)
                reader.start()

    except Exception:
        for _, child in children:
            if child.poll() is None:
                child.kill()
            child.wait(timeout=5)
            if child.stdin:
                child.stdin.close()
        for reader in readers:
            reader.join(timeout=5)
        raise

    if args.duration is not None:
        time.sleep(args.duration)
    else:
        wait_for_stop(threading.Event(), None)

    for _file_name, child in children:
        if child.stdin is not None and child.poll() is None:
            try:
                child.stdin.write("stop\n")
                child.stdin.flush()
            except (OSError, ValueError):
                pass

    captured_errors: list[str] = []
    for file_name, child in children:
        try:
            child.wait(timeout=12)
        except subprocess.TimeoutExpired:
            child.kill()
            child.wait(timeout=5)
            captured_errors.append(f"{file_name}: timed out while stopping")
        if child.stdin:
            child.stdin.close()
        if child.returncode != 0:
            captured_errors.append(f"{file_name}: recorder exited with code {child.returncode}")

    for reader in readers:
        reader.join(timeout=5)

    stopped = now_iso()
    duration_seconds = round(time.monotonic() - started_monotonic, 2)
    metadata["recording_stopped_at"] = stopped
    metadata["duration_seconds"] = duration_seconds
    (output_dir / "metadata.json").write_text(json.dumps(metadata, ensure_ascii=False, indent=2), encoding="utf-8")

    for message in captured_errors:
        write_log(output_dir, f"warning {message}")
        emit("warning", message=f"録音で警告: {message}")
    available = [name for name, _ in child_specs if has_audio_frames(output_dir / name)]
    if not available:
        raise UserFacingError("マイクとPC出力のどちらにも録音された音声フレームがありません。")
    for name, _ in child_specs:
        if name not in available:
            write_log(output_dir, f"{name} contains no audio frames; continuing")
            emit("warning", message=f"{name} に音声フレームがありません。")
    emit("recording_stopped", duration_seconds=duration_seconds)

    if not args.skip_transcribe:
        transcribe_pair(output_dir, args.model, args.transcribe_device)
        generate_transcript(output_dir)
        generate_prompt(output_dir)
    emit("complete", output_dir=str(output_dir.resolve()))
    return 0


def run_record_macos(args: argparse.Namespace) -> int:
    from backend import macos
    from backend.mlx_transcription import validate_model

    validate_model(args.model)
    output_dir = Path(args.output_dir) if args.output_dir else timestamp_dir(Path.home() / "Documents" / "Local Meeting Notes")
    output_dir.mkdir(parents=True, exist_ok=True)
    devices = macos.invoke("list-devices")
    if not devices.get("ok"):
        raise UserFacingError(str(devices.get("error")))
    mic_id = getattr(args, "mic_device_id", None)
    if not mic_id and args.mic_device_index is not None:
        selected = next((d for d in devices["devices"] if d["kind"] == "mic" and d["index"] == args.mic_device_index), None)
        if selected is None:
            raise UserFacingError("選択したマイクが見つかりません。デバイスを再読み込みしてください。")
        mic_id = selected["id"]
    command = macos.command("record", str(output_dir.resolve()), *([mic_id] if mic_id else []))
    child = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                             text=True, encoding="utf-8", bufsize=1)
    shutting_down = threading.Event()
    write_lock = threading.Lock()

    def stop(message: str = "stop") -> None:
        if message == "shutdown":
            shutting_down.set()
        with write_lock:
            if child.poll() is None and child.stdin:
                try:
                    child.stdin.write("stop\n")
                    child.stdin.flush()
                except (BrokenPipeError, OSError):
                    pass

    def relay_stdin() -> None:
        for line in sys.stdin:
            message = line.strip().lower()
            if message in {"stop", "quit", "exit", "shutdown"}:
                stop("shutdown" if message != "stop" else "stop")
        stop("shutdown")

    threading.Thread(target=relay_stdin, daemon=True).start()
    signal.signal(signal.SIGTERM, lambda *_: stop("shutdown"))
    signal.signal(signal.SIGINT, lambda *_: stop("shutdown"))
    def log_stderr() -> None:
        for line in child.stderr:
            write_log(output_dir, line.rstrip())
        child.stderr.close()
    error_reader = threading.Thread(target=log_stderr, daemon=True)
    error_reader.start()
    metadata: dict[str, Any] = {"app_version": APP_VERSION, "whisper_model": args.model, "platform": "darwin"}
    timer = None
    capture_error = None
    try:
        for line in child.stdout:
            payload = json.loads(line)
            event = payload.pop("event", "status")
            write_log(output_dir, json.dumps({"event": event, **payload}, ensure_ascii=False))
            if event == "recording_started":
                metadata.update({"recording_started_at": payload.get("recording_started_at"),
                                 "mic_device_name": payload.get("mic_device"), "system_device_name": payload.get("system_device"),
                                 "clock": payload.get("clock")})
                if args.duration is not None:
                    timer = threading.Timer(args.duration, stop)
                    timer.start()
            elif event == "recording_stopped":
                metadata.update({"recording_stopped_at": now_iso(), **payload})
            elif event == "error":
                capture_error = payload.get("message") or payload.get("error")
                metadata["error"] = capture_error
            (output_dir / "metadata.json").write_text(json.dumps(metadata, ensure_ascii=False, indent=2), encoding="utf-8")
            emit(event, **payload)
        code = child.wait()
    finally:
        if timer:
            timer.cancel()
        if child.poll() is None:
            stop("shutdown")
            try:
                child.wait(timeout=15)
            except subprocess.TimeoutExpired:
                child.kill()
                child.wait()
        if child.stdin:
            child.stdin.close()
        child.stdout.close()
        error_reader.join(timeout=2)
    if code or capture_error:
        raise UserFacingError(str(capture_error or "Macの録音に失敗しました。録音済みのファイルは保存先を確認してください。"))
    if not args.skip_transcribe and not shutting_down.is_set():
        transcribe_pair(output_dir, args.model, "mlx")
        generate_transcript(output_dir)
        generate_prompt(output_dir)
    emit("complete", output_dir=str(output_dir.resolve()), message="録音を保存しました。" if shutting_down.is_set() else "処理が完了しました。")
    return 0


def transcribe_audio(audio_path: Path, model_name: str, transcribe_device: str = "auto", session: Any = None) -> dict[str, Any]:
    global CUDA_DISABLED
    if sys.platform == "darwin":
        from backend import mlx_transcription
        mlx_transcription.validate_model(model_name)
        if not has_non_silent_samples(audio_path):
            return {"source_file": audio_path.name, "language": "ja", "language_probability": None,
                    "runtime_device": "mlx", "compute_type": "float16", "segments": []}
        result = mlx_transcription.transcribe(
            prepare_audio_for_whisper(audio_path), model_name,
            status=lambda message: emit("status", message=message),
        )
        return {"source_file": audio_path.name, **result}
    from backend.windows_transcription import WindowsTranscriptionSession, ModelDownloadError
    if session is None:
        with WindowsTranscriptionSession() as single_audio_session:
            return transcribe_audio(audio_path, model_name, transcribe_device, single_audio_session)
    if not has_non_silent_samples(audio_path):
        return {
            "source_file": audio_path.name,
            "language": "ja",
            "language_probability": 0,
            "segments": [],
        }
    configure_cuda_dll_paths()

    whisper_audio_path = prepare_audio_for_whisper(audio_path)
    whisper_input: Any = str(whisper_audio_path)
    if sys.platform == "win32":
        import numpy as np

        with wave.open(str(whisper_audio_path), "rb") as stream:
            whisper_input = np.frombuffer(stream.readframes(stream.getnframes()), dtype="<i2").astype(np.float32)
        whisper_input /= 32768.0
    last_error: Exception | None = None
    for device, compute_type in whisper_runtime_attempts(transcribe_device):
        try:
            model = session.get_model(model_name, device, compute_type,
                status=lambda message: emit("status", message=message))
            emit("transcribing", file=audio_path.name)
            segments, info = model.transcribe(
                whisper_input,
                language="ja",
                vad_filter=True,
                beam_size=1,
                best_of=1,
            )
            segment_items = [
                {"start": round(segment.start, 3), "end": round(segment.end, 3), "text": segment.text.strip()}
                for segment in segments
                if segment.text.strip()
            ]
            selected_runtime = (device, compute_type)
            break
        except ModelDownloadError:
            raise
        except Exception as exc:  # noqa: BLE001
            last_error = exc
            if device == "cuda":
                CUDA_DISABLED = True
                code, message = classify_cuda_error(exc)
                emit("warning", warning_code=code, message=message, detail=str(exc))
                continue
            raise
    else:
        raise last_error or UserFacingError("Could not run the Whisper model.")
    return {
        "source_file": audio_path.name,
        "language": info.language,
        "language_probability": info.language_probability,
        "runtime_device": selected_runtime[0] if selected_runtime else "unknown",
        "compute_type": selected_runtime[1] if selected_runtime else "unknown",
        "segments": segment_items,
    }


def whisper_runtime_attempts(transcribe_device: str) -> list[tuple[str, str]]:
    if sys.platform == "darwin":
        raise UserFacingError("Macの文字起こしはMLX専用です。")
    if CUDA_DISABLED:
        return [("cpu", "int8")]
    if transcribe_device == "cuda":
        return [("cuda", "float16"), ("cpu", "int8")]
    if transcribe_device == "auto":
        return [("cuda", "float16"), ("cpu", "int8")]
    return [("cpu", "int8")]


def prepare_audio_for_whisper(audio_path: Path) -> Path:
    prepared_path = audio_path.with_name(f"{audio_path.stem}_whisper.wav")
    if prepared_path.exists() and prepared_path.stat().st_mtime >= audio_path.stat().st_mtime:
        return prepared_path
    ffmpeg = None if sys.platform == "darwin" else resolve_ffmpeg()
    if sys.platform in ("darwin", "win32") and ffmpeg is None:
        # Keep WAV conversion streaming and retain the derived WAV.
        import miniaudio

        with tempfile.NamedTemporaryFile(dir=audio_path.parent, suffix=".wav.part", delete=False) as handle:
            temporary = Path(handle.name)
        try:
            with wave.open(str(temporary), "wb") as target:
                target.setparams((1, 2, 16000, 0, "NONE", "not compressed"))
                for frames in miniaudio.stream_file(str(audio_path), nchannels=1, sample_rate=16000, frames_to_read=16384):
                    target.writeframesraw(frames.tobytes())
            os.replace(temporary, prepared_path)
        finally:
            temporary.unlink(missing_ok=True)
        return prepared_path

    if ffmpeg is None:
        return audio_path

    with tempfile.TemporaryDirectory(prefix="local-meeting-notes-") as temp_dir:
        temp_root = Path(temp_dir)
        temp_input = temp_root / "input.wav"
        temp_output = temp_root / "output.wav"
        shutil.copyfile(audio_path, temp_input)
        command = [
            ffmpeg,
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-i",
            str(temp_input),
            "-vn",
            "-ac",
            "1",
            "-ar",
            "16000",
            "-sample_fmt",
            "s16",
            str(temp_output),
        ]
        result = subprocess.run(command, text=True, capture_output=True, check=False, encoding="utf-8",
                                errors="replace", creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
        if result.returncode != 0:
            detail = (result.stderr or result.stdout).strip()
            suffix = f": {detail}" if detail else ""
            raise UserFacingError(f"Whisper用の音声変換に失敗しました{suffix}")
        shutil.copyfile(temp_output, prepared_path)
    return prepared_path


def transcribe_pair(output_dir: Path, model_name: str, transcribe_device: str = "auto") -> None:
    from backend.windows_transcription import WindowsTranscriptionSession
    # One process/job owns the model; mic and system share its weights.
    with WindowsTranscriptionSession() as session:
        _transcribe_pair(output_dir, model_name, transcribe_device, session)


def _transcribe_pair(output_dir: Path, model_name: str, transcribe_device: str, session: Any) -> None:
    if sys.platform == "darwin":
        from backend.mlx_transcription import validate_model
        validate_model(model_name)
        transcribe_device = "mlx"
    emit("transcription_started", model=model_name, transcribe_device=transcribe_device)
    failures = []
    for source, target in [("mic.wav", "mic_transcript.json"), ("system.wav", "system_transcript.json")]:
        emit("transcribing", file=source)
        try:
            result = transcribe_audio(output_dir / source, model_name, transcribe_device, session)
        except Exception as exc:  # noqa: BLE001
            failures.append(f"{source}: {exc}")
            write_log(output_dir, f"warning transcription failed for {source}: {exc}")
            emit("warning", message=f"Transcription failed for {source}: {exc}")
            result = {
                "source_file": source,
                "language": "ja",
                "language_probability": 0,
                "segments": [],
                "error": str(exc),
            }
            if sys.platform == "darwin":
                result.update(language_probability=None, runtime_device="mlx", compute_type="float16")
        (output_dir / target).write_text(json.dumps(result, ensure_ascii=False, indent=2), encoding="utf-8")
    if failures:
        raise UserFacingError("文字起こしに失敗しました。音声は保存されています。既存フォルダから再実行できます。 " + "; ".join(failures))
    emit("transcription_complete")


def format_offset(seconds: float) -> str:
    total = max(0, int(seconds))
    return f"{total // 60:02d}:{total % 60:02d}"


def load_segments(output_dir: Path) -> list[dict[str, Any]]:
    combined: list[dict[str, Any]] = []
    for source, name in [("mic", "mic_transcript.json"), ("system", "system_transcript.json")]:
        path = output_dir / name
        if not path.exists():
            continue
        data = json.loads(path.read_text(encoding="utf-8"))
        for segment in data.get("segments", []):
            text = str(segment.get("text", "")).strip()
            if text:
                combined.append({"source": source, "start": float(segment.get("start", 0)), "text": text})
    return sorted(combined, key=lambda item: item["start"])


def generate_transcript(output_dir: Path) -> Path:
    lines = ["# 文字起こし", ""]
    for segment in load_segments(output_dir):
        lines.append(f"* [{format_offset(segment['start'])}] [{segment['source']}] {segment['text']}")
    lines.extend(
        [
            "",
            "## 元ファイル",
            "",
            "* mic.wav",
            "* system.wav",
            "* mic_transcript.json",
            "* system_transcript.json",
            "",
            "## メモ",
            "",
            "* [mic] は自分のマイク音声",
            "* [system] はPC出力音声",
            "",
        ]
    )
    path = output_dir / "transcript.md"
    path.write_text("\n".join(lines), encoding="utf-8")
    emit("transcript_generated", file=str(path.resolve()))
    return path


def generate_prompt(output_dir: Path) -> Path:
    transcript_path = output_dir / "transcript.md"
    transcript = transcript_path.read_text(encoding="utf-8") if transcript_path.exists() else ""
    from backend.prompts import render_prompt, worker_template
    prompt = render_prompt(worker_template(), transcript)
    path = output_dir / "chatgpt_prompt.md"
    path.write_text(prompt, encoding="utf-8")
    emit("prompt_generated", file=str(path.resolve()))
    return path

def run_list_devices(_args: argparse.Namespace) -> int:
    if sys.platform == "darwin":
        from backend import macos
        payload = macos.invoke("list-devices")
        if not payload.get("ok"):
            raise UserFacingError(str(payload.get("error")))
        print(json.dumps(payload, ensure_ascii=False), flush=True)
        return 0
    devices = read_devices()
    if getattr(_args, "json", False):
        print(
            json.dumps(
                {
                    "devices": [
                        {
                            "index": device.index,
                            "name": device.name,
                            "channels": device.channels,
                            "sample_rate": device.sample_rate,
                            "is_loopback": device.is_loopback,
                            "is_input": device.is_input,
                            "kind": "system" if device.is_loopback else "mic" if device.is_input else "other",
                        }
                        for device in devices
                    ]
                },
                ensure_ascii=True,
            ),
            flush=True,
        )
        return 0
    for device in devices:
        flags = []
        if device.is_input and not device.is_loopback:
            flags.append("mic")
        if device.is_loopback:
            flags.append("loopback")
        print(f"[{device.index}] {'/'.join(flags) or 'other'} {device.name} ({device.channels}ch, {device.sample_rate}Hz)")
    return 0


def run_generate(args: argparse.Namespace) -> int:
    output_dir = Path(args.output_dir)
    if args.transcribe:
        transcribe_pair(output_dir, args.model, args.transcribe_device)
    generate_transcript(output_dir)
    generate_prompt(output_dir)
    return 0


def build_parser() -> argparse.ArgumentParser:
    from backend.mlx_transcription import DEFAULT_MODEL
    from backend.windows_transcription import DEFAULT_MODEL as WINDOWS_MODEL, DEFAULT_DEVICE
    default_model = DEFAULT_MODEL if sys.platform == "darwin" else WINDOWS_MODEL
    default_device = "mlx" if sys.platform == "darwin" else DEFAULT_DEVICE
    parser = argparse.ArgumentParser(description="Local Meeting Notes backend")
    subparsers = parser.add_subparsers(dest="command", required=True)

    list_devices = subparsers.add_parser("list-devices")
    list_devices.add_argument("--json", action="store_true")
    list_devices.set_defaults(func=run_list_devices)

    record = subparsers.add_parser("record")
    record.add_argument("--duration", type=int, default=None, help="Stop automatically after this many seconds.")
    record.add_argument("--output-dir", default=None)
    record.add_argument("--mic-device-index", type=int, default=None)
    record.add_argument("--mic-device-id", default=None)
    record.add_argument("--system-device-index", type=int, default=None)
    record.add_argument("--model", default=default_model)
    record.add_argument("--transcribe-device", choices=["cpu", "auto", "cuda", "mlx"] if sys.platform == "darwin" else ["cpu", "auto", "cuda"], default=default_device)
    record.add_argument("--skip-transcribe", action="store_true")
    record.set_defaults(func=run_record)

    record_one = subparsers.add_parser("record-one")
    record_one.add_argument("--output-dir")
    record_one.add_argument("--monitor-only", action="store_true")
    record_one.add_argument("--source", choices=["mic", "system"])
    record_one.add_argument("--file-name", default="monitor.wav")
    record_one.add_argument("--device-index", type=int)
    record_one.add_argument("--duration", type=int, default=None)
    record_one.set_defaults(func=run_record_one)

    generate = subparsers.add_parser("generate")
    generate.add_argument("output_dir")
    generate.add_argument("--model", default=default_model)
    generate.add_argument("--transcribe", action="store_true")
    generate.add_argument("--transcribe-device", choices=["cpu", "auto", "cuda", "mlx"] if sys.platform == "darwin" else ["cpu", "auto", "cuda"], default=default_device)
    generate.set_defaults(func=run_generate)
    return parser


def main() -> int:
    configure_standard_streams()
    parser = build_parser()
    args = parser.parse_args()
    try:
        return int(args.func(args))
    except UserFacingError as exc:
        emit("error", message=str(exc))
        return 2
    except Exception as exc:
        emit("error", message=f"処理に失敗しました: {exc}")
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
