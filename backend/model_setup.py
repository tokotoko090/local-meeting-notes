"""Prepare the Windows Whisper cache without starting a transcription."""
from fnmatch import fnmatch
import shutil
import threading
from pathlib import Path

SIZES = {"base": 160_000_000, "small": 510_000_000, "medium": 1_600_000_000, "large-v3-turbo": 1_700_000_000}
REPOS = {
    "base": "Systran/faster-whisper-base",
    "small": "Systran/faster-whisper-small",
    "medium": "Systran/faster-whisper-medium",
    "large-v3-turbo": "mobiuslabsgmbh/faster-whisper-large-v3-turbo",
}
PATTERNS = ("config.json", "preprocessor_config.json", "model.bin", "tokenizer.json", "vocabulary.*")
LOCK = threading.Lock()
JOBS = {}


def cached(model):
    from huggingface_hub import try_to_load_from_cache

    return all(isinstance(try_to_load_from_cache(REPOS[model], filename), str)
               for filename in ("config.json", "model.bin", "tokenizer.json"))


def status(model):
    if model not in REPOS:
        return {"ok": False, "error": "モデルを確認できません。"}
    with LOCK:
        job = JOBS.get(model)
        if job and job["state"] in {"checking", "downloading", "error"}:
            return {"ok": True, "model": model, "required": SIZES[model], **job}
    ready = cached(model)
    return {"ok": True, "model": model, "required": SIZES[model], "state": "ready" if ready else "missing"}


def prepare(model):
    if model not in REPOS:
        return status(model)
    with LOCK:
        if JOBS.get(model, {}).get("state") in {"checking", "downloading"}:
            return {"ok": True}
        JOBS[model] = {"state": "checking"}
    threading.Thread(target=download, args=(model,), daemon=True).start()
    return {"ok": True}


def download(model):
    def set_state(state, **info):
        with LOCK:
            JOBS[model] = {"state": state, **info}

    try:
        if cached(model):
            set_state("ready")
            return
        from huggingface_hub import HfApi, constants, hf_hub_download
        from tqdm import tqdm

        repo = REPOS[model]
        metadata = HfApi().model_info(repo, files_metadata=True, timeout=15, token=False)
        files = [(entry.rfilename, entry.size) for entry in metadata.siblings
                 if any(fnmatch(entry.rfilename, pattern) for pattern in PATTERNS)]
        if not files or not all(isinstance(size, int) and size >= 0 for _, size in files):
            raise ValueError("モデルのファイルサイズを確認できません。")
        total = sum(size for _, size in files)
        cache = Path(constants.HF_HUB_CACHE)
        cache.mkdir(parents=True, exist_ok=True)
        if shutil.disk_usage(cache).free < total:
            raise ValueError("モデルキャッシュの保存先に空き容量が不足しています。")
        completed = 0

        class Progress(tqdm):
            def __init__(self, *args, **kwargs):
                self.reported = int(kwargs.get("initial") or 0)
                super().__init__(*args, **kwargs)

            def display(self, *args, **kwargs):
                pass

            def update(self, amount=1):
                self.reported += amount
                set_state("downloading", received=min(total, completed + self.reported), total=total)
                return super().update(amount)

        for name, size in files:
            set_state("downloading", received=completed, total=total)
            hf_hub_download(repo, name, token=False, tqdm_class=Progress)
            completed += size
        if not cached(model):
            raise ValueError("取得したモデルのファイル構成を確認できません。")
        set_state("ready")
    except ValueError as error:
        set_state("error", error=str(error))
    except Exception:  # Network or local storage failure.
        set_state("error", error="モデルを取得できませんでした。接続と空き容量を確認してください。")
