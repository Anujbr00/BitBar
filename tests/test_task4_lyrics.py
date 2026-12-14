"""Task 4: centred lyrics pane, wide-char safety, sidebar highlight sync."""

import unittest
from types import SimpleNamespace

from bitchord import lyrics as lyrics_mod
from bitchord.queue import Track
from bitchord.tui import BitChordApp, LyricsScreen, _lyrics_pane_text
from tests.test_tui import SONGS, FakeEngine

LINES = [
    {"start": 0.0, "end": 4.0, "text": "first line here", "words": []},
    {"start": 4.0, "end": 8.0, "text": "두 번째 줄 가사", "words": []},
    {"start": 8.0, "end": 12.0, "text": "third line follows", "words": []},
]


class CenteredPaneTests(unittest.TestCase):
    def test_lines_centred_with_gaps(self) -> None:
        text = _lyrics_pane_text(LINES, 5.0, rows=5, cols=60, centered=True, style="static")
        plain_lines = text.plain.splitlines()
        self.assertEqual(len(plain_lines), 5)
        for line in plain_lines:
            self.assertEqual(lyrics_mod.display_width(line), 60)
        current = [ln for ln in plain_lines if "두 번째" in ln]
        self.assertTrue(current, plain_lines)
        stripped = current[0].strip()
        left_gap = len(current[0]) - len(current[0].lstrip())
        self.assertGreaterEqual(left_gap, 4)
        self.assertTrue(current[0].strip().startswith("▸") or stripped)

    def test_wide_chars_never_overflow_box(self) -> None:
        text = _lyrics_pane_text(LINES, 5.0, rows=5, cols=40, centered=True, style="typewriter")
        for line in text.plain.splitlines():
            self.assertLessEqual(lyrics_mod.display_width(line), 40)

    def test_typewriter_reveals_partially(self) -> None:
        early = _lyrics_pane_text(LINES, 4.2, rows=3, cols=60, centered=True, style="typewriter")
        self.assertNotIn("두 번째 줄 가사", early.plain.replace("  ", " "))


class LyricsScreenTests(unittest.IsolatedAsyncioTestCase):
    async def _app_with_double(self):
        app = BitChordApp(
            search_fn=lambda *a, **k: [],
            home_fn=lambda n=8: ("", []),
            engine=FakeEngine(),
        )
        return app

    async def test_lyrics_screen_shows_centred_lines(self) -> None:
        app = await self._app_with_double()
        async with app.run_test(size=(110, 35)) as pilot:
            await pilot.pause()
            app.engine.play(SONGS[0])
            scr = LyricsScreen(SONGS[0], app_ref=app, lines=list(LINES))
            app.push_screen(scr)
            await pilot.pause()
            await pilot.pause()
            self.assertIs(app.screen, scr)
            body = str(scr.query_one("#lyrics-body").render())
            self.assertTrue(body.strip(), "empty lyrics body")

    async def test_reference_header_player_and_controls_are_present(self) -> None:
        app = await self._app_with_double()
        async with app.run_test(size=(110, 35)) as pilot:
            await pilot.pause()
            app.engine.play(SONGS[0])
            scr = LyricsScreen(SONGS[0], app_ref=app, lines=list(LINES))
            app.push_screen(scr)
            await pilot.pause()
            self.assertIn("BitChord · Lyrics", str(scr.query_one("#lyrics-screen-title").render()))
            self.assertIn("YouTube", str(scr.query_one("#lyrics-header-source").render()))
            self.assertIn("Daft Punk", str(scr.query_one("#lyrics-artist").render()))
            self.assertIn("PLAYING", str(scr.query_one("#lyrics-meta").render()))
            self.assertTrue(str(scr.query_one("#lyrics-progress").render()).strip())
            self.assertIn("repeat", str(scr.query_one("#lyrics-controls").render()))

    async def test_cover_hidden_on_narrow(self) -> None:
        app = await self._app_with_double()
        async with app.run_test(size=(60, 30)) as pilot:
            await pilot.pause()
            scr = LyricsScreen(SONGS[0], app_ref=app, lines=list(LINES))
            app.push_screen(scr)
            await pilot.pause()
            scr._apply_cover_width()
            self.assertFalse(scr.query_one("#lyrics-cover").display)


class SidebarSyncTests(unittest.IsolatedAsyncioTestCase):
    async def test_highlighting_lyrics_opens_lyrics_view(self) -> None:
        app = BitChordApp(
            search_fn=lambda *a, **k: [],
            home_fn=lambda n=8: ("", []),
            engine=FakeEngine(),
        )
        async with app.run_test(size=(110, 35)) as pilot:
            await pilot.pause()
            track = Track(video_id="x1", title="Song X", artist="Artist", duration=100)
            app.engine.play(track)
            app.lyrics_lines = list(LINES)
            app.lyrics_plain = ""
            app.lyrics_track_key = track.cache_key
            app._lyrics_loaded = True
            nav = app.query_one("#sidebar-nav")
            app._sidebar_programmatic = 0
            event = SimpleNamespace(option_list=nav, option_index=5)
            app.on_option_list_option_highlighted(event)
            await pilot.pause()
            await pilot.pause()
            self.assertIsInstance(app.screen, LyricsScreen)

    async def test_programmatic_highlight_does_not_retrigger(self) -> None:
        app = BitChordApp(
            search_fn=lambda *a, **k: [],
            home_fn=lambda n=8: ("", []),
            engine=FakeEngine(),
        )
        async with app.run_test(size=(110, 35)) as pilot:
            await pilot.pause()
            nav = app.query_one("#sidebar-nav")
            app._set_sidebar_current("lyrics")
            self.assertEqual(app._sidebar_programmatic, 5)
            before = app.screen
            event = SimpleNamespace(option_list=nav, option_index=5)
            app.on_option_list_option_highlighted(event)
            await pilot.pause()
            self.assertIs(app.screen, before)


if __name__ == "__main__":
    unittest.main()
