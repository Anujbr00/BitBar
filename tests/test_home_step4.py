"""Step 4: mood chips present, sidebar mapping, single player bar ids."""
import unittest


class Step4Tests(unittest.TestCase):
    def test_mood_chips_row(self):
        src = open("src/bitchord/tui.py", encoding="utf-8").read()
        for mood in ("Feel good", "Romance", "Relax", "Energize", "Party", "Workout", "Commute", "Sad", "Focus", "Sleep"):
            self.assertIn(mood, src)
        self.assertIn('id="mood-chips"', src)

    def test_one_player_bar(self):
        src = open("src/bitchord/tui.py", encoding="utf-8").read()
        self.assertEqual(src.count('id="player"'), 1)
        self.assertEqual(src.count('id="elapsed"'), 1)
        self.assertEqual(src.count('id="total"'), 1)

    def test_sidebar_highlights_current(self):
        src = open("src/bitchord/tui.py", encoding="utf-8").read()
        self.assertIn("_set_sidebar_current", src)
        self.assertIn('"nowplaying": 4', src)


if __name__ == "__main__":
    unittest.main()
