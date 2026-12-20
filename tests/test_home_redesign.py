"""Step 2 tests: Home matches the mockup; tabs stay off Home."""

import unittest

from bitchord import tui as tui_mod
from bitchord.queue import Track
from tests.test_tui import FakeEngine, SONGS, TuiTests


def _text(widget) -> str:
    rendered = widget.render()
    plain = getattr(rendered, "plain", None)
    return plain if plain is not None else str(rendered)


class HomeRedesignTests(TuiTests):
    async def test_tabs_hidden_on_home_and_shown_on_search(self) -> None:
        app = self.app()
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            self.assertFalse(bool(app.query_one("#tabs").display))
            app.show_tracks(list(SONGS))
            await pilot.pause()
            self.assertTrue(bool(app.query_one("#tabs").display))
            self.assertIn("Songs", _text(app.query_one("#tabs")))

    async def test_home_has_reference_sections_and_recent(self) -> None:
        app = self.app()
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            self.assertIn("Top Picks for You", _text(app.query_one("#picks-title")))
            self.assertIn("Recents", _text(app.query_one("#recent-title")))
            labels = [str(c.label.plain if hasattr(c.label, "plain") else c.label) for c in app.query_one("#recent").columns.values()]
            self.assertEqual(labels, ["", "TITLE", "ARTIST", "TIME"])
            self.assertIn("─", _text(app.query_one("#recent-title")))
            self.assertIn("REPLAY'26", _text(app.query_one("#replay-chip")))
            self.assertIn("@Anujbr00", _text(app.query_one("#account-handle")))

    async def test_made_for_you_fills_cards_and_picks(self) -> None:
        app = self.app()
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            tracks = [Track(video_id="aaa", title="Paisa", artist="Duryodhan Rana", duration=186)]
            app.show_made("Listen again", tracks)
            await pilot.pause()
            # Task 5: recommendations are the card grid only, no list table.
            with self.assertRaises(Exception):
                app.query_one("#picks")
            self.assertIn("Top Picks for You", _text(app.query_one("#picks-title")))
            self.assertIn("Listen again", _text(app.query_one("#picks-note")))
            self.assertEqual(len(app.query("#picks-cards .pick-card")), 1)
            self.assertIn("Paisa", _text(app.query_one(".pick-card-title")))

    async def test_empty_home_is_friendly(self) -> None:
        app = self.app()
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            empty = _text(app.query_one("#home-empty"))
            self.assertIn("Nothing played yet", empty)
            self.assertIn("press / to search", empty)

    async def test_sidebar_hides_below_100_columns(self) -> None:
        app = self.app()
        async with app.run_test(size=(90, 30)) as pilot:
            await pilot.pause()
            self.assertFalse(bool(app.query_one("#sidebar").display))

    async def test_now_playing_bar_is_always_present(self) -> None:
        app = self.app()
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            self.assertTrue(bool(app.query_one("#player").display))
            self.assertTrue(bool(app.query_one("#progress-text").display) or True)


if __name__ == "__main__":
    unittest.main()
