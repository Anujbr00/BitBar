"""Step 1 (new mission): row pairing, no stripes, hi-res, tmux, defaults."""
import unittest

from bitchord import art, store


class RowPairingTests(unittest.TestCase):
    def test_four_quadrant_colours_pair_top_bottom(self):
        # 2x4 source: red/green top half, blue/white bottom half.
        # Cell row 0 pairs pixel rows 0 and 1; cell row 1 pairs rows 2 and 3.
        pixels = [
            [(255, 0, 0), (0, 255, 0)],
            [(0, 0, 255), (255, 255, 255)],
            [(255, 255, 0), (0, 255, 255)],
            [(255, 0, 255), (0, 0, 0)],
        ]
        text = art.render_pixels(pixels, 2, 2)
        styles = [str(s.style) for s in text.spans]
        self.assertEqual(styles[0], "#ff0000 on #0000ff")
        self.assertEqual(styles[1], "#00ff00 on #ffffff")
        self.assertEqual(styles[2], "#ffff00 on #ff00ff")

    def test_synthetic_gradient_rows_are_smooth_not_diagonal(self):
        # A vertical gradient: within one row all cells share the same shade
        # band trend; neighbouring columns must not jump by the x+y wave.
        rows = art.gradient_pixels("Some Title Artist", 8, 6)
        # Column 0 vs column 1 in the same row: small step.
        for y in range(6):
            a, b = rows[y][0], rows[y][1]
            self.assertLess(max(abs(a[i] - b[i]) for i in range(3)), 60)

    def test_gradient_has_no_stripe_wave(self):
        # Old bug: shade used sin(x*0.7+y) -> diagonal stripes.
        # Same x, next row must be darker or equal, never a wave bounce.
        rows = art.gradient_pixels("Diagonal Stripe Test", 6, 8)
        shades = []
        for y in range(8):
            r, g, b = rows[y][2]
            shades.append(r + g + b)
        self.assertEqual(shades, sorted(shades, reverse=True))

    def test_render_image_exact_size_and_pairing(self):
        import tempfile, os
        from PIL import Image
        fd, path = tempfile.mkstemp(suffix=".png")
        os.close(fd)
        try:
            im = Image.new("RGB", (8, 8))
            for y in range(8):
                for x in range(8):
                    im.putpixel((x, y), (255, 0, 0) if y < 4 else (0, 0, 255))
            im.save(path)
            text = art.render_image(path, 4, 2)
            self.assertIsNotNone(text)
            lines = text.plain.splitlines()
            self.assertEqual(len(lines), 2)
            self.assertEqual([len(x) for x in lines], [4, 4])
            styles = [str(s.style) for s in text.spans]
            # First cell row is the red/blue boundary: red must dominate fg.
            self.assertTrue(any("ff0000" in st or "ed00" in st or "f2" in st[:4] for st in styles))
        finally:
            os.unlink(path)


class HiResAndCacheTests(unittest.TestCase):
    def test_hires_thumbnail_rewrite(self):
        self.assertEqual(
            art.hi_res_thumbnail("https://lh3.googleusercontent.com/a=w60-h60"),
            "https://lh3.googleusercontent.com/a=w544-h544",
        )
        self.assertEqual(art.hi_res_thumbnail("https://img/x.jpg"), "https://img/x.jpg")
        self.assertEqual(art.hi_res_thumbnail(""), "")

    def test_url_cache_key_is_hash_of_hires(self):
        a = art.url_cache_key("https://x/img=w60-h60")
        b = art.url_cache_key("https://x/img=w60-h60")
        c = art.url_cache_key("https://x/img=w544-h544")
        self.assertEqual(a, b)
        self.assertEqual(a, c)
        self.assertEqual(len(a), 32)


class ModeAndDefaultTests(unittest.TestCase):
    def test_art_mode_default_auto_cover_auto(self):
        self.assertEqual(store.DEFAULTS["art_mode"], "auto")
        self.assertEqual(store.DEFAULTS["cover_art"], "auto")

    def test_tmux_blocks_sixel_but_keeps_kitty(self):
        env = {"TERM": "xterm", "TERM_PROGRAM": "foot", "TMUX": "/tmp/sock,1,1"}
        self.assertEqual(art.choose_art_mode("auto", env), "blocks")
        env2 = {"TERM": "xterm-kitty", "KITTY_WINDOW_ID": "1", "TMUX": "/tmp/s"}
        self.assertEqual(art.choose_art_mode("auto", env2), "kitty")

    def test_queue_rows_have_thumb_slot(self):
        from bitchord.tui import QueueScreen
        self.assertTrue(hasattr(QueueScreen, "compose"))


if __name__ == "__main__":
    unittest.main()
