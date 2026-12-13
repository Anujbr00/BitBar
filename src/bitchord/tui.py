"""Full-screen BitChord interface, built with Textual.

The screen is a top bar, a search box, the results table, a player bar and a
key-hint row. mpv does the sound; this module only draws and sends commands.
"""

from __future__ import annotations

import asyncio
import shlex
import threading
import time
from dataclasses import dataclass

from textual.app import App, ComposeResult
from textual.binding import Binding
from textual.containers import Horizontal, Vertical, VerticalScroll
from textual.screen import ModalScreen
from textual.theme import Theme
from textual.widgets import DataTable, Input, ProgressBar, Static

from . import addons
from . import cache as cache_mod
from . import extras
from . import lyrics as lyrics_mod
from . import player as player_mod
from . import store, ytm
from .queue import Queue, Track
from .ui import format_duration

# -- themes ----------------------------------------------------------------
# One dictionary per palette. Textual needs every colour as a string.
THEMES: dict[str, dict[str, str]] = {
    "bitchord-ink": {
        "primary": "#7c8cff",
        "secondary": "#56c8d8",
        "accent": "#9d8cff",
        "foreground": "#e8ecf8",
        "background": "#0b0d12",
        "surface": "#12151d",
        "panel": "#171b25",
        "player": "#101420",
        "muted": "#8892a8",
        "faint": "#5b647a",
    },
    "bitchord-black": {
        "primary": "#8fa1ff",
        "secondary": "#5fd0e0",
        "accent": "#b0a0ff",
        "foreground": "#f2f4fa",
        "background": "#000000",
        "surface": "#08090c",
        "panel": "#0d0f13",
        "player": "#050608",
        "muted": "#9098aa",
        "faint": "#5d6474",
    },
    "bitchord-ember": {
        "primary": "#f0a45e",
        "secondary": "#e2705f",
        "accent": "#ffb877",
        "foreground": "#f6ece2",
        "background": "#14100d",
        "surface": "#1c1713",
        "panel": "#241d17",
        "player": "#191310",
        "muted": "#b09a88",
        "faint": "#7a6a5d",
    },
    "bitchord-daylight": {
        "primary": "#3f4bd8",
        "secondary": "#0f8f9c",
        "accent": "#6b4bd8",
        "foreground": "#1a1d24",
        "background": "#f4f5fa",
        "surface": "#ffffff",
        "panel": "#e7e9f4",
        "player": "#eceef8",
        "muted": "#5c6376",
        "faint": "#8a91a2",
    },
}
THEME_ORDER = list(THEMES)


def register_themes(app: App) -> None:
    """Add the BitChord palettes to this app's theme list."""
    for name, colours in THEMES.items():
        dark = name != "bitchord-daylight"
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
                dark=dark,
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


class Engine:
    """The queue plus one mpv process. Every call is safe to make from a worker thread."""

    def __init__(self, config: dict | None = None) -> None:
        self.config = config or store.load_config()
        self.queue = Queue()
        self.mpv: player_mod.Mpv | None = None
        self.loaded_at = 0.0
        self.finished = False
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
        return Snapshot(
            current=self.current,
            position=float(state["position"] or 0.0),
            duration=float(state["duration"] or 0.0),
            paused=bool(state["paused"]),
            idle=bool(state["idle"]),
            volume=self.mpv.volume,
            queue_length=len(self.queue),
            queue_index=self.queue.index,
            cached=self.cached_id is not None,
            quality=self.current.quality if self.current else "",
            upgrade_state=self.upgrade_state,
            upgrade_addon=self.upgrade_addon,
        )


# -- overlays --------------------------------------------------------------
class LyricsScreen(ModalScreen):
    """Lyrics in a scrollable panel over the main screen."""

    BINDINGS = [("escape", "close", "Close")]

    def __init__(self, track: Track | None, body: str) -> None:
        super().__init__()
        self.track = track
        self.body = body

    def compose(self) -> ComposeResult:
        title = self.track.label() if self.track else "Lyrics"
        with Vertical(id="lyrics-box"):
            yield Static(f"  {title}", id="lyrics-title")
            with VerticalScroll(id="lyrics-scroll"):
                yield Static(self.body, id="lyrics-body")
            yield Static("  esc  close", id="lyrics-hint")

    def action_close(self) -> None:
        self.dismiss()


class SleepScreen(ModalScreen):
    """Pick how long to keep playing; returns minutes, `"stop"` or None."""

    BINDINGS = [("escape", "close", "Close")]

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


class QueueScreen(ModalScreen):
    """The play queue; Enter jumps to a song."""

    BINDINGS = [("escape", "close", "Close")]

    def __init__(self, queue: Queue) -> None:
        super().__init__()
        self.queue_data = queue

    def compose(self) -> ComposeResult:
        with Vertical(id="queue-box"):
            yield Static(f"  Queue · {len(self.queue_data)} songs", id="queue-title")
            yield DataTable(id="queue-table", cursor_type="row")
            yield Static("  enter  play    esc  close", id="queue-hint")

    def on_mount(self) -> None:
        table = self.query_one("#queue-table", DataTable)
        table.add_columns("#", "TITLE", "ARTIST", "TIME")
        for number, track in enumerate(self.queue_data.tracks, start=1):
            marker = "▶" if number - 1 == self.queue_data.index else " "
            table.add_row(marker + str(number), track.title, track.artist, format_duration(track.duration))
        if self.queue_data.tracks:
            table.move_cursor(row=max(0, self.queue_data.index))

    def on_data_table_row_selected(self, event: DataTable.RowSelected) -> None:
        self.dismiss(int(event.row_key.value) if event.row_key.value is not None else None)

    def action_close(self) -> None:
        self.dismiss(None)


# -- app -------------------------------------------------------------------
HINTS = (
    " enter play  / search  esc home  ←→ tabs  space pause  ] [ skip  ⇧←→ seek"
    "  + - vol  e eq  t sleep  s upgrade  u accept  Q queue  z lyrics  , theme  ^q quit"
)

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
    Screen { background: $background; color: $foreground; }
    #main { height: 100%; }

    #topbar { height: 1; background: $panel; padding: 0 2; }
    #brand { width: auto; color: $accent; text-style: bold; }
    #tagline { width: 1fr; color: $text-muted; padding: 0 0 0 2; }
    #version { width: auto; color: $text-disabled; }

    #search { height: 3; margin: 1 2 0 2; border: tall $primary; background: $surface; }
    #search:focus { border: tall $accent; }

    #tabs { height: 1; margin: 1 2 0 2; color: $text-muted; }
    #results { height: 1fr; margin: 0 2 0 2; background: $surface; }
    #home { height: 1fr; margin: 1 2 0 2; }
    #home > Static { height: 1; color: $text-muted; text-style: bold; padding: 1 0 0 0; }
    #recent, #made { height: auto; max-height: 8; background: $surface; }
    #recent > .datatable--cursor, #made > .datatable--cursor { background: $accent; color: $background; text-style: bold; }
    #home-empty { height: 2; color: $text-muted; text-style: none; padding: 2 0 0 0; }
    #made-note { height: 1; color: $text-muted; text-style: none; padding: 1 0 0 0; }
    #results > .datatable--header { background: $panel; color: $foreground; text-style: bold; }
    #results > .datatable--cursor { background: $accent; color: $background; text-style: bold; }
    #results > .datatable--hover { background: $panel; }

    #player { height: 5; background: $surface-darken-1; padding: 0 2; border-top: solid $primary; }
    #now { height: 2; color: $foreground; }
    #progress-row { height: 1; }
    #elapsed, #total { width: 8; color: $text-muted; }
    #elapsed { text-align: right; padding: 0 1 0 0; }
    #total { padding: 0 0 0 1; }
    #progress { width: 1fr; }
    #controls { height: 1; color: $text-muted; }

    #hints { height: 1; background: $panel; color: $text-disabled; padding: 0 1; }

    LyricsScreen, QueueScreen, SleepScreen { align: center middle; }
    #lyrics-box, #queue-box { width: 80%; height: 80%; background: $surface; border: round $accent; }
    #sleep-box { width: 40; height: auto; max-height: 60%; background: $surface; border: round $accent; padding-bottom: 1; }
    #lyrics-title, #queue-title, #sleep-title { height: 2; padding: 1 1 0 1; color: $accent; text-style: bold; }
    #sleep-table { height: auto; max-height: 14; background: $surface; }
    #sleep-table > .datatable--cursor { background: $accent; color: $background; }
    #lyrics-scroll { height: 1fr; padding: 0 2; }
    #lyrics-body { color: $foreground; }
    #lyrics-hint, #queue-hint, #sleep-hint { height: 1; color: $text-disabled; }
    #queue-table { height: 1fr; background: $surface; }
    #queue-table > .datatable--cursor { background: $accent; color: $background; }
    """

    BINDINGS = [
        Binding("ctrl+q", "quit", "Quit", show=False),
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

    # -- layout ------------------------------------------------------------
    def compose(self) -> ComposeResult:
        with Vertical(id="main"):
            with Horizontal(id="topbar"):
                yield Static("♫ BitChord", id="brand")
                yield Static("YouTube Music in your terminal", id="tagline")
                yield Static("alpha", id="version")
            yield Input(placeholder="Type a song, artist or album, then press enter", id="search")
            with Vertical(id="home"):
                yield Static("  Recently played", id="recent-title")
                yield DataTable(id="recent", cursor_type="row")
                yield Static("  Made for you", id="made-title")
                yield DataTable(id="made", cursor_type="row")
                yield Static("", id="made-note")
                yield Static("", id="home-empty")
            yield Static("", id="tabs")
            yield DataTable(id="results", cursor_type="row", zebra_stripes=True)
            with Vertical(id="player"):
                yield Static("Nothing playing", id="now")
                with Horizontal(id="progress-row"):
                    yield Static("0:00", id="elapsed")
                    yield ProgressBar(total=100, show_eta=False, show_percentage=False, id="progress")
                    yield Static("0:00", id="total")
                yield Static("", id="controls")
            yield Static(HINTS, id="hints")

    def on_mount(self) -> None:
        register_themes(self)
        self.theme = "bitchord-ink"
        self.results = self.query_one("#results", DataTable)
        self.search_box = self.query_one("#search", Input)
        self.now_box = self.query_one("#now", Static)
        self.progress = self.query_one("#progress", ProgressBar)
        self.elapsed = self.query_one("#elapsed", Static)
        self.total = self.query_one("#total", Static)
        self.controls = self.query_one("#controls", Static)
        self.hints = self.query_one("#hints", Static)
        self.tagline = self.query_one("#tagline", Static)
        self.version = self.query_one("#version", Static)
        self.results.add_columns("#", "TITLE", "ARTIST", "ALBUM", "TIME", "SRC")
        self.draw_tabs()
        self.focus_home()
        self.update_tagline()
        self.set_interval(0.5, self.tick)
        self.run_worker(self.start_engine, thread=True, exclusive=True)
        if self.initial_query:
            self.search_box.value = self.initial_query
            self.run_worker(self.search(self.initial_query), exclusive=True, group="search")
        if self.sleep_minutes:
            self.set_sleep(self.sleep_minutes)

    def engine_upgrade_mode(self) -> None:
        if self.engine is not None:
            self.engine.upgrade_mode = "on" if self.upgrade_on else "off"

    def focus_home(self) -> None:
        """Show the home lists and put the cursor in the search box."""
        self.home_mode = True
        self.query_one("#home").display = True
        self.results.display = False
        self.fill_home()
        if self.search_box is not None:
            self.search_box.focus()
        self.run_worker(self.load_made_for_you, thread=True, exclusive=True, group="home")

    def when(self, stamp: int) -> str:
        return time.strftime("%d %b %H:%M", time.localtime(stamp)) if stamp else ""

    def fill_home(self) -> None:
        recent = self.query_one("#recent", DataTable)
        if not recent.columns:
            recent.add_columns("TITLE", "ARTIST", "WHEN")
        recent.clear()
        self.home_tracks = []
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
            recent.add_row(track.title, track.artist, self.when(int(entry.get("played_at") or 0)), key=str(len(self.home_tracks) - 1))
            if len(self.home_tracks) >= 8:
                break
        empty = self.query_one("#home-empty", Static)
        recent.display = True
        self.query_one("#recent-title").display = True
        if not self.home_tracks:
            empty.update("Nothing played yet. Type a song name above and press enter.")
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
        self.made_tracks = tracks
        made = self.query_one("#made", DataTable)
        made.clear(columns=True)
        made.add_columns("TITLE", "ARTIST", "TIME")
        for number, track in enumerate(tracks):
            made.add_row(track.title, track.artist, format_duration(track.duration), key=str(number))
        made.display = True
        label = f"Made for you · {title}" if title else "Made for you"
        self.query_one("#made-title", Static).update(f"  {label}")
        self.query_one("#made-title").display = True

    def hide_made(self) -> None:
        self.query_one("#made", DataTable).display = False
        self.query_one("#made-title").display = False
        self.query_one("#made-note", Static).update(
            "  Made for you: YouTube Music gave no list. Search above to play."
        )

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
        self.results.display = True
        self.results.clear()
        for number, track in enumerate(tracks, start=1):
            self.results.add_row(
                str(number),
                track.title,
                track.artist or "-",
                track.album or "-",
                format_duration(track.duration),
                "YouTube" if track.playable else TAB_LABELS[self.kind].rstrip("s"),
                key=str(number - 1),
            )
        self.results.focus()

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
        self._note = note
        if self.hints is not None:
            self.hints.update(note or HINTS)

    def selected_track(self) -> Track | None:
        if self.results is None or not self.tracks:
            return None
        if self.results.cursor_row < 0 or self.results.cursor_row >= len(self.tracks):
            return None
        return self.tracks[self.results.cursor_row]

    def tick(self) -> None:
        engine = self.engine
        if engine is None:
            return
        try:
            snap = engine.snapshot()
        except player_mod.PlayerError as error:
            self.set_note(f"player error: {error}")
            return
        # A finished song moves the queue on, once mpv has had time to start it.
        if (
            snap.current is not None
            and snap.idle
            and not engine.finished
            and time.monotonic() - engine.loaded_at > 1.5
        ):
            if engine.next_track() is not None:
                snap = engine.snapshot()
            else:
                self.set_note("queue finished")
        # Swap to the addon stream here, on the main thread, when the answer is ready.
        if getattr(engine, "pending", None) is not None and getattr(engine, "upgrade_mode", "on") == "on":
            engine.apply_pending_upgrade()
            snap = engine.snapshot()
        note = engine.take_note()
        if note:
            self.set_note(note)
        self.update_tagline()
        self.draw_now(snap)
        self.write_now(snap)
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
        if now is None or self.progress is None:
            return
        if track is None:
            now.update("[b]Nothing playing[/b]\n[dim]Press / to search, then enter on a song[/dim]")
        else:
            state = "paused" if snap.paused else "playing"
            bits = [track.artist or "unknown artist", state]
            # The escaped bracket stops Rich from reading [cached] as a style tag.
            if snap.cached:
                bits.append("\\[cached]")
            if snap.quality:
                bits.append(snap.quality)
            if self.engine is not None:
                label = getattr(self.engine, "source_label", None)
                bits.append(label() if callable(label) else "YouTube")
            if snap.upgrade_state == "asking":
                bits.append("upgrading…")
            elif snap.upgrade_state == "ready" and self.engine is not None and self.engine.upgrade_mode == "ask":
                bits.append("upgrade ready · u")
            now.update(f"[b]{track.title}[/b]\n[dim]{' · '.join(bits)}[/dim]")
        total = snap.duration or (track.duration if track and track.duration else 0)
        position = snap.position if track else 0
        self.progress.update(total=total or 1, progress=min(position, total or 0))
        if self.elapsed is not None:
            self.elapsed.update(format_duration(int(position)))
        if self.total is not None:
            self.total.update(format_duration(int(total)))
        if self.controls is not None:
            self.controls.update(self.controls_text(snap))

    def controls_text(self, snap: Snapshot) -> str:
        play = "⏸" if not snap.paused else "▶"
        filled = round(snap.volume / 130 * 10)
        volume = "▮" * filled + "▯" * (10 - filled)
        repeat = "on" if self.engine and self.engine.queue.repeat else "off"
        preset = str(self.engine.config.get("eq", "flat")) if self.engine else "flat"
        line = (
            f"⏮  {play}  ⏭     vol {volume} {snap.volume:>3}     "
            f"eq {extras.EQ_LABELS.get(preset, preset)}     "
            f"repeat {repeat}     {snap.queue_length} in queue"
        )
        if self.sleep_deadline is not None:
            left = extras.sleep_left(self.sleep_deadline, time.monotonic())
            line += f"     sleep {extras.format_left(left)}"
        return line

    # -- actions -----------------------------------------------------------
    def action_focus_search(self) -> None:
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
        for name in ("#recent", "#made"):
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
        elif name == "made":
            track = self.made_tracks[int(event.row_key.value or 0)] if self.made_tracks else None
        elif name == "results":
            track = self.selected_track()
        else:
            return
        if track is not None:
            self.play_track(track)

    def action_show_lyrics(self) -> None:
        track = self.engine.current if self.engine else None
        if track is None:
            self.set_note("nothing is playing")
            return
        self.set_note("looking up lyrics…")
        self.run_worker(self._lyrics_worker, thread=True, exclusive=True, group="lyrics")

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
        body = lyrics_mod.render(result)
        self.call_from_thread(self.set_note, "")
        self.call_from_thread(self.push_screen, LyricsScreen(track, body))

    def action_show_queue(self) -> None:
        if self.engine is None or not self.engine.queue:
            self.set_note("queue is empty")
            return
        self.push_screen(QueueScreen(self.engine.queue), self.queue_choice)

    def queue_choice(self, position: int | None) -> None:
        if position is not None and self.engine is not None:
            self.engine.jump(position + 1)

    def on_unmount(self) -> None:
        store.clear_now()
        if self.engine is not None:
            self.engine.close()


def run(query: str | None = None, sleep_minutes: int | None = None, upgrade: bool = True) -> int:
    """Start the interface. Returns the process exit code."""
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
