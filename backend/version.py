"""Product version for source runs, packaged backends, and recorder children."""
import json
import os
from pathlib import Path
import sys


def product_version() -> str:
    override = os.environ.get("LOCAL_MEETING_NOTES_VERSION")
    if override:
        return override
    if getattr(sys, "frozen", False):
        metadata = Path(sys._MEIPASS) / "build-metadata" / "package.json"
    else:
        metadata = Path(__file__).resolve().parents[1] / "package.json"
    return json.loads(metadata.read_text(encoding="utf-8"))["version"]
