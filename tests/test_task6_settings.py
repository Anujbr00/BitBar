"""Task 6: settings 90% overlay, KEY column, footer hints, real rows only."""

import unittest

from bitchord.tui import BitChordApp, SettingsScreen, _SettingsTable
from tests.test_tui import FakeEngine


class SettingsLayoutTests(unittest.IsolatedAsyncioTestCase):
    async def test_settings_box_uses_full_screen_area(self) -> None:
        app = BitChordApp(
            search_fn=lambda *a, **k: [],
            home_fn=lambda n=8: ("", []),
            engine=FakeEngine(),
        )
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            app.push_screen(SettingsScreen())
            await pilot.pause()
            box = app.screen.query_one("#settings-box")
            term_w, term_h = app.size
            self.assertGreaterEqual(box.size.width, term_w - 6)
            self.assertGreaterEqual(box.size.height, term_h - 4)

    async def test_narrow_terminal_keeps_both_settings_panes_renderable(self) -> None:
        app = BitChordApp(
            search_fn=lambda *a, **k: [],
            home_fn=lambda n=8: ("", []),
            engine=FakeEngine(),
        )
        async with app.run_test(size=(68, 24)) as pilot:
            await pilot.pause()
            app.push_screen(SettingsScreen())
            await pilot.pause()
            screen = app.screen
            self.assertGreater(screen.query_one("#settings-cats").size.width, 0)
            self.assertGreater(screen.query_one("#settings-table").size.width, 0)
            self.assertGreater(screen.query_one("#settings-player").size.width, 0)

    async def test_keybinds_has_key_column_and_no_info_rows(self) -> None:
        app = BitChordApp(
            search_fn=lambda *a, **k: [],
            home_fn=lambda n=8: ("", []),
            engine=FakeEngine(),
        )
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            scr = SettingsScreen()
            app.push_screen(scr)
            await pilot.pause()
            scr._cat = "Keybinds"
            scr._fill_table()
            await pilot.pause()
            table = scr.query_one("#settings-table")
            cols = [c.label.plain if hasattr(c.label, "plain") else str(c.label) for c in table.columns.values()]
            self.assertEqual(cols, ["OPTION", "ACTION", "KEY"])
            # No info rows => no skip rows => every row selectable
            self.assertEqual(getattr(table, "skip_rows", set()), set())


class KeybindRowOrderTests(unittest.TestCase):
    def test_reset_keys_instruction_is_not_selectable(self) -> None:
        scr = SettingsScreen()
        scr._cat = "Keybinds"
        rows = scr._rows_for("Keybinds")
        self.assertTrue(all(row[3] == "keybind" for row in rows))
        self.assertFalse(any(row[0] == "reset_keys_row" for row in rows))

    def test_first_row_is_real_keybind(self) -> None:
        scr = SettingsScreen()
        scr._cat = "Keybinds"
        rows = scr._rows_for("Keybinds")
        self.assertEqual(rows[0][3], "keybind")


if __name__ == "__main__":
    unittest.main()
