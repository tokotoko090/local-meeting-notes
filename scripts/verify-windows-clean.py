"""Installer and first-model acceptance test in an isolated Windows profile."""
import argparse
import ctypes
from ctypes import wintypes
import hashlib
import json
import math
import os
from pathlib import Path
import socket
import struct
import subprocess
import tempfile
import time
import urllib.request
import wave
import winreg
from contextlib import contextmanager


PRODUCTS = ("LocalMeetingNotes", "LocalMeetingNotesDev")
KEY = r"Software\Microsoft\Windows\CurrentVersion\Uninstall"


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def poll(action, timeout=60):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        try:
            if result := action():
                return result
        except (OSError, ValueError):
            pass
        time.sleep(.25)
    raise TimeoutError(action)


def call(address, route, body=None):
    request = urllib.request.Request(address + route,
        data=json.dumps(body).encode() if body is not None else None,
        headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(request, timeout=15) as response:
        return json.load(response)


@contextmanager
def preserve_registration():
    powershell = Path(os.environ["SystemRoot"]) / "System32/WindowsPowerShell/v1.0/powershell.exe"
    desktop, programs = subprocess.check_output([str(powershell), "-NoProfile", "-Command",
        "[Console]::OutputEncoding=[Text.Encoding]::UTF8; "
        "[Environment]::GetFolderPath('DesktopDirectory'); [Environment]::GetFolderPath('Programs')"],
        encoding="utf-8").splitlines()
    links = {}
    for name in ("Local Meeting Notes", "Local Meeting Notes (Dev)"):
        for path in (Path(desktop) / (name + ".lnk"), Path(programs) / name / (name + ".lnk"),
                     Path(programs) / name / "Uninstall.lnk"):
            links[path] = path.read_bytes() if path.is_file() else None
    saved = {}
    for product in PRODUCTS:
        key = KEY + chr(92) + product
        try:
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key) as handle:
                saved[key] = [winreg.EnumValue(handle, i) for i in range(winreg.QueryInfoKey(handle)[1])]
        except FileNotFoundError:
            saved[key] = None
    try:
        yield
    finally:
        for path, data in links.items():
            if data is None:
                path.unlink(missing_ok=True)
            else:
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(data)
        for key, values in saved.items():
            if values is None:
                try:
                    winreg.DeleteKey(winreg.HKEY_CURRENT_USER, key)
                except FileNotFoundError:
                    pass
            else:
                with winreg.CreateKey(winreg.HKEY_CURRENT_USER, key) as handle:
                    for name, value, kind in values:
                        winreg.SetValueEx(handle, name, 0, kind, value)


def install(installer, destination, env):
    subprocess.run(f'"{installer.resolve(strict=True)}" /S /D={destination}', env=env, check=True, timeout=180)


@contextmanager
def running(executable, data, env, offline=False, legacy=False):
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        port = listener.getsockname()[1]
    options = {**env, "LOCAL_MEETING_NOTES_DATA_ROOT": str(data), "LOCAL_MEETING_NOTES_PORT": str(port),
               "HF_HUB_OFFLINE": "1" if offline else "0"}
    log = data / "desktop/electron.log"
    previous = log.stat().st_size if log.exists() else 0
    process = subprocess.Popen([str(executable)], cwd=executable.parent, env=options,
        creationflags=subprocess.CREATE_NO_WINDOW)
    address = f"http://127.0.0.1:{port}" if legacy else None

    def locate():
        if process.poll() is not None:
            raise RuntimeError(f"Application exited: {process.returncode}")
        if legacy:
            return address if call(address, "/api/health")["ok"] else None
        for line in log.read_bytes()[previous:].splitlines()[::-1]:
            if b'"event": "server_ready"' in line:
                candidate = json.loads(line[line.index(b"{"):])["url"]
                if call(candidate, "/api/health")["ok"]:
                    return candidate

    try:
        address = poll(locate)
        yield address, process
    finally:
        try:
            if address and process.poll() is None:
                call(address, "/api/shutdown", {})
                process.wait(timeout=35)
        finally:
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=10)


def main():
    arguments = argparse.ArgumentParser()
    for edition in ("stable", "dev", "legacy"):
        arguments.add_argument("--" + edition, required=True, type=Path)
    options = arguments.parse_args()
    assert digest(options.legacy) == "11746c739fe47c6d8b8b9cb89a8d46c1708122ed69ef82ede0370d94c3ee1dd9"
    with tempfile.TemporaryDirectory(prefix="lmn-clean-") as work, preserve_registration():
        root = Path(work).resolve()
        stable, dev, dev_data = (root / name for name in ("日本語 Stable", "日本語 Dev", "Dev 設定"))
        hf = root / "empty-hf"
        system = Path(os.environ["SystemRoot"]) / "System32"
        remove = {"hf_token", "hugging_face_hub_token", "hf_endpoint", "pythonpath", "pythonhome", "local_meeting_notes_gpu_runtime"}
        env = {key: value for key, value in os.environ.items() if key.lower() not in remove}
        env.update(PATH=str(system), HF_HOME=str(hf), HF_HUB_CACHE=str(hf / "hub"),
            HF_XET_CACHE=str(hf / "xet"), HF_HUB_DISABLE_IMPLICIT_TOKEN="1", LOCAL_MEETING_NOTES_OPEN_BROWSER="0")
        install(options.legacy, stable, env)
        sample = stable / "output" / "検証録音"
        sample.mkdir(parents=True)
        audio = sample / "system.wav"
        with wave.open(str(audio), "wb") as wav:
            wav.setparams((1, 2, 32000, 0, "NONE", "not compressed"))
            wav.writeframes(b"".join(struct.pack("<h", round(5000 * math.sin(i * .05))) for i in range(32000 * 4)))
        original = digest(audio)
        stable_exe = stable / "LocalMeetingNotes.exe"
        with running(stable_exe, stable, env, legacy=True) as (address, _):
            assert call(address, "/api/health")["server_version"] == "1.0.0"
            assert call(address, "/api/settings", {"model": "base", "transcribe_device": "cpu"})["ok"]
        settings = stable / "settings.json"
        before = digest(settings)
        install(options.stable, stable, env)
        install(options.dev, dev, env)
        assert digest(settings) == before and digest(audio) == original and not hf.exists()

        ffmpeg = stable / "resources/backend/vendor/lmn-ffmpeg/ffmpeg.exe"
        target = root / "変換済み.wav"
        subprocess.run([str(ffmpeg), "-loglevel", "error", "-y", "-i", str(audio),
                        "-ac", "1", "-ar", "16000", str(target)], env=env, check=True, timeout=35)
        with wave.open(str(target), "rb") as converted:
            assert converted.getframerate() == 16000 and converted.getnframes() > 0
        route = "/api/model-setup?model=base"
        dev_exe = dev / "LocalMeetingNotesDev.exe"
        with running(stable_exe, stable, env) as (address, _), running(dev_exe, dev_data, env) as (dev_address, _):
            assert address != dev_address and call(address, "/api/settings")["model"] == "base"
            assert call(dev_address, route)["state"] == call(address, route)["state"] == "missing"
            assert call(address, "/api/model-setup", {"model": "base"})["ok"]

            def prepared():
                state = call(address, route)
                if state["state"] == "error":
                    raise RuntimeError(state["error"])
                return state["state"] == "ready"

            poll(prepared, 350)
            assert call(dev_address, route)["state"] == "ready"

        with running(dev_exe, dev_data, env, offline=True) as (address, _):
            assert call(address, route)["state"] == "ready"
            assert call(address, "/api/transcribe-existing",
                {"outputDir": str(sample), "model": "base", "transcribeDevice": "cpu"})["ok"]
            poll(lambda: (sample / "chatgpt_prompt.md").is_file(), 100)
            result = json.loads((sample / "system_transcript.json").read_text(encoding="utf-8"))
            assert result["runtime_device"] == "cpu" and result["compute_type"] == "int8"
            assert (sample / "transcript.md").is_file() and digest(audio) == original
        verify_automatic_update(root, stable, env, options.stable.resolve(), route)
        assert digest(settings) == before and digest(audio) == original
    print("PASS clean installers, v1.0.0 overwrite, settings/audio, bundled FFmpeg, first model, shared cache, offline CPU, prompt and automatic update.")


def close_window(process):
    user = ctypes.windll.user32
    callback = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    user.PostMessageW.argtypes = (wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM)

    def locate():
        matching = []

        @callback
        def visit(window, _):
            owner = wintypes.DWORD()
            user.GetWindowThreadProcessId(window, ctypes.byref(owner))
            if owner.value == process.pid and user.IsWindowVisible(window):
                matching.append(window)
            return True

        user.EnumWindows(visit, 0)
        return matching[0] if matching else None

    assert user.PostMessageW(poll(locate), 0x0010, 0, 0)
    assert process.wait(timeout=45) == 0


def verify_automatic_update(root, stable, env, installer, model_route):
    archive = stable / "resources/app.asar"
    expected = digest(archive)
    fixture = root / "update-fixture.json"
    version = installer.stem.removeprefix("LocalMeetingNotesSetup-")
    fixture.write_text(json.dumps({
        "installer": str(installer),
        "release": {"tag_name": f"v{version}", "draft": False, "prerelease": False, "assets": [{
            "name": installer.name, "state": "uploaded", "size": installer.stat().st_size,
            "digest": "sha256:" + digest(installer),
            "browser_download_url": f"https://github.com/tokotoko090/local-meeting-notes/releases/download/v{version}/{installer.name}",
        }]},
    }), encoding="utf-8")
    repackage = Path(__file__).with_name("windows-update-fixture.cjs")
    subprocess.run(["node", str(repackage), str(archive), str(root / "fixture-app")], check=True, timeout=30)
    assert digest(archive) != expected
    executable = stable / "LocalMeetingNotes.exe"
    updates = stable / "updates"
    with running(executable, stable, {**env, "LMN_UPDATE_FIXTURE": str(fixture)}) as (address, process):
        assert call(address, "/api/health")["server_version"] == "1.0.1"
        poll(lambda: (updates / installer.name).is_file(), 120)
        close_window(process)

    def applied():
        failure = updates / "update-error.txt"
        if failure.is_file():
            raise RuntimeError(failure.read_text(encoding="utf-8"))
        return digest(archive) == expected and not (updates / "applying").exists()

    poll(applied, 200)
    with running(executable, stable, env, offline=True) as (address, _):
        assert call(address, "/api/health")["server_version"] == version
        assert call(address, model_route)["state"] == "ready"


if __name__ == "__main__":
    main()
