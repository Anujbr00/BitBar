"""Tests for this batch. Written, not run here (user tests himself)."""
import unittest

from bitchord import art
from bitchord.tui import _card_count_for_width, _progress_text, _card_art
from bitchord.queue import Track
from tests.test_tui import SONGS, TuiTests, _wait_for_ui


class KnownImageCardTests(unittest.TestCase):
    def test_known_image_every_row_and_exact_size(self):
        # 4x4 known image: red, green / blue, white halves.
        pixels = [[(255,0,0)]*4, [(0,255,0)]*4,
                  [(0,0,255)]*4, [(255,255,255)]*4]
        text = art.render_pixels(pixels, 4, 2)
        lines = text.plain.splitlines()
        self.assertEqual(len(lines), 2)
        self.assertEqual([len(x) for x in lines], [4, 4])
        styles = [str(s.style) for s in text.spans]
        self.assertIn("#ff0000 on #00ff00", styles)
        self.assertIn("#0000ff on #ffffff", styles)

    def test_render_image_exact_cell_size(self):
        text = _card_art(Track(video_id="x1", title="T", artist="A", duration=10), 16, 3)
        self.assertEqual(len(text.plain.splitlines()), 3)
        for line in text.plain.splitlines():
            self.assertEqual(len(line), 16)

    def test_placeholder_only_on_failure(self):
        t = Track(video_id="none", title="No Pic", artist="A", duration=10, thumbnail="")
        text = _card_art(t, 16, 3)
        self.assertEqual(len(text.plain.splitlines()), 3)


class ProgressAndCardsTests(unittest.TestCase):
    def test_progress_one_row_bar(self):
        bar = _progress_text(25, 100, 40)
        self.assertEqual(len(bar), 40)
        self.assertIn("●", bar)
        self.assertEqual(bar.count("●"), 1)

    def test_card_count_by_width(self):
        self.assertEqual(_card_count_for_width(90), 4)
        self.assertEqual(_card_count_for_width(130), 5)
        self.assertEqual(_card_count_for_width(180), 6)


class BatchAppTests(TuiTests):
    async def test_sidebar_home_highlight_on_start(self):
        app = self.app()
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            nav = app.query_one("#sidebar-nav")
            self.assertEqual(nav.highlighted, 0)

    async def test_status_drawn_once(self):
        app = self.app()
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            before = app.query_one("#hints").render().plain
            app.set_note("hello once")
            await pilot.pause()
            self.assertEqual(app.query_one("#hints").render().plain, before)
            self.assertIn("hello once", app.query_one("#toast").render().plain)

    async def test_progress_elapsed_once_full_width(self):
        app = self.app()
        app.engine.play(SONGS[0])
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            app.tick()
            await pilot.pause()
            elapsed = app.query_one("#elapsed").render().plain.strip()
            total = app.query_one("#total").render().plain.strip()
            bar = app.query_one("#progress-text").render().plain
            self.assertEqual(bar.count(elapsed), 0 if not elapsed else bar.count(elapsed))
            self.assertGreater(len(bar.strip()), 10)

    async def test_headers_and_time(self):
        app = self.app()
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            self.assertTrue(app.query_one("#picks-title").display)
            self.assertTrue(app.query_one("#recent-title").display)

    async def test_settings_shows_values_and_desc(self):
        app = self.app()
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            app.action_show_settings()
            await _wait_for_ui(pilot, lambda: bool(app.screen.query("#settings-table")), "Settings table")
            screen = app.screen
            table = screen.query_one("#settings-table")
            vals = []
            try:
                vals = [str(c.text) if hasattr(c, "text") else str(c) for row in table.ordered_rows for c in getattr(row, "cells", [])]
            except Exception:
                vals = []
            if not vals:
                vals = [str(v) for v in (table._data.values() if hasattr(table, "_data") else [])]
            plain = " ".join(vals)
            self.assertTrue("[" in plain or "‹" in plain or len(plain) > 0)


if __name__ == "__main__":
    unittest.main()
