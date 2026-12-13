"""Small terminal helpers: durations, tables, colours and the now-playing line."""

from __future__ import annotations

import os
import re
import shutil
import sys

from .queue import Track

_DURATION_RE = re.compile(r"^(\d+):([0-5]\d)(?::([0-5]\d))?$")

RESET = "\033[0m"
BOLD = "\033[1m"
DIM = "\033[2m"
GREEN = "\033[32m"
CYAN = "\033[36m"


def colour_enabled() -> bool:
    return sys.stdout.isatty() and os.environ.get("NO_COLOR") is None


def paint(text: str, code: str) -> str:
    return f"{code}{text}{RESET}" if colour_enabled() and code else text


def parse_duration(text: str) -> int | None:
    """Turn "3:59" or "1:03:44" into seconds."""
    match = _DURATION_RE.match(text.strip())
    if not match:
        return None
    first, second, third = match.groups()
    if third is not None:
        return int(first) * 3600 + int(second) * 60 + int(third)
    return int(first) * 60 + int(second)


def format_duration(seconds: int | None) -> str:
    if seconds is None or seconds < 0:
        return "--:--"
    minutes, secs = divmod(int(seconds), 60)
    hours, minutes = divmod(minutes, 60)
    if hours:
        return f"{hours}:{minutes:02d}:{secs:02d}"
    return f"{minutes}:{secs:02d}"


ANSI_RE = re.compile(r"\x1b\[[0-9;?]*[ -/]*[@-~]|\x1b\][^\x07]*(?:\x07|\x1b\\)|\x1b[@-_]")


def clean_text(text) -> str:
    """Remove ANSI escapes and carriage returns so text widgets stay clean."""
    if text is None:
        return ""
    out = ANSI_RE.sub("", str(text))
    return out.replace("\r\n", "\n").replace("\r", "")


def escape_markup(text) -> str:
    """Escape Rich markup brackets after cleaning, for markup=True widgets."""
    return clean_text(text).replace("[", "\\[")


def truncate(text: str, width: int) -> str:
    if width <= 0:
        return ""
    text = clean_text(text).replace("\n", " ")
    return text if len(text) <= width else text[: width - 1] + "…"


def codec_label(codec_name: str = "", samplerate: int | None = None, quality: str = "") -> str:
    q = clean_text(quality or "").strip().lower()
    if q in ("max",):
        return "max"
    if q.startswith("hires") or "hi-res" in q or "hires" in q:
        return "Hi-Res Lossless"
    if q.startswith("lossless"):
        return "Lossless"
    if q and q not in ("auto", "aac", "medium"):
        # e.g. "flac 16/44"
        first = q.split()[0]
        if first in ("flac", "alac", "pcm", "wav"):
            return "Lossless"
        return q
    name = clean_text(codec_name or "").strip().lower()
    mapping = {"opus": "Opus", "aac": "AAC", "mp3": "MP3", "vorbis": "Vorbis", "flac": "Lossless", "alac": "Lossless", "pcm": "Lossless", "wav": "Lossless"}
    if name in mapping:
        if name == "flac" and samplerate and int(samplerate) >= 96000:
            return "Hi-Res Lossless"
        return mapping[name]
    if q == "aac":
        return "AAC"
    return "audio"


def table(headers: list[str], rows: list[list[str]]) -> str:
    """Plain aligned table, sized to the terminal when one is attached."""
    widths = [len(h) for h in headers]
    for row in rows:
        for i, cell in enumerate(row):
            if i < len(widths):
                widths[i] = max(widths[i], len(cell))

    terminal = shutil.get_terminal_size((100, 24)).columns
    extra = sum(widths) - widths[-1] + 2 * len(widths) - 2 + 4
    if extra > terminal - 10:
        widths[-1] = max(20, terminal - extra - 10)

    def line(cells: list[str]) -> str:
        parts = []
        for i, cell in enumerate(cells[:-1]):
            parts.append(f"{cell:<{widths[i]}}")
        parts.append(cells[-1])
        return "  ".join(parts).rstrip()

    out = [paint(line(headers), BOLD)]
    out.extend(line(row) for row in rows)
    return "\n".join(out)


def track_rows(tracks: list[Track], start: int = 1, album: bool = False) -> list[list[str]]:
    rows = []
    for number, track in enumerate(tracks, start):
        row = [str(number), truncate(track.title, 48), truncate(track.artist, 24)]
        if album:
            row.append(truncate(track.album, 24) or "-")
        row.append(format_duration(track.duration))
        rows.append(row)
    return rows


def progress_line(track: Track | None, position: float | None, duration: float | None, paused: bool) -> str:
    """One status line that fits the terminal."""
    if track is None:
        return paint("Idle. Add a song with: play <query>", DIM)
    columns = shutil.get_terminal_size((100, 24)).columns
    total = duration or track.duration or 0
    width = 10 if columns < 60 else 20
    ratio = 0.0 if not total else max(0.0, min(1.0, (position or 0) / total))
    filled = int(round(ratio * width))
    bar = "█" * filled + "░" * (width - filled)
    icon = "❚❚" if paused else "▶"
    timing = f"{format_duration(int(position or 0))}/{format_duration(int(total or 0))}"
    left = truncate(track.label(), max(12, columns - width - len(timing) - 6))
    return f"{paint(icon, CYAN)} {left} {bar} {timing}"
