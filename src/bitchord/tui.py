"""Full-screen BitChord interface, built with Textual.

The screen is a top bar, a search box, the results table, a player bar and a
key-hint row. mpv does the sound; this module only draws and sends commands.
"""

from __future__ import annotations

import asyncio
import math
import os
import shlex
import threading
import time
from dataclasses import dataclass

from textual.app import App, ComposeResult
from textual.binding import Binding
from textual.containers import Horizontal, Vertical, VerticalScroll
from textual.screen import ModalScreen
from textual.theme import Theme
from textual.widgets import DataTable, Input, OptionList, ProgressBar, Static
from textual.widget import Widget

from . import addons
from . import cache as cache_mod
from . import extras
from . import lyrics as lyrics_mod
from . import player as player_mod
from . import store, ytm
from .queue import Queue, Track
from . import art as art_mod
from . import theme as theme_mod
from .sources_screen import SourcesScreen
from .ui import clean_text, codec_label, escape_markup, format_duration

# -- terminal image support (Step 1) ----------------------------------------
# Real pictures need one probe of the terminal *before* Textual takes over
# stdin. We probe once, here, then reuse the answer for every cover.
# Order: kitty graphics, then sixel, then half-blocks. In tmux, sixel is
# skipped on purpose: tmux drops sixel images when other text touches the
# same cells. Kitty graphics survive tmux through passthrough, so they
# stay allowed. Set art_mode in Settings to force one method.
_PROBED_PROTOCOL: str | None = None
_PROBED_CELL = (10, 20)


# Known truecolour terminals. If COLORTERM is unset they still get forced
# to truecolor below: Rich otherwise drops to 256/16 colours and covers
# quantise to a handful of saturated primaries.
_TRUECOLOR_TERMS = (
    "kitty", "wezterm", "alacritty", "ghostty", "contour", "foot",
    "st", "xterm-ghostty", "iterm", "rio", "ptyxis",
)
_TRUECOLOR_PROGRAMS = {
    "kitty", "wezterm", "alacritty", "ghostty", "contour", "foot",
    "iTerm.app", "rio", "Ptyxis", "vscode",
}


def _track_from_watch(raw) -> Track | None:
    """One ytmusicapi watch/related dict -> Track, or None."""
    if not isinstance(raw, dict):
        return None
    vid = str(raw.get("videoId") or raw.get("video_id") or "")
    title = str(raw.get("title") or "")
    if not vid or not title:
        return None
    artist = ""
    artists = raw.get("artists")
    if isinstance(artists, list) and artists:
        first = artists[0]
        if isinstance(first, dict):
            artist = str(first.get("name") or "")
        else:
            artist = str(first or "")
    if not artist:
        artist = str(raw.get("artist") or raw.get("author") or "")
    thumb = ""
    thumbs = raw.get("thumbnails") or raw.get("thumbnail")
    if isinstance(thumbs, list) and thumbs:
        t0 = thumbs[0]
        thumb = str(t0.get("url") or "") if isinstance(t0, dict) else str(t0 or "")
    elif isinstance(thumbs, str):
        thumb = thumbs
    elif isinstance(raw.get("thumbnail"), dict):
        thumb = str((raw.get("thumbnail") or {}).get("url") or "")
    duration: int | None = None
    try:
        dur = raw.get("duration")
        if isinstance(dur, (int, float)) and dur:
            duration = int(dur)
        elif isinstance(dur, str) and dur:
            parts = [int(p) for p in dur.split(":") if p]
            duration = sum(p * 60 ** i for i, p in enumerate(reversed(parts)))
        elif raw.get("length"):
            duration = int(raw["length"])
    except Exception:
        duration = None
    return Track(video_id=vid, title=clean_text(title), artist=clean_text(artist), duration=duration, thumbnail=thumb)


def _looks_truecolor(env: dict | None = None) -> bool:
    """True when the terminal is known to do 24-bit colour."""
    env = os.environ if env is None else env
    ct = str(env.get("COLORTERM") or "").strip().lower()
    if ct in ("truecolor", "24bit"):
        return True
    term = str(env.get("TERM") or "").lower()
    prog = str(env.get("TERM_PROGRAM") or "")
    if prog in _TRUECOLOR_PROGRAMS:
        return True
    if term in ("xterm-kitty", "xterm-ghostty", "wezterm", "alacritty", "ghostty"):
        return True
    # xterm-256color alone is not proof: many terminals set it and are
    # 256 only. Only force via the program/term names above.
    return any(name in term for name in ("kitty", "wezterm", "alacritty", "ghostty", "contour"))


def _ensure_truecolor(env: dict | None = None) -> bool:
    """Force truecolor when safe. Returns True if the env was changed.

    Textual reads TEXTUAL_COLOR_SYSTEM once at import of its constants
    module; setting it here (before the App is created) is the safe
    point. Never overrides an explicit user choice.
    """
    env = os.environ if env is None else env
    if env.get("TEXTUAL_COLOR_SYSTEM") not in (None, "", "auto"):
        return False
    if not _looks_truecolor(env):
        return False
    env["TEXTUAL_COLOR_SYSTEM"] = "truecolor"
    try:
        from textual import constants as _tc
        object.__setattr__(_tc, "COLOR_SYSTEM", "truecolor")
    except Exception:
        pass
    art_mod.debug_log("forced truecolor (known truecolor terminal, COLORTERM was unset)")
    return True


def _probe_terminal_images() -> tuple[str, tuple[int, int]]:
    """Ask the terminal once. Returns (protocol, cell_pixels). Cached."""
    global _PROBED_PROTOCOL, _PROBED_CELL
    if _PROBED_PROTOCOL is not None:
        return _PROBED_PROTOCOL, _PROBED_CELL
    protocol = "blocks"
    cell = (10, 20)
    try:
        from textual_image._terminal import probe_terminal
        caps = probe_terminal()
        # A terminal that does not answer the cell-size query gets the
        # default 10x20 px cell. The image is then scaled to that guess.
        try:
            cell = (int(caps.cell_size.width) or 10, int(caps.cell_size.height) or 20)
        except Exception:
            cell = (10, 20)
        if caps.tgp:
            protocol = "kitty"
        elif caps.sixel and not art_mod.in_tmux():
            protocol = "sixel"
    except Exception as exc:
        art_mod.debug_log(f"image probe failed: {exc!r}; falling back to blocks")
    if protocol == "blocks":
        # The probe can fail while the terminal does support images. Trust
        # the environment detection before giving up.
        env_mode = art_mod.choose_art_mode("auto")
        if env_mode in ("kitty", "sixel", "iterm2"):
            protocol = env_mode
    _PROBED_PROTOCOL = protocol
    _PROBED_CELL = cell
    art_mod.debug_log(
        f"image probe protocol={protocol} cell={cell[0]}x{cell[1]} tmux={art_mod.in_tmux()}"
        f" colours={art_mod.colour_system_name()}"
    )
    return protocol, cell


def effective_art_mode() -> str:
    """The renderer for this run: env override, setting, then the probe.

    ``BITCHORD_ART=kitty|sixel|iterm2|blocks|none`` wins over Settings >
    Appearance > Art mode. The env override is for one run and is never saved.
    """
    env_art = str(os.environ.get("BITCHORD_ART", "")).strip().lower()
    if env_art == "off":
        env_art = "none"
    if env_art in ("kitty", "sixel", "iterm2", "blocks", "none"):
        art_mod.debug_log(f"art mode from BITCHORD_ART={env_art}")
        return env_art
    try:
        raw = str(store.load_config().get("art_mode", "auto")).lower()
    except Exception:
        raw = "auto"
    if raw in ("none", "off"):
        return "none"
    if raw in ("kitty", "sixel", "iterm2", "blocks"):
        return raw
    probed, _cell = _probe_terminal_images()
    if probed == "kitty":
        return "kitty"
    if probed == "sixel" and not art_mod.in_tmux():
        return "sixel"
    if probed == "iterm2" and not art_mod.in_tmux():
        return "iterm2"
    return "blocks"


def _cover_bytes_for(track, seed: str = "") -> bytes:
    """Cover bytes for one track: disk cache first, then the network.

    Logs URL, HTTP status, byte count, decode result, protocol and colour
    system when BITCHORD_DEBUG=1. Returns b"" on any failure. The hi-res
    thumbnail (=w544-h544) is requested and the answer is cached on disk
    keyed by video id.
    """
    vid = str(getattr(track, "video_id", "") or "")
    try:
        cached = store.cover_bytes(vid) if vid else b""
    except Exception:
        cached = b""
    if cached:
        art_mod.debug_log(
            f"cover cache-hit vid={vid} bytes={len(cached)} decode={art_mod.decode_ok(cached)}"
            f" protocol={effective_art_mode()} colours={art_mod.colour_system_name()}"
        )
        return cached
    thumb = str(getattr(track, "thumbnail", "") or "")
    if not thumb:
        art_mod.debug_log(f"cover no-thumbnail vid={vid} seed={seed!r}")
        return b""
    for url in art_mod.thumbnail_candidates(thumb):
        data, status, error = art_mod.fetch_cover_bytes(url, rewrite=False)
        ok = art_mod.decode_ok(data) if data else False
        art_mod.debug_log(
            f"cover fetch url={url} status={status} bytes={len(data)} decode={ok}"
            f" protocol={effective_art_mode()} colours={art_mod.colour_system_name()}"
            + (f" error={error}" if error else "")
        )
        if data and ok:
            try:
                store.save_cover(vid, data)
            except Exception:
                pass
            return data
        if data and not ok:
            art_mod.debug_log(f"cover undecodable vid={vid} bytes={len(data)}")
    return b""


class CoverImage(Vertical):
    """One cover picture. Real protocol image when the terminal allows it.

    Kitty graphics and sixel go through textual-image widgets, which own
    the terminal driver and clean up their images on unmount, resize and
    scroll. Half-blocks are plain styled text and need no cleanup. The
    widget never writes escape codes as text.

    This is a Vertical container, not a Static: a kitty/sixel image is a
    real child widget, and mounting a child into a Static leaves the slot
    empty. The half-block drawing lives in an inner Static.
    """

    def __init__(self, *args, seed: str = "", data: bytes = b"", markup: bool = False, **kwargs) -> None:
        child_widgets = [a for a in args if isinstance(a, Widget)]
        initial_text = next((str(a) for a in args if isinstance(a, str) and a), "")
        super().__init__(*child_widgets, **kwargs)
        self._seed = str(seed or "")
        self._data = bytes(data or b"")
        self._mode = effective_art_mode()
        self._image_widget = None
        self._cols = 16
        self._rows = 4
        self._blocks = Static("", classes="cover-blocks", markup=False)
        if initial_text:
            self._pending_text = initial_text

    def compose(self) -> ComposeResult:
        yield self._blocks

    def update(self, content="") -> None:
        """Back-compatible: text goes into the inner half-block Static."""
        self._set_text(content)

    def _set_text(self, content) -> None:
        try:
            self._blocks.update(content)
        except Exception:
            # Not mounted yet: keep the text for on_mount.
            self._pending_text = content

    # -- public API used by the app ---------------------------------------
    def set_cover(self, data: bytes, seed: str = "", cols: int = 16, rows: int = 4) -> None:
        """Show these cover bytes (or the gradient while none exist)."""
        self._data = bytes(data or b"")
        if seed:
            self._seed = str(seed)
        self._cols = max(1, int(cols)); self._rows = max(1, int(rows))
        self._mode = effective_art_mode()
        self._render_cover()

    def set_seed(self, seed: str, cols: int = 16, rows: int = 4) -> None:
        """Show the gradient placeholder for this title while loading."""
        self.set_cover(b"", seed=seed, cols=cols, rows=rows)

    def refresh_cover(self) -> None:
        """Redraw after a resize or a screen switch (modal over the art)."""
        self._render_cover()

    def on_mount(self) -> None:
        # Data may have been set before the widget was mounted.
        if getattr(self, "_pending_text", None) is not None and not (self._data or self._seed):
            self._set_text(self._pending_text)
            self._pending_text = None
        if self._data or self._seed:
            self._render_cover()

    def on_resize(self) -> None:
        # Real protocol images must be re-sent at the new size. The
        # textual-image widget cleans up the old placement itself when
        # it is removed and re-rendered. Sync cols/rows from the real
        # widget size first, so the image is never drawn at stale size.
        try:
            width = int(self.size.width or 0)
            height = int(self.size.height or 0)
        except Exception:
            width = height = 0
        if width > 0:
            self._cols = width
        if height > 0:
            self._rows = height
        try:
            self._render_cover()
        except Exception:
            pass

    # -- internals ---------------------------------------------------------
    def _render_cover(self) -> None:
        mode = self._mode
        if mode == "none":
            self._dispose_image_widget()
            self._set_text("")
            return
        if mode in ("kitty", "sixel", "iterm2") and self._data and art_mod.decode_ok(self._data):
            if self._mount_image_widget():
                self._set_text("")
                art_mod.debug_log(
                    f"cover widget mode={self._mode} cols={self._cols} rows={self._rows}"
                    f" data={len(self._data)} status=protocol-image"
                )
                return
            # The protocol image could not be mounted: half-blocks are the
            # safe fallback, so the slot is never empty.
            art_mod.debug_log(f"cover widget mode={self._mode} status=protocol-failed -> blocks")
        self._dispose_image_widget()
        self._show_blocks()

    def _show_blocks(self) -> None:
        """Half-block art. An empty slot is never allowed.

        If the picture path draws nothing (bad bytes, no Pillow, zero-size
        widget) the smooth gradient for the title hash is used instead.
        """
        status = "gradient"
        text = None
        if self._data and art_mod.decode_ok(self._data):
            text = art_mod.render_url_bytes(self._data, self._cols, self._rows, self._seed)
            status = "image"
        if text is None or not text.plain.strip(" \n\u2580"):
            text = art_mod.placeholder(self._seed, self._cols, self._rows)
            status = "gradient-fallback" if status == "image" else "gradient"
        try:
            self._set_text(text)
        except Exception as exc:
            art_mod.debug_log(f"cover blocks update failed: {exc!r}")
        art_mod.debug_log(
            f"cover widget mode={self._mode} cols={self._cols} rows={self._rows}"
            f" data={len(self._data)} status={status}"
            f" plain_len={len(getattr(text, 'plain', ''))}"
        )

    def _mount_image_widget(self) -> bool:
        try:
            from PIL import Image as PILImage
            import io as _io
        except Exception:
            return False
        try:
            pil = PILImage.open(_io.BytesIO(self._data)).convert("RGB")
        except Exception:
            return False
        widget = None
        try:
            if self._mode == "sixel":
                from textual_image.widget import SixelImage as _W
            elif self._mode == "iterm2":
                # textual-image has no iTerm2-inline widget; AutoImage asks
                # the terminal itself and falls back to half-cells there.
                from textual_image.widget import AutoImage as _W
            else:
                from textual_image.widget import TGPImage as _W
            widget = _W(pil)
        except Exception as exc:
            art_mod.debug_log(f"image widget failed mode={self._mode}: {exc!r}")
            return False
        # Size the widget to the cells we were asked for.
        try:
            widget.styles.width = max(1, self._cols)
            widget.styles.height = max(1, self._rows)
        except Exception:
            pass
        self._dispose_image_widget()
        self._image_widget = widget
        try:
            self.mount(widget)
            try:
                self._blocks.display = False
            except Exception:
                pass
            return True
        except Exception:
            self._image_widget = None
            return False

    def _dispose_image_widget(self) -> None:
        widget = self._image_widget
        self._image_widget = None
        if widget is None:
            return
        # Hide synchronously before scheduling removal: protocol images can
        # otherwise leave visible cells behind for one redraw on screen swaps.
        try:
            widget.styles.display = "none"
        except Exception:
            pass
        try:
            widget.remove()
        except Exception:
            pass
        try:
            self._blocks.display = True
        except Exception:
            pass

    def on_unmount(self) -> None:
        self._dispose_image_widget()


def _safe_probe() -> tuple[str, tuple[int, int]]:
    try:
        return _probe_terminal_images()
    except Exception:
        return "blocks", (10, 20)

# -- themes ----------------------------------------------------------------
# One dictionary per palette. Textual needs every colour as a string.
from rich.text import Text


def _rule(title: str, width: int = 60) -> str:
    head = f" {title} "
    gap = max(0, int(width) - lyrics_mod.display_width(head))
    left = gap // 2
    return "─" * left + head + "─" * (gap - left)


def _ellipsize(text: str, width: int) -> str:
    text = clean_text(text).replace("\n", " ")
    width = max(0, int(width))
    if lyrics_mod.display_width(text) <= width:
        return text
    return _truncate_display(text, max(0, width - 1)) + ("…" if width else "")


def _ellipsize_display(text: str, cols: int) -> str:
    """Truncate to a display width, ending with an ellipsis.

    Wide (CJK) characters count by display width and grapheme clusters
    are never split, so a truncated title can never push its column.
    """
    cols = max(0, int(cols))
    if cols <= 0:
        return ""
    text = clean_text(text).replace("\n", " ")
    if lyrics_mod.display_width(text) <= cols:
        return text
    if cols == 1:
        return "…"
    return _truncate_display(text, cols - 1) + "…"


def _home_table_widths(term_w: int) -> tuple[int, int, int]:
    """(title, artist, time) column widths for the Home tables."""
    term_w = int(term_w or 100)
    content = max(30, term_w - (22 if term_w >= 100 else 0) - 10)
    time_w = 8
    artist_w = max(10, int(content * 0.32))
    title_w = max(12, content - artist_w - time_w - 6)
    return title_w, artist_w, time_w


def _progress_text(position: float, total: float, width: int) -> str:
    width = max(4, int(width))
    if not total or total <= 0:
        return "─" * width
    ratio = max(0.0, min(1.0, float(position or 0) / float(total)))
    filled = int(round(ratio * width))
    if filled >= width:
        filled = width - 1
    if filled < 0:
        filled = 0
    return "━" * filled + "●" + "─" * (width - filled - 1)


def _mini_player_text(app) -> Text:
    """One-line player summary shared by Settings and Sources."""
    theme_name = getattr(app, "theme", "bitchord-mocha")
    dim = theme_mod.color(theme_name, "dim")
    accent = theme_mod.color(theme_name, "accent")
    track_color = theme_mod.color(theme_name, "track")
    engine = getattr(app, "engine", None)
    try:
        snap = engine.snapshot() if engine is not None else None
    except Exception:
        snap = None
    current = getattr(snap, "current", None) if snap is not None else None
    width = max(40, int(getattr(getattr(app, "size", None), "width", 100) or 100) - 8)
    if current is None:
        return Text("▸ Nothing playing", style=dim)
    title = clean_text(getattr(current, "title", "") or "Unknown")
    artist = clean_text(getattr(current, "artist", "") or "")
    position = float(getattr(snap, "position", 0) or 0)
    total = float(getattr(snap, "duration", 0) or getattr(current, "duration", 0) or 0)
    volume = int(getattr(snap, "volume", 100) or 100)
    quality = clean_text(getattr(snap, "quality", "") or "")
    if not quality:
        quality = codec_label(getattr(snap, "codec_name", ""), getattr(snap, "samplerate", None), "")
    fixed = 3 + len(artist) + 4 + 14 + len(quality) + 7
    title = _ellipsize_display(title, max(8, min(30, width - fixed)))
    bar_width = max(4, min(18, width - fixed - lyrics_mod.display_width(title)))
    bar = _progress_text(position, total, bar_width)
    out = Text()
    out.append("▸ ", style=accent)
    out.append(title, style="bold")
    if artist:
        out.append(f"  {artist}", style=dim)
    out.append(f"  {format_duration(int(position))} ", style=dim)
    handle = bar.find("●")
    if handle >= 0:
        out.append(bar[:handle], style=accent)
        out.append("●", style=accent)
        out.append(bar[handle + 1:], style=track_color)
    else:
        out.append(bar, style=track_color)
    out.append(f" {format_duration(int(total))}", style=dim)
    if quality:
        out.append(f"  {quality}", style=accent)
    out.append(f"  vol {volume}", style=dim)
    return out


def _spectrum_levels(count: int, when: float, playing: bool, volume: int = 100) -> list[int]:
    """Bar heights 0..5 for a small spectrum strip.

    mpv exposes no audio level over IPC, so while playing the levels are
    a plausible animation from playback state: low bars hit harder than
    high ones, each bar has its own phase, and volume scales the lot.
    Paused (or nothing playing) flattens every bar to the baseline.
    """
    count = max(1, int(count))
    if not playing:
        return [0] * count
    vol = max(0.15, min(1.3, float(volume or 100) / 100.0))
    levels: list[int] = []
    for i in range(count):
        falloff = 1.0 - 0.55 * (i / max(1, count - 1)) if count > 1 else 1.0
        v = 0.5 + 0.28 * math.sin(when * 3.7 + i * 1.13) + 0.22 * math.sin(when * 7.9 + i * 0.41)
        lvl = int(max(0, min(7, round(v * falloff * vol * 7))))
        levels.append(lvl)
    return levels


def _visualizer_text(width: int, when: float, playing: bool, volume: int = 100) -> str:
    blocks = "▁▂▃▄▅▆▇█"
    return "".join(blocks[lvl] for lvl in _spectrum_levels(max(1, int(width)), when, playing, volume))


def _player_status(snap) -> str:
    """playing / paused / buffering for the player panel."""
    if snap is None or getattr(snap, "current", None) is None:
        return ""
    if getattr(snap, "paused", False):
        return "paused"
    if getattr(snap, "idle", False) and float(getattr(snap, "position", 0) or 0) <= 0.05:
        return "buffering"
    return "playing"


def _seek_target(offset_x: float, widget_width: float, total: float) -> float | None:
    """Absolute seek position for a click on a progress bar, or None."""
    if not total or total <= 0 or not widget_width or widget_width <= 0:
        return None
    frac = max(0.0, min(1.0, float(offset_x or 0) / float(widget_width)))
    return frac * float(total)


def _click_offset_x(event, widget) -> float:
    offset = getattr(event, "offset", None)
    if offset is not None:
        try:
            return float(offset.x)
        except Exception:
            pass
    try:
        return float(event.x) - float(widget.region.x)
    except Exception:
        return 0.0


# -- lyrics pane (typewriter style) ----------------------------------------

def _truncate_display(text: str, cols: int) -> str:
    """Cut to a display width without splitting a grapheme cluster."""
    cols = max(0, int(cols))
    out: list[str] = []
    used = 0
    for cluster in lyrics_mod.graphemes(text):
        width = lyrics_mod.display_width(cluster)
        if used + width > cols:
            break
        out.append(cluster)
        used += width
    return "".join(out)


def _wrap_display(text: str, cols: int) -> list[str]:
    """Wrap a lyric line by display width, grapheme-safe, before typing."""
    cols = max(1, int(cols))
    text = clean_text(text or "")
    if not text:
        return [""]
    if lyrics_mod.display_width(text) <= cols:
        return [text]
    out: list[str] = []
    line = ""
    for word in text.split():
        candidate = word if not line else f"{line} {word}"
        if lyrics_mod.display_width(candidate) <= cols:
            line = candidate
            continue
        if line:
            out.append(line)
            line = ""
        while lyrics_mod.display_width(word) > cols:
            chunk = _truncate_display(word, cols)
            out.append(chunk)
            word = word[len(chunk):]
        line = word
    if line:
        out.append(line)
    return out or [""]


def _pad_display(text: str, cols: int) -> str:
    """Pad to the full width so the pane never reflows or wraps."""
    text = _truncate_display(text, cols)
    return text + " " * max(0, int(cols) - lyrics_mod.display_width(text))


def _lerp_colour(a: str, b: str, t: float) -> str:
    try:
        ar, ag, ab = int(a[1:3], 16), int(a[3:5], 16), int(a[5:7], 16)
        br, bg, bb = int(b[1:3], 16), int(b[3:5], 16), int(b[5:7], 16)
    except Exception:
        return b
    t = max(0.0, min(1.0, float(t)))
    return "#%02x%02x%02x" % (
        int(ar + (br - ar) * t), int(ag + (bg - ag) * t), int(ab + (bb - ab) * t)
    )


def _shown_from_chunks(chunks: list[str], revealed: int) -> list[str]:
    """Distribute a revealed grapheme count across wrapped chunks."""
    out: list[str] = []
    left = max(0, int(revealed))
    for chunk in chunks:
        clusters = lyrics_mod.graphemes(chunk)
        take = min(left, len(clusters))
        out.append("".join(clusters[:take]))
        left -= take
    return out


def _lyrics_style() -> tuple[str, str, bool]:
    cfg = store.load_config()
    style = str(cfg.get("lyrics_style", "typewriter") or "typewriter").lower()
    if style not in ("typewriter", "fade-in", "static"):
        style = "typewriter"
    speed = str(cfg.get("lyrics_speed", "auto") or "auto").lower()
    show_upcoming = str(cfg.get("show_upcoming", "on")).lower() not in ("off", "false", "0", "no")
    return style, speed, show_upcoming


def _lyrics_pane_text(
    lines: list[dict],
    position: float,
    rows: int,
    cols: int,
    accent: str = theme_mod.color("bitchord-mocha", "accent"),
    style: str = "typewriter",
    speed: str = "auto",
    show_upcoming: bool = True,
    playing: bool = True,
    now: float | None = None,
    centered: bool = False,
    dim: str = theme_mod.color("bitchord-mocha", "dim"),
    track: str = theme_mod.color("bitchord-mocha", "track"),
) -> Text:
    """Render the lyrics pane with fixed rows: no overlap, no reflow.

    Past lines are full and dim, the current line is bright and bold with
    a ▸ marker, upcoming lines are dim or hidden per the setting. The
    typewriter style reveals graphemes from the playback position, with a
    blinking ▌ cursor while typing. With ``centered``, lines are centred
    horizontally with clear gaps on both sides (the Lyrics screen).
    """
    out = Text()
    rows = max(1, int(rows))
    cols = max(8, int(cols))
    if not lines:
        return out
    now = time.monotonic() if now is None else float(now)
    current = lyrics_mod.current_lyric_index(lines, position)
    current = 0 if current is None else int(current)
    if centered:
        gap = max(6, cols // 6)
        text_cols = max(8, cols - 2 * gap)
    else:
        text_cols = max(4, cols - 2)

    def _row_text(content: str) -> str:
        if not centered:
            return _pad_display(content, cols)
        content = _truncate_display(content, text_cols)
        w = lyrics_mod.display_width(content)
        left = max(0, (cols - w) // 2)
        return " " * left + content + " " * max(0, cols - left - w)
    expanded: list[tuple[int, int, str]] = []
    first_row: dict[int, int] = {}
    for i, item in enumerate(lines):
        chunks = _wrap_display(str(item.get("text", "") or ""), text_cols)
        first_row[i] = len(expanded)
        for j, chunk in enumerate(chunks):
            expanded.append((i, j, chunk))
    # The current line stays centred; a new line scrolls the pane one row.
    centre = first_row.get(current, 0) - max(0, (rows - 1) // 2)
    top = max(0, min(centre, max(0, len(expanded) - rows)))
    blink_on = (now * 2.0) % 2.0 < 1.0
    for row in range(rows):
        idx = top + row
        if idx >= len(expanded):
            out.append(_pad_display("", cols))
            if row != rows - 1:
                out.append("\n")
            continue
        line_index, chunk_index, chunk = expanded[idx]
        item = lines[line_index]
        line_start = float(item.get("start", 0) or 0)
        text = str(item.get("text", "") or "")
        if line_index < current:
            shown = _row_text(chunk if centered else "  " + chunk)
            out.append(shown, style=dim)
        elif line_index > current:
            if show_upcoming:
                out.append(_row_text(chunk if centered else "  " + chunk), style=track)
            else:
                out.append(_pad_display("", cols))
        else:
            if not text.strip():
                # Instrumental gap: a dim note that fades in, no typing.
                elapsed = max(0.0, float(position or 0) - line_start)
                shade = _lerp_colour(track, dim, min(1.0, elapsed / 3.0))
                out.append(_row_text("\u266a" if centered else "  \u266a"), style=shade)
            else:
                prefix = ("\u25b8 " if chunk_index == 0 else "") if centered else ("\u25b8 " if chunk_index == 0 else "  ")
                state = lyrics_mod.typewriter_state(item, position, speed)
                chunks = _wrap_display(text, text_cols)
                revealed_chunks = _shown_from_chunks(chunks, state["revealed"])
                shown = revealed_chunks[chunk_index] if chunk_index < len(revealed_chunks) else ""
                is_last_chunk = chunk_index >= len(chunks) - 1
                if style == "static":
                    shown = chunk
                    cursor = ""
                elif style == "fade-in":
                    duration = max(0.3, lyrics_mod.typing_duration(item, speed))
                    ratio = max(0.0, min(1.0, (float(position or 0) - line_start) / duration))
                    shown = chunk
                    cursor = ""
                    colour = _lerp_colour(track, accent, ratio)
                    body = prefix + shown
                    out.append(_row_text(body), style=f"bold {colour}")
                    if row != rows - 1:
                        out.append("\n")
                    continue
                else:
                    cursor = ""
                    if state["typing"] and is_last_chunk:
                        cursor = "\u258c" if blink_on else " "
                    elif state["complete"] and is_last_chunk and playing:
                        # Soft 2 Hz blink on the finished line.
                        cursor = ""
                body = prefix + shown + cursor
                if style == "typewriter" and state["complete"] and is_last_chunk and playing and not blink_on:
                    colour = _lerp_colour(accent, dim, 0.65)
                else:
                    colour = accent
                out.append(_row_text(body), style=f"bold {colour}")
        if row != rows - 1:
            out.append("\n")
    return out


def _player_lyric_text(
    line: dict | None,
    position: float,
    accent: str = theme_mod.color("bitchord-mocha", "accent"),
    style: str = "typewriter",
    speed: str = "auto",
    playing: bool = True,
    now: float | None = None,
    dim: str = theme_mod.color("bitchord-mocha", "dim"),
    track: str = theme_mod.color("bitchord-mocha", "track"),
) -> Text:
    """One lyric line for the player bar, in the selected style."""
    out = Text()
    if not line:
        return out
    now = time.monotonic() if now is None else float(now)
    text = str(line.get("text", "") or "")
    if not text.strip():
        return out.append("\u266a", style=track) or out
    if style == "static":
        out.append(text, style=f"bold {accent}")
        return out
    state = lyrics_mod.typewriter_state(line, position, speed)
    shown = text if style == "fade-in" else state["text"]
    if style == "fade-in":
        start = float(line.get("start", 0) or 0)
        duration = max(0.3, lyrics_mod.typing_duration(line, speed))
        ratio = max(0.0, min(1.0, (float(position or 0) - start) / duration))
        accent = _lerp_colour(track, accent, ratio)
    out.append(shown, style=f"bold {accent}")
    if state["typing"] and (now * 2.0) % 2.0 < 1.0:
        out.append("\u258c", style=accent)
    return out


def _gradient_card_pixels(track) -> Text:
    seed = f"{clean_text(getattr(track, 'title', ''))} {clean_text(getattr(track, 'artist', ''))}"
    return art_mod.placeholder(seed, 16, 3)


def _card_count_for_width(term_width: int) -> int:
    """How many pick cards fit across the row: 4-6 by terminal width."""
    if term_width >= 160:
        return 6
    if term_width >= 120:
        return 5
    return 4


def _card_art(track, width: int = 16, half_rows: int = 3):
    """Real cover for one home card, gradient only while loading/on failure."""
    seed = f"{clean_text(getattr(track, 'title', ''))} {clean_text(getattr(track, 'artist', ''))}"
    vid = str(getattr(track, "video_id", "") or "")
    thumb = str(getattr(track, "thumbnail", "") or "")
    try:
        cached = store.cover_bytes(vid) if vid else b""
    except Exception:
        cached = b""
    if cached:
        art = art_mod.render_url_bytes(cached, width, half_rows, seed)
        if art is not None and art.plain.strip(" \n▀"):
            return art
        return art
    if thumb:
        try:
            import urllib.request as _u
            req = _u.Request(art_mod.hi_res_thumbnail(thumb), headers={"User-Agent": "bitchord-cli"})
            with _u.urlopen(req, timeout=10) as resp:
                data = resp.read()
            if data:
                try:
                    store.save_cover(vid, data)
                except Exception:
                    pass
                return art_mod.render_url_bytes(data, width, half_rows, seed)
        except Exception:
            pass
    return art_mod.placeholder(seed, width, half_rows)


THEMES: dict[str, dict[str, str]] = {
    name: theme_mod.textual_theme_colors(name) for name in theme_mod.THEME_TOKENS
}
THEME_ORDER = [k for k in THEMES if k != "bitchord-mocha"] + (["bitchord-mocha"] if "bitchord-mocha" in THEMES else [])


def register_themes(app: App) -> None:
    """Add each palette through the shared seven-token color system."""
    for name, colours in THEMES.items():
        app.register_theme(
            Theme(
                name=name,
                primary=colours["primary"],
                secondary=colours["secondary"],
                accent=colours["accent"],
                foreground=colours["foreground"],
                background=colours["background"],
                surface=colours["surface"],
                panel=colours["panel"],
                dark=name != "bitchord-daylight",
            )
        )


# -- engine ----------------------------------------------------------------
@dataclass
class Snapshot:
    """What the player bar shows at one moment."""

    current: Track | None = None
    position: float = 0.0
    duration: float = 0.0
    paused: bool = False
    idle: bool = True
    volume: int = 100
    queue_length: int = 0
    queue_index: int = -1
    cached: bool = False
    quality: str = ""
    upgrade_state: str = ""
    upgrade_addon: str = ""
    codec_name: str = ""
    samplerate: int | None = None


class Engine:
    """The queue plus one mpv process. Every call is safe to make from a worker thread."""

    def __init__(self, config: dict | None = None) -> None:
        self.config = config or store.load_config()
        self.queue = Queue()
        self.mpv: player_mod.Mpv | None = None
        self.loaded_at = 0.0
        self.finished = False
        # idle-active also occurs when stream resolution fails; only advance
        # after MPV has reported actual position progress for this load.
        self.playback_started = False
        self.load_error_noted = False
        self.cache = cache_mod.Cache(
            store.cache_dir(),
            int(self.config.get("cache_mb", cache_mod.DEFAULT_MAX_MB)) * 1024 * 1024,
        )
        self.cached_id: str | None = None
        self._saving: set[str] = set()
        self._saving_lock = threading.Lock()
        self.note = ""
        # Upgrade: YouTube plays first; an addon may replace the stream later.
        self.upgrade_mode = str(self.config.get("upgrade") or "on").lower()
        self.upgrade_state = ""  # asking, ready, done or failed
        self.upgrade_addon = ""
        self.pending: dict | None = None
        self.play_token = 0
        self.swap_seconds = 0.0
        self._upgrade_lock = threading.Lock()

    def start(self) -> None:
        self.mpv = player_mod.Mpv(
            volume=int(self.config["volume"]),
            extra_args=shlex.split(str(self.config.get("mpv_args", ""))),
        )
        self.mpv.start()
        filters = extras.af_string(str(self.config.get("eq", "flat")))
        if filters:
            self.mpv.set_filters(filters)

    def close(self) -> None:
        if self.mpv is not None:
            self.mpv.close()
            self.mpv = None

    @property
    def current(self) -> Track | None:
        return self.queue.current

    def _load(self, track: Track) -> None:
        if self.mpv is None:
            return
        store.add_history(track)
        # A new song cancels any upgrade that is still running for the old one.
        self.play_token += 1
        token = self.play_token
        self.pending = None
        self.upgrade_state = ""
        self.upgrade_addon = ""
        self._upgrade_lock = threading.Lock()
        self.playback_started = False
        self.load_error_noted = False
        track.quality = ""
        cached_file = self.cache.get(track.cache_key) if self.cache.enabled else None
        if cached_file is not None:
            # Saved audio: no network, and it starts at once.
            self.cached_id = track.cache_key
            try:
                self.mpv.load(str(cached_file))
            except player_mod.PlayerError:
                self.cached_id = None
                self.mpv.load(track.url)
            else:
                self.cache.touch(track.cache_key)
        else:
            self.cached_id = None
            if track.is_addon:
                self._load_addon(track)
            else:
                self.mpv.load(track.url)
                self.save_to_cache(track)
        self.loaded_at = time.monotonic()
        self.finished = False
        self._start_upgrade(track, token)

    # -- upgrade -----------------------------------------------------------
    def _start_upgrade(self, track: Track, token: int) -> None:
        """Ask the addons for a better stream, in the background. Never blocks play."""
        if self.upgrade_mode not in ("on", "ask") or track.is_addon:
            return
        candidates = addons.upgrade_order()
        if not candidates:
            return
        # A fresh saved url needs no request at all.
        saved = self.cache.get_stream(track.cache_key) if self.cache.enabled else None
        if saved is not None:
            self.pending = {
                "url": str(saved.get("url") or ""),
                "quality": str(saved.get("quality") or "lossless"),
                "addon": str(saved.get("addon") or "addon"),
                "expires_at": saved.get("expires_at"),
            }
            self.upgrade_state = "ready"
            return
        self.upgrade_state = "asking"
        threading.Thread(
            target=self._upgrade_worker, args=(track, token, candidates), daemon=True
        ).start()

    def _upgrade_worker(self, track: Track, token: int, candidates: list) -> None:
        query = addons.search_query(track)
        deadline = time.monotonic() + 20.0
        for addon in candidates:
            if self.play_token != token or self.upgrade_mode == "off":
                return
            if time.monotonic() > deadline:
                break
            try:
                found = addons.search_tracks(addon, query, 10)
                match = addons.pick_match(track, found)
                if match is None:
                    continue
                info = addons.stream(addon, match.video_id)
            except addons.AddonError:
                continue
            if not addons.is_lossless(info):
                continue
            url = str(info.get("url") or "")
            if not url or self.play_token != token:
                return
            with self._upgrade_lock:
                self.pending = {
                    "url": url,
                    "quality": addons.quality_label(info),
                    "addon": addon.name,
                    "expires_at": addons.expiry_of(info),
                }
                self.upgrade_state = "ready"
            return
        if self.play_token == token:
            self.upgrade_state = "failed"

    def apply_pending_upgrade(self) -> bool:
        """Swap mpv to the addon stream, at the same position, volume and pause state."""
        upgrade = self.pending
        track = self.current
        if self.mpv is None or upgrade is None or track is None or not upgrade.get("url"):
            return False
        self.pending = None
        state = self.mpv.state()
        position = float(state["position"] or 0.0)
        paused = bool(state["paused"])
        self.playback_started = False
        self.load_error_noted = False
        self.loaded_at = time.monotonic()
        started = time.monotonic()
        try:
            self.mpv.load(str(upgrade["url"]), start=position, pause=paused)
        except player_mod.PlayerError:
            # The swap did not load. Put YouTube back at the same time, quietly.
            try:
                self.mpv.load(track.url, start=position, pause=paused)
            except player_mod.PlayerError:
                pass
            self.upgrade_state = "failed"
            return False
        self.swap_seconds = time.monotonic() - started
        self.upgrade_state = "done"
        self.upgrade_addon = str(upgrade["addon"])
        track.quality = str(upgrade["quality"])
        self.cached_id = None
        self.loaded_at = time.monotonic()
        if self.cache.enabled:
            self.cache.set_stream(
                track.cache_key,
                str(upgrade["url"]),
                expires_at=upgrade.get("expires_at"),
                quality=track.quality,
                title=track.title,
                addon=self.upgrade_addon,
            )
        return True

    def toggle_upgrade(self) -> str:
        """Turn upgrades on or off for this session."""
        if self.upgrade_mode == "off":
            self.upgrade_mode = "on"
            if self.current is not None and self.upgrade_state in ("", "failed"):
                self.play_token += 1
                self._start_upgrade(self.current, self.play_token)
        else:
            self.upgrade_mode = "off"
            self.pending = None
            self.upgrade_state = ""
        return self.upgrade_mode

    def source_label(self) -> str:
        if self.upgrade_state == "done" and self.upgrade_addon:
            return f"YouTube + {self.upgrade_addon}"
        return "YouTube"

    def _load_addon(self, track: Track) -> None:
        """Ask the addon for a stream url and give it to mpv."""
        addon = addons.find(track.source)
        if addon is None:
            self._fallback_to_youtube(track, f"the addon “{track.source}” is not saved")
            return
        # A DASH url is short-lived. If the cache has a fresh one, skip the call.
        saved = self.cache.get_stream(track.cache_key) if self.cache.enabled else None
        if saved is not None:
            track.quality = str(saved.get("quality") or track.quality)
            self.mpv.load(str(saved["url"]))
            return
        try:
            info = addons.stream(addon, track.video_id)
        except addons.AddonError as error:
            self._fallback_to_youtube(track, f"addon failed: {error}")
            return
        track.quality = addons.quality_label(info)
        url = str(info["url"])
        self.mpv.load(url)
        if addons.is_dash(info):
            # mpv reads the .mpd itself. Keep the url and its expiry, not a file.
            self.cache.set_stream(
                track.cache_key,
                url,
                expires_at=addons.expiry_of(info),
                quality=track.quality,
                title=track.title,
            )
        else:
            self.save_addon_to_cache(track, url)

    def _fallback_to_youtube(self, track: Track, why: str) -> None:
        """One clear line, then the same song from YouTube Music."""
        track.quality = ""
        self.note = f"{why}. Playing from YouTube Music."
        try:
            found = ytm.search(f"{track.title} {track.artist}".strip(), limit=1)
        except ytm.YtmError as error:
            self.note = f"{why}. YouTube Music failed too: {error}"
            return
        if not found or self.mpv is None:
            self.note = f"{why}. No YouTube Music match."
            return
        self.mpv.load(found[0].url)

    def take_note(self) -> str:
        """The waiting message, read once by the screen."""
        note, self.note = self.note, ""
        return note

    def current_key(self) -> str | None:
        track = self.current
        return track.cache_key if track else None

    def save_to_cache(self, track: Track) -> None:
        """Save a song in the background while it plays. One download per song at a time."""
        self._start_save(track, None, direct=False)

    def save_addon_to_cache(self, track: Track, url: str) -> None:
        self._start_save(track, url, direct=True)

    def _start_save(self, track: Track, url: str | None, direct: bool) -> None:
        if not self.cache.enabled:
            return
        key = track.cache_key
        with self._saving_lock:
            if key in self._saving:
                return
            self._saving.add(key)
        threading.Thread(target=self._save_worker, args=(track, url, key, direct), daemon=True).start()

    def _save_worker(self, track: Track, url: str | None, key: str, direct: bool) -> None:
        try:
            cache_mod.download_to_cache(track, self.cache, url=url, direct=direct)
            self.cache.evict(keep=self.current_key())
        except (cache_mod.CacheError, OSError):
            pass
        finally:
            with self._saving_lock:
                self._saving.discard(key)

    def play(self, track: Track) -> None:
        """Add a song and play it right away."""
        self.queue.add(track)
        self.queue.index = len(self.queue) - 1
        self._load(track)

    def enqueue(self, track: Track) -> None:
        self.queue.add(track)

    def jump(self, position: int) -> Track | None:
        track = self.queue.jump(position)
        if track is not None:
            self._load(track)
        return track

    def next_track(self) -> Track | None:
        track = self.queue.next()
        if track is not None:
            self._load(track)
        else:
            self.finished = True
        return track

    def prev_track(self) -> Track | None:
        track = self.queue.prev()
        if track is not None:
            self._load(track)
        return track

    def toggle(self) -> bool:
        if self.mpv is None:
            return False
        return self.mpv.pause_toggle()

    def seek(self, seconds: float) -> None:
        if self.mpv is not None:
            self.mpv.seek(seconds)

    def set_volume(self, volume: int) -> int:
        volume = max(0, min(130, int(volume)))
        if self.mpv is not None:
            self.mpv.set_volume(volume)
        self.config["volume"] = volume
        return volume

    def apply_eq(self, preset: str) -> None:
        """Change the sound shape now, and remember the name in the config."""
        self.config["eq"] = preset
        if self.mpv is not None:
            self.mpv.set_filters(extras.af_string(preset))

    def stop_playback(self) -> None:
        """Stop the current song but keep mpv open, so play still works."""
        if self.mpv is not None:
            try:
                self.mpv.stop()
            except player_mod.PlayerError:
                pass
        self.finished = True

    def snapshot(self) -> Snapshot:
        if self.mpv is None:
            return Snapshot(
                current=self.current,
                queue_length=len(self.queue),
                queue_index=self.queue.index,
                cached=self.cached_id is not None,
                upgrade_state=self.upgrade_state,
                upgrade_addon=self.upgrade_addon,
            )
        state = self.mpv.state()
        position = float(state["position"] or 0.0)
        duration = float(state["duration"] or 0.0)
        idle = bool(state["idle"])
        if self.current is not None and not idle and position > 0.05:
            self.playback_started = True
        return Snapshot(
            current=self.current,
            position=position,
            duration=duration,
            paused=bool(state["paused"]),
            idle=idle,
            volume=self.mpv.volume,
            queue_length=len(self.queue),
            queue_index=self.queue.index,
            cached=self.cached_id is not None,
            quality=self.current.quality if self.current else "",
            upgrade_state=self.upgrade_state,
            upgrade_addon=self.upgrade_addon,
        )


# -- overlays --------------------------------------------------------------
class CommandPaletteScreen(ModalScreen):
    """Ctrl+K fuzzy palette: action (shortcut on the right) + playlists."""

    BINDINGS = [Binding("escape", "close", "Close")]

    def __init__(self, app_ref, fuzzy_fn=None) -> None:
        super().__init__()
        self.app_ref = app_ref

    def compose(self) -> ComposeResult:
        with Vertical(id="palette-box"):
            yield Input(placeholder="Type to search commands\u2026", id="palette-input")
            yield OptionList(id="palette-list")
            yield Static("  esc close  enter run", id="palette-hint")

    def on_mount(self) -> None:
        self._items = self._build_items()
        self._refresh("")
        try:
            self.query_one("#palette-input", Input).focus()
        except Exception:
            pass

    def _build_items(self):
        items = [
            ("Home", "q", "go_home"),
            ("Search", "/", "focus_search"),
            ("Library", "", "go_home"),
            ("Play / Pause", "space", "toggle"),
            ("Next track", "n", "next_track"),
            ("Previous track", "p", "prev_track"),
            ("Now playing and lyrics", "z", "show_lyrics"),
            ("Queue", "Q", "show_queue"),
            ("Like current", "Enter on song", "palette_like"),
            ("Add to queue", "a", "enqueue"),
            ("Add to playlist", "A", "enqueue"),
            ("Shuffle queue", "S", "palette_shuffle"),
            ("Repeat", "r", "repeat"),
            ("Toggle autoplay", "", "toggle_autoplay"),
            ("Cycle lyrics style", "", "cycle_lyrics_style"),
            ("Volume up", "+", "volume_up"),
            ("Volume down", "-", "volume_down"),
            ("Settings", "", "show_settings"),
            ("Sleep timer", "t", "sleep_timer"),
            ("Equalizer", "e", "cycle_eq"),
            ("Quit", "ctrl+q", "quit"),
        ]
        # playlists from store history if present
        try:
            names = store.load_playlists() if hasattr(store, "load_playlists") else []
        except Exception:
            names = []
        for name in names or []:
            label = str(name.get("name") if isinstance(name, dict) else name)
            items.append((f"Playlist: {label}", "", "palette_playlist"))
        return items

    def _refresh(self, query: str) -> None:
        try:
            lst = self.query_one("#palette-list", OptionList)
        except Exception:
            return
        q = (query or "").lower()
        self._shown = [it for it in self._items if not q or q in it[0].lower() or q in str(it[2]).lower()]
        try:
            lst.clear_options()
            for label, key, _act in self._shown:
                lst.add_option(f"{label}   {key}")
            if self._shown:
                lst.highlighted = 0
        except Exception:
            pass

    def on_input_changed(self, event: Input.Changed) -> None:
        if event.input.id == "palette-input":
            self._refresh(str(event.value or ""))

    def on_option_list_option_selected(self, event: OptionList.OptionSelected) -> None:
        idx = int(getattr(event, "option_index", 0) or 0)
        self._run(idx)

    def _run(self, index: int) -> None:
        if index < 0 or index >= len(getattr(self, "_shown", [])):
            return
        _label, _key, act_name = self._shown[index]
        self.dismiss()
        app = self.app_ref
        try:
            if act_name == "palette_like":
                app.set_note("liked current song")
                liked = getattr(app, "_liked", None)
                if isinstance(liked, set) and app.engine is not None and app.engine.current is not None:
                    liked.add(app.engine.current.cache_key)
            elif act_name == "palette_shuffle":
                eng = getattr(app, "engine", None)
                if eng is not None and hasattr(eng.queue, "shuffle"):
                    eng.queue.shuffle()
                app.set_note("queue shuffled")
            elif act_name == "palette_playlist":
                app.set_note("playlist opened")
            else:
                fn = getattr(app, f"action_{act_name}", None)
                if callable(fn):
                    fn()
        except Exception:
            pass

    def action_close(self) -> None:
        self.dismiss()


class NowPlayingScreen(ModalScreen):
    """Full now-playing view: big cover, synced lyrics, fake visualizer."""

    BINDINGS = [
        Binding("escape", "close", "Close"),
        Binding("space", "toggle", "Play/pause", show=False),
        Binding("left", "seek_back", "Back 5s", show=False),
        Binding("right", "seek_forward", "Forward 5s", show=False),
        Binding("shift+left", "seek_back10", "Back 10s", show=False),
        Binding("shift+right", "seek_forward10", "Forward 10s", show=False),
        Binding("plus", "volume_up", "Vol up", show=False),
        Binding("equals", "volume_up", "Vol up", show=False),
        Binding("minus", "volume_down", "Vol down", show=False),
        Binding("n", "next", "Next", show=False),
        Binding("p", "prev", "Prev", show=False),
        Binding("right_square_bracket", "next", "Next", show=False),
        Binding("left_square_bracket", "prev", "Prev", show=False),
        Binding("s", "shuffle", "Shuffle", show=False),
        Binding("r", "repeat", "Repeat", show=False),
        Binding("l", "close", "Back", show=False),
        Binding("z", "close", "Back", show=False),
    ]

    def __init__(self, app_ref, track: Track | None, lines=None, plain_body: str = "") -> None:
        super().__init__()
        self.app_ref = app_ref
        self.track = track
        self.lyrics_lines = list(lines or [])
        self.lyrics_source = ""
        self.plain_body = plain_body or ""
        self._timer = None
        self._visualizer_clock = time.time

    # Fixed rows: title, artist, progress with knob, transport, small
    # visualiser, hint. The cover sits exactly in its left box; the lyrics
    # pane keeps the same height, so nothing overlaps.
    def compose(self) -> ComposeResult:
        with Vertical(id="nowplaying-box"):
            with Horizontal(id="np-top"):
                with Vertical(id="np-left"):
                    yield CoverImage("", id="np-cover", markup=False)
                    yield Static("", id="np-title")
                    yield Static("", id="np-artist")
                with Vertical(id="np-right"):
                    yield Static("", id="np-lyrics")
                    yield Static("", id="np-source")
            yield Static("", id="np-progress")
            yield Static("", id="np-transport")
            yield Static("", id="np-viz")
            yield Static("  space play · \u2190/\u2192 seek 5s · +/- vol · s shuffle · r repeat · esc back", id="np-hint")

    def on_mount(self) -> None:
        self._now_rows = 9
        self._cover_fetch_vid = ""
        if self.track is not None:
            seed = f"{clean_text(self.track.title)} {clean_text(self.track.artist)}"
            cached = store.cover_bytes(self.track.video_id) if self.track.video_id else b""
            self._cover_vid = str(getattr(self.track, "video_id", "") or "")
            self._cover_seed = seed
            self._cover_data = cached or b""
            self._apply_tint(cached or b"")
        self.call_after_refresh(self._layout_cover)
        self._refresh()
        self._timer = self.set_interval(0.1, self._refresh)

    def on_resize(self, event) -> None:
        try:
            self.call_after_refresh(self._layout_cover)
        except Exception:
            pass
        try:
            self._refresh()
        except Exception:
            pass

    def _layout_cover(self) -> None:
        """Size the cover to its box exactly and fetch missing art once."""
        try:
            cover = self.query_one("#np-cover", CoverImage)
            cols = max(8, int(cover.size.width or 30))
            rows = max(3, int(cover.size.height or 15))
        except Exception:
            cols, rows = 30, 15
        self._cover_cols, self._cover_rows = cols, rows
        if self.track is not None:
            try:
                cover.set_cover(getattr(self, "_cover_data", b"") or b"",
                                seed=getattr(self, "_cover_seed", ""), cols=cols, rows=rows)
            except Exception:
                pass
        try:
            pane = self.query_one("#np-lyrics", Static)
            self._now_rows = max(1, int(pane.size.height or max(1, rows - 2)))
        except Exception:
            self._now_rows = max(1, rows - 2)
        art_mod.debug_log(
            f"now-playing cover cols={cols} rows={rows} lyrics_rows={self._now_rows}"
            f" data={len(getattr(self, '_cover_data', b'') or b'')}"
            f" mode={effective_art_mode()}"
        )
        if self.track is not None and not getattr(self, "_cover_data", b""):
            self._start_cover_fetch()

    def _start_cover_fetch(self) -> None:
        """Fetch missing art once per track, not once per screen."""
        vid = str(getattr(self.track, "video_id", "") or "")
        if not vid or getattr(self, "_cover_fetch_vid", "") == vid:
            return
        self._cover_fetch_vid = vid
        try:
            self.run_worker(self._fetch_np_cover, thread=True, exclusive=True)
        except Exception:
            self._cover_fetch_vid = ""

    def on_unmount(self) -> None:
        # Clear the picture when the screen goes away so no ghost art is left.
        try:
            cover = self.query_one("#np-cover", CoverImage)
            cover.set_cover(b"")
        except Exception:
            pass
        self._timer = None

    def _set_timer_interval(self, interval: float) -> None:
        """Run the redraw at 30 fps only while a line is typing."""
        timer = self._timer
        if timer is None:
            return
        current = float(getattr(timer, "_interval", interval) or interval)
        if abs(current - interval) < 0.005:
            return
        try:
            timer.stop()
        except Exception:
            pass
        try:
            self._timer = self.set_interval(interval, self._refresh)
        except Exception:
            self._timer = None

    def _fetch_np_cover(self) -> None:
        track = self.track
        if track is None:
            return
        vid = str(getattr(track, "video_id", "") or "")
        seed = f"{clean_text(track.title)} {clean_text(track.artist)}"
        data = _cover_bytes_for(track, seed)
        def _put() -> None:
            if self.track is not track:
                return
            self._cover_data = data or b""
            try:
                self.query_one("#np-cover", CoverImage).set_cover(
                    data or b"", seed=seed,
                    cols=getattr(self, "_cover_cols", 30), rows=getattr(self, "_cover_rows", 15),
                )
            except Exception:
                pass
            self._apply_tint(data or b"")
        try:
            self.call_from_thread(_put)
        except Exception:
            if getattr(self, "_cover_fetch_vid", "") == vid:
                self._cover_fetch_vid = ""

    def _apply_tint(self, data: bytes) -> None:
        """Tint the box from the cover's dominant colour (real bytes only)."""
        tint = theme_mod.color(getattr(self.app_ref, "theme", "bitchord-mocha"), "bg")
        if data:
            try:
                pixels = art_mod._pil_pixels(data)  # type: ignore[attr-defined]
            except Exception:
                pixels = []
            try:
                if pixels:
                    dom = art_mod.dominant_colour(pixels)
                    r, g, b = int(dom[1:3], 16), int(dom[3:5], 16), int(dom[5:7], 16)
                    tint = "#%02x%02x%02x" % (r // 5 + 10, g // 5 + 10, b // 5 + 8)
            except Exception:
                tint = theme_mod.color(getattr(self.app_ref, "theme", "bitchord-mocha"), "bg")
        try:
            self.query_one("#nowplaying-box", Vertical).styles.background = tint
        except Exception:
            pass
        self._tint = tint

    def _engine(self):
        return getattr(self.app_ref, "engine", None)

    def _snapshot(self):
        engine = self._engine()
        if engine is None:
            return None
        try:
            return engine.snapshot()
        except Exception:
            return None

    def _refresh(self) -> None:
        snap = self._snapshot()
        engine = self._engine()
        track = (snap.current if snap is not None else None) or self.track
        if track is not None and track is not self.track:
            self.track = track
            self._cover_vid = str(getattr(track, "video_id", "") or "")
            try:
                seed = f"{clean_text(track.title)} {clean_text(track.artist)}"
                cached = store.cover_bytes(track.video_id) if getattr(track, "video_id", "") else b""
                self._cover_seed = seed
                self._cover_data = cached or b""
                self.query_one("#np-cover", CoverImage).set_cover(
                    cached or b"", seed=seed,
                    cols=getattr(self, "_cover_cols", 30), rows=getattr(self, "_cover_rows", 15),
                )
                self._apply_tint(cached or b"")
                if not cached:
                    self._start_cover_fetch()
            except Exception:
                pass
        position = float(snap.position) if snap is not None else 0.0
        total = float(snap.duration or (track.duration if track else 0) or 0)
        if engine is not None:
            offset = 0
            try:
                offset = int(store.load_config().get("lyrics_offset", 0) or 0)
            except Exception:
                offset = 0
            pos = position + offset
        else:
            pos = position
        acc = getattr(self.app_ref, "dynamic_accent", theme_mod.color("bitchord-mocha", "accent")) or theme_mod.color("bitchord-mocha", "accent")
        playing = bool(snap is not None and not snap.paused)
        style, speed, show_upcoming = _lyrics_style()
        try:
            lyrics_box = self.query_one("#np-lyrics", Static)
            pane_rows = max(1, int(getattr(self, "_now_rows", 9) or 9))
            pane_cols = max(8, int(lyrics_box.size.width or 40))
            if self.lyrics_lines:
                lyrics_box.update(_lyrics_pane_text(
                    self.lyrics_lines, pos, pane_rows, pane_cols, acc,
                    style=style, speed=speed, show_upcoming=show_upcoming,
                    playing=playing, now=time.monotonic(),
                ))
                # While the line is typing, redraw about 30 fps.
                typing_now = False
                try:
                    idx = lyrics_mod.current_lyric_index(self.lyrics_lines, pos)
                    if idx is not None:
                        typing_now = bool(lyrics_mod.typewriter_state(self.lyrics_lines[idx], pos, speed)["typing"])
                except Exception:
                    typing_now = False
                wanted = (1 / 30) if (style == "typewriter" and typing_now and playing) else 0.1
                self._set_timer_interval(wanted)
            elif self.plain_body:
                body = Text()
                body.append(_pad_display("Lyrics (unsynced)", pane_cols), style="dim")
                body.append("\n" + _pad_display("", pane_cols))
                for row in self.plain_body.splitlines()[: max(0, pane_rows - 2)]:
                    body.append("\n" + _pad_display("  " + row, pane_cols))
                lyrics_box.update(body)
            else:
                lyrics_box.update(Text(_pad_display("no synced lyrics", pane_cols), style="dim"))
            # Source label at the bottom right of the lyrics pane.
            try:
                source = Text()
                if getattr(self, "lyrics_source", ""):
                    label = f"Lyrics \u00b7 {self.lyrics_source}"
                    source.append(label.rjust(max(1, pane_cols)), style="dim")
                self.query_one("#np-source", Static).update(source)
            except Exception:
                pass
        except Exception:
            pass
        try:
            title_line = Text()
            if track is not None:
                title_line.append(clean_text(track.title or "unknown"), style="bold")
                codec = codec_label(getattr(snap, "codec_name", "") if snap else "", getattr(snap, "samplerate", None) if snap else None, getattr(snap, "quality", "") if snap else "")
                if codec:
                    title_line.append(f"  [ {clean_text(codec)} ]", style="dim")
            self.query_one("#np-title", Static).update(title_line)
            try:
                artist_line = Text()
                if track is not None:
                    artist_line.append(clean_text(track.artist or ""), style="dim")
                    status = _player_status(snap)
                    if status:
                        artist_line.append(f"  {status}", style="dim")
                self.query_one("#np-artist", Static).update(artist_line)
                play_label = "[ pause ]" if (snap is not None and not snap.paused) else "[ play ]"
                self.query_one("#np-transport", Static).update(f"  |<  {play_label}  >|   space play/pause  n next  p prev")
            except Exception:
                pass
            width = max(12, int(self.size.width or 80) - 12)
            bar = _progress_text(position, total, width)
            pline = Text()
            pline.append(f"{format_duration(int(position))} ", style="dim")
            handle = bar.find("●")
            if handle >= 0:
                pline.append(bar[:handle], style=acc); pline.append("●", style=acc); pline.append(bar[handle + 1:], style="dim")
            else:
                pline.append(bar, style=acc)
            pline.append(f"  {format_duration(int(total))}", style="dim")
            self.query_one("#np-progress", Static).update(pline)
            volume = int(snap.volume) if snap is not None else 100
            viz_w = max(8, min(16, width // 6))
            self.query_one("#np-viz", Static).update("  " + _visualizer_text(viz_w, self._visualizer_clock(), playing, volume))
        except Exception:
            pass

    def action_close(self) -> None:
        self.dismiss()

    def on_click(self, event) -> None:
        try:
            widget = getattr(event, "widget", None)
            if widget is None or str(getattr(widget, "id", "") or "") != "np-progress":
                return
            snap = self._snapshot()
            engine = self._engine()
            if snap is None or engine is None:
                return
            track = snap.current or self.track
            total = float(snap.duration or (track.duration if track else 0) or 0)
            target = _seek_target(_click_offset_x(event, widget), widget.size.width, total)
            if target is None:
                return
            engine.seek(target - float(snap.position or 0))
        except Exception:
            pass

    def _act(self, name: str) -> None:
        fn = getattr(self.app_ref, name, None) if self.app_ref is not None else None
        if callable(fn):
            fn()

    def action_toggle(self) -> None: self._act("action_toggle")
    def action_seek_back(self) -> None:
        if self._engine() is not None: self._engine().seek(-5)
    def action_seek_forward(self) -> None:
        if self._engine() is not None: self._engine().seek(5)
    def action_seek_back10(self) -> None:
        if self._engine() is not None: self._engine().seek(-10)
    def action_seek_forward10(self) -> None:
        if self._engine() is not None: self._engine().seek(10)
    def action_volume_up(self) -> None: self._act("action_volume_up")
    def action_volume_down(self) -> None: self._act("action_volume_down")
    def action_next(self) -> None: self._act("action_next_track")
    def action_prev(self) -> None: self._act("action_prev_track")
    def action_repeat(self) -> None: self._act("action_repeat")
    def action_shuffle(self) -> None:
        engine = self._engine()
        if engine is not None and hasattr(engine.queue, "shuffle"):
            engine.queue.shuffle()


class LyricsScreen(ModalScreen):
    """Centred synced-lyrics view.

    Lyrics sit in the middle of the screen, horizontally and vertically,
    with clear gaps on both sides. The cover is a small picture in the
    top corner, hidden on narrow terminals, never stuck to the lyrics.
    Synced lines typewrite word by word; the input is the two-argument
    plain form (`track, body`) plus optional synced `lines` and the app
    reference for live position.
    """

    BINDINGS = [
        Binding("escape", "close", "Close"),
        Binding("z", "close", "Close", show=False),
        Binding("l", "close", "Close", show=False),
    ]

    def __init__(self, track: Track | None, body: str = "", app_ref=None, lines=None) -> None:
        super().__init__()
        self.track = track
        self.body = body
        self.app_ref = app_ref
        self.lines = list(lines or [])
        self.lyrics_source = ""
        self._timer = None
        self._cover_vid = ""

    def compose(self) -> ComposeResult:
        with Vertical(id="lyrics-box"):
            with Horizontal(id="lyrics-header"):
                yield Static("♫ BitChord · Lyrics", id="lyrics-screen-title")
                yield Static("", id="lyrics-header-source")
            with Horizontal(id="lyrics-top"):
                yield CoverImage("", id="lyrics-cover", markup=False)
                with Vertical(id="lyrics-head"):
                    yield Static(clean_text(self.track.title) if self.track else "Lyrics", id="lyrics-title")
                    yield Static(clean_text(self.track.artist) if self.track else "", id="lyrics-artist")
                    yield Static("", id="lyrics-meta")
                    yield Static("", id="lyrics-source")
            yield Static("", id="lyrics-body")
            yield Static("", id="lyrics-viz")
            with Vertical(id="lyrics-player"):
                yield Static("", id="lyrics-progress")
                yield Static("", id="lyrics-controls")
            yield Static("↑↓ lyric context · space play/pause · n/p track · shift+←/→ seek · e EQ · esc back", id="lyrics-hint")

    def on_mount(self) -> None:
        self._apply_cover_width()
        self._start_cover()
        self._refresh()
        self._timer = self.set_interval(0.1, self._refresh)

    def on_resize(self, event) -> None:
        self._apply_cover_width()
        self._refresh()

    def _apply_cover_width(self) -> None:
        try:
            width = int(self.size.width or 0)
        except Exception:
            width = 0
        try:
            self.query_one("#lyrics-cover", CoverImage).display = width >= 70 if width else True
        except Exception:
            pass

    def _start_cover(self) -> None:
        track = self.track
        if track is None:
            return
        vid = str(getattr(track, "video_id", "") or "")
        self._cover_vid = vid
        try:
            seed = f"{clean_text(track.title)} {clean_text(track.artist)}"
            cached = store.cover_bytes(vid) if vid else b""
            self.query_one("#lyrics-cover", CoverImage).set_cover(
                cached or b"", seed=seed, cols=12, rows=6
            )
            if not cached and getattr(track, "thumbnail", ""):
                self.run_worker(self._fetch_cover, thread=True, exclusive=True, group="lyrics-cover")
        except Exception:
            pass

    def _fetch_cover(self) -> None:
        track = self.track
        if track is None:
            return
        try:
            data = _cover_bytes_for(track)
        except Exception:
            data = b""

        def _put() -> None:
            try:
                self.query_one("#lyrics-cover", CoverImage).set_cover(
                    data or b"", seed=f"{clean_text(track.title)} {clean_text(track.artist)}", cols=12, rows=6
                )
            except Exception:
                pass

        try:
            self.call_from_thread(_put)
        except Exception:
            pass

    def _snapshot(self):
        engine = getattr(self.app_ref, "engine", None) if self.app_ref is not None else None
        if engine is None:
            return None
        try:
            return engine.snapshot()
        except Exception:
            return None

    def _position(self) -> tuple[float, bool]:
        snap = self._snapshot()
        if snap is None:
            return 0.0, False
        try:
            offset = int(store.load_config().get("lyrics_offset", 0) or 0)
        except Exception:
            offset = 0
        return float(getattr(snap, "position", 0) or 0) + offset, not bool(getattr(snap, "paused", False))

    def _set_timer_interval(self, interval: float) -> None:
        timer = self._timer
        if timer is None:
            return
        current = float(getattr(timer, "_interval", interval) or interval)
        if abs(current - interval) < 0.005:
            return
        try:
            timer.stop()
        except Exception:
            pass
        try:
            self._timer = self.set_interval(interval, self._refresh)
        except Exception:
            self._timer = None

    def _refresh(self) -> None:
        snap = self._snapshot()
        pos, playing = self._position()
        current = getattr(snap, "current", None) if snap is not None else None
        if current is not None and str(getattr(current, "video_id", "") or "") != self._cover_vid:
            self.track = current
            self.lines = list(getattr(self.app_ref, "lyrics_lines", []) or [])
            self.body = str(getattr(self.app_ref, "lyrics_plain", "") or "")
            self.lyrics_source = str(getattr(self.app_ref, "lyrics_source", "") or "")
            try:
                self.query_one("#lyrics-title", Static).update(clean_text(current.title))
                self.query_one("#lyrics-artist", Static).update(clean_text(current.artist))
            except Exception:
                pass
            self._start_cover()
        style, speed, show_upcoming = _lyrics_style()
        theme_name = getattr(self.app_ref, "theme", "bitchord-mocha")
        try:
            body_box = self.query_one("#lyrics-body", Static)
            cols = max(20, int(body_box.size.width or self.size.width or 80))
            rows = max(3, int(body_box.size.height or 9))
            if self.lines:
                acc = getattr(self.app_ref, "dynamic_accent", theme_mod.color(theme_name, "accent")) or theme_mod.color(theme_name, "accent")
                body_box.update(_lyrics_pane_text(
                    self.lines, pos, rows, cols, accent=acc,
                    style=style, speed=speed, show_upcoming=show_upcoming,
                    playing=playing, now=time.monotonic(), centered=True,
                    dim=theme_mod.color(theme_name, "dim"),
                    track=theme_mod.color(theme_name, "track"),
                ))
                typing_now = False
                try:
                    idx = lyrics_mod.current_lyric_index(self.lines, pos)
                    if idx is not None:
                        typing_now = bool(lyrics_mod.typewriter_state(self.lines[idx], pos, speed)["typing"])
                except Exception:
                    typing_now = False
                wanted = (1 / 30) if (style == "typewriter" and typing_now and playing) else 0.1
                self._set_timer_interval(wanted)
            elif self.body:
                out = Text()
                shown = [ln for ln in clean_text(self.body).splitlines()]
                start = max(0, (len(shown) - rows) // 2) if len(shown) > rows else 0
                for ln in shown[start:start + rows]:
                    w = lyrics_mod.display_width(ln)
                    left = max(0, (cols - w) // 2)
                    out.append(" " * left + _truncate_display(ln, cols) + "\n", style=f"bold {theme_mod.color(theme_name, 'text')}")
                body_box.update(out)
            else:
                body_box.update(Text("No synced lyrics available", style=theme_mod.color(theme_name, "dim")))
        except Exception:
            pass
        try:
            src = self.lyrics_source or getattr(self.app_ref, "lyrics_source", "") or ""
            self.query_one("#lyrics-source", Static).update(f"Lyrics · {src}" if src else "")
        except Exception:
            pass
        self._refresh_transport(snap, pos, playing)

    def _refresh_transport(self, snap, position: float, playing: bool) -> None:
        theme_name = getattr(self.app_ref, "theme", "bitchord-mocha")
        accent = theme_mod.color(theme_name, "accent")
        bg = theme_mod.color(theme_name, "bg")
        dim = theme_mod.color(theme_name, "dim")
        track_color = theme_mod.color(theme_name, "track")
        engine = getattr(self.app_ref, "engine", None) if self.app_ref is not None else None
        track = getattr(snap, "current", None) if snap is not None else self.track
        track = track or self.track
        total = float(getattr(snap, "duration", 0) or (getattr(track, "duration", 0) if track else 0) or 0)
        source_label = getattr(engine, "source_label", None) if engine is not None else None
        source = clean_text(source_label() if callable(source_label) else "YouTube Music")
        upgrade = str(getattr(engine, "upgrade_mode", "on") or "on").lower() if engine is not None else "on"
        try:
            self.query_one("#lyrics-header-source", Static).update(f"{source} · upgrade {upgrade}")
        except Exception:
            pass
        try:
            meta = Text()
            state = _player_status(snap) if snap is not None else ""
            if state:
                meta.append(f" {state.upper()} ", style=f"bold {bg} on {accent}")
            if snap is not None and getattr(snap, "cached", False):
                meta.append("  cached", style=dim)
            quality = clean_text(getattr(snap, "quality", "") or "") if snap is not None else ""
            if not quality and snap is not None:
                quality = codec_label(getattr(snap, "codec_name", ""), getattr(snap, "samplerate", None), "")
            if quality:
                meta.append(f"  {quality}", style=accent)
            self.query_one("#lyrics-meta", Static).update(meta)
        except Exception:
            pass
        try:
            progress_widget = self.query_one("#lyrics-progress", Static)
            width = max(8, int(progress_widget.size.width or self.size.width or 80))
            time_w = 7
            bar_w = max(4, width - time_w * 2 - 2)
            bar = _progress_text(position, total, bar_w)
            handle = bar.find("●")
            line = Text()
            line.append(format_duration(int(position)), style=dim)
            line.append(" ")
            if handle >= 0:
                line.append(bar[:handle], style=accent)
                line.append("●", style=accent)
                line.append(bar[handle + 1:], style=track_color)
            else:
                line.append(bar, style=track_color)
            line.append(" ")
            line.append(format_duration(int(total)), style=dim)
            progress_widget.update(line)
        except Exception:
            pass
        try:
            bars = max(8, min(24, int(self.size.width or 80) - 8))
            self.query_one("#lyrics-viz", Static).update(
                Text(_visualizer_text(bars, time.time(), playing, int(getattr(snap, "volume", 100) or 100)), style=accent)
            )
        except Exception:
            pass
        try:
            volume = int(getattr(snap, "volume", 100) or 100) if snap is not None else 100
            fill = max(0, min(10, round(volume / 130 * 10)))
            preset = str(getattr(engine, "config", {}).get("eq", "flat")) if engine is not None else "flat"
            repeat_on = bool(getattr(getattr(engine, "queue", None), "repeat", False))
            controls = Text()
            controls.append("shuffle   ◂◂   ", style=dim)
            controls.append(" ▮▮ PAUSE " if playing else " ▶ PLAY ", style=f"bold {bg} on {accent}")
            controls.append("   ▸▸   ", style=dim)
            controls.append(f"repeat {'on' if repeat_on else 'off'}   ", style=dim)
            controls.append("vol ", style=dim)
            controls.append("━" * fill, style=accent)
            controls.append("─" * (10 - fill) + f" {volume}   ", style=track_color)
            controls.append(f"eq {extras.EQ_LABELS.get(preset, preset)}", style=dim)
            self.query_one("#lyrics-controls", Static).update(controls)
        except Exception:
            pass

    def on_unmount(self) -> None:
        try:
            self.query_one("#lyrics-cover", CoverImage).set_cover(b"", seed="", cols=12, rows=6)
        except Exception:
            pass

    def action_close(self) -> None:
        self.dismiss()


class SleepScreen(ModalScreen):
    """Pick how long to keep playing; returns minutes, `"stop"` or None."""

    BINDINGS = [Binding("escape", "close", "Close")]

    def __init__(self, running: bool) -> None:
        super().__init__()
        self.running = running

    def compose(self) -> ComposeResult:
        with Vertical(id="sleep-box"):
            yield Static("  Sleep timer", id="sleep-title")
            yield DataTable(id="sleep-table", cursor_type="row")
            yield Static("  enter  choose    esc  close", id="sleep-hint")

    def on_mount(self) -> None:
        table = self.query_one("#sleep-table", DataTable)
        table.add_columns("CHOICE")
        if self.running:
            table.add_row("Stop the timer", key="stop")
        for minutes in extras.SLEEP_CHOICES:
            table.add_row(f"{minutes} minutes", key=str(minutes))
        table.focus()

    def on_data_table_row_selected(self, event: DataTable.RowSelected) -> None:
        value = event.row_key.value
        self.dismiss(int(value) if value and str(value).isdigit() else value)

    def action_close(self) -> None:
        self.dismiss(None)


class QueueRow(Horizontal):
    """One queue entry: cover thumbnail plus number, title, artist, time.

    The thumbnail uses the same CoverImage widget and the same fallbacks
    as the rest of the app: real cover, half-blocks, or the gradient for
    the title hash while the picture loads.
    """

    can_focus = True

    def __init__(self, number: int, track: Track, current: bool, autoplay: bool) -> None:
        super().__init__(classes="queue-row")
        self.number = int(number)
        self.track = track
        self.current = bool(current)
        self.autoplay = bool(autoplay)
        self._seed = f"{clean_text(getattr(track, 'title', ''))} {clean_text(getattr(track, 'artist', ''))}"
        self._data = b""

    def compose(self) -> ComposeResult:
        yield CoverImage("", classes="queue-thumb", markup=False)
        yield Static(("\u25b6" if self.current else " ") + str(self.number), classes="queue-num", markup=False)
        title = _ellipsize(getattr(self.track, "title", "") or "unknown", 48)
        if self.autoplay:
            title = f"{title}  \u00b7 autoplay"
        yield Static(title, classes="queue-name", markup=False)
        yield Static(_ellipsize(clean_text(getattr(self.track, "artist", "") or ""), 24), classes="queue-artist", markup=False)
        yield Static(format_duration(self.track.duration) if getattr(self.track, "duration", None) else "", classes="queue-time", markup=False)

    def on_mount(self) -> None:
        vid = str(getattr(self.track, "video_id", "") or "")
        try:
            cached = store.cover_bytes(vid) if vid else b""
        except Exception:
            cached = b""
        self._data = cached or b""
        try:
            self.query_one(CoverImage).set_cover(self._data, seed=self._seed, cols=8, rows=3)
        except Exception:
            pass
        if not self._data and getattr(self.track, "thumbnail", ""):
            try:
                self.run_worker(self._fetch, thread=True, exclusive=False)
            except Exception:
                pass

    def _fetch(self) -> None:
        data = _cover_bytes_for(self.track, self._seed)
        def _put() -> None:
            self._data = data or b""
            try:
                self.query_one(CoverImage).set_cover(self._data, seed=self._seed, cols=8, rows=3)
            except Exception:
                pass
        try:
            self.app.call_from_thread(_put)
        except Exception:
            pass

    def on_click(self) -> None:
        try:
            self.focus()
        except Exception:
            pass


class QueueScreen(ModalScreen):
    """The play queue with real cover thumbnails; Enter jumps to a song."""

    BINDINGS = [
        Binding("escape", "close", "Close"),
        Binding("enter", "choose", "Play", show=False),
        Binding("up", "row_up", "Up", show=False),
        Binding("down", "row_down", "Down", show=False),
    ]

    def __init__(self, queue: Queue) -> None:
        super().__init__()
        self.queue_data = queue
        self._rows: list[QueueRow] = []

    def compose(self) -> ComposeResult:
        with Vertical(id="queue-box"):
            yield Static(f"  Queue \u00b7 {len(self.queue_data)} songs", id="queue-title")
            with VerticalScroll(id="queue-list"):
                pass
            yield Static("  enter  play    esc  close", id="queue-hint")

    def on_mount(self) -> None:
        holder = self.query_one("#queue-list", VerticalScroll)
        tagged: set[int] = set()
        try:
            tagged = set(getattr(self.queue_data, "_autoplay_positions", set()) or set())
        except Exception:
            pass
        separator_shown = False
        focus_row: QueueRow | None = None
        for number, track in enumerate(self.queue_data.tracks, start=1):
            is_auto = bool(getattr(track, "autoplay", False)) or (number - 1) in tagged
            if is_auto and not separator_shown:
                holder.mount(Static("\u2014 Autoplay \u2014", classes="queue-sep", markup=False))
                separator_shown = True
            row = QueueRow(number, track, number - 1 == self.queue_data.index, is_auto)
            self._rows.append(row)
            holder.mount(row)
            if number - 1 == self.queue_data.index:
                focus_row = row
        try:
            target = focus_row or (self._rows[0] if self._rows else None)
            if target is not None:
                self.call_after_refresh(target.focus)
        except Exception:
            pass

    def _focus_index(self) -> int:
        focused = self.focused
        for index, row in enumerate(self._rows):
            if row is focused:
                return index
        return 0

    def action_row_down(self) -> None:
        if not self._rows:
            return
        self._rows[min(len(self._rows) - 1, self._focus_index() + 1)].focus()

    def action_row_up(self) -> None:
        if not self._rows:
            return
        self._rows[max(0, self._focus_index() - 1)].focus()

    def action_choose(self) -> None:
        if not self._rows:
            self.dismiss(None)
            return
        row = self._rows[self._focus_index()]
        self.dismiss(int(row.number) - 1)

    def action_close(self) -> None:
        self.dismiss(None)


# -- settings --------------------------------------------------------------
REMAP_ACTIONS = [
    ("toggle", "Play / pause"),
    ("next_track", "Next song"),
    ("prev_track", "Previous song"),
    ("seek_forward", "Seek forward"),
    ("seek_back", "Seek back"),
    ("volume_up", "Volume up"),
    ("volume_down", "Volume down"),
    ("cycle_eq", "Cycle EQ"),
    ("sleep", "Sleep timer"),
    ("toggle_upgrade", "Toggle upgrade"),
    ("accept_upgrade", "Accept upgrade"),
    ("show_queue", "Show queue"),
    ("show_lyrics", "Show lyrics"),
    ("next_theme", "Next theme"),
]

SETTINGS_CATS = [
    "Account & integrations", "Listen together", "Sources", "Audio quality",
    "Downloads", "Playback", "Content preferences", "Appearance",
    "Performance", "Local music", "Storage", "Backup & restore",
    "Miscellaneous", "Keybinds", "Language",
]


def _key_label(key: str) -> str:
    return {
        "space": "space", "slash": "/", "comma": ",", "plus": "+", "minus": "-",
        "right_square_bracket": "]", "left_square_bracket": "[",
        "shift+right": "shift+→", "shift+left": "shift+←",
        "shift+q": "shift+q", "escape": "esc", "enter": "enter",
    }.get(key, key)


def keybind_conflict(key: str, for_action: str, effective: dict[str, str]) -> str | None:
    for action, bound in effective.items():
        if bound == key and action != for_action:
            return action
    # Fixed keys that can never be remapped onto.
    if key in ("ctrl+q", "escape"):
        return "fixed"
    return None


def _settings_hints(effective: dict[str, str]) -> str:
    return "enter change · ctrl+r reset keys · esc close"


def _textual_key(key: str) -> str:
    """Map a display key (from DEFAULT_KEYBINDS / config) to a Textual key name."""
    return {
        "]": "right_square_bracket", "[": "left_square_bracket",
        "+": "plus", "-": "minus", ",": "comma", "/": "slash",
        "=": "equals", ">": "greater_than_sign", "<": "less_than_sign",
        "?": "question_mark",
    }.get(key, key)


def _apply_keybinds(app: "BitChordApp", effective: dict[str, str]) -> None:
    """Rebind the remappable actions on the app from the effective map.

    Textual keeps an active BindingsMap on the instance. A key can point at
    only one action, so first remove every remappable action from the map,
    then bind the new keys with the public bind() API.
    """
    app.keybinds = dict(effective)
    remap = {
        "toggle": "toggle", "next_track": "next_track", "prev_track": "prev_track",
        "seek_forward": "seek_forward", "seek_back": "seek_back",
        "volume_up": "volume_up", "volume_down": "volume_down",
        "cycle_eq": "cycle_eq", "sleep": "sleep_timer", "toggle_upgrade": "toggle_upgrade",
        "accept_upgrade": "accept_upgrade", "show_queue": "show_queue",
        "show_lyrics": "show_lyrics", "next_theme": "next_theme",
    }
    labels = {a: lbl for a, lbl in REMAP_ACTIONS}
    actions = set(remap.values())
    # Rebuild the instance list (class list stays as the factory default).
    # NOTE: the class BINDINGS for BitChordApp uses keys "n"/"p" via the
    # next_track/prev_track actions; the factory defaults are loaded below.
    try:
        base = [b for b in BitChordApp.BINDINGS if getattr(b, "action", "") not in actions]
    except Exception:
        base = []
    current = list(base)
    for action, act in remap.items():
        key = effective.get(action, "")
        if key:
            current.append(Binding(_textual_key(key), act, labels.get(action, act), show=False))
    # Always-on aliases (not remappable): seek with > / < and volume with =.
    for alias_key, alias_act in (("greater_than_sign", "seek_forward"), ("less_than_sign", "seek_back"), ("equals", "volume_up"), ("ctrl+k", "command_palette")):
        if not any(b.action == alias_act and getattr(b, "key", "") == alias_key for b in current):
            current.append(Binding(alias_key, alias_act, alias_act, show=False))
    try:
        app.__dict__["BINDINGS"] = current
    except Exception:
        pass
    # refresh_bindings() rebuilds the active map from the *class* list, so
    # rebuild our map after it; otherwise the old key would keep working.
    try:
        app.refresh_bindings()
    except Exception:
        pass
    # Mutate the existing map in place: replacing the attribute does not take
    # effect for Textual's cached lookup, but the dict inside the map does.
    try:
        from textual.binding import BindingsMap
        fresh = BindingsMap(current)
        app._bindings.key_to_bindings.clear()
        app._bindings.key_to_bindings.update(fresh.key_to_bindings)
    except Exception:
        pass



class _SettingsTable(DataTable):
    """DataTable whose info rows are dim and cannot be selected.

    The cursor steps over rows in ``skip_rows`` on up/down and page keys,
    so it never starts on or lands on an information row.
    """

    def __init__(self, *args, **kwargs) -> None:
        super().__init__(*args, **kwargs)
        self.skip_rows: set[int] = set()

    def _step_to_selectable(self, direction: int) -> bool:
        row = self.cursor_row + direction
        total = int(getattr(self, "row_count", 0) or 0)
        while 0 <= row < total and row in self.skip_rows:
            row += direction
        if 0 <= row < total:
            self.move_cursor(row=row)
            return True
        return True  # already at an edge: do not fall through to a raw move

    def _selectable_from(self, row: int, direction: int) -> int | None:
        total = int(getattr(self, "row_count", 0) or 0)
        while 0 <= row < total and row in self.skip_rows:
            row += direction
        return row if 0 <= row < total else None

    def move_cursor(self, *, row=None, column=None, animate: bool = False, scroll: bool = True) -> None:  # type: ignore[override]
        """Mouse clicks and direct moves cannot land on an info row either."""
        if row is not None and row in self.skip_rows:
            direction = 1 if row >= self.cursor_row else -1
            target = self._selectable_from(row, direction)
            if target is None:
                target = self._selectable_from(row, -direction)
            if target is not None:
                row = target
        super().move_cursor(row=row, column=column, animate=animate, scroll=scroll)

    def action_cursor_down(self) -> None:  # type: ignore[override]
        self._step_to_selectable(1)

    def action_cursor_up(self) -> None:  # type: ignore[override]
        self._step_to_selectable(-1)

    def action_page_down(self) -> None:  # type: ignore[override]
        for _ in range(max(1, self.size.height - 1)):
            self._step_to_selectable(1)

    def action_page_up(self) -> None:  # type: ignore[override]
        for _ in range(max(1, self.size.height - 1)):
            self._step_to_selectable(-1)


class SettingsScreen(ModalScreen):
    """Two-pane settings. The Keybinds pane is a flat list (rows 0-4 are the
    five quick rows the older tests drive); other panes show their options."""

    BINDINGS = [
        Binding("escape", "close", "Close"),
        Binding("ctrl+r", "reset_keys", "Reset keys", show=False),
        Binding("enter", "choose", "Change", show=False),
        Binding("space", "toggle_row", "Toggle", show=False),
        Binding("left", "cycle_left", "Left", show=False),
        Binding("right", "cycle_right", "Right", show=False),
        Binding("tab", "toggle_pane", "Switch pane", show=False),
    ]

    # Row keys in table order: (id, label, description, renderer kind).
    ROWS: dict[str, list[tuple[str, str, str, str]]] = {
        "Sources": [
            ("open_sources", "Manage sources", "Source order, add-ons and WebDAV.", "action"),
        ],
        "Audio quality": [
            ("streaming_quality", "Streaming quality", "PC preference only · playback uses the configured YouTube Music/add-on flow.", "cycle"),
        ],
        "Downloads": [
            ("download_quality", "Download quality", "Saved preference; downloads remain managed by the existing CLI command.", "cycle"),
            ("wifi_only", "Wi-Fi only", "Download policy preference; not enforced by the TUI downloader.", "toggle"),
            ("export_compatible", "Export compatible downloads", "Export conversion is not available in this TUI yet.", "info"),
            ("keep_playlists_updated", "Keep playlists updated", "Playlist sync is not available in this TUI yet.", "info"),
            ("download_liked", "Download liked songs", "Liked-song downloads are not available in this TUI yet.", "info"),
        ],
        "Playback": [
            ("output_precision", "Output precision", "mpv output · 48.0 kHz · current PCM precision.", "cycle"),
            ("prefer_usb_dac", "Prefer USB DAC", "Bit-perfect: waiting for a lossless track · USB DAC routing is not available in this PC TUI.", "toggle"),
            ("normalization", "Loudness normalization", "Levels every track to the same loudness.", "toggle"),
            ("crossfade", "Crossfade", "Blends one track into the next · seconds.", "slider"),
            ("autoplay", "Automix [BETA]", "Continue with similar songs when the queue runs out.", "toggle"),
            ("skip_silence", "Skip silence", "Saved preference only; silence detection is not wired to the audio engine.", "toggle"),
            ("fade_before_pause", "Fade out before pausing", "Saved preference only; pause fade is not available in the TUI yet.", "toggle"),
            ("spatial_audio", "Spatial audio", "Saved preference only; spatial processing is not available in the TUI yet.", "toggle"),
            ("eq", "Equalizer", "Tone, seven bands and balance; this TUI uses existing EQ presets.", "cycle"),
        ],
        "Content preferences": [
            ("show_upcoming", "Show upcoming lyric lines", "Show a few upcoming synced lines, dimmed.", "toggle"),
        ],
        "Appearance": [
            ("theme", "Theme", "Cycle between the available BitChord palettes.", "cycle"),
            ("reduce_animation", "Reduce animation", "Reduce decorative motion in the interface.", "toggle"),
            ("art_mode", "Cover art mode", "Auto, kitty, sixel, blocks or off.", "cycle"),
            ("cover_art", "Show cover art", "Display cached or fetched artwork in supported terminals.", "toggle"),
            ("show_duration", "Show total duration", "Display the track duration beside elapsed time.", "toggle"),
            ("lyrics_provider", "Lyrics sources", "Auto tries the available synced-lyrics providers.", "cycle"),
            ("lyrics_style", "Lyrics style", "Typewriter, fade-in or static rendering.", "cycle"),
            ("lyrics_speed", "Lyrics typing speed", "Typewriter speed: auto, faster or slower.", "cycle"),
            ("lyrics_offset", "Lyrics offset", "Shift synced lyrics by seconds.", "cycle"),
            ("accent_mode", "Accent mode", "Dynamic uses the cover colour; fixed uses the palette accent.", "cycle"),
            ("translation_language", "Translation language", "Translation is not available in TUI yet.", "cycle"),
        ],
        "Performance": [
            ("cache_ahead", "Cache ahead", "Download the next queued song in the background.", "toggle"),
            ("compact_mode", "Compact spacing", "Use tighter screen spacing.", "toggle"),
        ],
        "Storage": [
            ("cache_path", "Cached songs folder", "Path to the existing audio cache directory.", "info"),
            ("cache_mb", "Song cache limit", "Maximum saved audio cache size.", "slider"),
            ("clear_song_cache", "Clear song cache", "Run `bitchord cache clear` to remove saved audio.", "info"),
            ("clear_image_cache", "Clear image cache", "Image-cache management is not available in TUI yet.", "info"),
        ],
        "Miscellaneous": [
            ("sleep_timer", "Sleep timer", "Set a timer with the existing t key.", "info"),
            ("upgrade", "Quality upgrade", "Try configured add-ons after YouTube starts playback.", "cycle"),
        ],
    }

    CHOICES: dict[str, tuple[str, ...]] = {
        "output_precision": ("16-bit PCM", "24-bit PCM", "32-bit float"),
        "streaming_quality": ("Lossless", "High", "Medium", "Low"),
        "download_quality": ("Lossless", "High", "Medium", "Low"),
        "translation_language": ("Off", "English", "Hindi", "Korean"),
        "lyrics_provider": ("auto", "ytmusic", "syncedlyrics", "lrclib"),
        "lyrics_style": ("typewriter", "fade-in", "static"),
        "lyrics_speed": ("auto", "faster", "slower"),
        "accent_mode": ("dynamic", "fixed"),
        "eq": tuple(extras.EQ_PRESETS) if hasattr(extras, "EQ_PRESETS") else ("flat", "bass", "vocal", "treble"),
        "theme": tuple(THEME_ORDER),
        "art_mode": ("auto", "kitty", "sixel", "blocks", "off"),
        "upgrade": ("on", "off", "ask"),
    }

    def __init__(self) -> None:
        super().__init__()
        self._cat = "Playback"
        self._capturing: str | None = None
        self._input_id: str | None = None
        self._input_row: int | None = None
        self._mini_timer = None

    def compose(self) -> ComposeResult:
        with Vertical(id="settings-box"):
            with Horizontal(id="settings-toolbar"):
                yield Static("Settings", id="settings-title")
                yield Static("/ search settings", id="settings-search-hint")
            with Horizontal(id="settings-main"):
                yield OptionList(*SETTINGS_CATS, id="settings-cats")
                with Vertical(id="settings-right"):
                    yield Static(self._cat, id="settings-section")
                    yield _SettingsTable(id="settings-table", cursor_type="row")
                    yield Static("", id="settings-desc")
                    yield Input(placeholder="Type, then enter (esc cancels)", id="settings-input")
            yield Static("", id="settings-player")
            yield Static("  ↑↓ move · tab switch pane · enter/space change · ctrl+r reset keys · esc close", id="settings-hint")

    def on_mount(self) -> None:
        cats = self.query_one("#settings-cats", OptionList)
        cats.highlighted = SETTINGS_CATS.index(self._cat)
        self._input_id = None
        inp = self.query_one("#settings-input", Input)
        inp.display = False
        self._fill_table()
        try:
            self.query_one("#settings-table", DataTable).move_cursor(row=self._first_selectable_row())
        except Exception:
            pass
        self.query_one("#settings-table", DataTable).focus()
        self._refresh_mini_player()
        self._mini_timer = self.set_interval(0.25, self._refresh_mini_player)

    def _refresh_mini_player(self) -> None:
        try:
            self.query_one("#settings-player", Static).update(_mini_player_text(self.app))
        except Exception:
            pass

    def on_resize(self, event) -> None:
        try:
            self._fill_table()
        except Exception:
            pass

    # -- table ------------------------------------------------------------
    def _app(self):
        return self.app

    def _value(self, row_id: str) -> str:
        cfg = store.load_config()
        if row_id == "quality":
            return str(cfg.get("audio_quality", cfg.get("quality", "auto")))
        if row_id == "crossfade":
            return f"{cfg.get('crossfade', '0')}s"
        if row_id == "eq":
            return str(cfg.get("eq", "flat"))
        if row_id == "volume":
            return str(int(cfg.get("volume", 100)))
        if row_id == "theme":
            return str(cfg.get("theme", "bitchord-mocha"))
        if row_id == "cache_mb":
            return f"{cfg.get('cache_mb', 500)} MB"
        if row_id == "cache_path":
            return str(store.cache_dir())
        if row_id == "lyrics_offset":
            value = cfg.get("lyrics_offset", 0)
            return f"{value:+d}s" if isinstance(value, int) else str(value)
        if row_id == "bitperfect_status":
            return "Not available in TUI yet"
        return str(cfg.get(row_id, ""))

    def _toggle_on(self, row_id: str) -> bool:
        cfg = store.load_config()
        return str(cfg.get(row_id, "")).lower() in ("on", "true", "1", "yes")

    def _rows_for(self, cat: str):
        if cat == "Keybinds":
            groups = {
                "toggle": "Playback", "next_track": "Navigation", "prev_track": "Navigation",
                "seek_forward": "Navigation", "seek_back": "Navigation",
                "volume_up": "Volume", "volume_down": "Volume", "cycle_eq": "Playback",
                "sleep": "Playback", "toggle_upgrade": "Sources", "accept_upgrade": "Sources",
                "show_queue": "Navigation", "show_lyrics": "Navigation", "next_theme": "Appearance",
            }
            return [
                (f"kb:{action}", label, f"Action: {action}.", "keybind", groups.get(action, "General"))
                for action, label in REMAP_ACTIONS
            ]
        rows = self.ROWS.get(cat)
        if rows is None:
            return [("unavailable", "Not available in TUI yet", "This category has no matching TUI feature yet.", "info")]
        return list(rows)

    def _first_selectable_row(self) -> int:
        rows = self._rows_for(self._cat)
        for index, row in enumerate(rows):
            if row[3] != "info":
                return index
        return 0

    def _choice_label(self, row_id: str, value: str) -> str:
        if row_id == "theme":
            return {
                "bitchord-mocha": "Mocha", "bitchord-ink": "Ink",
                "bitchord-black": "Black", "bitchord-ember": "Ember",
                "bitchord-daylight": "Light",
            }.get(value, value)
        if row_id == "output_precision":
            return {"16-bit PCM": "16 PCM", "24-bit PCM": "24 PCM", "32-bit float": "32 float"}.get(value, value)
        if row_id == "translation_language":
            return {"English": "EN", "Hindi": "HI", "Korean": "KO"}.get(value, value)
        return value

    def _fill_table(self) -> None:
        table = self.query_one("#settings-table", DataTable)
        table.clear(columns=True)
        term_width = int(self.size.width or 100)
        category_width = 30 if term_width >= 100 else max(15, term_width // 3)
        try:
            self.query_one("#settings-cats", OptionList).styles.width = category_width
            self.query_one("#settings-search-hint", Static).display = term_width >= 80
        except Exception:
            pass
        available = max(24, term_width - category_width - 8)
        if self._cat == "Keybinds":
            option_width = max(10, available // 4)
            key_width = max(7, min(12, available // 6))
            action_width = max(10, available - option_width - key_width)
            table.add_column("OPTION", width=option_width)
            table.add_column("ACTION", width=action_width)
            table.add_column("KEY", width=key_width)
        else:
            value_width = min(30, max(11, available // 3))
            table.add_column("OPTION", width=max(12, available - value_width))
            table.add_column("VALUE", width=value_width)
        self.query_one("#settings-section", Static).update(self._cat)
        skip: set[int] = set()
        rows = self._rows_for(self._cat)
        theme_name = getattr(self.app, "theme", "bitchord-mocha")
        accent = theme_mod.color(theme_name, "accent")
        bg = theme_mod.color(theme_name, "bg")
        track_color = theme_mod.color(theme_name, "track")
        dim = theme_mod.color(theme_name, "dim")
        for index, row in enumerate(rows):
            row_id, label, desc, kind = row[:4]
            if kind == "info":
                skip.add(index)
            if kind == "keybind":
                action = row_id.split(":", 1)[1]
                eff = dict(store.load_keybinds())
                try:
                    if hasattr(self.app, "keybinds"):
                        eff = dict(self.app.keybinds)
                except Exception:
                    pass
                group = row[4] if len(row) > 4 else "General"
                table.add_row(group, label, _key_label(eff.get(action, "")), key=row_id)
                continue

            option = Text()
            option.append(label + "\n", style="bold" if kind != "info" else dim)
            if row_id == "streaming_quality":
                desc = "Approx data per hour · Lossless 1.2 GB · High 144 MB · Medium 72 MB · Low 36 MB"
            option.append(desc, style=dim)
            choices = self.CHOICES.get(row_id, ())
            if kind == "toggle":
                value = Text()
                if self._toggle_on(row_id):
                    value.append(" ON ", style=f"bold {bg} on {accent}")
                else:
                    value.append(" OFF ", style=f"bold {theme_mod.color(theme_name, 'text')} on {track_color}")
            elif choices:
                value = Text()
                current = str(store.load_config().get(row_id, ""))
                if row_id == "art_mode" and current == "none":
                    current = "off"
                for choice in choices:
                    shown = self._choice_label(row_id, choice)
                    value.append(f" {shown} ", style=f"bold {bg} on {accent}" if choice == current else f"{dim} on {track_color}")
            elif kind == "slider":
                value = Text()
                current = int(store.load_config().get(row_id, 0) or 0)
                maximum = 12 if row_id == "crossfade" else 1000
                minimum = 0 if row_id == "crossfade" else 100
                ratio = max(0.0, min(1.0, (current - minimum) / max(1, maximum - minimum)))
                width = 9
                thumb = min(width - 1, round(ratio * (width - 1)))
                value.append("━" * thumb, style=accent)
                value.append("●", style=accent)
                value.append("━" * (width - thumb - 1), style=track_color)
                value.append(f" {self._value(row_id)}", style=dim)
            elif kind == "action":
                value = Text("open ▸", style=accent)
            else:
                value = Text(self._value(row_id) or "Not available in TUI yet", style=dim)
            table.add_row(option, value, key=row_id)

        if isinstance(table, _SettingsTable):
            table.skip_rows = skip
        try:
            if table.cursor_row in skip:
                table.move_cursor(row=self._first_selectable_row())
        except Exception:
            pass
        try:
            hint = self.query_one("#settings-hint", Static)
            if self._cat == "Keybinds":
                hint.update("  enter on an action, then press the new key · conflicts refused · ctrl+r reset · esc close")
            else:
                hint.update("  ↑↓ move · tab categories/details · enter/space change · ctrl+r reset keys · esc close")
        except Exception:
            pass
        self._update_desc()

    def _update_desc(self) -> None:
        try:
            table = self.query_one("#settings-table", DataTable)
            row = table.cursor_row
            rows = self._rows_for(self._cat)
            if 0 <= row < len(rows):
                self.query_one("#settings-desc", Static).update("  " + rows[row][2])
        except Exception:
            pass

    def on_data_table_row_highlighted(self, event) -> None:
        self._update_desc()

    def on_option_list_option_highlighted(self, event) -> None:
        if getattr(event.option_list, "id", None) == "settings-cats":
            self._cat = SETTINGS_CATS[event.option_index]
            self._fill_table()

    def on_option_list_option_selected(self, event) -> None:
        if getattr(event.option_list, "id", None) == "settings-cats":
            self._cat = SETTINGS_CATS[event.option_index]
            self._fill_table()
            self.query_one("#settings-table", DataTable).focus()

    # -- actions ----------------------------------------------------------
    def action_close(self) -> None:
        self.dismiss()

    def action_toggle_pane(self) -> None:
        cats = self.query_one("#settings-cats", OptionList)
        table = self.query_one("#settings-table", DataTable)
        if self.focused is cats:
            table.focus()
        else:
            cats.focus()

    def action_reset_keys(self) -> None:
        store.reset_keybinds()
        app = self._app()
        if hasattr(app, "keybinds"):
            _apply_keybinds(app, store.load_keybinds())  # type: ignore[arg-type]
        if hasattr(app, "set_note"):
            app.set_note("keybinds reset")  # type: ignore[attr-defined]
        self._fill_table()

    def _current_row(self):
        table = self.query_one("#settings-table", DataTable)
        row = table.cursor_row
        rows = self._rows_for(self._cat)
        if not (0 <= row < len(rows)):
            return None
        if rows[row][3] == "info":
            return None
        return rows[row]

    def _cycle(self, row_id: str, delta: int) -> None:
        cfg = store.load_config()
        choices = self.CHOICES.get(row_id)
        if choices:
            current = str(cfg.get(row_id, choices[0]))
            if row_id == "art_mode" and current == "none":
                current = "off"
            index = choices.index(current) if current in choices else 0
            value = choices[(index + delta) % len(choices)]
            store.set_config(row_id, value)
            if row_id == "theme":
                try:
                    self.app.theme = value
                except Exception:
                    pass
            elif row_id == "eq":
                engine = getattr(self.app, "engine", None)
                if engine is not None:
                    try:
                        engine.apply_eq(value)
                    except Exception:
                        pass
            elif row_id == "upgrade":
                engine = getattr(self.app, "engine", None)
                if engine is not None:
                    engine.upgrade_mode = value
                if hasattr(self.app, "upgrade_on"):
                    self.app.upgrade_on = value != "off"
            elif row_id == "art_mode":
                app = self.app
                if hasattr(app, "_apply_art_mode"):
                    try:
                        app._apply_art_mode()
                    except Exception:
                        pass
            self._fill_table()
            return
        if row_id == "eq":
            presets = list(extras.EQ_PRESETS) if hasattr(extras, "EQ_PRESETS") else ["flat", "bass", "vocal", "treble"]
            try:
                idx = presets.index(str(cfg.get("eq", "flat")))
            except ValueError:
                idx = 0
            store.set_config("eq", presets[(idx + delta) % len(presets)])
            app = self._app()
            if hasattr(app, "engine") and getattr(app, "engine", None) is not None:
                try:
                    app.engine.apply_eq(presets[(idx + delta) % len(presets)])  # type: ignore[attr-defined]
                except Exception:
                    pass
        elif row_id == "theme":
            order = THEME_ORDER
            cur = str(cfg.get("theme", order[0]))
            idx = order.index(cur) if cur in order else 0
            nxt = order[(idx + delta) % len(order)]
            store.set_config("theme", nxt)
            try:
                self._app().theme = nxt  # type: ignore[attr-defined]
            except Exception:
                pass
        elif row_id == "volume":
            vol = max(0, min(130, int(cfg.get("volume", 100)) + 5 * delta))
            store.set_config("volume", str(vol))
        elif row_id == "cover_art":
            vals = ["auto", "on", "off"]
            cur = str(cfg.get("cover_art", "auto")).lower()
            store.set_config("cover_art", vals[(vals.index(cur) + delta) % len(vals)] if cur in vals else "auto")
            app = self._app()
            if hasattr(app, "_apply_art_mode"):
                try: app._apply_art_mode()  # type: ignore[attr-defined]
                except Exception: pass
        elif row_id == "accent_mode":
            vals = ["dynamic", "fixed"]
            cur = str(cfg.get("accent_mode", "dynamic"))
            store.set_config("accent_mode", vals[(vals.index(cur) + delta) % len(vals)] if cur in vals else vals[0])
        elif row_id == "art_mode":
            vals = ["auto", "kitty", "sixel", "iterm2", "blocks", "off"]
            cur = str(cfg.get("art_mode", "auto")).lower()
            if cur == "none":
                cur = "off"
            store.set_config("art_mode", vals[(vals.index(cur) + delta) % len(vals)] if cur in vals else vals[0])
            app = self._app()
            if hasattr(app, "_apply_art_mode"):
                try: app._apply_art_mode()  # type: ignore[attr-defined]
                except Exception: pass
        elif row_id == "quality":
            vals = ["auto", "max", "high"]
            cur = str(cfg.get("audio_quality", cfg.get("quality", "auto")))
            store.set_config("audio_quality", vals[(vals.index(cur) + delta) % len(vals)] if cur in vals else "auto")
        elif row_id == "crossfade":
            vals = ["0", "2", "4", "6", "8", "10", "12"]
            cur = str(cfg.get("crossfade", "0"))
            idx = vals.index(cur) if cur in vals else 0
            store.set_config("crossfade", vals[(idx + delta) % len(vals)])
        elif row_id == "lyrics_provider":
            vals = ["auto", "ytmusic", "syncedlyrics", "lrclib"]
            cur = str(cfg.get("lyrics_provider", "auto")).lower()
            store.set_config("lyrics_provider", vals[(vals.index(cur) + delta) % len(vals)] if cur in vals else "auto")
        elif row_id == "lyrics_style":
            vals = ["typewriter", "fade-in", "static"]
            cur = str(cfg.get("lyrics_style", "typewriter")).lower()
            store.set_config("lyrics_style", vals[(vals.index(cur) + delta) % len(vals)] if cur in vals else vals[0])
        elif row_id == "lyrics_speed":
            vals = ["auto", "faster", "slower"]
            cur = str(cfg.get("lyrics_speed", "auto")).lower()
            store.set_config("lyrics_speed", vals[(vals.index(cur) + delta) % len(vals)] if cur in vals else vals[0])
        elif row_id == "lyrics_offset":
            cur = int(cfg.get("lyrics_offset", 0) or 0)
            store.set_config("lyrics_offset", str(cur + delta))
        elif row_id == "cache_mb":
            vals = [100, 250, 500, 750, 1000]
            cur = int(cfg.get("cache_mb", 500) or 500)
            idx = vals.index(cur) if cur in vals else 2
            store.set_config("cache_mb", str(vals[(idx + delta) % len(vals)]))
        self._fill_table()

    def _toggle_row(self, row_id: str) -> None:
        cfg = store.load_config()
        cur = str(cfg.get(row_id, "off")).lower()
        nxt = "off" if cur in ("on", "true", "1", "yes") else "on"
        store.set_config(row_id, nxt)
        app = self._app()
        if row_id == "cover_art" and hasattr(app, "_apply_art_mode"):
            try: app._apply_art_mode()  # type: ignore[attr-defined]
            except Exception: pass
        self._fill_table()

    def action_cycle_left(self) -> None:
        if self._capturing:
            return
        row = self._current_row()
        if row and row[3] in ("cycle", "slider"):
            self._cycle(row[0], -1)

    def action_cycle_right(self) -> None:
        if self._capturing:
            return
        row = self._current_row()
        if row and row[3] in ("cycle", "slider"):
            self._cycle(row[0], 1)

    def action_toggle_row(self) -> None:
        if self._capturing:
            return
        row = self._current_row()
        if row and row[3] == "toggle":
            self._toggle_row(row[0])

    def action_choose(self) -> None:
        if self._capturing:
            return
        row = self._current_row()
        if row is None:
            return
        row_id, _label, _desc, kind = row[:4]
        if kind == "keybind":
            self._capturing = row_id.split(":", 1)[1]
            self._update_desc()
            return
        if kind == "toggle":
            self._toggle_row(row_id); return
        if kind in ("cycle", "slider"):
            self._cycle(row_id, 1); return
        if kind == "action" and row_id == "open_sources":
            self.app.push_screen(SourcesScreen())
            return
        if kind in ("text", "info") and row_id == "addon":
            self._input_row = self.query_one("#settings-table", DataTable).cursor_row
            inp = self.query_one("#settings-input", Input)
            inp.display = True
            inp.focus()
            return
        if kind == "action" and row_id in ("reset_keys", "reset_keys_row"):
            self.action_reset_keys(); return

    def on_data_table_row_selected(self, event) -> None:
        if getattr(event.data_table, "id", None) == "settings-table" and not self._capturing:
            self.action_choose()

    async def on_event(self, event) -> None:  # capture raw keys while remapping
        if getattr(self, "_capturing", None) and getattr(event, "key", None):
            handled = self._capture_key(event.key)
            if handled:
                try:
                    event.prevent_default()
                except Exception:
                    pass
                try:
                    event.stop()
                except Exception:
                    pass
                return
        await super().on_event(event)

    def _capture_key(self, key: str) -> bool:
        if not self._capturing:
            return False
        if key == "escape":
            self._capturing = None
            return True
        action = self._capturing
        self._capturing = None
        app = self._app()
        effective = dict(getattr(app, "keybinds", None) or store.load_keybinds())
        conflict = keybind_conflict(key, action, effective)
        if conflict:
            if hasattr(app, "set_note"):
                app.set_note(f"key {key} already used by {conflict}")
            return True
        store.save_keybind(action, key)
        if hasattr(app, "keybinds"):
            _apply_keybinds(app, store.load_keybinds())
            if hasattr(app, "set_note"):
                app.set_note(f"{action} bound to {key}")
        self._fill_table()
        return True

    def on_key(self, event) -> None:
        if not self._capturing:
            return
        if self._capture_key(event.key):
            event.prevent_default(); event.stop()
            return

    def on_input_submitted(self, event: Input.Submitted) -> None:
        if getattr(event.input, "id", None) != "settings-input":
            return
        value = event.value.strip()
        inp = event.input
        inp.display = False
        try:
            self.query_one("#settings-table", DataTable).focus()
        except Exception:
            pass


# -- app -------------------------------------------------------------------
HINTS = "↑↓ navigate   enter play   space pause   n/p track   z lyrics   shift+q queue   , theme   ctrl+q quit"

# Search tabs, in display order. Songs is the default.
TABS = list(ytm.KINDS)
TAB_LABELS = {
    "songs": "Songs",
    "videos": "Videos",
    "albums": "Albums",
    "artists": "Artists",
    "playlists": "Playlists",
}


class BitChordApp(App):
    """The BitChord CLI screen."""

    TITLE = "BitChord CLI"
    SUB_TITLE = "alpha"
    CSS = """
    Screen { background: $background; color: $foreground; border: round $accent; }
    #main { layout: horizontal; height: 100%; }
    LyricsScreen, NowPlayingScreen, QueueScreen, SleepScreen, CommandPaletteScreen { align: center middle; }
    #sidebar { width: 20; height: 100%; background: $panel; padding: 1 1; border-right: round $accent; }
    #sidebar-brand { height: 2; color: $primary; text-style: bold; padding: 0 1; }
    #sidebar-nav { height: 1fr; background: $panel; }
    #sidebar-nav > .option-list--option-highlighted { background: $primary; color: $background; text-style: bold; }
    #sidebar-sources { height: auto; color: $secondary; padding: 1 1 0 1; }
    #content { width: 1fr; height: 100%; }
    #brand, #tagline, #version { display: none; }
    #topbar { height: 3; background: $background; padding: 0 1; align: center middle; }
    #search { width: 1fr; height: 3; margin: 0; border: round $surface; background: $panel; color: $foreground; }
    #search:focus { border: round $primary; }
    #replay-chip { width: 12; height: 1; margin: 0 1; background: $primary; color: $background; text-style: bold; content-align: center middle; }
    #account-handle { width: 12; color: $primary; content-align: right middle; }
    #home-scroll { height: 1fr; margin: 0 1; }
    #home { height: auto; padding: 0 1 1 1; }
    #picks-title, #recent-title { height: 1; color: $primary; text-style: bold; padding: 1 0 0 0; }
    #picks-cards { height: 10; width: 100%; }
    .pick-card { width: 1fr; min-width: 12; height: 10; margin: 0 1 0 0; padding: 0 1; border: round $surface; background: $panel; }
    .pick-card-title { height: 1; color: $foreground; text-style: bold; }
    .pick-card-artist { height: 1; color: $secondary; }
    .pick-card-art { height: 6; }
    #recent { height: auto; max-height: 10; background: $panel; }
    #recent > .datatable--header { background: $panel; color: $secondary; text-style: bold; }
    #recent > .datatable--cursor { background: $primary; color: $background; text-style: bold; }
    #home-empty { height: 2; color: $secondary; padding: 1 0 0 0; }
    #picks-note { height: 1; color: $secondary; padding: 1 0 0 0; }
    #tabs { height: 1; margin: 1 2 0 2; color: $secondary; }
    #results { height: 1fr; margin: 0 2 0 2; background: $panel; }
    #results > .datatable--header { background: $panel; color: $foreground; text-style: bold; }
    #results > .datatable--cursor { background: $primary; color: $background; text-style: bold; }
    #results > .datatable--hover { background: $surface; }
    #player { height: 9; margin: 0 1; border: round $accent; background: $panel; padding: 0 1; }
    #cover-box { width: 10; height: 100%; padding: 0 1; }
    #cover { height: 4; overflow: hidden hidden; }
    .cover-blocks { width: 100%; height: 100%; }
    #lyrics { height: 1; color: $primary; overflow: hidden hidden; }
    #player-main { width: 1fr; height: 100%; padding: 0 1; }
    #player-main > Static { width: 100%; }
    #player-side { width: 18; height: 100%; content-align: center middle; }
    #now { height: 2; color: $foreground; overflow: hidden hidden; }
    #viz { width: 100%; height: 100%; color: $primary; content-align: center middle; overflow: hidden hidden; }
    #progress-row { height: 1; width: 100%; }
    #elapsed, #total { width: 6; color: $secondary; }
    #elapsed { text-align: right; padding: 0 1 0 0; }
    #total { padding: 0 0 0 1; }
    #progress { width: 1fr; display: none; }
    #progress-text { width: 1fr; height: 1; color: $secondary; overflow: hidden hidden; }
    #controls { height: 1; color: $secondary; overflow: hidden hidden; }
    #toast { height: 1; background: $panel; color: $primary; padding: 0 2; }
    #hints { height: 1; background: $background; color: $secondary; padding: 0 2; }
    SettingsScreen, SourcesScreen { align: center middle; }
    #nowplaying-box { width: 100%; height: 100%; background: $background; padding: 1 2; }
    #np-top { height: 1fr; }
    #np-left { width: 30; height: 100%; }
    #np-right { width: 1fr; height: 100%; padding: 0 0 0 2; }
    #np-cover { width: 100%; height: 1fr; min-height: 4; }
    #np-lyrics { width: 100%; height: 1fr; }
    #np-source { width: 100%; height: 1; color: $secondary; text-align: right; }
    #np-title { height: 1; color: $foreground; text-style: bold; overflow: hidden hidden; }
    #np-artist { height: 1; color: $secondary; overflow: hidden hidden; }
    #np-transport { height: 1; color: $foreground; padding: 0 0 0 1; }
    #np-progress { height: 1; }
    #np-viz { height: 1; color: $primary; }
    #np-hint { height: 1; color: $secondary; }
    #settings-box, #sources-box { width: 100%; height: 100%; background: $background; padding: 1 2; }
    #settings-toolbar { height: 2; }
    #settings-title, #sources-title { width: 1fr; height: 2; padding: 0 1; color: $primary; text-style: bold; }
    #settings-search-hint { width: auto; height: 1; color: $secondary; content-align: right middle; }
    #settings-main { height: 1fr; }
    #settings-cats { width: 30; height: 100%; background: $panel; border-right: round $accent; }
    #settings-cats > .option-list--option-highlighted { background: $primary; color: $background; text-style: bold; }
    #settings-right { width: 1fr; height: 100%; padding: 0 1; }
    #settings-section { height: 1; color: $primary; text-style: bold; padding: 0 1; }
    #settings-table { height: 1fr; background: $background; scrollbar-gutter: stable; scrollbar-size-vertical: 1; scrollbar-size-horizontal: 0; }
    #settings-table > .datatable--cursor { background: $primary; color: $background; text-style: bold; }
    #settings-desc { height: 1; color: $secondary; padding: 0 1; }
    #settings-hint { height: 1; color: $secondary; }
    #settings-input { height: 3; margin: 0 1 1 1; border: round $surface; background: $panel; }
    #settings-player, #sources-player { height: 1; color: $secondary; background: $panel; padding: 0 1; }
    #sources-toolbar { height: 2; }
    #sources-order-note { width: auto; height: 1; color: $secondary; content-align: right middle; }
    #sources-table { height: 12; background: $background; }
    #sources-table > .datatable--header { background: $panel; color: $secondary; text-style: bold; }
    #sources-table > .datatable--cursor { background: $primary; color: $background; text-style: bold; }
    #sources-add { height: 2; color: $primary; padding: 0 1; }
    #sources-footnote { height: 2; color: $secondary; padding: 0 1; }
    #webdav-panel { height: 4; background: $panel; border: round $accent; padding: 0 1; }
    #webdav-title { height: 1; color: $primary; text-style: bold; }
    #webdav-detail, #sources-note { height: 1; color: $secondary; }
    #sources-hint { height: 1; color: $secondary; }
    #lyrics-box { width: 100%; height: 100%; background: $background; padding: 0 1; }
    #queue-box { width: 80%; height: 80%; background: $panel; border: round $accent; }
    #lyrics-header { height: 1; background: $panel; padding: 0 1; }
    #lyrics-screen-title { width: 1fr; color: $primary; text-style: bold; }
    #lyrics-header-source { width: auto; color: $secondary; text-align: right; }
    #lyrics-top { height: 7; padding: 0 1; }
    #lyrics-cover { width: 12; height: 6; margin: 0 1 0 0; }
    #lyrics-head { width: 1fr; height: 100%; }
    #lyrics-title { height: 1; color: $foreground; text-style: bold; }
    #lyrics-artist { height: 1; color: $secondary; }
    #lyrics-meta { height: 1; color: $primary; }
    #lyrics-source { height: 1; color: $secondary; }
    #lyrics-body { height: 1fr; width: 100%; color: $foreground; padding: 0; }
    #lyrics-viz { height: 1; color: $primary; content-align: center middle; }
    #lyrics-player { height: 3; background: $panel; padding: 0 1; }
    #lyrics-progress { height: 1; width: 100%; }
    #lyrics-controls { height: 1; width: 100%; content-align: center middle; color: $foreground; }
    #palette-box { width: 70%; max-width: 80; height: 60%; max-height: 24; background: $background; border: round $accent; padding: 1 2; }
    #palette-list { height: 1fr; background: $background; }
    #palette-input { height: 3; margin: 0 0 1 0; border: round $surface; }
    #palette-hint { height: 1; color: $secondary; }
    #sleep-box { width: 40; height: auto; max-height: 60%; background: $panel; border: round $accent; padding-bottom: 1; }
    #lyrics-title, #queue-title, #sleep-title { height: 2; padding: 1 1 0 1; color: $primary; text-style: bold; }
    #sleep-table { height: auto; max-height: 14; background: $panel; }
    #sleep-table > .datatable--cursor { background: $primary; color: $background; }
    #lyrics-hint, #queue-hint, #sleep-hint { height: 1; color: $secondary; }
    #queue-table { height: 1fr; background: $panel; }
    #queue-table > .datatable--cursor { background: $primary; color: $background; }
    #queue-list { height: 1fr; }
    .queue-row { height: 3; padding: 0 1; }
    .queue-row:focus { background: $surface; }
    .queue-thumb { width: 8; height: 3; }
    .queue-num { width: 4; color: $secondary; content-align: left middle; }
    .queue-name { width: 1fr; color: $foreground; text-style: bold; content-align: left middle; }
    .queue-artist { width: 24; color: $secondary; content-align: left middle; }
    .queue-time { width: 6; color: $secondary; content-align: right middle; }
    .queue-sep { height: 1; color: $secondary; padding: 0 1; }
    """

    BINDINGS = [
        Binding("ctrl+q", "quit", "Quit", show=False),
        Binding("ctrl+k", "command_palette", "Commands", show=False),
        Binding("slash", "focus_search", "Search", show=False),
        Binding("escape", "blur_search", "Back", show=False),
        Binding("space", "toggle", "Play/pause", show=False),
        Binding("right_square_bracket", "next_track", "Next", show=False),
        Binding("left_square_bracket", "prev_track", "Prev", show=False),
        Binding("shift+right", "seek_forward", "Seek +10", show=False),
        Binding("shift+left", "seek_back", "Seek -10", show=False),
        Binding("greater_than_sign", "seek_forward", "Seek +10", show=False),
        Binding("less_than_sign", "seek_back", "Seek -10", show=False),
        Binding("e", "cycle_eq", "Equalizer", show=False),
        Binding("t", "sleep_timer", "Sleep timer", show=False),
        Binding("s", "toggle_upgrade", "Upgrade", show=False),
        Binding("u", "accept_upgrade", "Accept upgrade", show=False),
        Binding("plus", "volume_up", "Volume up", show=False),
        Binding("equals", "volume_up", "Volume up", show=False),
        Binding("minus", "volume_down", "Volume down", show=False),
        Binding("a", "enqueue", "Add to queue", show=False),
        Binding("q", "go_home", "Home", show=False),
        Binding("shift+q", "show_queue", "Queue", show=False),
        Binding("z", "show_lyrics", "Lyrics", show=False),
        Binding("l", "show_lyrics", "Lyrics", show=False),
        Binding("n", "next_track", "Next", show=False),
        Binding("p", "prev_track", "Prev", show=False),
        Binding("question_mark", "help", "Help", show=False),
        Binding("r", "repeat", "Repeat", show=False),
        Binding("comma", "next_theme", "Theme", show=False),
        Binding("right", "next_tab", "Next tab", show=False),
        Binding("left", "prev_tab", "Previous tab", show=False),
        Binding("1", "tab_1", "Songs", show=False),
        Binding("2", "tab_2", "Videos", show=False),
        Binding("3", "tab_3", "Albums", show=False),
        Binding("4", "tab_4", "Artists", show=False),
        Binding("5", "tab_5", "Playlists", show=False),
    ]

    def __init__(
        self,
        query: str | None = None,
        search_fn=None,
        engine: Engine | None = None,
        sleep_minutes: int | None = None,
        upgrade: bool = True,
        home_fn=None,
    ) -> None:
        super().__init__()
        self.initial_query = query
        self.search_fn = search_fn or ytm.search
        self.home_fn = home_fn or ytm.home
        self.engine = engine
        self.tracks: list[Track] = []
        self._theme_index = 0
        self._note = ""
        self.sleep_minutes = sleep_minutes
        self.sleep_deadline: float | None = None
        self.upgrade_on = upgrade
        self.home_mode = True
        self.home_tracks: list[Track] = []
        self.made_tracks: list[Track] = []
        self.quick_tracks: list[Track] = []
        self.lyrics_lines: list[dict] = []
        self.lyrics_source = ''
        self.lyrics_plain = ''
        self.lyrics_track_key: str | None = None
        self._lyrics_loaded: bool = False
        self.cover_ascii: str = ""
        self.cover_art_text = None
        self.cover_art_bytes: bytes = b""
        self.cover_seed: str = ""
        self.dynamic_accent = theme_mod.color("bitchord-mocha", "accent")
        self.cover_track_key: str | None = None
        self._recent_video_ids: list[str] = []
        self._autoplay_inflight: bool = False
        self._autoplay_failed_vid: str = ""
        self._autoplay_seed_vid: str = ""
        self._autoplay_tagged: set[int] = set()
        self._player_lyric_line: str = ""
        self.keybinds: dict[str, str] = dict(store.DEFAULT_KEYBINDS)
        # The YouTube Music filter tab: songs, videos, albums, artists or playlists.
        self.kind = "songs"
        self.last_query = ""
        # Widget references, cached at mount: `self.query_one` would look at the top
        # screen, which is an overlay while one is open.
        self.results: DataTable | None = None
        self.search_box: Input | None = None
        self.now_box: Static | None = None
        self.progress: ProgressBar | None = None
        self.elapsed: Static | None = None
        self.total: Static | None = None
        self.controls: Static | None = None
        self.hints: Static | None = None
        self.tagline: Static | None = None
        self.version: Static | None = None
        self.toast_box: Static | None = None
        self.progress_text_box: Static | None = None
        self.top_date_box: Static | None = None
        self.greeting_box: Static | None = None
        self.sidebar_sources_box: Static | None = None
        self.lyrics_box_main: Static | None = None
        self.cover_box_main: Static | None = None

    # -- layout ------------------------------------------------------------
    def compose(self) -> ComposeResult:
        with Horizontal(id="main"):
            with Vertical(id="sidebar"):
                yield Static("♫ BitChord", id="sidebar-brand")
                yield OptionList("Home", "Explore", "Radio", "Library", "Search", "Lyrics", "Settings", id="sidebar-nav")
                yield Static("", id="sidebar-sources")
            with Vertical(id="content"):
                with Horizontal(id="topbar"):
                    yield Input(placeholder="/  Search songs, artists, albums…", id="search")
                    yield Static("REPLAY'26", id="replay-chip")
                    yield Static("@Anujbr00", id="account-handle")
                # Retained hidden labels for command-palette/status integrations.
                yield Static("♫ BitChord", id="brand")
                yield Static("", id="tagline")
                yield Static("alpha", id="version")
                with VerticalScroll(id="home-scroll"):
                    with Vertical(id="home"):
                        yield Static("── Top Picks for You ──", id="picks-title")
                        yield Horizontal(id="picks-cards")
                        yield Static("", id="picks-note")
                        yield Static("── Recents ──", id="recent-title")
                        yield DataTable(id="recent", cursor_type="row")
                        yield Static("", id="home-empty")
                yield Static("", id="tabs")
                yield DataTable(id="results", cursor_type="row", zebra_stripes=True)
                with Horizontal(id="player"):
                    with Vertical(id="cover-box"):
                        yield CoverImage("", id="cover", markup=False)
                    with Vertical(id="player-main"):
                        yield Static("Nothing playing", id="now")
                        with Horizontal(id="progress-row"):
                            yield Static("0:00", id="elapsed")
                            yield Static("", id="progress-text")
                            yield Static("0:00", id="total")
                        yield Static("", id="lyrics")
                        yield Static("", id="controls")
                    with Vertical(id="player-side"):
                        yield Static("", id="viz")
                yield Static("", id="toast")
                yield Static(HINTS, id="hints")

    def on_mount(self) -> None:
        register_themes(self)
        saved = str(store.load_config().get("theme", "bitchord-mocha"))
        self.theme = saved if saved in THEMES else "bitchord-mocha"
        self.results = self.query_one("#results", DataTable)
        self.search_box = self.query_one("#search", Input)
        self.now_box = self.query_one("#now", Static)
        self.progress = None  # single text bar in #progress-text
        self.elapsed = self.query_one("#elapsed", Static)
        self.total = self.query_one("#total", Static)
        self.controls = self.query_one("#controls", Static)
        self.hints = self.query_one("#hints", Static)
        self.toast_box = self.query_one("#toast", Static)
        self.progress_text_box = self.query_one("#progress-text", Static)
        self.top_date_box = None
        self.greeting_box = None
        self.sidebar_sources_box = self.query_one("#sidebar-sources", Static)
        self.lyrics_box_main = self.query_one("#lyrics", Static)  # own row, never in art box
        self.cover_box_main = self.query_one("#cover", CoverImage)
        self._build_mood_chips()
        self._update_greeting()
        self._update_sources()
        self.tagline = self.query_one("#tagline", Static)
        self.version = self.query_one("#version", Static)
        self.results.add_columns("#", "TITLE", "ARTIST", "ALBUM", "TIME", "SRC")
        _apply_keybinds(self, store.load_keybinds())
        self.query_one("#tabs", Static).display = False
        self.draw_tabs()
        self.focus_home()
        self._set_sidebar_current("home")
        self.update_tagline()
        self.set_interval(0.1, self.tick)
        self.run_worker(self.start_engine, thread=True, exclusive=True)
        if self.initial_query:
            self.search_box.value = self.initial_query
            self.run_worker(self.search(self.initial_query), exclusive=True, group="search")
        if self.sleep_minutes:
            self.set_sleep(self.sleep_minutes)

    def engine_upgrade_mode(self) -> None:
        if self.engine is not None:
            self.engine.upgrade_mode = "on" if self.upgrade_on else "off"

    def _set_sidebar_current(self, name: str) -> None:
        """Highlight the sidebar row for the screen now shown."""
        mapping = {"home": 0, "explore": 1, "radio": 2, "library": 3, "search": 4, "lyrics": 5, "settings": 6, "queue": 3, "nowplaying": 5}
        index = mapping.get(str(name).lower(), 0)
        self._sidebar_programmatic = index
        try:
            nav = self.query_one("#sidebar-nav", OptionList)
            nav.highlighted = index
        except Exception:
            pass

    def focus_home(self) -> None:
        """Show the home lists and put the cursor in the search box."""
        self._set_sidebar_current("home")
        self.home_mode = True
        self.query_one("#tabs", Static).display = False
        self.query_one("#home").display = True
        self.results.display = False
        self.fill_home()
        if self.search_box is not None:
            self.search_box.focus()
        self.run_worker(self.load_made_for_you, thread=True, exclusive=True, group="home")

    def when(self, stamp: int) -> str:
        return time.strftime("%d %b %H:%M", time.localtime(stamp)) if stamp else ""

    def _build_mood_chips(self) -> None:
        """One clickable chip per mood, in a single row."""
        try:
            holder = self.query_one("#mood-chips", Horizontal)
        except Exception:
            return
        try:
            holder.remove_children()
        except Exception:
            pass
        for mood in self.MOODS:
            chip = Static(mood, classes="mood-chip", markup=False)
            chip.data_mood = mood  # type: ignore[attr-defined]
            try:
                holder.mount(chip)
            except Exception:
                pass

    def _show_cover_seed(self, track, cols: int = 16, rows: int = 4) -> None:
        seed = f"{clean_text(track.title)} {clean_text(track.artist)}"
        self.cover_seed = seed
        self.cover_art_bytes = b""
        box = getattr(self, "cover_box_main", None)
        if box is not None and self._cover_art_on():
            try:
                box.set_seed(seed, cols=cols, rows=rows)
            except Exception:
                pass

    def _show_cover_bytes(self, data: bytes, track, cols: int = 16, rows: int = 4) -> None:
        seed = f"{clean_text(track.title)} {clean_text(track.artist)}"
        self.cover_seed = seed
        self.cover_art_bytes = bytes(data or b"")
        box = getattr(self, "cover_box_main", None)
        if box is not None and self._cover_art_on():
            try:
                box.set_cover(self.cover_art_bytes, seed=seed, cols=cols, rows=rows)
            except Exception:
                pass

    def _update_greeting(self) -> None:
        hour = time.localtime().tm_hour
        word = "Good morning" if hour < 12 else "Good afternoon" if hour < 18 else "Good evening"
        if getattr(self, "greeting_box", None) is not None:
            self.greeting_box.update(word)
        if getattr(self, "top_date_box", None) is not None:
            self.top_date_box.update(time.strftime("%a %d %b", time.localtime()))

    def _update_sources(self) -> None:
        if getattr(self, "sidebar_sources_box", None) is None:
            return
        addon = ""
        try:
            addon = str(store.load_config().get("addon", "") or "")
        except Exception:
            addon = ""
        lines = ["SOURCES"]
        if addon:
            lines.append(clean_text(addon))
        lines.append("YouTube Music")
        self.sidebar_sources_box.update("\n".join(lines))

    def _playing_key(self) -> str:
        if self.engine is not None and self.engine.current is not None:
            return self.engine.current.cache_key
        return ""

    def _apply_width_rules(self) -> None:
        try:
            width = int(self.size.width or 0)
        except Exception:
            width = 0
        try:
            self.query_one("#sidebar").display = width >= 100 if width else True
        except Exception:
            pass
        try:
            # Narrow terminals: drop cover art and the side visualizer so text fits.
            self.query_one("#cover-box").display = width >= 70 if width else True
            self.query_one("#player-side").display = width >= 70 if width else True
        except Exception:
            pass
        for table_id in ("#results", "#recent"):
            try:
                table = self.query_one(table_id, DataTable)
            except Exception:
                continue
            title_w, artist_w, time_w = _home_table_widths(width or 100)
            fixed = {"": 5, "ART": 5, "TITLE": title_w, "ARTIST": artist_w, "TIME": time_w}
            for column in table.columns.values():
                label = str(column.label.plain) if hasattr(column.label, "plain") else str(column.label)
                try:
                    if table_id == "#recent" and label.upper() in fixed:
                        column.width = fixed[label.upper()]
                    elif label.upper() == "ARTIST":
                        column.width = 0 if (width and width < 60) else max(10, column.content_width or 12)
                except Exception:
                    pass

    def _build_pick_cards(self, tracks) -> None:
        try:
            holder = self.query_one("#picks-cards", Horizontal)
        except Exception:
            return
        try:
            holder.remove_children()
        except Exception:
            pass
        try:
            term_w = int(self.size.width or 120)
        except Exception:
            term_w = 120
        count = _card_count_for_width(term_w)
        # Card width in cells: the row is the terminal minus the sidebar,
        # margins and the per-card border/padding.
        card_w = max(10, (term_w - 8) // max(1, count))
        art_cols = max(6, min(12, card_w - 4))
        self._pick_card_widgets: dict[str, object] = {}
        self._pick_card_size: dict[str, tuple[int, int]] = {}
        seen_vids: set[str] = set()
        for track in list(tracks)[:count]:
            art_widget = CoverImage("", classes="pick-card-art", markup=False)
            seed = f"{clean_text(getattr(track, 'title', ''))} {clean_text(getattr(track, 'artist', ''))}"
            vid = str(getattr(track, "video_id", "") or track.cache_key)
            if vid in seen_vids:
                continue
            seen_vids.add(vid)
            # Show cached real art at once; the gradient is only for the
            # time before the picture arrives. The slot is never empty.
            cached = b""
            try:
                cached = store.cover_bytes(str(getattr(track, "video_id", "") or "")) if getattr(track, "video_id", "") else b""
            except Exception:
                cached = b""
            try:
                art_widget.set_cover(cached or b"", seed=seed, cols=art_cols, rows=6)
            except Exception:
                pass
            try:
                self._pick_card_widgets[vid] = art_widget
                self._pick_card_size[vid] = (art_cols, 6)
            except Exception:
                pass
            card = Vertical(
                art_widget,
                Static(_ellipsize(track.title, max(8, art_cols + 2)), classes="pick-card-title", markup=False),
                Static(_ellipsize(track.artist, max(8, art_cols + 2)), classes="pick-card-artist", markup=False),
                classes="pick-card",
            )
            try:
                holder.mount(card)
            except Exception:
                pass
            if getattr(track, "thumbnail", "") and not cached:
                self.run_worker(lambda track=track: self._fetch_card_art(track), thread=True, exclusive=False)
            art_mod.debug_log(
                f"home card vid={vid} cols={art_cols} rows=6 cached={len(cached)}"
                f" thumb={bool(getattr(track, 'thumbnail', ''))}"
            )

    def _fetch_card_art(self, track) -> None:
        seed = f"{clean_text(getattr(track, 'title', ''))} {clean_text(getattr(track, 'artist', ''))}"
        data = _cover_bytes_for(track, seed)
        vid = str(getattr(track, "video_id", "") or track.cache_key)
        cols, rows = (getattr(self, "_pick_card_size", {}) or {}).get(vid, (12, 6))
        def _put() -> None:
            widgets = getattr(self, "_pick_card_widgets", {}) or {}
            w = widgets.get(vid)
            if w is not None:
                try:
                    w.set_cover(data or b"", seed=seed, cols=cols, rows=rows)
                except Exception:
                    try:
                        w.update(art_mod.render_url_bytes(data, cols, rows, seed) if data else _gradient_card_pixels(track))
                    except Exception:
                        pass
        self.call_from_thread(_put)

    def fill_home(self) -> None:
        recent = self.query_one("#recent", DataTable)
        if not recent.columns:
            recent.add_columns("", "TITLE", "ARTIST", "TIME")
        recent.clear()
        self.home_tracks = []
        try:
            term_w = int(self.size.width or 100)
        except Exception:
            term_w = 100
        title_w, artist_w, _time_w = _home_table_widths(term_w)
        seen: set[str] = set()
        for entry in store.load_history(limit=80):
            data = entry.get("track") or {}
            video = str(data.get("video_id") or "")
            if not video or video in seen:
                continue
            try:
                track = Track.from_dict(data)
            except (ValueError, TypeError):
                continue
            seen.add(video)
            self.home_tracks.append(track)
            _t = clean_text(track.title)
            if self._playing_key() == track.cache_key:
                _t = "▶ " + _t
            duration_text = format_duration(track.duration) if getattr(track, "duration", None) else "–:––"
            try:
                cover = store.cover_bytes(video)
            except Exception:
                cover = b""
            seed = f"{clean_text(track.title)} {clean_text(track.artist)}"
            thumb = (art_mod.render_url_bytes(cover, 4, 2, seed) if cover else art_mod.placeholder(seed, 4, 2)).rstrip()
            recent.add_row(
                thumb,
                _ellipsize_display(_t, title_w),
                _ellipsize_display(clean_text(track.artist), artist_w),
                duration_text,
                key=str(len(self.home_tracks) - 1),
            )
            if len(self.home_tracks) >= 8:
                break
        empty = self.query_one("#home-empty", Static)
        recent.display = True
        try:
            width = max(30, int(self.size.width or 100) - 28)
            self.query_one("#recent-title", Static).update(_rule("Recents", width))
        except Exception:
            pass
        self.query_one("#recent-title").display = True
        try:
            self.query_one("#picks-title").display = True
        except Exception:
            pass
        if not self.home_tracks:
            empty.update("Nothing played yet — press / to search. Type a song name above and press enter.")
        else:
            empty.update("")

    def load_made_for_you(self) -> None:
        try:
            title, tracks = self.home_fn(8)
        except Exception:  # a home list is a bonus; it never breaks the app
            self.call_from_thread(self.hide_made)
            return
        if not tracks:
            self.call_from_thread(self.hide_made)
            return
        self.call_from_thread(self.show_made, title, tracks)

    def show_made(self, title: str, tracks: list[Track]) -> None:
        # Section 1 is the cover-card grid only. Recently played wins:
        # a song already in history never also appears as a recommendation.
        recent_ids: set[str] = set()
        for t in (getattr(self, "home_tracks", []) or []):
            recent_ids.add(str(getattr(t, "video_id", "") or ""))
            recent_ids.add(str(getattr(t, "cache_key", "") or ""))
        fresh: list[Track] = []
        seen: set[str] = set()
        for track in (tracks or []):
            vid = str(getattr(track, "video_id", "") or "")
            key = str(getattr(track, "cache_key", "") or "")
            if (vid and vid in recent_ids) or (key and key in recent_ids):
                continue
            marker = vid or key
            if marker and marker in seen:
                continue
            if marker:
                seen.add(marker)
            fresh.append(track)
        self.made_tracks = fresh
        self.quick_tracks = fresh
        try:
            width = max(30, int(self.size.width or 100) - 28)
            self.query_one("#picks-title", Static).update(_rule("Top Picks for You", width))
            self.query_one("#picks-title").display = True
            if title:
                self.query_one("#picks-note", Static).update(f"  Made for you · {clean_text(title)}")
        except Exception:
            pass
        self._build_pick_cards(fresh)
        self._apply_width_rules()

    # Alias used by the new home wording.
    show_quick_picks = show_made

    def hide_made(self) -> None:
        try:
            self._build_pick_cards([])
        except Exception:
            pass
        try:
            self.query_one("#picks-title").display = True
        except Exception:
            pass
        try:
            self.query_one("#picks-note", Static).update(
                "  Made for you: YouTube Music gave no list. Search above to play."
            )
        except Exception:
            pass

    hide_quick_picks = hide_made

    def start_engine(self) -> None:
        if self.engine is not None:
            self.engine_upgrade_mode()
            return
        engine = Engine(store.load_config())
        engine.upgrade_mode = "on" if self.upgrade_on else "off"
        try:
            engine.start()
        except player_mod.PlayerError as error:
            self.call_from_thread(self.set_note, f"player error: {error}")
            return
        self.engine = engine
        self.call_from_thread(self.set_note, "")

    # -- data --------------------------------------------------------------
    def show_tracks(self, tracks: list[Track]) -> None:
        self.tracks = tracks
        if self.results is None:
            return
        self.home_mode = False
        self.query_one("#home").display = False
        self.query_one("#tabs", Static).display = True
        self.results.display = True
        self.draw_tabs()
        self._refill_results()
        self.results.focus()

    def _refill_results(self) -> None:
        if self.results is None:
            return
        self.results.clear()
        current_key = self.engine.current.cache_key if self.engine is not None and self.engine.current else ""
        for number, track in enumerate(self.tracks, start=1):
            title = clean_text(track.title)
            if current_key and track.cache_key == current_key:
                title = "▶ " + title
            self.results.add_row(
                str(number),
                title,
                clean_text(track.artist or "-"),
                clean_text(track.album or "-"),
                format_duration(track.duration),
                "YouTube" if track.playable else TAB_LABELS[self.kind].rstrip("s"),
                key=str(number - 1),
            )
        self._apply_width_rules()

    def update_tagline(self) -> None:
        if self.tagline is None:
            return
        source = "YouTube"
        if self.engine is not None:
            label = getattr(self.engine, "source_label", None)
            source = label() if callable(label) else "YouTube"
        mode = "on" if self.upgrade_on else "off"
        self.tagline.update(f"{source} · upgrade: {mode}")
        if self.version is not None:
            self.version.update(f"alpha · upgrade {mode}")

    async def search(self, query: str) -> None:
        query = query.strip()
        if not query:
            return
        self.last_query = query
        self.set_note(f"searching {TAB_LABELS[self.kind]} on YouTube Music for “{query}”…")
        try:
            tracks = await asyncio.to_thread(self.search_fn, query, limit=30, kind=self.kind)
        except ytm.YtmError as error:
            self.set_note(f"search failed: {error}")
            return
        if not tracks:
            self.set_note(f"nothing found for “{query}” in {TAB_LABELS[self.kind]}")
            return
        store.save_last_search(tracks)
        self.show_tracks(tracks)
        self.set_note(f"{len(tracks)} {TAB_LABELS[self.kind].lower()} from YouTube Music")

    def draw_tabs(self) -> None:
        bar = self.query_one("#tabs", Static)
        if getattr(self, "home_mode", False):
            bar.display = False
            # still fill the text below so render() can be inspected
        else:
            bar.display = True
        cells = []
        for number, kind in enumerate(TABS, start=1):
            label = f" {number} {TAB_LABELS[kind]} "
            cells.append(f"[reverse b]{label}[/]" if kind == self.kind else f"[dim]{label}[/]")
        bar.update(" ".join(cells))

    def set_kind(self, kind: str) -> None:
        if kind not in TABS or kind == self.kind:
            return
        self.kind = kind
        self.draw_tabs()
        if self.last_query and not self.home_mode:
            self.run_worker(self.search(self.last_query), exclusive=True, group="search")
        else:
            self.set_note(f"tab: {TAB_LABELS[kind]}")

    async def on_input_submitted(self, event: Input.Submitted) -> None:
        await self.search(event.value)

    # -- player bar --------------------------------------------------------
    def set_note(self, note: str) -> None:
        """Draw the status line once, in #toast only. #hints stays fixed."""
        self._note = note
        if getattr(self, "toast_box", None) is not None:
            self.toast_box.update(escape_markup(note) if note else "")

    def selected_track(self) -> Track | None:
        if self.results is None or not self.tracks:
            return None
        if self.results.cursor_row < 0 or self.results.cursor_row >= len(self.tracks):
            return None
        return self.tracks[self.results.cursor_row]

    def _autoplay_on(self) -> bool:
        """Autoplay is on unless off, and never while repeat is engaged."""
        try:
            cfg = store.load_config()
        except Exception:
            cfg = {}
        val = str(cfg.get("autoplay", "on")).strip().lower()
        if val in ("off", "false", "0", "no"):
            return False
        engine = getattr(self, "engine", None)
        q = getattr(engine, "queue", None) if engine is not None else None
        if q is not None and (getattr(q, "repeat", False) or getattr(q, "repeat_one", False)):
            return False
        return True

    def action_toggle_autoplay(self) -> None:
        try:
            cfg = store.load_config()
        except Exception:
            cfg = {}
        cur = str(cfg.get("autoplay", "on")).strip().lower()
        nxt = "off" if cur not in ("off", "false", "0", "no") else "on"
        try:
            store.set_config("autoplay", nxt)
        except Exception:
            pass
        self.set_note(f"autoplay {nxt}")

    def _similar_tracks(self, track, limit: int = 25) -> list[Track]:
        """Radio for one track: watch-playlist radio, then related, then search.

        Tries each source once, in order. Raises nothing a caller cannot
        handle: returns [] when everything fails."""
        vid = str(getattr(track, "video_id", "") or "")
        art_mod.debug_log(f"autoplay similar request vid={vid} title={track.title!r}")
        # (a) ytmusicapi radio.
        try:
            from ytmusicapi import YTMusic as _YTM
            client = _YTM()
            watch = client.get_watch_playlist(videoId=vid, radio=True, limit=int(limit))
            out: list[Track] = []
            if isinstance(watch, dict):
                for raw in (watch.get("tracks") or []):
                    t = _track_from_watch(raw)
                    if t is not None and t.video_id != vid:
                        out.append(t)
            art_mod.debug_log(f"autoplay radio returned {len(out)} tracks")
            if out:
                return out
        except Exception as exc:
            art_mod.debug_log(f"autoplay radio failed vid={vid}: {exc!r}")
        # (b) related content, then artist search.
        try:
            from ytmusicapi import YTMusic as _YTM2
            client = _YTM2()
            rel = client.get_song_related(vid)
            out = []
            if isinstance(rel, dict):
                for _key, section in rel.items():
                    if not isinstance(section, dict):
                        continue
                    for raw in (section.get("contents") or section.get("tracks") or []):
                        t = _track_from_watch(raw)
                        if t is not None and t.video_id != vid:
                            out.append(t)
            art_mod.debug_log(f"autoplay related returned {len(out)} tracks")
            if out:
                return out
        except Exception as exc:
            art_mod.debug_log(f"autoplay related failed vid={vid}: {exc!r}")
        try:
            artist = clean_text(getattr(track, "artist", "") or "")
            if artist:
                search = getattr(self, "search_fn", None) or ytm.search
                found = search(f"{artist} songs", limit=int(limit))
                out = [t for t in (found or []) if t.video_id != vid]
                art_mod.debug_log(f"autoplay search returned {len(out)} tracks")
                return out
        except Exception as exc:
            art_mod.debug_log(f"autoplay search failed vid={vid}: {exc!r}")
        return []

    def _autoplay_remaining(self) -> int:
        engine = getattr(self, "engine", None)
        q = getattr(engine, "queue", None) if engine is not None else None
        if q is None:
            return 0
        tracks = getattr(q, "tracks", []) or []
        idx = int(getattr(q, "index", -1))
        return max(0, len(tracks) - idx - 1)

    def _maybe_autoplay(self) -> None:
        """End-of-queue hook: fire once when ~1 song is left."""
        engine = getattr(self, "engine", None)
        if engine is None:
            return
        track = engine.current
        if track is None:
            return
        remaining = self._autoplay_remaining()
        art_mod.debug_log(f"autoplay check remaining={remaining} on={self._autoplay_on()} inflight={self._autoplay_inflight}")
        if remaining > 1:
            return
        if not self._autoplay_on():
            return
        if self._autoplay_inflight:
            return
        seed_vid = str(getattr(track, "video_id", "") or track.cache_key)
        if self._autoplay_failed_vid == seed_vid:
            return
        self._autoplay_inflight = True
        self._autoplay_seed_vid = seed_vid
        try:
            self.run_worker(self._autoplay_worker, thread=True, exclusive=False, group="autoplay")
        except Exception:
            self._autoplay_inflight = False

    def _autoplay_worker(self) -> None:
        """Worker: ask for similar songs, retry once, then apply on the UI thread."""
        engine = getattr(self, "engine", None)
        track = engine.current if engine is not None else None
        # Manual queueing reseeds: prefer the newest user-added tail track.
        seed_track = track
        try:
            q = engine.queue if engine is not None else None
            if q is not None and getattr(q, "tracks", None):
                tail = q.tracks[-1]
                if not bool(getattr(tail, "autoplay", False)):
                    seed_track = tail
        except Exception:
            pass
        tracks: list[Track] = []
        last_exc: Exception | None = None
        for _attempt in range(2):
            try:
                tracks = self._similar_tracks(seed_track) if seed_track is not None else []
            except Exception as exc:  # _similar_tracks already swallows; belt and braces
                last_exc = exc
                tracks = []
            if tracks:
                break
        vid = str(getattr(seed_track, "video_id", "") or "") if seed_track is not None else ""
        art_mod.debug_log(f"autoplay worker seed={vid} got={len(tracks)} exc={last_exc!r}")
        try:
            self.call_from_thread(self._apply_autoplay, vid, tracks)
        except Exception:
            self._autoplay_inflight = False

    def _apply_autoplay(self, seed_vid: str, tracks) -> None:
        self._autoplay_inflight = False
        engine = getattr(self, "engine", None)
        if engine is None:
            return
        q = getattr(engine, "queue", None)
        if q is None:
            return
        if not tracks:
            self._autoplay_failed_vid = seed_vid
            self.set_note("Autoplay: couldn't find similar songs")
            return
        # Dedupe against the queue and the last 50 played (history).
        existing: set[str] = set()
        for t in (getattr(q, "tracks", []) or []):
            existing.add(str(getattr(t, "video_id", "") or ""))
            existing.add(str(getattr(t, "cache_key", "") or ""))
        try:
            for entry in (store.load_history(limit=50) or []):
                data = entry.get("track") or {}
                v = str(data.get("video_id") or "")
                if v:
                    existing.add(v)
                    self._recent_video_ids.append(v)
        except Exception:
            pass
        existing.update(self._recent_video_ids[-50:])
        fresh: list[Track] = []
        for t in (tracks or []):
            v = str(getattr(t, "video_id", "") or "")
            if not v or v in existing or v == seed_vid:
                continue
            t.autoplay = True
            fresh.append(t)
            existing.add(v)
            if len(fresh) >= 25:
                break
        if not fresh:
            self._autoplay_failed_vid = seed_vid
            self.set_note("Autoplay: couldn't find similar songs")
            return
        start = len(q.tracks)
        for t in fresh[:25]:
            q.add(t)
        try:
            tagged = set(getattr(q, "_autoplay_positions", set()) or set())
        except Exception:
            tagged = set()
        for i in range(start, start + len(fresh[:25])):
            tagged.add(i)
        try:
            q._autoplay_positions = tagged  # type: ignore[attr-defined]
        except Exception:
            pass
        self._autoplay_tagged.update(tagged)
        self._autoplay_failed_vid = ""
        art_mod.debug_log(f"autoplay applied {len(fresh)} tracks seed={seed_vid}")
        # Prefetch the next stream with the existing cache-ahead logic.
        try:
            nxt = None
            tracks_now = getattr(q, "tracks", []) or []
            idx = int(getattr(q, "index", -1))
            if 0 <= idx + 1 < len(tracks_now):
                nxt = tracks_now[idx + 1]
            if nxt is not None and str(store.load_config().get("cache_ahead", "on")).lower() == "on":
                save = getattr(engine, "save_to_cache", None)
                if callable(save):
                    save(nxt)
        except Exception:
            pass

    def _recent_ids(self) -> list[str]:
        ids: list[str] = []
        try:
            for entry in (store.load_history(limit=50) or []):
                v = str((entry.get("track") or {}).get("video_id") or "")
                if v:
                    ids.append(v)
        except Exception:
            pass
        return ids

    def tick(self) -> None:
        engine = self.engine
        if engine is None:
            return
        try:
            snap = engine.snapshot()
        except player_mod.PlayerError as error:
            self.set_note(f"player error: {error}")
            return
        # `idle-active` can also mean load failure. Advance only after playback
        # had real position progress, and let unresolved loads surface an error.
        idle_age = time.monotonic() - float(getattr(engine, "loaded_at", 0.0) or 0.0)
        playback_started = bool(getattr(engine, "playback_started", False))
        if (
            snap.current is not None
            and snap.idle
            and playback_started
            and not engine.finished
            and idle_age > 1.5
        ):
            if engine.next_track() is not None:
                snap = engine.snapshot()
            else:
                self.set_note("queue finished")
        elif (
            snap.current is not None
            and snap.idle
            and not playback_started
            and idle_age > 10.0
            and not bool(getattr(engine, "load_error_noted", False))
        ):
            engine.load_error_noted = True
            self.set_note("Unable to start this track · check the network or mpv")
        # Swap to the addon stream here, on the main thread, when the answer is ready.
        if getattr(engine, "pending", None) is not None and getattr(engine, "upgrade_mode", "on") == "on":
            engine.apply_pending_upgrade()
            snap = engine.snapshot()
        # Autoplay similar music: top up before the queue runs dry.
        try:
            self._maybe_autoplay()
        except Exception:
            pass
        note = engine.take_note()
        if note:
            self.set_note(note)
        self.update_tagline()
        self.draw_now(snap)
        self.write_now(snap)
        self._update_media(snap)
        if self.sleep_deadline is not None and extras.sleep_left(self.sleep_deadline, time.monotonic()) <= 0:
            self.start_fade()

    def write_now(self, snap: Snapshot) -> None:
        """Leave a small file for `bitchord status --line`."""
        track = snap.current
        if track is None:
            store.clear_now()
            return
        store.save_now(
            {
                "title": track.title,
                "artist": track.artist,
                "position": round(snap.position, 1),
                "duration": round(snap.duration or (track.duration or 0), 1),
                "paused": snap.paused,
                "at": time.time(),
            }
        )

    def draw_now(self, snap: Snapshot) -> None:
        track = snap.current
        now = self.now_box
        if now is None:
            return
        total = float(snap.duration or (track.duration if track and track.duration else 0) or 0)
        position = float(snap.position or 0)
        if track is None:
            t = Text()
            t.append("Nothing playing", style="bold")
            t.append("\nPress / to search, then enter on a song", style="dim")
            now.update(t)
        else:
            state = _player_status(snap) or "playing"
            theme_name = getattr(self, "theme", "bitchord-mocha")
            dim = theme_mod.color(theme_name, "dim")
            accent = theme_mod.color(theme_name, "accent")
            bg = theme_mod.color(theme_name, "bg")
            t = Text()
            t.append(clean_text(track.title or "unknown"), style="bold")
            t.append("\n" + clean_text(track.artist or "unknown artist"), style=dim)
            t.append("  ")
            t.append(f" {state.upper()} ", style=f"bold {bg} on {accent}")
            if snap.cached:
                t.append("  [cached]", style=dim)
            codec = codec_label(getattr(snap, "codec_name", ""), getattr(snap, "samplerate", None), getattr(snap, "quality", ""))
            quality = clean_text(snap.quality or codec or "")
            if quality:
                t.append(f"  {quality}", style=accent)
            if self.engine is not None:
                label = getattr(self.engine, "source_label", None)
                t.append(f"  {clean_text(label() if callable(label) else 'YouTube')}", style=dim)
            if snap.upgrade_state == "asking":
                t.append("  upgrading…", style=dim)
            elif snap.upgrade_state == "ready" and self.engine is not None and self.engine.upgrade_mode == "ask":
                t.append("  upgrade ready · u", style=dim)
            now.update(t)
        acc = self.dynamic_accent or theme_mod.color("bitchord-mocha", "accent")
        # ONE progress row only: elapsed | full-width bar | total.
        if getattr(self, "progress_text_box", None) is not None:
            try:
                bar_w = int(self.progress_text_box.size.width or 0)
            except Exception:
                bar_w = 0
            if bar_w <= 2:
                bar_w = max(12, int(self.size.width or 100) - 44)
            bar = _progress_text(position, total, bar_w)
            line = Text()
            handle = bar.find("●")
            if handle >= 0:
                line.append(bar[:handle], style=acc)
                line.append("●", style=acc)
                line.append(bar[handle + 1:], style="dim")
            else:
                line.append(bar, style=acc)
            self.progress_text_box.update(line)
        if getattr(self, "elapsed", None) is not None:
            self.elapsed.update(format_duration(int(position)))
        if getattr(self, "total", None) is not None:
            self.total.update(format_duration(int(total)))
        if self.controls is not None:
            self.controls.update(self.controls_text(snap))
        try:
            viz_box = self.query_one("#viz", Static)
            viz_box.styles.color = acc
            playing = bool(track is not None and not snap.paused)
            viz_box.update(_visualizer_text(12, time.time(), playing, int(snap.volume or 100)))
        except Exception:
            pass

    def _update_media(self, snap: Snapshot) -> None:
        track = snap.current
        lyrics_box = getattr(self, "lyrics_box_main", None)
        cover_box = getattr(self, "cover_box_main", None)
        if track is None:
            self.lyrics_lines = []
            self.lyrics_source = ''
            self.lyrics_plain = ''
            self.lyrics_track_key = None
            self._lyrics_loaded = False
            self.cover_ascii = ""
            self.cover_art_text = None
            self.cover_art_bytes = b""
            self.cover_track_key = None
            if lyrics_box is not None:
                lyrics_box.update("")
            if cover_box is not None:
                cover_box.update("")
            return
        key = track.cache_key
        if self.lyrics_track_key != key:
            self.lyrics_track_key = key
            self.lyrics_lines = []
            self._lyrics_loaded = False
            self.cover_ascii = ""
            self.cover_art_text = None
            self.cover_art_bytes = b""
            self.cover_track_key = None
            if cover_box is not None and self._art_mode() != "none" and self._cover_art_on():
                self._show_cover_seed(track, cols=8, rows=4)
            self.run_worker(self._fetch_media, thread=True, exclusive=True, group="media")
            self._refresh_markers_now()
        if lyrics_box is not None:
            if not self._lyrics_loaded:
                lyrics_box.update("[dim]loading lyrics…[/dim]")
                self._player_lyric_line = ""
            elif self.lyrics_lines:
                try:
                    offset = int(store.load_config().get("lyrics_offset", 0) or 0)
                except Exception:
                    offset = 0
                src = getattr(self, "lyrics_source", "") or ""
                pos = snap.position + offset
                idx = lyrics_mod.current_lyric_index(self.lyrics_lines, pos) if hasattr(lyrics_mod, "current_lyric_index") else None
                line = None
                line_text = ""
                if idx is not None and 0 <= int(idx) < len(self.lyrics_lines):
                    line = self.lyrics_lines[int(idx)]
                    line_text = str(line.get("text") or "")
                self._player_lyric_line = line_text
                # One synced lyric line under the progress bar, typed in the
                # selected lyrics style.
                style, speed, _upcoming = _lyrics_style()
                lyrics_box.update(_player_lyric_text(
                    line, pos, self.dynamic_accent or theme_mod.color("bitchord-mocha", "accent"), style, speed,
                    playing=not snap.paused, now=time.monotonic(),
                ))
            elif getattr(self, "lyrics_plain", ""):
                src = getattr(self, "lyrics_source", "") or ""
                head = f"[dim]Lyrics (unsynced) \u00b7 {escape_markup(src)}[/dim]\n" if src else "[dim]Lyrics (unsynced)[/dim]\n"
                lyrics_box.update(head + escape_markup(self.lyrics_plain[:3000]))
                self._player_lyric_line = ""
            else:
                lyrics_box.update("[dim]no synced lyrics[/dim]")
                self._player_lyric_line = ""
        if cover_box is not None and self.cover_art_bytes and self._cover_art_on():
            pass

    def _refresh_markers_now(self) -> None:
        try:
            if not self.home_mode and self.tracks:
                self._refill_results()
            if self.home_tracks:
                self.fill_home()
        except Exception:
            pass

    def _art_mode(self) -> str:
        """The renderer for this run (probed once, then reused)."""
        return effective_art_mode()

    def _apply_art_mode(self) -> None:
        box = getattr(self, "cover_box_main", None)
        if box is None:
            return
        if self._art_mode() == "none" or not self._cover_art_on():
            try:
                box.set_cover(b"", seed=self.cover_seed or "bitchord", cols=8, rows=4)
            except Exception:
                pass
            return
        try:
            box.refresh_cover()
        except Exception:
            pass

    def _cover_art_on(self) -> bool:
        """True when art may show. cover_art: auto/on show it, off hides it."""
        if self._art_mode() == "none":
            return False
        engine = getattr(self, "engine", None)
        if engine is not None and isinstance(getattr(engine, "config", None), dict) and "cover_art" in engine.config:
            return str(engine.config.get("cover_art", "auto")).lower() != "off"
        cfg = store.load_config()
        return str(cfg.get("cover_art", "auto")).lower() != "off"

    def _fetch_media(self) -> None:
        """Worker: lyrics for the current song, then its cover bytes."""
        track = self.engine.current if self.engine is not None else None
        if track is None:
            return
        key = track.cache_key
        lines: list[dict] = []
        try:
            result = lyrics_mod.find_lyrics(track)
        except lyrics_mod.LyricsError:
            result = None
        source = ""
        plain_body = ""
        if result:
            synced = result.get("syncedLyrics")
            if synced:
                lines = lyrics_mod.parse_synced(synced)
            source = str(result.get("provider") or result.get("source") or "")
            plain_body = str(result.get("plainLyrics") or "")
            if not lines and plain_body and result.get("_plain_only"):
                pass
            elif lines and not result.get("syncedLyrics"):
                lines = []
        # The typewriter style replaces word highlighting, so no fake word
        # times are needed. Real enhanced-LRC word times are kept as parsed.
        self.lyrics_source_pending = source
        self.lyrics_plain_pending = plain_body if not lines else ""
        self.call_from_thread(self._apply_lyrics, key, lines)
        if not self._cover_art_on():
            return
        seed = f"{clean_text(track.title)} {clean_text(track.artist)}"
        data = _cover_bytes_for(track, seed)
        self.cover_bytes_pending = data
        self.call_from_thread(self._apply_cover_bytes, key, data, seed)

    def _apply_lyrics(self, key: str, lines: list[dict]) -> None:
        if self.engine is not None and self.engine.current is not None and self.engine.current.cache_key == key:
            self.lyrics_lines = lines
            self.lyrics_source = getattr(self, "lyrics_source_pending", "") or ""
            self.lyrics_plain = getattr(self, "lyrics_plain_pending", "") or ""
            self._lyrics_loaded = True

    def _apply_cover(self, key: str, art) -> None:
        """Compatibility: tests pass styled Text. Bytes stay the truth."""
        try:
            plain = str(getattr(art, "plain", "") or "")
        except Exception:
            plain = ""
        self.cover_art_text = art
        self.cover_ascii = plain
        self.cover_track_key = key
        try:
            mode = str(store.load_config().get("accent_mode", "dynamic")).lower()
            if mode == "dynamic" and self.engine is not None and isinstance(getattr(self.engine, "config", None), dict) and "accent_mode" in self.engine.config:
                mode = str(self.engine.config.get("accent_mode", "dynamic")).lower()
        except Exception:
            mode = "dynamic"
        if mode == "dynamic":
            acc = self._accent_from_text(art)
            if acc:
                self.dynamic_accent = acc
                self._apply_accent()
        if getattr(self, "cover_box_main", None) is not None and self._cover_art_on():
            try:
                self.cover_box_main.update(art or "")
            except Exception:
                pass

    def _apply_cover_bytes(self, key: str, data: bytes, seed: str = "") -> None:
        if self.engine is None or self.engine.current is None or self.engine.current.cache_key != key:
            return
        track = self.engine.current
        self._show_cover_bytes(data or b"", track, cols=8, rows=4)
        self.cover_track_key = key
        # Text mirror for accent tests and the ascii cache.
        try:
            self.cover_art_text = art_mod.render_url_bytes(
                self.cover_art_bytes, 16, 4, seed or self.cover_seed
            ) if self.cover_art_bytes else art_mod.placeholder(seed or self.cover_seed, 16, 4)
        except Exception:
            self.cover_art_text = None
        try:
            self.cover_ascii = str(self.cover_art_text.plain) if self.cover_art_text is not None else ""
        except Exception:
            self.cover_ascii = ""
        try:
            mode = str(store.load_config().get("accent_mode", "dynamic")).lower()
            if mode == "dynamic" and self.engine is not None and isinstance(getattr(self.engine, "config", None), dict) and "accent_mode" in self.engine.config:
                mode = str(self.engine.config.get("accent_mode", "dynamic")).lower()
        except Exception:
            mode = "dynamic"
        if mode == "dynamic":
            acc = self._accent_from_text(self.cover_art_text) if self.cover_art_text is not None else ""
            if acc:
                self.dynamic_accent = acc
                self._apply_accent()

    def _apply_accent(self) -> None:
        """Push the dynamic accent into the live widgets."""
        acc = self.dynamic_accent or theme_mod.color("bitchord-mocha", "accent")
        for selector in ("#player", "#nowplaying-box"):
            try:
                widget = self.query_one(selector)
            except Exception:
                continue
            try:
                widget.styles.border = ("round", acc)
            except Exception:
                pass
        try:
            self.query_one("#np-viz").styles.color = acc
        except Exception:
            pass

    def _accent_from_text(self, art) -> str:
        try:
            counts: dict[str, int] = {}
            if hasattr(art, "spans"):
                for span in art.spans:
                    style = str(span.style or "")
                    fg = style.split(" on ")[0].strip()
                    if fg.startswith("#") and len(fg) == 7:
                        bright = "#%02x%02x%02x" % tuple(min(255, int(fg[i:i+2], 16) * 5 // 4 + 12) for i in (1, 3, 5))
                        counts[bright] = counts.get(bright, 0) + 1
            if counts:
                return max(counts, key=counts.get)
        except Exception:
            pass
        return ""

    def controls_text(self, snap: Snapshot) -> str:
        play = "⏸" if not snap.paused else "▶"
        filled = round(snap.volume / 130 * 10)
        volume = "▮" * filled + "▯" * (10 - filled)
        repeat = "on" if self.engine and self.engine.queue.repeat else "off"
        preset = str(self.engine.config.get("eq", "flat")) if self.engine else "flat"
        if snap.queue_length:
            queue_text = f"queue {max(1, snap.queue_index + 1)}/{snap.queue_length}"
        else:
            queue_text = "queue 0/0"
        line = (
            f"⏮  {play}  ⏭     vol {volume} {snap.volume:>3}     "
            f"eq {extras.EQ_LABELS.get(preset, preset)}     "
            f"repeat {repeat}     {queue_text}"
        )
        if self.sleep_deadline is not None:
            left = extras.sleep_left(self.sleep_deadline, time.monotonic())
            line += f"     sleep {extras.format_left(left)}"
        return line

    # -- actions -----------------------------------------------------------
    def action_focus_search(self) -> None:
        self._set_sidebar_current("search")
        if self.search_box is not None:
            if not self.home_mode:
                self.results.display = True
            self.search_box.focus()

    def action_blur_search(self) -> None:
        """Esc leaves the search box or the results, and goes back to the home lists."""
        if not self.home_mode:
            self.action_go_home()
            return
        if self.search_box is not None and self.search_box.value:
            self.search_box.value = ""
            return
        # Move the cursor to a list, so the single-key shortcuts work again.
        for name in ("#recent",):
            table = self.query_one(name, DataTable)
            if table.display and table.row_count:
                table.focus()
                return
        self.set_note("type a song name, or press / to search")

    def action_go_home(self) -> None:
        self.focus_home()
        self.set_note("home · type to search")

    def action_toggle(self) -> None:
        if self.engine is None:
            return
        try:
            self.engine.toggle()
        except player_mod.PlayerError as error:
            self.set_note(f"player error: {error}")

    def action_next_track(self) -> None:
        if self.engine is not None:
            self.engine.next_track()

    def action_prev_track(self) -> None:
        if self.engine is not None:
            self.engine.prev_track()

    def action_seek_forward(self) -> None:
        if self.engine is not None:
            self.engine.seek(10)

    def action_seek_back(self) -> None:
        if self.engine is not None:
            self.engine.seek(-10)

    def action_volume_up(self) -> None:
        if self.engine is not None:
            self.engine.set_volume(self.engine.config["volume"] + 5)

    def action_volume_down(self) -> None:
        if self.engine is not None:
            self.engine.set_volume(self.engine.config["volume"] - 5)

    def action_next_tab(self) -> None:
        self.set_kind(TABS[(TABS.index(self.kind) + 1) % len(TABS)])

    def action_prev_tab(self) -> None:
        self.set_kind(TABS[(TABS.index(self.kind) - 1) % len(TABS)])

    def action_tab_1(self) -> None:
        self.set_kind("songs")

    def action_tab_2(self) -> None:
        self.set_kind("videos")

    def action_tab_3(self) -> None:
        self.set_kind("albums")

    def action_tab_4(self) -> None:
        self.set_kind("artists")

    def action_tab_5(self) -> None:
        self.set_kind("playlists")

    def action_toggle_upgrade(self) -> None:
        if self.engine is not None and hasattr(self.engine, "toggle_upgrade"):
            self.upgrade_on = self.engine.toggle_upgrade() != "off"
        else:
            self.upgrade_on = not self.upgrade_on
        mode = self.upgrade_on
        self.update_tagline()
        self.set_note(
            "upgrade on: addons may replace the YouTube stream"
            if mode
            else "upgrade off: YouTube only, this session"
        )

    def action_accept_upgrade(self) -> None:
        if self.engine is None or getattr(self.engine, "pending", None) is None:
            self.set_note("no upgrade to accept")
            return
        if self.engine.apply_pending_upgrade():
            self.set_note(f"upgraded to {self.engine.current.quality}" if self.engine.current else "upgraded")
        else:
            self.set_note("the upgrade did not load. YouTube keeps playing.")

    def action_cycle_lyrics_style(self) -> None:
        vals = ["typewriter", "fade-in", "static"]
        cur = str(store.load_config().get("lyrics_style", "typewriter")).lower()
        nxt = vals[(vals.index(cur) + 1) % len(vals)] if cur in vals else vals[0]
        store.set_config("lyrics_style", nxt)
        self.set_note(f"lyrics style: {nxt}")

    def action_cycle_eq(self) -> None:
        current = str(self.engine.config.get("eq", "flat")) if self.engine else str(store.load_config().get("eq", "flat"))
        preset = extras.next_preset(current)
        if self.engine is not None:
            self.engine.apply_eq(preset)
        store.set_config("eq", preset)
        self.set_note(f"equalizer: {extras.EQ_LABELS.get(preset, preset)}")

    def action_sleep_timer(self) -> None:
        self.push_screen(SleepScreen(running=self.sleep_deadline is not None), self.sleep_choice)

    def sleep_choice(self, choice) -> None:
        if choice == "stop":
            self.cancel_sleep()
        elif isinstance(choice, int):
            self.set_sleep(choice)

    def set_sleep(self, minutes: int) -> None:
        self.sleep_deadline = time.monotonic() + minutes * 60
        self.set_note(f"sleep timer: {minutes} minutes. press t to change or stop it")

    def cancel_sleep(self) -> None:
        self.sleep_deadline = None
        self.set_note("sleep timer cancelled")

    def start_fade(self) -> None:
        """Fade the volume down, then stop; runs once per timer."""
        self.sleep_deadline = None
        self.run_worker(self.fade_and_stop(), exclusive=True, group="fade")

    async def fade_and_stop(self) -> None:
        engine = self.engine
        if engine is None:
            return
        start = int(engine.config.get("volume", 100))
        self.set_note("sleep timer: fading out")
        for level in extras.fade_steps(start):
            engine.set_volume(level)
            await asyncio.sleep(extras.FADE_SECONDS / extras.FADE_STEPS)
        engine.stop_playback()
        engine.set_volume(start)
        store.clear_now()
        self.set_note("sleep timer: playback stopped")

    def action_repeat(self) -> None:
        if self.engine is not None:
            self.engine.queue.repeat = not self.engine.queue.repeat
            self.set_note(f"repeat {'on' if self.engine.queue.repeat else 'off'}")

    def action_enqueue(self) -> None:
        track = self.selected_track()
        if track is None or self.engine is None:
            return
        self.engine.enqueue(track)
        # Manual queueing reseeds autoplay from this track if it is at the tail.
        self._autoplay_seed_vid = str(getattr(track, "video_id", "") or "")
        self._autoplay_failed_vid = ""
        self.set_note(f"added {track.label()} to the queue")

    def action_next_theme(self) -> None:
        self._theme_index = (self._theme_index + 1) % len(THEME_ORDER)
        self.theme = THEME_ORDER[self._theme_index]
        self.set_note(f"theme: {THEME_ORDER[self._theme_index]}")

    def play_track(self, track: Track) -> None:
        if not track.playable:
            self.set_note("this tab lists pages, not songs. Press 1 for Songs.")
            return
        if self.engine is None:
            self.set_note("player is not ready yet")
            return
        try:
            self.engine.play(track)
        except player_mod.PlayerError as error:
            self.set_note(f"player error: {error}")
            return
        self.set_note(f"playing {track.label()}")

    def on_data_table_row_selected(self, event: DataTable.RowSelected) -> None:
        name = event.data_table.id
        if name == "recent":
            track = self.home_tracks[int(event.row_key.value or 0)] if self.home_tracks else None
        elif name == "results":
            track = self.selected_track()
        else:
            return
        if track is not None:
            self.play_track(track)

    def action_show_lyrics(self) -> None:
        self._set_sidebar_current("lyrics")
        track = self.engine.current if self.engine else None
        if track is None:
            self.set_note("nothing is playing")
            self._restore_sidebar_after_modal()
            return
        if self.lyrics_track_key == track.cache_key and self._lyrics_loaded:
            scr = LyricsScreen(track, body=getattr(self, 'lyrics_plain', '') or '', app_ref=self, lines=list(self.lyrics_lines))
            scr.lyrics_source = getattr(self, 'lyrics_source', '') or ''
            self.push_screen(scr, self._restore_sidebar_after_modal)
            return
        self.set_note("looking up lyrics…")
        self.run_worker(self._lyrics_worker, thread=True, exclusive=True, group="lyrics")

    def _restore_sidebar_after_modal(self, _result=None) -> None:
        self._set_sidebar_current("home" if getattr(self, "home_mode", True) else "search")

    def _open_now_playing(self) -> None:
        track = self.engine.current if self.engine else None
        if track is None:
            self.set_note("nothing is playing")
            return
        if self.lyrics_track_key == track.cache_key and self._lyrics_loaded:
            scr = NowPlayingScreen(self, track, lines=list(self.lyrics_lines), plain_body=getattr(self, 'lyrics_plain', '') or '')
            scr.lyrics_source = getattr(self, 'lyrics_source', '') or ''
            self.push_screen(scr, self._restore_sidebar_after_modal)
            return
        self.set_note("looking up lyrics…")
        self.run_worker(self._lyrics_worker, thread=True, exclusive=True, group="lyrics")

    def action_open_player(self) -> None:
        self._open_now_playing()

    def _lyrics_worker(self) -> None:
        track = self.engine.current if self.engine else None
        if track is None:
            return
        try:
            result = lyrics_mod.find_lyrics(track)
        except lyrics_mod.LyricsError as error:
            self.call_from_thread(self.set_note, str(error))
            return
        if not result:
            self.call_from_thread(self.set_note, "no lyrics found")
            return
        synced = result.get("syncedLyrics")
        lines = lyrics_mod.parse_synced(synced) if synced else []
        body = lyrics_mod.render(result)
        source = str(result.get("provider") or result.get("source") or "")
        self.call_from_thread(self.set_note, "")
        scr2 = LyricsScreen(track, body=body, app_ref=self, lines=lines)
        scr2.lyrics_source = source or (getattr(self, 'lyrics_source', '') or '')
        self.call_from_thread(self.push_screen, scr2, self._restore_sidebar_after_modal)

    def action_show_queue(self) -> None:
        self._set_sidebar_current("queue")
        if self.engine is None or not self.engine.queue:
            self.set_note("queue is empty")
            return
        self.push_screen(QueueScreen(self.engine.queue), self.queue_choice)

    def queue_choice(self, position: int | None) -> None:
        if position is not None and self.engine is not None:
            self.engine.jump(position + 1)

    def action_command_palette(self) -> None:
        self.push_screen(CommandPaletteScreen(self))

    def action_show_settings(self) -> None:
        self._set_sidebar_current("settings")
        self.push_screen(SettingsScreen())

    def action_help(self) -> None:
        self.set_note("keys: / search  space play  n next  p prev  l lyrics  tab focus  q home  ^q quit")

    def on_option_list_option_highlighted(self, event) -> None:
        # Sidebar highlight and the shown view stay in sync: moving the
        # highlight onto Lyrics (or Home/Search) switches the main pane
        # at once, not only on Enter. Queue/Library/Settings are
        # overlays and stay selection-triggered, so arrowing through
        # them does not flash modals. Programmatic highlights (set by
        # _set_sidebar_current) are ignored via _sidebar_programmatic.
        if getattr(getattr(event, "option_list", None), "id", None) != "sidebar-nav":
            return
        index = getattr(event, "option_index", None)
        if index is None or index == getattr(self, "_sidebar_programmatic", -1):
            return
        if index == 0:
            self.action_go_home()
        elif index == 4:
            self.action_focus_search()
        elif index == 5:
            self.action_show_lyrics()

    def on_option_list_option_selected(self, event) -> None:
        if getattr(event.option_list, "id", None) != "sidebar-nav":
            return
        index = event.option_index
        if index == 0:
            self.action_go_home()
        elif index == 4:
            self.action_focus_search()
        elif index == 5:
            self.action_show_lyrics()
        elif index == 6:
            self.action_show_settings()
        elif index == 3:
            self.action_go_home()
            self.set_note("library: your history is on Home under Recents")
        elif index == 4:
            self.action_show_lyrics()
        elif index == 5:
            self.action_show_settings()

    MOODS = ("Feel good", "Romance", "Relax", "Energize", "Party", "Workout", "Commute", "Sad", "Focus", "Sleep")

    def action_mood(self, mood: str = "") -> None:
        pick = mood or self.MOODS[0]
        self._set_sidebar_current("home")
        self.set_note(f"mood: {pick}")
        self.run_worker(self._load_mood(pick), exclusive=True, group="search")

    def _load_mood(self, mood: str):
        def work():
            query = f"{mood} playlist"
            try:
                tracks = self.search_fn(query, 20) if callable(getattr(self, "search_fn", None)) else ytm_mod.search(query, 20)
            except Exception:
                tracks = []
            self.call_from_thread(self.show_tracks, list(tracks or []))
        return work

    def _seek_from_bar_click(self, widget, offset_x: float) -> bool:
        """Click-to-seek on the player progress bar. Returns True if it sought."""
        engine = getattr(self, "engine", None)
        if engine is None:
            return False
        try:
            snap = engine.snapshot()
        except Exception:
            return False
        track = getattr(snap, "current", None)
        total = float(getattr(snap, "duration", 0) or (track.duration if track else 0) or 0)
        target = _seek_target(offset_x, widget.size.width, total)
        if target is None:
            return False
        try:
            engine.seek(target - float(getattr(snap, "position", 0) or 0))
        except Exception:
            return False
        return True

    def on_click(self, event) -> None:
        try:
            wid = str(getattr(getattr(event, "widget", None), "id", "") or "")
            if wid == "progress-text":
                widget = getattr(event, "widget", None)
                if widget is not None and self._seek_from_bar_click(widget, _click_offset_x(event, widget)):
                    try:
                        event.stop()
                    except Exception:
                        pass
                return
            if wid == "mood-chips":
                self.action_mood()
                return
            mood = getattr(getattr(event, "widget", None), "data_mood", "")
            if mood:
                self.action_mood(str(mood))
                return
            if wid in ("player", "cover-box", "cover", "now", "player-main", "controls", "progress-text", "lyrics"):
                self.action_open_player()
        except Exception:
            pass

    def on_key(self, event) -> None:
        if str(getattr(event, "key", "")) == "ctrl+k":
            try:
                event.prevent_default(); event.stop()
            except Exception:
                pass
            self.action_command_palette()
            return

    def on_resize(self, event) -> None:
        self._update_greeting()
        self._apply_width_rules()
        try:
            cover = getattr(self, "cover_box_main", None)
            if cover is not None:
                cover.refresh_cover()
        except Exception:
            pass

    def on_unmount(self) -> None:
        store.clear_now()
        if self.engine is not None:
            self.engine.close()


def run(query: str | None = None, sleep_minutes: int | None = None, upgrade: bool = True) -> int:
    """Start the interface. Returns the process exit code."""
    _ensure_truecolor()
    BitChordApp(query=query, sleep_minutes=sleep_minutes, upgrade=upgrade).run()
    return 0


def main(argv: list[str] | None = None) -> int:
    import argparse

    parser = argparse.ArgumentParser(prog="bitchord tui", description="Full-screen BitChord.")
    parser.add_argument("query", nargs="*", help="start with this search")
    parser.add_argument("--sleep", type=int, metavar="MINUTES", help="stop playback after this many minutes")
    parser.add_argument("--no-upgrade", dest="no_upgrade", action="store_true", help="start with upgrades off")
    args = parser.parse_args(argv)
    return run(" ".join(args.query) if args.query else None, sleep_minutes=args.sleep, upgrade=not args.no_upgrade)
