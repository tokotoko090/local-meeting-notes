# Third-party software

## Windows installer

- Electron and Chromium notices are included as `LICENSE` and `LICENSES.chromium.html`. The Electron source and pinned Chromium and FFmpeg revisions are listed in the [Electron 42.11.18 source and DEPS](https://github.com/electron/electron/tree/v42.11.18). The Electron media DLL comes from the unmodified [Windows Electron distribution](https://github.com/electron/electron/releases/tag/v42.11.18).
- Python dependency versions and available distribution license files are in `resources/backend/_internal/licenses`. The Python runtime license is included there. PyInstaller's license includes its bootloader exception.
- Windows converts recorded WAVs with a separate FFmpeg 9.1 executable built from the unmodified upstream source without GPL, nonfree or external codec libraries. The LGPL license texts and source SHA-256 are installed with the executable. The corresponding source archive and build script are included in the Windows Release as `ffmpeg-9.1-windows-source.zip`. See [FFmpeg legal information](https://ffmpeg.org/legal.html).
- Windows passes PCM samples to [faster-whisper](https://github.com/SYSTRAN/faster-whisper). The bundled faster-whisper 1.2.1 makes its optional decoder import lazy. See `LocalMeetingNotes.spec` for the build change. [python-miniaudio](https://github.com/irmen/pyminiaudio) also supports WAV conversion in development environments.
- The installer excludes the standalone Gyan FFmpeg executable, the PyAV wheel, NVIDIA CUDA/cuDNN runtime packages and speech model weights. Optional GPU runtimes and models are obtained separately when selected.

## macOS distribution

- Electron and Chromium notices are included in the packaged application. See the Electron source and Chromium revision linked above.
- Python dependency distribution notices and the Python runtime license are in the packaged backend's <code>_internal/licenses</code> directory. MLX and MLX Whisper are distributed under their respective upstream licenses. Speech model weights are downloaded separately.
- The backend converts PCM WAV files with [python-miniaudio](https://github.com/irmen/pyminiaudio). The macOS application excludes Homebrew FFmpeg and the PyAV wheel. Electron's own Chromium media frameworks remain part of the unmodified Electron runtime.
