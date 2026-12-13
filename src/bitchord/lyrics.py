"""Lyrics from LRCLIB, the same free provider BitChord falls back to."""

from __future__ import annotations

import json
import urllib.parse
import urllib.request

from .queue import Track
from .ui import clean_text, escape_markup

SEARCH_URL = "https://lrclib.net/api/search"
HEADERS = {"User-Agent": "bitchord-cli (https://github.com/kushagrasinghx/BitChord)"}


class LyricsError(RuntimeError):
    """No lyrics could be fetched."""


def _get(url: str, timeout: float = 15.0) -> object:
    request = urllib.request.Request(url, headers=HEADERS)
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            return json.load(response)
    except Exception as exc:  # network and JSON errors are all "cannot show lyrics"
        raise LyricsError(f"lyrics lookup failed: {exc}") from exc


def _tag_time(raw: str) -> float:
    parts = raw.strip().split(":")
    try:
        if len(parts) == 2:
            return int(parts[0]) * 60 + float(parts[1])
        if len(parts) == 3:
            return int(parts[0]) * 3600 + int(parts[1]) * 60 + float(parts[2])
    except ValueError:
        return 0.0
    return 0.0


import re as _re

_LINE_RE = _re.compile(r"^\s*(?:\[([^\]]+)\])+\s*(.*)$")
_WORD_RE = _re.compile(r"<([^>]+)>([^<]*)")


def parse_synced(text) -> list[dict]:
    """Parse LRC into [{start, end, text, words: [(t, word)]}]."""
    if not text:
        return []
    lines: list[dict] = []
    for raw in str(text).splitlines():
        match = _LINE_RE.match(raw)
        if not match:
            continue
        body = match.group(2) or ""
        # Re-find all leading tags (the regex above keeps only the last group).
        tags = _re.findall(r"\[([^\]]+)\]", raw)
        times = [_tag_time(t) for t in tags if ":" in t]
        if not times:
            continue
        start = times[0]
        words = [( _tag_time(m.group(1)), m.group(2).strip()) for m in _WORD_RE.finditer(body) if m.group(2).strip() != ""]
        plain = _WORD_RE.sub(lambda m: m.group(2), body).strip()
        lines.append({"start": float(start), "end": 0.0, "text": clean_text(plain), "words": words})
    lines.sort(key=lambda item: item["start"])
    for i, item in enumerate(lines):
        item["end"] = float(lines[i + 1]["start"]) if i + 1 < len(lines) else float(item["start"] + 10.0)
    return lines


def current_lyric_index(lines: list[dict], position: float) -> int | None:
    if not lines:
        return None
    index = None
    for i, item in enumerate(lines):
        if float(item.get("start", 0)) <= float(position or 0):
            index = i
        else:
            break
    return index


def render_lyrics(lines: list[dict], position: float) -> str:
    """Rich-markup string for the player bar: dim past/future, bright current."""
    if not lines:
        return ""
    current = current_lyric_index(lines, position)
    out: list[str] = []
    for i, item in enumerate(lines):
        text = escape_markup(item.get("text", ""))
        if current is None:
            out.append(f"[dim]{text}[/dim]")
        elif i == current:
            # Word reveal: show words up to position bright, rest dim.
            words = item.get("words") or []
            if words:
                plain_words = []
                for when, word in words:
                    plain_words.append(escape_markup(word) if float(when) <= float(position or 0) else f"[dim]{escape_markup(word)}[/dim]")
                shown = " ".join(plain_words)
                out.append(f"[b]{shown}[/b]")
            else:
                out.append(f"[b]{text}[/b]")
        elif i < current:
            out.append(f"[dim]{text}[/dim]")
        else:
            out.append(f"[dim]{text}[/dim]")
    return "\n".join(out)


def find_lyrics(track: Track) -> dict | None:
    cached = _load_cached(track)
    if cached is not None:
        return cached
    query = " ".join(part for part in (track.title, track.artist) if part)
    url = f"{SEARCH_URL}?{urllib.parse.urlencode({'q': query})}"
    results = _get(url)
    if not isinstance(results, list) or not results:
        return None
    picked = pick_result(results, track.artist)
    _save_cached(track, picked)
    return picked


def _cache_path(track: Track):
    from . import store as _store
    safe = "".join(ch if ch.isalnum() or ch in "_.-" else "_" for ch in (track.cache_key or "x"))
    return _store.art_cache_dir() / f"lyrics-{safe}.json"


def _load_cached(track: Track):
    try:
        path = _cache_path(track)
        if path.exists():
            with path.open(encoding="utf-8") as handle:
                data = json.load(handle)
            return data if isinstance(data, dict) else None
    except Exception:
        return None
    return None


def _save_cached(track: Track, result) -> None:
    try:
        path = _cache_path(track)
        path.parent.mkdir(parents=True, exist_ok=True)
        with path.open("w", encoding="utf-8") as handle:
            json.dump(result, handle)
    except Exception:
        pass


def pick_result(results: list[dict], artist: str) -> dict:
    """Prefer a result whose artist matches, then one with synced lyrics."""
    wanted = artist.lower()

    def score(item: dict) -> tuple[int, int, int]:
        match = int(wanted and wanted in str(item.get("artistName", "")).lower())
        synced = int(bool(item.get("syncedLyrics")))
        return (match, synced, int(item.get("duration") or 0))

    return max(results, key=score)


def render(result: dict) -> str:
    body = result.get("plainLyrics") or ""
    if not body and result.get("syncedLyrics"):
        lines = []
        for line in str(result["syncedLyrics"]).splitlines():
            text = line.split("]", 1)[-1].strip()
            if text:
                lines.append(text)
        body = "\n".join(lines)
    header = f"{result.get('trackName', '')} — {result.get('artistName', '')}".strip(" —")
    return f"{header}\n{'-' * len(header)}\n{body}".strip()
