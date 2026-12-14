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
    "cover_art": "on",
    "theme": "bitchord-mocha",
    "art_mode": "auto",
    "accent_mode": "dynamic",
    "compact_mode": "off",
    "gapless": "on",
    "cache_ahead": "on",
    "autoplay": "on",
    "crossfade": "0",
    "normalization": "off",
    "lyrics_provider": "auto",
    "word_by_word": "on",
    "lyrics_style": "typewriter",
    "lyrics_speed": "auto",
    "show_upcoming": "on",
    "lyrics_offset": 0,
    # Presentation preferences shown in the expanded TUI settings surface.
    # Unsupported controls remain descriptive and are not consumed by the audio engine.
    "output_precision": "16-bit PCM",
    "prefer_usb_dac": "off",
    "convert_dac": "off",
    "skip_silence": "off",
    "fade_before_pause": "on",
    "spatial_audio": "off",
    "wifi_quality": "Lossless",
    "mobile_quality": "High",
    "download_quality": "Lossless",
    "wifi_only": "on",
    "export_compatible": "on",
    "keep_playlists_updated": "on",
    "download_liked": "off",
    "reduce_animation": "off",
    "show_duration": "on",
    "translation_language": "Off",
    "keybinds": {},
}

DEFAULT_KEYBINDS = {
    "toggle": "space",
    "next_track": "]",
    "prev_track": "[",
    "seek_forward": "shift+right",
    "seek_back": "shift+left",
    "volume_up": "+",
    "volume_down": "-",
    "cycle_eq": "e",
    "sleep": "t",
    "toggle_upgrade": "s",
    "accept_upgrade": "u",
    "show_queue": "shift+q",
    "show_lyrics": "z",
    "next_theme": ",",
    "next_tab": "right",
    "prev_tab": "left",
    "focus_search": "slash",
    "go_home": "escape",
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
    config["keybinds"] = {}
    stored = _read_json(_config_path(), {})
    if isinstance(stored, dict):
        config.update({k: v for k, v in stored.items() if k in DEFAULTS})
        kb = stored.get("keybinds")
        config["keybinds"] = dict(kb) if isinstance(kb, dict) else {}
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
    if key == "cover_art" and str(value).strip().lower() not in ("on", "off", "auto"):
        raise ValueError("cover_art must be on, off or auto")
    if key == "art_mode" and str(value).strip().lower() not in ("on", "off", "auto", "kitty", "sixel", "iterm2", "blocks", "none"):
        raise ValueError("art_mode must be auto, kitty, sixel, iterm2, blocks or off")
    if key == "art_mode" and str(value).strip().lower() in ("off", "none"):
        parsed = "none"
    if key == "lyrics_provider" and str(value).strip().lower() not in ("auto", "ytmusic", "syncedlyrics", "lrclib"):
        raise ValueError("lyrics_provider must be auto, ytmusic, syncedlyrics or lrclib")
    if key == "autoplay" and str(value).strip().lower() not in ("on", "off", "true", "false", "1", "0", "yes", "no"):
        raise ValueError("autoplay must be on or off")
    if key == "word_by_word" and str(value).strip().lower() not in ("on", "off"):
        raise ValueError("word_by_word must be on or off")
    if key == "keybinds":
        try:
            parsed = json.loads(value) if isinstance(value, str) else value
        except Exception as exc:
            raise ValueError("keybinds must be JSON") from exc
        if not isinstance(parsed, dict):
            raise ValueError("keybinds must be a JSON object")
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


def load_keybinds() -> dict:
    effective = dict(DEFAULT_KEYBINDS)
    stored = load_config().get("keybinds") or {}
    if isinstance(stored, dict):
        for action, key in stored.items():
            if action in DEFAULT_KEYBINDS and isinstance(key, str) and key and "," not in key:
                effective[action] = key
    return effective


def save_keybind(action: str, key: str) -> None:
    if action not in DEFAULT_KEYBINDS:
        raise KeyError(action)
    config = load_config()
    overrides = dict(config.get("keybinds") or {})
    overrides[action] = key
    config["keybinds"] = overrides
    save_config(config)


def reset_keybinds() -> None:
    config = load_config()
    config["keybinds"] = {}
    save_config(config)


def art_cache_dir() -> Path:
    base = os.environ.get("XDG_CACHE_HOME") or os.path.expanduser("~/.cache")
    return Path(base) / "bitchord" / "art"


def cover_cache_path(video_id: str) -> Path:
    safe = "".join(ch if ch.isalnum() or ch in "_.-" else "_" for ch in (video_id or "x"))
    return art_cache_dir() / f"{safe}.img"


def cover_bytes(video_id: str) -> bytes:
    try:
        return cover_cache_path(video_id).read_bytes()
    except OSError:
        return b""


def save_cover(video_id: str, data: bytes) -> None:
    try:
        path = cover_cache_path(video_id)
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
    except OSError:
        pass


def downloads_dir(config: dict) -> Path:
    return Path(os.path.expanduser(str(config["download_dir"])))
