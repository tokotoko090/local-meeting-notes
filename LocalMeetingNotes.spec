# -*- mode: python ; coding: utf-8 -*-

from importlib.metadata import distribution, packages_distributions
from pathlib import Path
import re
import shutil
import sys

from PyInstaller.utils.hooks import collect_data_files, collect_dynamic_libs


# Windows feeds faster-whisper PCM samples directly. Make its optional PyAV
# decoder lazy so the bundle does not need the GPL-configured PyAV wheel.
whisper = distribution("faster-whisper")
if whisper.version != "1.2.1":
    raise RuntimeError("Recheck the Windows audio dependency against this faster-whisper version.")
staged = Path(workpath) / "windows-python"
staged.mkdir()
shutil.copytree(whisper.locate_file("faster_whisper"), staged / "faster_whisper")
audio = staged / "faster_whisper" / "audio.py"
source = audio.read_text(encoding="utf-8")
anchor = "    resampler = av.audio.resampler.AudioResampler("
if source.count("\nimport av\n") != 1 or source.count(anchor) != 1:
    raise RuntimeError("The upstream faster-whisper audio adapter has changed.")
audio.write_text(source.replace("\nimport av\n", "\n").replace(anchor, "    import av\n\n" + anchor), encoding="utf-8")


datas = [
    ("dist", "dist"),
    ("package.json", "build-metadata"),
]

# NSIS installs ffmpeg beside the executable, outside PyInstaller's temporary tree.

for package_name in ("faster_whisper", "tokenizers", "huggingface_hub", "onnxruntime"):
    datas += collect_data_files(package_name)

datas += collect_dynamic_libs("ctranslate2")
datas += collect_dynamic_libs("onnxruntime")

hiddenimports = [
    "_cffi_backend",
    "_miniaudio",
    "ctranslate2",
    "faster_whisper",
    "faster_whisper.audio",
    "faster_whisper.transcribe",
    "huggingface_hub",
    "onnxruntime",
    "onnxruntime.capi",
    "onnxruntime.capi._pybind_state",
    "pyaudiowpatch",
    "tokenizers",
]

excludes = [
    "av",
    "fairseq",
    "librosa",
    "numba",
    "opennmt",
    "pandas",
    "pytest",
    "scipy",
    "sklearn",
    "tensorflow",
    "torch",
    "transformers",
]


a = Analysis(
    ["app_launcher.py"],
    pathex=[str(staged)],
    binaries=[],
    datas=datas,
    hiddenimports=hiddenimports,
    hookspath=[],
    hooksconfig={},
    runtime_hooks=[],
    excludes=excludes,
    noarchive=False,
    optimize=0,
)

# CUDA remains an optional user-installed runtime. Recent CTranslate2 wheels
# include a cuDNN dispatcher which must not override the managed GPU runtime.
cuda_dll = re.compile(r"^(?:cublas|cudnn|cudart|cufft|curand|cusolver|cusparse|nvrtc|nvjitlink|nvcuda).*\.dll$", re.IGNORECASE)
a.binaries = [entry for entry in a.binaries if not cuda_dll.fullmatch(Path(entry[0]).name)]

license_dir = Path(workpath) / "licenses"
license_dir.mkdir()
python_license = Path(sys.base_prefix) / "LICENSE.txt"
shutil.copy2(python_license, license_dir / "Python-LICENSE.txt")
owners = packages_distributions()
modules = {name.split(".")[0] for name, _, _ in a.pure}
modules |= {Path(name).parts[0] for name, _, _ in a.binaries}
package_names = {owner for module in modules for owner in owners.get(module, [])}
package_names |= {"cffi", "pyinstaller", "pyaudiowpatch", "faster-whisper", "miniaudio"}
inventory = []
for name in sorted(package_names):
    package = distribution(name)
    inventory.append(f"{name}=={package.version}")
    for entry in package.files or ():
        if entry.is_absolute() or ".." in entry.parts:
            continue
        if not any(word in entry.name.lower() for word in ("license", "copying", "notice", "copyright")):
            continue
        source_file = package.locate_file(entry)
        if source_file.is_file():
            destination = license_dir / name / Path(*entry.parts)
            destination.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(source_file, destination)
(license_dir / "python-packages.txt").write_text("\n".join(inventory) + "\n", encoding="utf-8")
from PyInstaller.building.datastruct import Tree
a.datas += Tree(str(license_dir), prefix="licenses")
pyz = PYZ(a.pure)

exe = EXE(
    pyz,
    a.scripts,
    [],
    exclude_binaries=True,
    name="LocalMeetingNotesBackend",
    debug=False,
    bootloader_ignore_signals=False,
    strip=False,
    upx=True,
    upx_exclude=[],
    runtime_tmpdir=None,
    console=True,
    disable_windowed_traceback=False,
    argv_emulation=False,
    target_arch=None,
    codesign_identity=None,
    entitlements_file=None,
)

coll = COLLECT(
    exe, a.binaries, a.datas,
    strip=False, upx=True, name="LocalMeetingNotesBackend",
)
