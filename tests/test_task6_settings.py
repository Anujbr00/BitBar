"""Task 6: settings 90% overlay, KEY column, footer hints, real rows only."""

import unittest

from bitchord.tui import BitChordApp, SettingsScreen, _SettingsTable
from tests.test_tui import FakeEngine


class SettingsLayoutTests(unittest.IsolatedAsyncioTestCase):
    async def test_box_is_90_percent_and_centered(self) -> None:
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
            # ModalScreen { align: center middle } centres; the box is 90%.
            # Textual may floor/ceil by one cell; allow ±2.
            self.assertAlmostEqual(box.size.width, int(term_w * 0.9), delta=2)
            self.assertAlmostEqual(box.size.height, int(term_h * 0.9), delta=2)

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
            self.assertEqual(cols[0], "ACTION")
            self.assertEqual(cols[1], "KEY")
            # No info rows => no skip rows => every row selectable
            self.assertEqual(getattr(table, "skip_rows", set()), set())


class KeybindRowOrderTests(unittest.TestCase):
    def test_reset_keys_is_last_row(self) -> None:
        scr = SettingsScreen()
        scr._cat = "Keybinds"
        rows = scr._rows_for("Keybinds")
        self.assertEqual(rows[-1][0], "reset_keys_row")
        self.assertEqual(rows[-1][3], "action")

    def test_first_row_is_real_keybind(self) -> None:
        scr = SettingsScreen()
        scr._cat = "Keybinds"
        rows = scr._rows_for("Keybinds")
        self.assertEqual(rows[0][3], "keybind")


if __name__ == "__main__":
    unittest.main()
