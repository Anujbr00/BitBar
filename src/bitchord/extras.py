"""Player extras: equalizer presets, the sleep timer and the prompt status line.

Pure functions only, so they are easy to test without mpv or a terminal.
"""

from __future__ import annotations

from .ui import format_duration

# Each band is (centre frequency in Hz, gain in dB). mpv's `equalizer` filter
# takes f = frequency, t = type (q = peaking band), w = width, g = gain.
EQ_PRESETS: dict[str, tuple[tuple[int, int], ...]] = {
    "flat": (),
    "bass": ((60, 6), (170, 3), (400, -1), (1000, -2)),
    "vocal": ((250, -2), (1000, 2), (2500, 5), (4000, 2)),
    "loud": ((80, 5), (1000, 2), (3000, 1), (8000, 4)),
}
EQ_ORDER = list(EQ_PRESETS)
EQ_LABELS = {"flat": "Flat", "bass": "Bass", "vocal": "Vocal", "loud": "Loud"}

# Minutes offered by the sleep timer overlay.
SLEEP_CHOICES = (15, 30, 45, 60)
# How long the fade-down takes, in seconds, and how many steps it uses.
FADE_SECONDS = 4.0
FADE_STEPS = 8


def af_string(preset: str) -> str:
    """The mpv audio-filter string for a preset; empty for flat."""
    bands = EQ_PRESETS.get(preset, ())
    return ",".join(f"equalizer=f={freq}:t=q:w=1:g={gain}" for freq, gain in bands)


def next_preset(preset: str) -> str:
    """The preset after this one, wrapping round."""
    try:
        index = EQ_ORDER.index(preset)
    except ValueError:
        index = -1
    return EQ_ORDER[(index + 1) % len(EQ_ORDER)]


def sleep_left(deadline: float | None, now: float) -> int:
    """Whole seconds left before the sleep timer fires. Zero when unset or due."""
    if deadline is None:
        return 0
    return max(0, int(round(deadline - now)))


def format_left(seconds: int) -> str:
    """`12m 05s` or `40s`, for the player bar."""
    minutes, secs = divmod(max(0, int(seconds)), 60)
    if minutes:
        return f"{minutes}m {secs:02d}s"
    return f"{secs}s"


def fade_steps(start_volume: int, steps: int = FADE_STEPS) -> list[int]:
    """Volume values from just below `start` down to 0, so the last step stops in silence."""
    start = max(0, int(start_volume))
    return [round(start * (steps - 1 - index) / steps) for index in range(steps)]


def status_line(state: dict | None) -> str | None:
    """One short line for a shell prompt, or None when nothing is playing."""
    if not state:
        return None
    title = str(state.get("title") or "").strip()
    if not title:
        return None
    artist = str(state.get("artist") or "").strip()
    name = f"{artist} - {title}" if artist else title
    position = int(state.get("position") or 0)
    duration = int(state.get("duration") or 0)
    mark = "⏸" if state.get("paused") else "♫"
    return f"{mark} {name} {format_duration(position)}/{format_duration(duration)}"
