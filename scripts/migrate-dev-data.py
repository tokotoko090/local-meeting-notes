"""Copy a closed legacy desktop profile into a new Dev profile."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import stat
import sys
import tempfile


def linked(path: Path) -> bool:
    return path.is_symlink() or bool(getattr(path.lstat(), "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT)


def digest(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def checked_copy(source: Path, target: Path) -> None:
    if linked(source):
        raise ValueError(f"Linked source path: {source.name}")
    if source.is_dir():
        target.mkdir()
        for entry in source.iterdir():
            checked_copy(entry, target / entry.name)
    else:
        before = source.stat()
        shutil.copy2(source, target)
        if digest(source) != digest(target) or before.st_mtime_ns != source.stat().st_mtime_ns:
            raise ValueError(f"Source changed or failed verification: {source.name}")


def migrate(source: Path, target: Path) -> tuple[int, int]:
    if target.exists() or target.is_symlink():
        raise FileExistsError("Dev settings already exist. Migration requires a new destination.")
    settings_file = source / "settings.json"
    if linked(settings_file):
        raise ValueError("Settings path is a link.")
    original = settings_file.read_bytes()
    settings = json.loads(original)
    output = source / "output" if sys.platform == "win32" else Path.home() / "Documents/Local Meeting Notes"
    configured = settings.get("output_root")
    roots = [output.resolve()]
    if configured:
        selected = (source / configured).resolve()
        if not selected.is_dir():
            raise FileNotFoundError("The configured recording folder is unavailable.")
        if selected not in roots:
            roots.append(selected)
    target.parent.mkdir(parents=True, exist_ok=True)
    working = Path(tempfile.mkdtemp(prefix=".lmn-dev-migration-", dir=target.parent))
    try:
        recordings = working / "output"
        recordings.mkdir()
        count = 0
        for root in roots:
            if not root.is_dir():
                continue
            for folder in sorted(root.iterdir()):
                if linked(folder) or not folder.is_dir():
                    continue
                if not any((folder / name).is_file() for name in ("metadata.json", "mic.wav", "system.wav")):
                    continue
                dest = recordings / folder.name
                if dest.exists():
                    dest = recordings / (folder.name + "-imported")
                checked_copy(folder, dest)
                count += 1
        if settings_file.read_bytes() != original:
            raise ValueError("Settings changed during migration.")
        runtime = source / "gpu-runtime"
        if sys.platform == "win32" and runtime.is_dir():
            checked_copy(runtime, working / "gpu-runtime")
        (working / "migration-original-settings.json").write_bytes(original)
        settings["output_root"] = str(target / "output")
        (working / "settings.json").write_text(json.dumps(settings, ensure_ascii=False, indent=2), encoding="utf-8")
        files = sum(file.is_file() for file in recordings.rglob("*"))
        if target.exists():
            raise FileExistsError("Dev settings appeared during migration.")
        working.rename(target)
        return count, files
    finally:
        if working.exists() and working.parent == target.parent and working.name.startswith(".lmn-dev-migration-"):
            shutil.rmtree(working)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    if sys.platform == "win32":
        root = Path(os.environ["LOCALAPPDATA"])
        stable, dev = root / "LocalMeetingNotes", root / "LocalMeetingNotesDev"
    else:
        root = Path.home() / "Library/Application Support"
        stable, dev = root / "Local Meeting Notes", root / "Local Meeting Notes (Dev)"
    parser.add_argument("--source", type=Path, default=stable)
    parser.add_argument("--target", type=Path, default=dev)
    options = parser.parse_args()
    count, files = migrate(options.source.absolute(), options.target.absolute())
    print(f"Verified Dev import: {count} recording folders, {files} files.")
