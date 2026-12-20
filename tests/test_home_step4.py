"""Home layout contracts for the reference design."""
import unittest


class HomeLayoutTests(unittest.TestCase):
    def test_home_has_reference_sections_and_navigation(self):
        src = open("src/bitchord/tui.py", encoding="utf-8").read()
        self.assertIn('"Home", "Explore", "Radio", "Library", "Search", "Lyrics", "Settings"', src)
        self.assertIn("── Top Picks for You ──", src)
        self.assertIn("── Recents ──", src)
        self.assertNotIn('id="mood-chips"', src)

    def test_one_player_bar(self):
        src = open("src/bitchord/tui.py", encoding="utf-8").read()
        self.assertEqual(src.count('id="player"'), 1)
        self.assertEqual(src.count('id="elapsed"'), 1)
        self.assertEqual(src.count('id="total"'), 1)

    def test_sidebar_highlights_current(self):
        src = open("src/bitchord/tui.py", encoding="utf-8").read()
        self.assertIn("_set_sidebar_current", src)
        self.assertIn('"nowplaying": 5', src)


if __name__ == "__main__":
    unittest.main()
