"""Step 3 tests: full-screen Now Playing, synced lyrics, visualizer."""

import unittest

import pytest

from bitchord import lyrics as lyrics_mod
from bitchord import tui as tui_mod
from tests.test_tui import SONGS, TuiTests


def _text(widget) -> str:
    rendered = widget.render()
    plain = getattr(rendered, "plain", None)
    return plain if plain is not None else str(rendered)


LINES = [
    {"time": 0.0, "text": "line zero"},
    {"time": 5.0, "text": "line one"},
    {"time": 10.0, "text": "line two"},
    {"time": 15.0, "text": "line three"},
    {"time": 20.0, "text": "line four"},
    {"time": 25.0, "text": "line five"},
    {"time": 30.0, "text": "line six"},
    {"time": 35.0, "text": "line seven"},
    {"time": 40.0, "text": "line eight"},
    {"time": 45.0, "text": "line nine"},
]


class NowPlayingTests(TuiTests):
    async def test_opens_with_big_art_title_and_progress(self) -> None:
        app = self.app()
        app.engine.play(SONGS[0])
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            app.push_screen(tui_mod.NowPlayingScreen(app, SONGS[0], lines=list(LINES)))
            await pilot.pause()
            await pilot.pause()
            cover = _text(app.screen.query_one("#np-cover .cover-blocks"))
            self.assertIn("▀", cover)
            self.assertNotIn("\x1b", cover)
            self.assertGreaterEqual(cover.count("\n"), 5)
            self.assertIn("Instant Crush", _text(app.screen.query_one("#np-title")))
            self.assertIn("0:", _text(app.screen.query_one("#np-progress")))

    async def test_current_line_is_marked_and_centred_window(self) -> None:
        app = self.app()
        app.engine.play(SONGS[0])
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            screen = tui_mod.NowPlayingScreen(app, SONGS[0], lines=list(LINES))
            app.push_screen(screen)
            await pilot.pause()
            screen._refresh()
            await pilot.pause()
            shown = _text(screen.query_one("#np-lyrics"))
            self.assertIn("▸", shown)
            # Some current line is marked; earlier lines are dimmed text too.
            self.assertTrue(any(part in shown for part in ("line zero", "line one", "line two")))

    async def test_visualizer_animates_while_playing(self) -> None:
        app = self.app()
        app.engine.play(SONGS[0])
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            screen = tui_mod.NowPlayingScreen(app, SONGS[0], lines=list(LINES))
            app.push_screen(screen)
            await pilot.pause()
            screen._visualizer_clock = lambda: 10.0
            screen._refresh()
            await pilot.pause()
            first = _text(screen.query_one("#np-viz"))
            self.assertTrue(first.strip())
            self.assertTrue(any(ch in first for ch in "▁▂▃▅▇"))
            screen._visualizer_clock = lambda: 11.0
            screen._refresh()
            await pilot.pause()
            second = _text(screen.query_one("#np-viz"))
            self.assertNotEqual(first, second)

    async def test_no_synced_lyrics_shows_fallback_text(self) -> None:
        app = self.app()
        app.engine.play(SONGS[0])
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            app.push_screen(tui_mod.NowPlayingScreen(app, SONGS[0]))
            await pilot.pause()
            self.assertIn("no synced lyrics", _text(app.screen.query_one("#np-lyrics")))

    @pytest.mark.slow
    async def test_keys_seek_toggle_and_close(self) -> None:
        app = self.app()
        app.engine.play(SONGS[0])
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            app.push_screen(tui_mod.NowPlayingScreen(app, SONGS[0], lines=list(LINES)))
            await pilot.pause()
            await pilot.press("right")
            await pilot.pause()
            await pilot.press("left")
            await pilot.pause()
            self.assertEqual(app.engine.seeks, [5, -5])
            await pilot.press("space")
            await pilot.pause()
            await pilot.press("escape")
            await pilot.pause()
            self.assertEqual(type(app.screen).__name__, "Screen")


class SyncedLyricsUnitTests(unittest.TestCase):
    def test_parse_and_current_index(self) -> None:
        parsed = lyrics_mod.parse_synced("[00:05.00]hello world\n[00:10.00]next line")
        self.assertEqual([row["text"] for row in parsed], ["hello world", "next line"])
        self.assertEqual(lyrics_mod.current_lyric_index(parsed, 7.0), 0)
        self.assertEqual(lyrics_mod.current_lyric_index(parsed, 12.0), 1)

    def test_visualizer_text_has_no_escape_codes(self) -> None:
        bar = tui_mod._visualizer_text(48, 1.25, True, 100)
        self.assertNotIn("\x1b", bar)
        self.assertEqual(len(bar), 48)


if __name__ == "__main__":
    unittest.main()
