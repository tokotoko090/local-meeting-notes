# Third-party software

## Local Meeting Notes 1.3

- Rust dependencies, including Tauri, and the React, React DOM, Scheduler and Lucide React licenses are listed in `notices/dependencies.txt` under the application resources. The file includes build dependencies and links to the exact, unmodified crate sources, including all Mozilla Public License 2.0 components.
- The native inference engine is [whisper.cpp](https://github.com/ggml-org/whisper.cpp). The app downloads [OpenAI Whisper](https://github.com/openai/whisper) model weights separately. Their MIT license is included in the dependency notices.
- `test.wav` contains the first 5.96 seconds of the [whisper.cpp JFK sample](https://github.com/ggml-org/whisper.cpp/blob/b5907/samples/jfk.wav). It is an excerpt of the [public-domain presidential inaugural address of January 20, 1961](https://commons.wikimedia.org/wiki/File:JFK_inaugural_address.ogg), used solely to test local inference.

### Windows runtimes

- The CPU and GPU engines include `LICENSE-whisper.cpp.txt`. The GPU engine uses the [CUDA 12.4 runtime and cuBLAS](https://docs.nvidia.com/cuda/archive/12.4.0/eula/index.html) for NVIDIA GPUs. See `resources/gpu/NVIDIA-CUDA-12.4-EULA.html` and `resources/notices/runtime-terms.txt`.
- The Microsoft Visual C++ runtime and OpenMP files come from the [Visual Studio redistributable directories](https://learn.microsoft.com/en-us/visualstudio/releases/2022/redistribution). Windows uses the separately installed Microsoft Edge WebView2 Runtime.

## Earlier releases through 1.2.2

### Windows installer

- Electron and Chromium notices are included as `LICENSE` and `LICENSES.chromium.html`. The Electron source and pinned Chromium and FFmpeg revisions are listed in the [Electron 42.11.18 source and DEPS](https://github.com/electron/electron/tree/v42.11.18). The Electron media DLL comes from the unmodified [Windows Electron distribution](https://github.com/electron/electron/releases/tag/v42.11.18).
- Python dependency versions and available distribution license files are in `resources/backend/_internal/licenses`. The Python runtime license is included there. PyInstaller's license includes its bootloader exception.
- Windows converts recorded WAVs with a separate FFmpeg 9.1 executable built from the unmodified upstream source without GPL, nonfree or external codec libraries. The LGPL license texts and source SHA-256 are installed with the executable. The corresponding source archive and build script are included in the Windows Release as `ffmpeg-9.1-windows-source.zip`. See [FFmpeg legal information](https://ffmpeg.org/legal.html).
- Windows passes PCM samples to [faster-whisper](https://github.com/SYSTRAN/faster-whisper). The bundled faster-whisper 1.2.1 makes its optional decoder import lazy. See `LocalMeetingNotes.spec` for the build change. [python-miniaudio](https://github.com/irmen/pyminiaudio) also supports WAV conversion in development environments.
- The installer excludes the standalone Gyan FFmpeg executable, the PyAV wheel, NVIDIA CUDA/cuDNN runtime packages and speech model weights. Optional GPU runtimes and models are obtained separately when selected.

### macOS distribution

- Electron and Chromium notices are included in the packaged application. See the Electron source and Chromium revision linked above.
- Python dependency distribution notices and the Python runtime license are in the packaged backend's <code>_internal/licenses</code> directory. MLX and MLX Whisper are distributed under their respective upstream licenses. Speech model weights are downloaded separately.
- The backend converts PCM WAV files with [python-miniaudio](https://github.com/irmen/pyminiaudio). The macOS application excludes Homebrew FFmpeg and the PyAV wheel. Electron's own Chromium media frameworks remain part of the unmodified Electron runtime.
