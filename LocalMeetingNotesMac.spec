# Build on Apple Silicon using the same Python environment as runtime tests.
from pathlib import Path
from importlib.metadata import distributions
import sys
import sysconfig
from PyInstaller.utils.hooks import collect_data_files, collect_dynamic_libs, collect_submodules, copy_metadata

datas = [('package.json', 'build-metadata')]
binaries = []
for distribution in distributions():
    name = distribution.metadata['Name']
    for entry in distribution.files or ():
        if entry.parts[0].endswith('.dist-info') and 'licenses' in entry.parts[1:]:
            datas.append((str(distribution.locate_file(entry)), str(Path('licenses', name, *entry.parts[2:-1]))))
        elif entry.parts[0].endswith('.dist-info') and entry.name.lower().startswith(('license', 'copying', 'notice')):
            datas.append((str(distribution.locate_file(entry)), str(Path('licenses', name))))
for python_license in (Path(sysconfig.get_path('stdlib')) / 'LICENSE.txt', Path(sys.base_prefix) / 'LICENSE.txt'):
    if python_license.is_file():
        datas.append((str(python_license), 'licenses/Python'))
        break
for package in ('mlx', 'mlx_whisper', 'tiktoken', 'huggingface_hub', 'certifi'):
    datas += collect_data_files(package)
for package in ('mlx', 'llvmlite'):
    binaries += collect_dynamic_libs(package)
# Keep package discovery metadata and tokenizer plugins available offline.
for package in ('mlx', 'mlx-whisper', 'huggingface_hub', 'tiktoken'):
    datas += copy_metadata(package)
# mlx.core imports these Python helpers from C++, invisible to static analysis.
hiddenimports = ['backend.macos', 'miniaudio', 'mlx.core', 'mlx._reprlib_fix', 'mlx.__array_api_info', 'mlx_whisper', 'hf_xet']
hiddenimports += collect_submodules('tiktoken_ext')
a = Analysis(['app_launcher.py'], pathex=[str(Path.cwd())], binaries=binaries, datas=datas,
             hiddenimports=hiddenimports,
             excludes=['av', 'pyaudiowpatch', 'faster_whisper', 'ctranslate2', 'onnxruntime', 'mlx_whisper.torch_whisper', 'torch', 'tensorflow', 'pandas', 'pytest', 'tkinter'],
             noarchive=False)
pyz = PYZ(a.pure)
exe = EXE(pyz, a.scripts, [], exclude_binaries=True, name='LocalMeetingNotesBackend',
          console=True, target_arch='arm64', codesign_identity=None)
coll = COLLECT(exe, a.binaries, a.datas, strip=False, upx=False, name='LocalMeetingNotesBackend')
