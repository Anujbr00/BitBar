"""Reference Sources screen and presentation-only controls."""

import os
import shutil
import tempfile
import unittest

from bitchord import store
from bitchord.tui import BitChordApp, SettingsScreen, SourcesScreen
from tests.test_tui import FakeEngine


class SourcesScreenTests(unittest.IsolatedAsyncioTestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp()
        self.old = {key: os.environ.get(key) for key in ("XDG_CONFIG_HOME", "XDG_DATA_HOME")}
        os.environ["XDG_CONFIG_HOME"] = os.path.join(self.tmp, "config")
        os.environ["XDG_DATA_HOME"] = os.path.join(self.tmp, "data")

    def tearDown(self):
        for key, value in self.old.items():
            if value is None:
                os.environ.pop(key, None)
            else:
                os.environ[key] = value
        shutil.rmtree(self.tmp, ignore_errors=True)

    def app(self):
        return BitChordApp(search_fn=lambda *a, **k: [], home_fn=lambda n=8: ("", []), engine=FakeEngine())

    async def test_reference_sources_and_footer_render(self):
        app = self.app()
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            screen = SourcesScreen()
            app.push_screen(screen)
            await pilot.pause()
            table = screen.query_one("#sources-table")
            self.assertEqual(table.row_count, 5)
            names = [source["name"] for source in screen.sources]
            self.assertEqual(names, [
                "NullBeat · Max (Auto)", "Apple Music (in, jp)", "Unified",
                "JioSaavn", "YouTube Music",
            ])
            self.assertTrue(screen.sources[-1]["on"])
            self.assertIn("tried in this order", str(screen.query_one("#sources-order-note").render()))
            self.assertIn("WebDAV", str(screen.query_one("#webdav-title").render()))
            self.assertIn("space toggle", str(screen.query_one("#sources-hint").render()))

    async def test_display_toggle_and_reorder_do_not_change_backend_config(self):
        store.set_config("addon", "NullBeat · Max")
        app = self.app()
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            screen = SourcesScreen()
            app.push_screen(screen)
            await pilot.pause()
            await pilot.press("space")
            await pilot.pause()
            self.assertFalse(screen.sources[0]["on"])
            self.assertEqual(store.load_config()["addon"], "NullBeat · Max")
            await pilot.press("shift+down")
            await pilot.pause()
            self.assertEqual(screen.sources[0]["name"], "Apple Music (in, jp)")
            self.assertEqual(screen.sources[-1]["name"], "YouTube Music")
            self.assertEqual(store.load_config()["addon"], "NullBeat · Max")

    async def test_narrow_terminal_keeps_sources_and_footer_usable(self):
        app = self.app()
        async with app.run_test(size=(68, 24)) as pilot:
            await pilot.pause()
            screen = SourcesScreen()
            app.push_screen(screen)
            await pilot.pause()
            self.assertEqual(screen.query_one("#sources-table").row_count, 5)
            self.assertGreater(screen.query_one("#sources-player").size.width, 0)
            self.assertGreater(screen.query_one("#sources-hint").size.width, 0)

    async def test_settings_sources_page_opens_the_screen(self):
        app = self.app()
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            settings = SettingsScreen()
            app.push_screen(settings)
            await pilot.pause()
            settings._cat = "Sources"
            settings._fill_table()
            settings.query_one("#settings-table").focus()
            await pilot.press("enter")
            await pilot.pause()
            self.assertIsInstance(app.screen, SourcesScreen)


if __name__ == "__main__":
    unittest.main()
