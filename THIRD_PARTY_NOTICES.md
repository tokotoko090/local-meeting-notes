# Third-party software

## Windows installer

- Electron and Chromium notices are included as `LICENSE` and `LICENSES.chromium.html`. The Electron source and pinned Chromium and FFmpeg revisions are listed in the [Electron 42.11.18 source and DEPS](https://github.com/electron/electron/tree/v42.11.18). The Electron media DLL comes from the unmodified [Windows Electron distribution](https://github.com/electron/electron/releases/tag/v42.11.18).
- Python dependency versions and available distribution license files are in `resources/backend/_internal/licenses`. The Python runtime license is included there. PyInstaller's license includes its bootloader exception.
- Windows converts recorded WAVs with [python-miniaudio](https://github.com/irmen/pyminiaudio) and passes PCM samples to [faster-whisper](https://github.com/SYSTRAN/faster-whisper). The bundled faster-whisper 1.2.1 makes its optional decoder import lazy. See `LocalMeetingNotes.spec` for the build change.
- The installer excludes the standalone Gyan FFmpeg executable, the PyAV wheel, NVIDIA CUDA/cuDNN runtime packages and speech model weights. Optional GPU runtimes and models are obtained separately when selected.
