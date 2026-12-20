"""Reference-style source screen, with presentation-only controls."""

from __future__ import annotations

from rich.text import Text
from textual.app import ComposeResult
from textual.binding import Binding
from textual.containers import Horizontal, Vertical
from textual.screen import ModalScreen
from textual.widgets import DataTable, Static

from . import store
from . import theme as theme_mod
from .ui import clean_text


class SourcesScreen(ModalScreen):
    """Source-order view without changing the playback backend."""

    BINDINGS = [
        Binding("escape", "close", "Back"),
        Binding("up", "move_up", "Up", show=False),
        Binding("down", "move_down", "Down", show=False),
        Binding("shift+up", "reorder_up", "Reorder up", show=False),
        Binding("shift+down", "reorder_down", "Reorder down", show=False),
        Binding("space", "toggle_source", "Toggle", show=False),
        Binding("a", "add_addon", "Add addon", show=False),
    ]

    def __init__(self) -> None:
        super().__init__()
        addon = str(store.load_config().get("addon", "") or "").strip()
        addon_hint = f"Configured add-on: {clean_text(addon)}" if addon else "Add-on not configured · use + Add an addon for setup details"
        self.sources = [
            {"name": "NullBeat · Max (Auto)", "detail": addon_hint + " · lossless upgrade when available", "on": bool(addon), "toggle": bool(addon), "supported": bool(addon)},
            {"name": "Apple Music (in, jp)", "detail": "Not available in TUI yet · FLAC · Lossless · Hi-Res · downloads allowed", "on": False, "toggle": False, "supported": False},
            {"name": "Unified", "detail": "Not available in TUI yet · Needs a lossless output · use a supported device", "on": False, "toggle": False, "supported": False},
            {"name": "JioSaavn", "detail": "Not available in TUI yet · May match the wrong version of a song", "on": False, "toggle": False, "supported": False},
            {"name": "YouTube Music", "detail": "Built-in · Lossy · Full catalogue · Radio", "on": True, "toggle": False, "supported": True},
        ]
        self._mini_timer = None

    def compose(self) -> ComposeResult:
        with Vertical(id="sources-box"):
            with Horizontal(id="sources-toolbar"):
                yield Static("Settings ▸ Sources", id="sources-title")
                yield Static("tried in this order", id="sources-order-note")
            yield DataTable(id="sources-table", cursor_type="row")
            yield Static("+ Add an addon  ·  Point BitChord at an add-on server you host or were given a link to", id="sources-add")
            yield Static("If a source has no track or cannot be reached, the next one is tried. Sources above YouTube can replace its recording with a better version.", id="sources-footnote")
            with Vertical(id="webdav-panel"):
                yield Static("WebDAV", id="webdav-title")
                yield Static("Connect a server under Sources · WebDAV is not available in TUI yet", id="webdav-detail")
            yield Static("Source controls here are a UI preview; playback continues using the existing configured add-on and YouTube Music flow.", id="sources-note")
            yield Static("", id="sources-player")
            yield Static("↑↓ move · shift+↑/↓ reorder · space toggle · a add addon · esc back", id="sources-hint")

    def on_mount(self) -> None:
        table = self.query_one("#sources-table", DataTable)
        table.add_column("SOURCE", width=max(20, int(self.size.width or 80) - 30))
        table.add_column("STATE", width=12)
        self._fill_sources()
        table.focus()
        self._refresh_mini_player()
        self._mini_timer = self.set_interval(0.25, self._refresh_mini_player)

    def on_resize(self, event) -> None:
        try:
            width = int(self.size.width or 80)
            height = int(self.size.height or 30)
            table = self.query_one("#sources-table", DataTable)
            columns = list(table.columns.values())
            if columns:
                columns[0].width = max(14, width - 30)
            table.styles.height = max(6, min(12, height - 17))
            if height < 28:
                self.query_one("#sources-footnote", Static).styles.height = 1
                self.query_one("#webdav-panel", Vertical).styles.height = 3
                self.query_one("#sources-note", Static).display = False
            else:
                self.query_one("#sources-footnote", Static).styles.height = 2
                self.query_one("#webdav-panel", Vertical).styles.height = 4
                self.query_one("#sources-note", Static).display = True
        except Exception:
            pass

    def _fill_sources(self) -> None:
        table = self.query_one("#sources-table", DataTable)
        table.clear()
        theme_name = getattr(self.app, "theme", "bitchord-mocha")
        accent = theme_mod.color(theme_name, "accent")
        bg = theme_mod.color(theme_name, "bg")
        dim = theme_mod.color(theme_name, "dim")
        track_color = theme_mod.color(theme_name, "track")
        for index, source in enumerate(self.sources, start=1):
            title_style = "bold" if source.get("on") and source.get("supported") else dim
            name = Text(f"{index}  {source['name']}\n", style=title_style)
            name.append(str(source["detail"]), style=dim)
            state = Text()
            if source["on"]:
                state.append(" ON ", style=f"bold {bg} on {accent}")
            else:
                state.append(" OFF ", style=f"bold {dim} on {track_color}")
            table.add_row(name, state, key=str(index - 1))

    def _refresh_mini_player(self) -> None:
        try:
            from .tui import _mini_player_text
            self.query_one("#sources-player", Static).update(_mini_player_text(self.app))
        except Exception:
            pass

    def _move_cursor(self, delta: int) -> None:
        table = self.query_one("#sources-table", DataTable)
        table.move_cursor(row=max(0, min(len(self.sources) - 1, table.cursor_row + delta)))

    def action_move_up(self) -> None:
        self._move_cursor(-1)

    def action_move_down(self) -> None:
        self._move_cursor(1)

    def _reorder(self, delta: int) -> None:
        table = self.query_one("#sources-table", DataTable)
        current = table.cursor_row
        target = max(0, min(len(self.sources) - 1, current + delta))
        if current == target:
            return
        if self.sources[current]["name"] == "YouTube Music" or self.sources[target]["name"] == "YouTube Music":
            self.query_one("#sources-note", Static).update("YouTube Music remains the final fallback source.")
            return
        self.sources[current], self.sources[target] = self.sources[target], self.sources[current]
        self._fill_sources()
        table.move_cursor(row=target)
        self.query_one("#sources-note", Static).update("Order changed for this screen; the playback source order is unchanged.")

    def action_reorder_up(self) -> None:
        self._reorder(-1)

    def action_reorder_down(self) -> None:
        self._reorder(1)

    def action_toggle_source(self) -> None:
        table = self.query_one("#sources-table", DataTable)
        source = self.sources[table.cursor_row]
        if not source["toggle"]:
            self.query_one("#sources-note", Static).update("This source is unsupported or always on in the current TUI backend.")
            return
        source["on"] = not source["on"]
        self._fill_sources()
        table.move_cursor(row=self.sources.index(source))
        self.query_one("#sources-note", Static).update("Display preference changed for this screen; playback configuration is unchanged.")

    def action_add_addon(self) -> None:
        self.query_one("#sources-note", Static).update("Manage add-ons with `bitchord addon add <url>`; no source configuration was changed.")

    def action_close(self) -> None:
        self.dismiss()
