"""Step 1 tests: real cover art, one half-block path, no escape text."""

import unittest

from bitchord import art, store


class ArtModeTests(unittest.TestCase):
    def test_kitty_env_picks_kitty(self) -> None:
        env = {"TERM": "xterm-kitty", "KITTY_WINDOW_ID": "1"}
        self.assertTrue(art.terminal_supports_kitty(env))
        self.assertEqual(art.choose_art_mode("auto", env), "kitty")

    def test_sixel_env_picks_sixel(self) -> None:
        env = {"TERM": "xterm", "TERM_PROGRAM": "foot"}
        self.assertTrue(art.terminal_supports_sixel(env))
        self.assertEqual(art.choose_art_mode("auto", env), "sixel")

    def test_unknown_terminal_falls_back_to_blocks(self) -> None:
        self.assertEqual(art.choose_art_mode("auto", {"TERM": "dumb"}), "blocks")
        self.assertEqual(art.choose_art_mode("", {"TERM": "dumb"}), "blocks")

    def test_explicit_modes_are_kept(self) -> None:
        self.assertEqual(art.choose_art_mode("blocks", {"TERM": "xterm-kitty"}), "blocks")
        self.assertEqual(art.choose_art_mode("none", {}), "none")

    def test_kitty_payload_is_for_terminal_not_text(self) -> None:
        payload = art.kitty_payload(b"\xff\xd8jpeg", 16, 4)
        self.assertTrue(payload.startswith("\x1b_G"))
        self.assertIn("/9hq", payload)  # base64 of the jpeg magic bytes


class HalfBlockTests(unittest.TestCase):
    def test_placeholder_has_blocks_and_no_escape_text(self) -> None:
        text = art.placeholder("Paisa Duryodhan", 16, 4)
        self.assertNotIn("\x1b", text.plain)
        self.assertIn("▀", text.plain)
        self.assertTrue(text.spans)

    def test_same_title_same_placeholder_colours(self) -> None:
        one = art.placeholder("Paisa Duryodhan", 16, 4)
        two = art.placeholder("Paisa Duryodhan", 16, 4)
        self.assertEqual(one.plain, two.plain)
        style_one = [str(s.style) for s in one.spans]
        style_two = [str(s.style) for s in two.spans]
        self.assertEqual(style_one, style_two)

    def test_bad_bytes_fall_back_to_placeholder(self) -> None:
        text = art.render_url_bytes(b"not an image", 8, 2, "Some Song")
        self.assertNotIn("\x1b", text.plain)
        self.assertIn("▀", text.plain)

    def test_empty_bytes_fall_back_to_placeholder(self) -> None:
        text = art.render_url_bytes(b"", 8, 2, "Some Song")
        self.assertIn("▀", text.plain)


class CoverDefaultTests(unittest.TestCase):
    def test_cover_art_defaults_to_on(self) -> None:
        self.assertEqual(store.DEFAULTS["cover_art"], "on")

    def test_cover_art_accepts_auto_on_off(self) -> None:
        for value in ("auto", "on", "off"):
            store.set_config("cover_art", value)
            self.assertEqual(store.load_config()["cover_art"], value)
        with self.assertRaises(ValueError):
            store.set_config("cover_art", "maybe")

    def test_art_mode_accepts_auto_kitty_sixel_blocks_none(self) -> None:
        for value in ("auto", "kitty", "sixel", "iterm2", "blocks", "none", "off"):
            store.set_config("art_mode", value)
        self.assertEqual(store.load_config()["art_mode"], "none")
        with self.assertRaises(ValueError):
            store.set_config("art_mode", "hologram")


if __name__ == "__main__":
    unittest.main()
