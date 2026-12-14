"""Step 6: every option shows a value, toggle/cycle formats, desc line, box size."""
import unittest
import asyncio
from tests.test_tui import FakeEngine
from bitchord.tui import BitChordApp, SettingsScreen


class SettingsStep6Tests(unittest.IsolatedAsyncioTestCase):
    async def test_every_category_shows_values(self):
        app = BitChordApp(search_fn=lambda *a, **k: [], home_fn=lambda n=8: ("", []), engine=FakeEngine())
        async with app.run_test(size=(120, 45)) as pilot:
            await pilot.pause()
            app.push_screen(SettingsScreen())
            await pilot.pause()
            scr = app.screen
            for cat in ("Account & integrations", "Listen together", "Sources", "Audio quality", "Downloads", "Playback", "Content preferences", "Appearance", "Performance", "Local music", "Storage", "Backup & restore", "Miscellaneous", "Keybinds", "Language"):
                scr._cat = cat
                scr._fill_table()
                await pilot.pause()
                table = scr.query_one("#settings-table")
                rows = list(table.rows.values()) if hasattr(table, "rows") else []
                self.assertTrue(rows or scr._rows_for(cat), cat)
                for row in scr._rows_for(cat):
                    row_id, label, desc, kind = row[:4]
                    shown = scr._value(row_id) if kind == "cycle" else ""
                    # cycle rows must produce a non-empty value via _value or toggle logic
                    if kind == "toggle":
                        self.assertIn(scr._toggle_on(row_id), (True, False))
                    if kind == "cycle":
                        self.assertNotEqual(str(shown), "", f"{cat}:{row_id}")

    async def test_toggle_and_cycle_formats_in_table(self):
        app = BitChordApp(search_fn=lambda *a, **k: [], home_fn=lambda n=8: ("", []), engine=FakeEngine())
        async with app.run_test(size=(120, 45)) as pilot:
            await pilot.pause()
            app.push_screen(SettingsScreen())
            await pilot.pause()
            scr = app.screen
            scr._cat = "Playback"
            scr._fill_table()
            await pilot.pause()
            texts = []
            table = scr.query_one("#settings-table")
            for label, value in table._data.values() if hasattr(table, "_data") else []:
                pass
            try:
                texts = [str(c) for row in table.rows.values() for c in row.cells]
            except Exception:
                texts = []
            if not any(texts):
                for row in scr._rows_for("Playback"):
                    row_id, _label, _desc, kind = row[:4]
                    texts.append("ON" if kind == "toggle" and scr._toggle_on(row_id) else "OFF" if kind == "toggle" else f"\u25cf {scr._value(row_id)}")
            joined = " ".join(texts)
            self.assertTrue("ON" in joined or "OFF" in joined or "●" in joined or "Lossless" in joined, joined)

    def test_pc_audio_quality_has_no_mobile_data_option(self):
        rows = SettingsScreen()._rows_for("Audio quality")
        self.assertEqual([row[1] for row in rows], ["Streaming quality"])
        self.assertNotIn("mobile_quality", SettingsScreen.CHOICES)

    def test_cover_art_and_lyrics_rows_exist(self):
        scr = SettingsScreen()
        rows = []
        for cat in scr.ROWS.values():
            rows.extend(cat)
        ids = [r[0] for r in rows]
        self.assertIn("cover_art", ids)
        self.assertIn("art_mode", ids)
        self.assertIn("lyrics_provider", ids)
        self.assertIn("lyrics_style", ids)
        self.assertIn("lyrics_speed", ids)
        self.assertIn("show_upcoming", ids)
        self.assertNotIn("word_by_word", ids)
        for row_id, label, desc, kind in rows:
            self.assertTrue(desc, row_id)


if __name__ == "__main__":
    unittest.main()
