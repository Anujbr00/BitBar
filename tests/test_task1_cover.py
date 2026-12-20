"""Task 1: protocol detection order, thumbnail fallback, aspect-fit blocks."""

import os
import tempfile
import unittest

from bitchord import art


class Iterm2DetectionTests(unittest.TestCase):
    def test_iterm_app_env_picks_iterm2_after_kitty(self) -> None:
        env = {"TERM_PROGRAM": "iTerm.app"}
        self.assertTrue(art.terminal_supports_iterm2(env))
        self.assertEqual(art.choose_art_mode("auto", env), "iterm2")

    def test_iterm_session_env_picks_iterm2(self) -> None:
        env = {"TERM": "xterm-256color", "ITERM_SESSION_ID": "w0t1p0"}
        self.assertEqual(art.choose_art_mode("auto", env), "iterm2")

    def test_kitty_wins_over_iterm2(self) -> None:
        env = {"TERM": "xterm-kitty", "TERM_PROGRAM": "iTerm.app"}
        self.assertEqual(art.choose_art_mode("auto", env), "kitty")

    def test_sixel_precedes_iterm2_when_both_are_available(self) -> None:
        env = {"TERM": "xterm-sixel", "TERM_PROGRAM": "iTerm.app", "ITERM_SESSION_ID": "session"}
        self.assertEqual(art.choose_art_mode("auto", env), "sixel")

    def test_tmux_blocks_iterm2_and_sixel(self) -> None:
        env = {"TERM_PROGRAM": "iTerm.app", "TMUX": "/tmp/sock,1,1"}
        self.assertEqual(art.choose_art_mode("auto", env), "blocks")

    def test_vscode_is_not_iterm2(self) -> None:
        env = {"TERM_PROGRAM": "vscode"}
        self.assertFalse(art.terminal_supports_iterm2(env))

    def test_off_alias_means_none(self) -> None:
        self.assertEqual(art.choose_art_mode("off", {}), "none")
        self.assertEqual(art.choose_art_mode("iterm2", {"TERM": "dumb"}), "iterm2")


class ThumbnailCandidateTests(unittest.TestCase):
    def test_hi_res_first_then_original(self) -> None:
        url = "https://lh3.googleusercontent.com/a=w60-h60"
        got = art.thumbnail_candidates(url)
        self.assertEqual(got[0], "https://lh3.googleusercontent.com/a=w544-h544")
        self.assertEqual(got[1], url)

    def test_plain_url_is_single_candidate(self) -> None:
        self.assertEqual(art.thumbnail_candidates("https://img/x.jpg"), ["https://img/x.jpg"])
        self.assertEqual(art.thumbnail_candidates(""), [])


class AspectFitTests(unittest.TestCase):
    def test_wide_image_fits_box_without_stretching_to_fill(self) -> None:
        from PIL import Image

        path = ""
        try:
            with tempfile.NamedTemporaryFile(suffix=".png", delete=False) as fh:
                path = fh.name
            Image.new("RGB", (400, 100), (200, 40, 40)).save(path)
            text = art.render_image(path, 20, 10)
        finally:
            if path:
                os.unlink(path)
        self.assertIsNotNone(text)
        lines = text.plain.splitlines()
        self.assertEqual(len(lines), 10)
        self.assertTrue(all(len(line) == 20 for line in lines))
        # Aspect kept: the middle rows carry the picture colour, the
        # padding rows are black letterbox, not stretched picture.
        styles = [str(s.style or "") for s in text.spans]
        self.assertTrue(any("#c82828" in s for s in styles))
        self.assertTrue(any("#000000" in s for s in styles))


if __name__ == "__main__":
    unittest.main()
