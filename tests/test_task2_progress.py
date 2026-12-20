"""Task 2: progress bar chars, spectrum visualizer flattening, click-seek."""

import unittest

from bitchord.tui import (
    BitChordApp,
    _progress_text,
    _seek_target,
    _spectrum_levels,
    _visualizer_text,
)
from tests.test_tui import SONGS, FakeEngine


class ProgressBarTests(unittest.TestCase):
    def test_filled_thumb_and_unfilled_chars(self) -> None:
        bar = _progress_text(50, 100, 20)
        self.assertEqual(len(bar), 20)
        self.assertEqual(bar.count("━"), 10)
        self.assertEqual(bar.count("●"), 1)
        self.assertEqual(bar.count("─"), 9)

    def test_empty_and_full(self) -> None:
        self.assertEqual(_progress_text(0, 100, 10), "●" + "─" * 9)
        self.assertEqual(_progress_text(100, 100, 10), "━" * 9 + "●")
        self.assertEqual(_progress_text(5, 0, 6), "─" * 6)


class SpectrumTests(unittest.TestCase):
    def test_paused_flattens(self) -> None:
        self.assertEqual(_spectrum_levels(12, 3.3, False, 100), [0] * 12)
        self.assertEqual(_visualizer_text(12, 3.3, False, 100), "▁" * 12)

    def test_playing_varies_and_stays_in_range(self) -> None:
        a = _spectrum_levels(12, 1.0, True, 100)
        b = _spectrum_levels(12, 2.7, True, 100)
        self.assertEqual(len(a), 12)
        self.assertTrue(all(0 <= v <= 5 for v in a))
        self.assertNotEqual(a, b)
        self.assertTrue(any(v > 0 for v in a))

    def test_visualizer_len_matches_width(self) -> None:
        self.assertEqual(len(_visualizer_text(48, 1.25, True, 100)), 48)
        self.assertEqual(len(_visualizer_text(12, 1.25, True, 100)), 12)


class SeekTargetTests(unittest.TestCase):
    def test_fraction_math_and_clamp(self) -> None:
        self.assertEqual(_seek_target(0, 100, 200), 0.0)
        self.assertEqual(_seek_target(50, 100, 200), 100.0)
        self.assertEqual(_seek_target(100, 100, 200), 200.0)
        self.assertEqual(_seek_target(150, 100, 200), 200.0)
        self.assertEqual(_seek_target(-5, 100, 200), 0.0)

    def test_no_total_or_width(self) -> None:
        self.assertIsNone(_seek_target(10, 100, 0))
        self.assertIsNone(_seek_target(10, 0, 200))


class ClickSeekTests(unittest.IsolatedAsyncioTestCase):
    async def test_bar_click_seeks_to_fraction(self) -> None:
        app = BitChordApp(
            search_fn=lambda *a, **k: [],
            home_fn=lambda n=8: ("", []),
            engine=FakeEngine(),
        )
        async with app.run_test(size=(100, 30)) as pilot:
            await pilot.pause()
            track = SONGS[0]
            track.duration = 200
            app.engine.play(track)
            widget = app.query_one("#progress-text")
            await pilot.pause()
            half = widget.size.width / 2
            self.assertTrue(app._seek_from_bar_click(widget, half))
            self.assertAlmostEqual(app.engine.seeks[-1], 100.0)

    async def test_player_panel_has_viz_widget(self) -> None:
        app = BitChordApp(
            search_fn=lambda *a, **k: [],
            home_fn=lambda n=8: ("", []),
            engine=FakeEngine(),
        )
        async with app.run_test(size=(100, 30)) as pilot:
            await pilot.pause()
            self.assertTrue(bool(app.query_one("#viz")))


if __name__ == "__main__":
    unittest.main()
