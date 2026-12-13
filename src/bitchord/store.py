"""Configuration, history and the last search, kept in XDG folders."""

from __future__ import annotations

import json
import os
import time
from pathlib import Path

from .queue import Track

DEFAULTS = {
    "volume": 100,
    "download_dir": "~/Music/BitChord",
    "audio_format": "m4a",
    "limit": 20,
    "mpv_args": "",
    "eq": "flat",
    "cache_mb": 500,
    "addon": "",
    # on: upgrade every song in the background. off: YouTube only. ask: wait for a key.
    "upgrade": "on",
}


def config_dir() -> Path:
    base = os.environ.get("XDG_CONFIG_HOME") or os.path.expanduser("~/.config")
    return Path(base) / "bitchord"


def data_dir() -> Path:
    base = os.environ.get("XDG_DATA_HOME") or os.path.expanduser("~/.local/share")
    return Path(base) / "bitchord"


def cache_dir() -> Path:
    """Where saved audio lives, so repeat plays need no network."""
    base = os.environ.get("XDG_CACHE_HOME") or os.path.expanduser("~/.cache")
    return Path(base) / "bitchord" / "audio"


def _config_path() -> Path:
    return config_dir() / "config.json"


def _history_path() -> Path:
    return data_dir() / "history.jsonl"


def _last_search_path() -> Path:
    return data_dir() / "last-search.json"


def _read_json(path: Path, fallback):
    try:
        with path.open(encoding="utf-8") as handle:
            return json.load(handle)
    except (OSError, json.JSONDecodeError):
        return fallback


def load_config() -> dict:
    config = dict(DEFAULTS)
    stored = _read_json(_config_path(), {})
    if isinstance(stored, dict):
        config.update({k: v for k, v in stored.items() if k in DEFAULTS})
    return config


def save_config(config: dict) -> None:
    config_dir().mkdir(parents=True, exist_ok=True)
    with _config_path().open("w", encoding="utf-8") as handle:
        json.dump(config, handle, indent=2)
        handle.write("\n")


def set_config(key: str, value: str) -> None:
    if key not in DEFAULTS:
        raise KeyError(key)
    default = DEFAULTS[key]
    if isinstance(default, int):
        try:
            parsed: object = int(value)
        except ValueError as exc:
            raise ValueError(f"{key} must be a number") from exc
    else:
        parsed = value
    if key == "upgrade" and str(value).strip().lower() not in ("on", "off", "ask"):
        raise ValueError("upgrade must be on, off or ask")
    config = load_config()
    config[key] = parsed
    save_config(config)


def _last_search_meta_path() -> Path:
    return data_dir() / "last-search-meta.json"


def save_last_search(tracks: list[Track], upgrade: bool = True) -> None:
    data_dir().mkdir(parents=True, exist_ok=True)
    with _last_search_path().open("w", encoding="utf-8") as handle:
        json.dump([track.to_dict() for track in tracks], handle, indent=2)
    try:
        with _last_search_meta_path().open("w", encoding="utf-8") as handle:
            json.dump({"upgrade": bool(upgrade)}, handle)
    except OSError:
        pass


def last_search_upgrade() -> bool:
    """Whether the last search asked for quality upgrades (default yes)."""
    meta = _read_json(_last_search_meta_path(), {})
    if isinstance(meta, dict) and "upgrade" in meta:
        return bool(meta["upgrade"])
    return True


def load_last_search() -> list[Track]:
    raw = _read_json(_last_search_path(), [])
    tracks = []
    for item in raw if isinstance(raw, list) else []:
        try:
            tracks.append(Track.from_dict(item))
        except (ValueError, TypeError):
            continue
    return tracks


def add_history(track: Track) -> None:
    data_dir().mkdir(parents=True, exist_ok=True)
    entry = {"played_at": int(time.time()), "track": track.to_dict()}
    with _history_path().open("a", encoding="utf-8") as handle:
        handle.write(json.dumps(entry) + "\n")


def load_history(limit: int = 20) -> list[dict]:
    try:
        lines = _history_path().read_text(encoding="utf-8").splitlines()
    except OSError:
        return []
    entries = []
    for line in reversed(lines[-500:]):
        try:
            entries.append(json.loads(line))
        except json.JSONDecodeError:
            continue
        if len(entries) >= limit:
            break
    return entries


def _now_path() -> Path:
    return data_dir() / "now.json"


def save_now(state: dict) -> None:
    """Write what is playing, for `bitchord status`. A failure here never breaks the app."""
    try:
        data_dir().mkdir(parents=True, exist_ok=True)
        with _now_path().open("w", encoding="utf-8") as handle:
            json.dump(state, handle)
    except OSError:
        pass


def load_now(max_age: float | None = None) -> dict | None:
    """The last written player state, or None when it is missing or too old."""
    state = _read_json(_now_path(), None)
    if not isinstance(state, dict):
        return None
    if max_age is not None:
        written = state.get("at")
        if not isinstance(written, (int, float)) or time.time() - written > max_age:
            return None
    return state


def clear_now() -> None:
    try:
        _now_path().unlink(missing_ok=True)
    except OSError:
        pass


def downloads_dir(config: dict) -> Path:
    return Path(os.path.expanduser(str(config["download_dir"])))
