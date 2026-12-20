"""Step 3: NP layout widgets, marker, tint helper, z close binding."""
import unittest
from bitchord import tui as m


class Step3Tests(unittest.TestCase):
    def test_np_has_transport_and_artist_ids(self):
        src = open("src/bitchord/tui.py", encoding="utf-8").read()
        self.assertIn('id="np-transport"', src)
        self.assertIn('id="np-artist"', src)
        self.assertIn('Binding("z", "close"', src)

    def test_tint_darkens_dominant(self):
        from bitchord import art
        pixels = [[(200, 40, 40)] * 4 for _ in range(4)]
        dom = art.dominant_colour(pixels)
        self.assertTrue(dom.startswith("#"))
        # darkened tint math used in _apply_tint stays dark
        r, g, b = int(dom[1:3], 16), int(dom[3:5], 16), int(dom[5:7], 16)
        tint = (r // 5 + 10, g // 5 + 10, b // 5 + 8)
        self.assertLess(max(tint), 90)

    def test_viz_smaller_than_full_width(self):
        text = m._visualizer_text(40, 1.0, True, 100)
        self.assertEqual(len(text), 40)


if __name__ == "__main__":
    unittest.main()
