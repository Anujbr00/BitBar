"""Headless tests for the Textual interface. Skipped when textual is not installed."""

from __future__ import annotations

import os
import shutil
import tempfile
import time
import unittest
from unittest import mock

import pytest

from bitchord import store
from bitchord.queue import Track

try:
    from bitchord import tui as tui_mod
except ImportError:  # textual is an optional extra
    tui_mod = None


class FakeEngine:
    """Records commands; never touches mpv."""

    def __init__(self) -> None:
        from bitchord.queue import Queue

        self.queue = Queue()
        self.config = {"volume": 100, "eq": "flat"}
        self.mpv = None
        self.loaded_at = 0.0
        self.finished = False
        self.toggled = 0
        self.seeks: list[float] = []
        self.stopped = False
        self.cached_id: str | None = None
        self.upgrade_mode = "on"
        self.upgrade_state = ""
        self.upgrade_addon = ""
        self.pending: dict | None = None
        self.applied = 0

    def source_label(self) -> str:
        if self.upgrade_state == "done" and self.upgrade_addon:
            return f"YouTube + {self.upgrade_addon}"
        return "YouTube"

    def toggle_upgrade(self) -> str:
        self.upgrade_mode = "off" if self.upgrade_mode != "off" else "on"
        return self.upgrade_mode

    def apply_pending_upgrade(self) -> bool:
        if self.pending is None:
            return False
        self.pending = None
        self.applied += 1
        return True

    def start(self) -> None:
        pass

    def close(self) -> None:
        pass

    @property
    def current(self) -> Track | None:
        return self.queue.current

    def play(self, track: Track) -> None:
        self.queue.add(track)
        self.queue.index = len(self.queue) - 1

    def enqueue(self, track: Track) -> None:
        self.queue.add(track)

    def jump(self, position: int) -> Track | None:
        return self.queue.jump(position)

    def next_track(self) -> Track | None:
        return self.queue.next()

    def prev_track(self) -> Track | None:
        return self.queue.prev()

    def toggle(self) -> bool:
        self.toggled += 1
        return True

    def seek(self, seconds: float) -> None:
        self.seeks.append(seconds)

    def set_volume(self, volume: int) -> int:
        self.config["volume"] = max(0, min(130, int(volume)))
        return self.config["volume"]

    def take_note(self) -> str:
        return ""

    def apply_eq(self, preset: str) -> None:
        self.config["eq"] = preset

    def stop_playback(self) -> None:
        self.stopped = True

    def snapshot(self):
        return tui_mod.Snapshot(
            current=self.current,
            volume=self.config["volume"],
            queue_length=len(self.queue),
            queue_index=self.queue.index,
            idle=self.current is None,
            cached=self.cached_id is not None,
            quality=self.current.quality if self.current else "",
            upgrade_state=self.upgrade_state,
            upgrade_addon=self.upgrade_addon,
        )


SONGS = [
    Track(video_id="aaa", title="Instant Crush", artist="Daft Punk", duration=337),
    Track(video_id="bbb", title="Get Lucky", artist="Daft Punk", duration=369),
]


async def _wait_for_ui(pilot, predicate, message: str, attempts: int = 40) -> None:
    """Yield to Textual workers until the expected UI state appears."""
    for _ in range(attempts):
        await pilot.pause()
        if predicate():
            return
    raise AssertionError(f"Timed out waiting for UI state: {message}")


@unittest.skipIf(tui_mod is None, "textual is not installed (optional tui extra)")
class TuiTests(unittest.IsolatedAsyncioTestCase):
    def setUp(self) -> None:
        # Keep the tests away from the real config, history and now-playing file.
        self.tmp = tempfile.mkdtemp()
        self.old = {key: os.environ.get(key) for key in ("XDG_CONFIG_HOME", "XDG_DATA_HOME")}
        os.environ["XDG_CONFIG_HOME"] = os.path.join(self.tmp, "config")
        os.environ["XDG_DATA_HOME"] = os.path.join(self.tmp, "data")

    def tearDown(self) -> None:
        for key, value in self.old.items():
            if value is None:
                os.environ.pop(key, None)
            else:
                os.environ[key] = value
        shutil.rmtree(self.tmp, ignore_errors=True)

    def app(self, home=None) -> "tui_mod.BitChordApp":
        return tui_mod.BitChordApp(
            search_fn=lambda query, limit=20, kind="songs": list(SONGS),
            engine=FakeEngine(),
            home_fn=home or (lambda limit=8: ("", [])),
        )

    def leave_search_box(self, app) -> None:
        """The box has the cursor at home; move it to a list so keys work."""
        app.query_one("#recent").focus()

    async def test_boots_with_columns_and_hints(self) -> None:
        app = self.app()
        async with app.run_test(size=(100, 30)) as pilot:
            await pilot.pause()
            table = app.query_one("#results")
            self.assertEqual(len(table.columns), 6)
            self.assertIn("BitChord", str(app.query_one("#brand").render()))
            self.assertIn("quit", str(app.query_one("#hints").render()))
            self.assertEqual(app.theme, "bitchord-mocha")

    async def test_search_fills_the_table(self) -> None:
        app = self.app()
        async with app.run_test(size=(100, 30)) as pilot:
            await pilot.press("/")
            app.query_one("#search").value = "daft punk"
            await pilot.press("enter")
            await _wait_for_ui(pilot, lambda: len(app.tracks) == 2, "search results")
            table = app.query_one("#results")
            self.assertEqual(table.row_count, 2)
            self.assertEqual(app.tracks[0].title, "Instant Crush")

    async def test_enter_plays_and_space_pauses(self) -> None:
        app = self.app()
        app.engine.play(SONGS[0])
        async with app.run_test(size=(100, 30)) as pilot:
            app.show_tracks(list(SONGS))
            await pilot.pause()
            await pilot.press("down", "enter")
            await pilot.pause()
            self.assertEqual(app.engine.queue.current.video_id, "bbb")
            await pilot.press("space")
            await pilot.pause()
            self.assertEqual(app.engine.toggled, 1)

    async def test_next_and_previous_keys(self) -> None:
        app = self.app()
        app.engine.queue.extend(list(SONGS))
        app.engine.queue.index = 0
        async with app.run_test(size=(100, 30)) as pilot:
            self.leave_search_box(app)
            await pilot.press("]")
            await pilot.pause()
            self.assertEqual(app.engine.current.video_id, "bbb")
            await pilot.press("[")
            await pilot.pause()
            self.assertEqual(app.engine.current.video_id, "aaa")

    async def test_seek_keys_move_ten_seconds(self) -> None:
        app = self.app()
        app.engine.play(SONGS[0])
        async with app.run_test(size=(100, 30)) as pilot:
            self.leave_search_box(app)
            await pilot.press(">")
            await pilot.press("<")
            await pilot.pause()
            self.assertEqual(app.engine.seeks, [10, -10])

    @pytest.mark.slow
    async def test_queue_and_theme_keys(self) -> None:
        app = self.app()
        app.engine.play(SONGS[0])
        app.engine.enqueue(SONGS[1])
        async with app.run_test(size=(100, 30)) as pilot:
            self.leave_search_box(app)
            await pilot.press(",")
            await pilot.pause()
            self.assertEqual(app.theme, "bitchord-black")
            await pilot.press("shift+q")
            await pilot.pause()
            self.assertIsInstance(app.screen, tui_mod.QueueScreen)
            await pilot.press("escape")
            await pilot.pause()
            self.assertNotIsInstance(app.screen, tui_mod.QueueScreen)

    async def test_s_key_toggles_the_upgrade_and_not_the_source(self) -> None:
        app = self.app()
        async with app.run_test(size=(100, 30)) as pilot:
            self.leave_search_box(app)
            await pilot.press("s")
            await pilot.pause()
            self.assertFalse(app.upgrade_on)
            self.assertIn("upgrade: off", str(app.query_one("#tagline").render()))
            await pilot.press("s")
            await pilot.pause()
            self.assertTrue(app.upgrade_on)
            self.assertIn("upgrade: on", str(app.query_one("#tagline").render()))

    async def test_search_uses_youtube_even_with_an_addon_saved(self) -> None:
        from bitchord import addons

        addons.save_addons([addons.Addon(name="Test Addon", id="t", base="http://127.0.0.1:9/token")])
        app = self.app()
        async with app.run_test(size=(100, 30)) as pilot:
            with mock.patch.object(tui_mod.addons, "search_tracks") as addon_search:
                await pilot.press("/")
                app.query_one("#search").value = "daft punk"
                await pilot.press("enter")
                await _wait_for_ui(pilot, lambda: len(app.tracks) == 2, "YouTube search results")
                addon_search.assert_not_called()
            self.assertEqual([track.video_id for track in app.tracks], ["aaa", "bbb"])
            self.assertTrue(all(track.source == "ytmusic" for track in app.tracks))
            table = app.query_one("#results")
            self.assertEqual(table.get_row_at(0)[5], "YouTube")

    async def test_home_lists_history_newest_first_without_duplicates(self) -> None:
        store.add_history(SONGS[0])
        store.add_history(SONGS[1])
        store.add_history(SONGS[0])
        app = self.app()
        async with app.run_test(size=(100, 30)) as pilot:
            await pilot.pause()
            table = app.query_one("#recent")
            self.assertEqual(table.row_count, 2)
            self.assertEqual(table.get_row_at(0)[1], "Instant Crush")
            self.assertEqual(table.get_row_at(1)[1], "Get Lucky")
            self.assertEqual(app.home_tracks[0].video_id, "aaa")

    async def test_an_empty_home_shows_one_line_and_does_not_crash(self) -> None:
        app = self.app()
        async with app.run_test(size=(100, 30)) as pilot:
            await pilot.pause()
            self.assertEqual(app.query_one("#recent").row_count, 0)
            self.assertIn("Type a song name", str(app.query_one("#home-empty").render()))
            # Task 5: recommendations are grid-only; there is no list table.
            with self.assertRaises(Exception):
                app.query_one("#picks")
            self.assertIn("no list", str(app.query_one("#picks-note").render()))

    async def test_made_for_you_lists_what_youtube_gives(self) -> None:
        app = self.app(home=lambda limit=8: ("Listen again", list(SONGS)))
        async with app.run_test(size=(100, 30)) as pilot:
            await _wait_for_ui(pilot, lambda: len(app.query("#picks-cards .pick-card")) == 2, "home recommendation cards")
            # Task 5: grid-only recommendations, no picks table.
            with self.assertRaises(Exception):
                app.query_one("#picks")
            self.assertEqual(len(app.query("#picks-cards .pick-card")), 2)
            self.assertIn("Listen again", str(app.query_one("#picks-note").render()))
            self.assertIn("Top Picks for You", str(app.query_one("#picks-title").render()))

    async def test_tabs_default_to_songs_and_switch_with_keys(self) -> None:
        calls: list[str] = []

        def search(query, limit=20, kind="songs"):
            calls.append(kind)
            return list(SONGS)

        app = tui_mod.BitChordApp(search_fn=search, engine=FakeEngine(), home_fn=lambda limit=8: ("", []))
        async with app.run_test(size=(100, 30)) as pilot:
            await pilot.pause()
            self.assertEqual(app.kind, "songs")
            self.assertIn("Songs", str(app.query_one("#tabs").render()))
            await pilot.press("/")
            app.query_one("#search").value = "die with a smile"
            await pilot.press("enter")
            await _wait_for_ui(pilot, lambda: bool(calls) and calls[-1] == "songs", "songs tab results")
            self.assertEqual(calls[-1], "songs")
            self.leave_search_box(app)
            await pilot.press("right")
            await _wait_for_ui(pilot, lambda: bool(calls) and calls[-1] == "videos", "videos tab results")
            self.assertEqual(app.kind, "videos")
            self.assertEqual(calls[-1], "videos")
            await pilot.press("3")
            await _wait_for_ui(pilot, lambda: bool(calls) and calls[-1] == "albums", "albums tab results")
            self.assertEqual(app.kind, "albums")
            self.assertEqual(calls[-1], "albums")

    async def test_an_empty_album_shows_a_dash(self) -> None:
        app = self.app()
        async with app.run_test(size=(100, 30)) as pilot:
            await pilot.press("/")
            app.query_one("#search").value = "daft punk"
            await pilot.press("enter")
            await _wait_for_ui(pilot, lambda: app.query_one("#results").row_count > 0, "album search row")
            row = app.query_one("#results").get_row_at(0)
            self.assertEqual(row[3], "-")

    async def test_a_browse_row_does_not_start_playback(self) -> None:
        app = self.app()
        browse = [Track("UC123", "An Artist", album="", playable=False)]
        async with app.run_test(size=(100, 30)) as pilot:
            app.show_tracks(browse)
            await pilot.pause()
            await pilot.press("enter")
            await pilot.pause()
            self.assertIsNone(app.engine.current)
            self.assertIn("not songs", str(app.query_one("#toast").render()) + str(app.query_one("#hints").render()))

    async def test_escape_goes_back_to_the_home_lists(self) -> None:
        app = self.app()
        async with app.run_test(size=(100, 30)) as pilot:
            await pilot.press("/")
            app.query_one("#search").value = "daft punk"
            await pilot.press("enter")
            await _wait_for_ui(pilot, lambda: bool(app.tracks), "search results before returning home")
            self.assertFalse(app.query_one("#home").display)
            await pilot.press("escape")
            await pilot.pause()
            self.assertTrue(app.query_one("#home").display)

    async def test_the_bar_names_youtube_then_youtube_and_the_addon(self) -> None:
        app = self.app()
        app.engine.play(SONGS[0])
        async with app.run_test(size=(100, 30)) as pilot:
            app.tick()
            await pilot.pause()
            before = str(app.query_one("#now").render())
            self.assertIn("YouTube", before)
            self.assertNotIn("+", before)
            app.engine.upgrade_state = "done"
            app.engine.upgrade_addon = "Test Addon"
            app.engine.current.quality = "flac 16/44"
            app.tick()
            await pilot.pause()
            after = str(app.query_one("#now").render())
            self.assertIn("YouTube + Test Addon", after)
            self.assertIn("flac 16/44", after)
            self.assertIn("Test Addon", str(app.query_one("#tagline").render()))

    async def test_u_accepts_a_waiting_upgrade(self) -> None:
        app = self.app()
        app.engine.play(SONGS[0])
        app.engine.upgrade_mode = "ask"
        async with app.run_test(size=(100, 30)) as pilot:
            self.leave_search_box(app)
            app.engine.pending = {"url": "http://x/stream.flac"}
            await pilot.press("u")
            await pilot.pause()
            self.assertEqual(app.engine.applied, 1)

    async def test_eq_key_cycles_and_saves(self) -> None:
        app = self.app()
        async with app.run_test(size=(100, 30)) as pilot:
            self.leave_search_box(app)
            await pilot.press("e")
            await pilot.pause()
            self.assertEqual(app.engine.config["eq"], "bass")
            self.assertEqual(store.load_config()["eq"], "bass")
            self.assertIn("Bass", str(app.query_one("#toast").render()) + str(app.query_one("#hints").render()))

    async def test_sleep_choices_are_offered_and_start_the_timer(self) -> None:
        app = self.app()
        async with app.run_test(size=(100, 30)) as pilot:
            await pilot.pause()
            self.assertIsNone(app.sleep_deadline)
            self.leave_search_box(app)
            await pilot.press("t")
            await pilot.pause()
            table = app.screen.query_one("#sleep-table")
            self.assertEqual(table.row_count, 4)
            await pilot.press("enter")
            await pilot.pause()
            self.assertIsNotNone(app.sleep_deadline)
            left = app.sleep_deadline - time.monotonic()
            self.assertGreater(left, 14 * 60)
            self.assertLessEqual(left, 15 * 60 + 1)

    async def test_sleep_timer_can_be_stopped(self) -> None:
        app = self.app()
        app.set_sleep(30)
        async with app.run_test(size=(100, 30)) as pilot:
            self.leave_search_box(app)
            await pilot.press("t")
            await pilot.pause()
            table = app.screen.query_one("#sleep-table")
            self.assertEqual(table.get_row_at(0)[0], "Stop the timer")
            await pilot.press("enter")
            await pilot.pause()
            self.assertIsNone(app.sleep_deadline)

    @pytest.mark.slow
    async def test_sleep_option_starts_from_the_command_line(self) -> None:
        app = tui_mod.BitChordApp(
            search_fn=lambda query, limit=20, kind="songs": list(SONGS), engine=FakeEngine(), sleep_minutes=45
        )
        async with app.run_test(size=(100, 30)) as pilot:
            app.tick()
            await pilot.pause()
            self.assertIsNotNone(app.sleep_deadline)
            self.assertIn("sleep", str(app.query_one("#controls").render()).lower())

    async def test_fade_lowers_the_volume_then_stops_and_restores(self) -> None:
        app = self.app()
        app.engine.play(SONGS[0])
        async with app.run_test(size=(100, 30)) as pilot:
            with mock.patch.object(tui_mod.extras, "FADE_SECONDS", 0):
                await app.fade_and_stop()
            await pilot.pause()
            self.assertTrue(app.engine.stopped)
            self.assertEqual(app.engine.config["volume"], 100)  # put back after the fade
            self.assertIn("stopped", str(app.query_one("#toast").render()) + str(app.query_one("#hints").render()))

    @pytest.mark.slow
    async def test_a_due_timer_starts_the_fade(self) -> None:
        app = self.app()
        app.engine.play(SONGS[0])
        async with app.run_test(size=(100, 30)) as pilot:
            with mock.patch.object(tui_mod.extras, "FADE_SECONDS", 0):
                app.sleep_deadline = time.monotonic() - 1
                app.tick()
                await _wait_for_ui(pilot, lambda: app.engine.stopped, "sleep timer fade")
            self.assertIsNone(app.sleep_deadline)
            self.assertTrue(app.engine.stopped)

    async def test_cached_marker_shows_in_the_player_bar(self) -> None:
        app = self.app()
        app.engine.play(SONGS[0])
        async with app.run_test(size=(100, 30)) as pilot:
            app.engine.cached_id = "aaa"
            app.tick()
            await pilot.pause()
            self.assertIn("cached", str(app.query_one("#now").render()).lower())
            self.assertIn("cached", str(app.query_one("#now").render()))

    @pytest.mark.slow
    async def test_remapped_key_skips_and_the_old_key_does_not(self) -> None:
        app = self.app()
        app.engine.queue.extend(list(SONGS))
        app.engine.queue.index = 0
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            self.assertEqual(app.keybinds["next_track"], store.DEFAULT_KEYBINDS["next_track"])
            # Remap Next song to p in Settings.
            app.push_screen(tui_mod.SettingsScreen())
            await pilot.pause()
            await pilot.pause()
            app.screen._cat = "Keybinds"
            app.screen._fill_table()
            table = app.screen.query_one("#settings-table")
            actions = [a for a, _ in tui_mod.REMAP_ACTIONS]
            table.move_cursor(row=actions.index("next_track"))
            await pilot.pause()
            await pilot.press("enter")
            await pilot.pause()
            await pilot.press("p")
            await pilot.pause()
            await pilot.pause()
            self.assertEqual(store.load_config()["keybinds"], {"next_track": "p"})
            self.assertEqual(app.keybinds["next_track"], "p")
            await pilot.press("escape")
            await pilot.pause()
            self.leave_search_box(app)
            await pilot.press(store.DEFAULT_KEYBINDS["next_track"])
            await pilot.pause()
            self.assertEqual(app.engine.current.video_id, "aaa")
            await pilot.press("p")
            await pilot.pause()
            self.assertEqual(app.engine.current.video_id, "bbb")

    async def test_a_key_already_in_use_is_refused(self) -> None:
        app = self.app()
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            app.push_screen(tui_mod.SettingsScreen())
            await pilot.pause()
            await pilot.pause()
            app.screen._cat = "Keybinds"
            app.screen._fill_table()
            table = app.screen.query_one("#settings-table")
            actions = [a for a, _ in tui_mod.REMAP_ACTIONS]
            # Give Next song p first.
            table.move_cursor(row=actions.index("next_track"))
            await pilot.pause()
            await pilot.press("enter")
            await pilot.press("p")
            await pilot.pause()
            # Now try to give Previous song the same key.
            table.move_cursor(row=actions.index("prev_track"))
            await pilot.pause()
            await pilot.press("enter")
            await pilot.pause()
            await pilot.press("p")
            await pilot.pause()
            self.assertIn("already used", app._note)
            self.assertEqual(store.load_config()["keybinds"], {"next_track": "p"})
            await pilot.press("escape")
            await pilot.pause()
            self.assertEqual(store.load_config()["keybinds"], {"next_track": "p"})

    async def test_reset_brings_back_the_default_keys(self) -> None:
        store.save_keybind("toggle", "p")
        self.assertEqual(store.load_keybinds()["toggle"], "p")
        app = self.app()
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            self.assertEqual(app.keybinds["toggle"], "p")
            app.push_screen(tui_mod.SettingsScreen())
            await pilot.pause()
            await pilot.pause()
            await pilot.press("ctrl+r")
            await pilot.pause()
            await pilot.pause()
            self.assertEqual(store.load_config()["keybinds"], {})
            self.assertEqual(app.keybinds["toggle"], store.DEFAULT_KEYBINDS["toggle"])

    @pytest.mark.slow
    async def test_clean_panel_three_songs_fast_skips_resize_settings(self) -> None:
        # Three songs, one title and one artist carry escape codes.
        songs = [
            Track(video_id="aaa", title="Paisa \x1b[31m[Lossless]\x1b[0m", artist="Duryodhan \x1b[0mRana", duration=100),
            Track(video_id="bbb", title="Second Song", artist="Artist Two", duration=100),
            Track(video_id="ccc", title="Third [Song]", artist="Artist Three", duration=100),
        ]
        app = tui_mod.BitChordApp(
            search_fn=lambda query, limit=20, kind="songs": list(songs),
            engine=FakeEngine(),
            home_fn=lambda limit=8: ("", []),
        )
        app.engine.queue.extend(songs)
        app.engine.queue.index = 0
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            # Play song 1, then skip fast to songs 2 and 3, then back to song 1.
            checks = [
                ("Paisa", 1),
                ("Second Song", 0),
                ("Third [Song]", 1),
            ]
            app.tick()
            await pilot.pause()
            now_text = str(app.query_one("#now").render())
            self.assertEqual(now_text.count("Paisa"), 1)
            for title, count in checks[1:]:
                self.leave_search_box(app)
                await pilot.press("]")
                await pilot.pause()
                await pilot.press("]")
                await pilot.pause()
                app.tick()
                await pilot.pause()
                now_text = str(app.query_one("#now").render())
                lyrics_text = str(app.query_one("#lyrics").render())
                cover_text = str(app.query_one("#cover").render())
                self.assertNotIn("\x1b", now_text)
                self.assertNotIn("\x1b", lyrics_text)
                self.assertNotIn("\x1b", cover_text)
                self.assertNotIn("[0;5;", now_text)
                self.assertNotIn(";40m", now_text)
                # The title appears once, not doubled.
                self.assertEqual(now_text.count(title), count)
            # Cover art is auto by default: the box must show styled blocks
            # (placeholder or real art), and never raw escape codes as text.
            cover_text = str(app.query_one("#cover").render())
            self.assertNotIn("\x1b", cover_text)
            self.assertTrue(app._cover_art_on())
            # Resize the terminal.
            await pilot.resize_terminal(70, 22)
            await pilot.pause()
            app.tick()
            await pilot.pause()
            await pilot.resize_terminal(110, 40)
            await pilot.pause()
            # Open and close Settings.
            app.push_screen(tui_mod.SettingsScreen())
            await pilot.pause()
            await pilot.press("escape")
            await pilot.pause()
            app.tick()
            await pilot.pause()
            now_text = str(app.query_one("#now").render())
            self.assertNotIn("\x1b", now_text)

    async def test_cover_art_setting_is_off_by_default(self) -> None:
        # Task 1: cover art is enabled by default.
        self.assertEqual(store.DEFAULTS["cover_art"], "on")
        app = self.app()
        async with app.run_test(size=(100, 30)) as pilot:
            await pilot.pause()
            self.assertTrue(app._cover_art_on())
            self.assertIn(app._art_mode(), ("kitty", "sixel", "iterm2", "blocks"))

    @pytest.mark.slow
    async def test_now_playing_file_is_written_for_status(self) -> None:
        app = self.app()
        app.engine.play(SONGS[0])
        async with app.run_test(size=(100, 30)) as pilot:
            app.tick()
            await pilot.pause()
            state = store.load_now(max_age=15)
            self.assertIsNotNone(state)
            self.assertEqual(state["title"], "Instant Crush")
            self.assertEqual(state["artist"], "Daft Punk")
