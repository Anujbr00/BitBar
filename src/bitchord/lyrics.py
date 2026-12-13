"""Lyrics from LRCLIB, the same free provider BitChord falls back to."""

from __future__ import annotations

import json
import urllib.parse
import urllib.request

from .queue import Track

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


def find_lyrics(track: Track) -> dict | None:
    query = " ".join(part for part in (track.title, track.artist) if part)
    url = f"{SEARCH_URL}?{urllib.parse.urlencode({'q': query})}"
    results = _get(url)
    if not isinstance(results, list) or not results:
        return None
    return pick_result(results, track.artist)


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
