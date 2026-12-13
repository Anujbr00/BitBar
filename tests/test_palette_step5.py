"""Step 5: Ctrl+K palette items, fuzzy filter, Esc close."""
import asyncio
import unittest
from tests.test_tui import FakeEngine, SONGS
from bitchord.tui import BitChordApp, CommandPaletteScreen


def _app():
    return BitChordApp(search_fn=lambda *a, **k: [], home_fn=lambda n=8: ("", []), engine=FakeEngine())


class PaletteTests(unittest.IsolatedAsyncioTestCase):
    async def test_ctrl_k_opens_and_lists_actions(self):
        app = _app()
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.press("ctrl+k")
            await pilot.pause()
            self.assertIsInstance(app.screen, CommandPaletteScreen)
            items = app.screen._build_items()
            labels = [x[0] for x in items]
            for want in ("Home", "Library", "Play / Pause", "Next track", "Previous track",
                         "Now playing and lyrics", "Queue", "Like current", "Add to queue",
                         "Search", "Shuffle queue", "Repeat", "Volume up"):
                self.assertIn(want, labels)
            shown = [x[0] for x in app.screen._shown]
            self.assertIn("Home", shown)

    async def test_fuzzy_filter_and_escape_closes(self):
        app = _app()
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.press("ctrl+k")
            await pilot.pause()
            app.screen._refresh("vol")
            labels = [x[0] for x in app.screen._shown]
            self.assertTrue(any("Volume" in x for x in labels))
            await pilot.press("escape")
            await pilot.pause()
            self.assertNotIsInstance(app.screen, CommandPaletteScreen)


if __name__ == "__main__":
    unittest.main()
