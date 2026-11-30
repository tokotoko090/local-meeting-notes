"""Verify the licensed WAV-only Windows build input and its source archive."""
import hashlib
from pathlib import Path
import re
import subprocess
import sys

from prepare_windows_ffmpeg import validate_standalone

root = Path(sys.argv[1]).resolve(strict=True)
source_sha = "1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433"
expected = {"ffmpeg.exe", "ffmpeg-9.1.tar.xz"}
for line in (root / "SHA256SUMS").read_text(encoding="ascii").splitlines():
    digest, name = line.split("  ", 1)
    if name not in expected or not re.fullmatch("[0-9a-f]{64}", digest):
        raise ValueError("Unexpected FFmpeg checksum entry.")
    expected.remove(name)
    with (root / name).open("rb") as file:
        if hashlib.file_digest(file, "sha256").hexdigest() != digest or (name.endswith(".xz") and digest != source_sha):
            raise ValueError("FFmpeg input SHA-256 mismatch.")
if expected or not all((root / ("COPYING." + name)).is_file() for name in ("LGPLv2.1", "LGPLv3")):
    raise ValueError("The FFmpeg distribution or its notices are incomplete.")
binary = root / "ffmpeg.exe"
version = subprocess.check_output([str(binary), "-version"], text=True, encoding="utf-8", timeout=30)
if not version.startswith("ffmpeg version 9.1 ") or "--disable-autodetect" not in version or any(
    flag in version for flag in ("--enable-gpl", "--enable-nonfree", "--enable-lib")
):
    raise ValueError("The FFmpeg configuration does not match the WAV-only license review.")
validate_standalone(binary)
