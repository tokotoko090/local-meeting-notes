import io
import queue
import tempfile
import threading
import unittest
import wave
from pathlib import Path
from unittest.mock import Mock, patch

from backend import meeting_notes as notes
from backend import server


class WindowsRecordingTests(unittest.TestCase):
    def test_mic_recorder_failure_still_transcribes_saved_system_audio(self):
        with tempfile.TemporaryDirectory() as folder:
            output_dir = Path(folder)
            with wave.open(str(output_dir / "system.wav"), "wb") as output:
                output.setparams((2, 2, 48000, 0, "NONE", "not compressed"))
                output.writeframes(b"\x01\x00\x00\x00" * 100)
            mic = Mock(returncode=1, stdout=io.StringIO(), stderr=io.StringIO())
            system = Mock(returncode=0, stdout=io.StringIO(), stderr=io.StringIO())
            args = Mock(output_dir=folder, duration=0, skip_transcribe=False, model="base",
                        transcribe_device="cpu")
            with (
                patch.object(notes.sys, "platform", "win32"),
                patch.object(notes, "resolve_ffmpeg", return_value="ffmpeg"),
                patch.object(notes, "read_devices"),
                patch.object(notes, "choose_microphone", return_value=notes.AudioDevice(1, "mic", 1, 48000, False, True)),
                patch.object(notes, "choose_loopback", return_value=notes.AudioDevice(2, "loopback", 2, 48000, True, False)),
                patch.object(notes.subprocess, "Popen", side_effect=[mic, system]),
                patch.object(notes, "emit") as emit,
                patch.object(notes, "transcribe_pair") as transcribe,
                patch.object(notes, "generate_transcript"),
                patch.object(notes, "generate_prompt"),
            ):
                self.assertEqual(notes.run_record(args), 0)
            transcribe.assert_called_once_with(output_dir, "base", "cpu")
            self.assertTrue(any(call.args == ("warning",) and "mic.wav" in call.kwargs["message"]
                                for call in emit.call_args_list))
            self.assertIn("mic.wav: recorder exited with code 1", (output_dir / "app.log").read_text(encoding="utf-8"))

    def test_window_close_leaves_running_workers_untouched(self):
        for worker_name in ("RECORDER", "TRANSCRIBER"):
            worker = Mock()
            worker.poll.return_value = None
            with (
                self.subTest(worker=worker_name),
                patch.object(server, "SHUTTING_DOWN", False),
                patch.object(server, worker_name, worker),
                patch.object(server, "stop_audio_monitor") as stop_monitor,
            ):
                self.assertEqual(server.shutdown_app(idle_only=True), {"ok": False, "busy": True})
                self.assertFalse(server.SHUTTING_DOWN)
                worker.stdin.write.assert_not_called()
                stop_monitor.assert_not_called()

    def test_stop_unblocks_silent_loopback_and_finalizes_wav(self):
        reading = threading.Event()
        interrupted = threading.Event()
        stop = threading.Event()
        errors = queue.Queue()
        stream = Mock()

        def blocking_read(*args, **kwargs):
            reading.set()
            if not interrupted.wait(3):
                raise RuntimeError('read was never interrupted')
            raise OSError('Stream is stopped')

        stream.read.side_effect = blocking_read
        stream.stop_stream.side_effect = interrupted.set
        stream.is_active.return_value = False
        pa = Mock()
        pa.open.return_value = stream
        audio = Mock()
        audio.PyAudio.return_value = pa
        with tempfile.TemporaryDirectory() as folder, patch.object(notes, 'import_audio', return_value=audio):
            worker = threading.Thread(target=notes.record_device, kwargs={
                'stop_event': stop, 'error_queue': errors, 'output_dir': Path(folder),
                'file_name': 'system.wav',
                'device': notes.AudioDevice(1, 'loopback', 2, 48000, True, False),
            })
            worker.start()
            try:
                self.assertTrue(reading.wait(1))
                stop.set()
                worker.join(2)
                self.assertFalse(worker.is_alive())
                self.assertTrue(errors.empty())
                stream.stop_stream.assert_called_once()
                stream.close.assert_called_once()
                pa.terminate.assert_called_once()
                with wave.open(str(Path(folder) / 'system.wav'), 'rb') as saved:
                    self.assertEqual(saved.getnchannels(), 2)
                    self.assertEqual(saved.getnframes(), 0)
            finally:
                stop.set()
                interrupted.set()
                worker.join(3)

    def test_read_failure_is_reported_without_stop(self):
        stream = Mock()
        stream.read.side_effect = OSError('device disconnected')
        stream.is_active.return_value = False
        audio = Mock()
        audio.PyAudio.return_value.open.return_value = stream
        errors = queue.Queue()
        with tempfile.TemporaryDirectory() as folder, patch.object(notes, 'import_audio', return_value=audio):
            notes.record_device(
                stop_event=threading.Event(), error_queue=errors, output_dir=Path(folder),
                file_name='mic.wav', device=notes.AudioDevice(1, 'microphone', 1, 48000, False, True),
            )
        self.assertEqual(errors.get_nowait(), 'mic.wav: device disconnected')
        stream.close.assert_called_once()


if __name__ == '__main__':
    unittest.main()
