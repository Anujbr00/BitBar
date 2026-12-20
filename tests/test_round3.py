"""Round 3: grapheme-safe typewriter lyrics, art overrides, settings rows."""

from __future__ import annotations

import os
import unittest
from unittest import mock

from bitchord import lyrics

try:
    from bitchord import tui as tui_mod
except ImportError:  # textual is an optional extra
    tui_mod = None


class GraphemeTests(unittest.TestCase):
    def test_devanagari_conjunct_and_matra_reveal_whole(self) -> None:
        self.assertEqual(lyrics.graphemes("क्षत्रिय"), ["क्ष", "त्रि", "य"])

    def test_never_splits_by_code_point(self) -> None:
        for text in ("नमस्ते", "हिन्दी", "한글", "a\u0301"):
            self.assertEqual("".join(lyrics.graphemes(text)), text)


class TypewriterTests(unittest.TestCase):
    def test_typing_duration_bounds(self) -> None:
        self.assertAlmostEqual(lyrics.typing_duration({"start": 0, "end": 10}), 4.0)
        self.assertAlmostEqual(lyrics.typing_duration({"start": 0, "end": 0.2}), 0.3)

    def test_reveal_is_position_driven_and_monotonic(self) -> None:
        line = {"start": 10.0, "end": 14.0, "text": "hello world"}
        counts = [lyrics.reveal_count(line, t)[0] for t in (9.0, 10.0, 11.0, 12.0, 20.0)]
        self.assertEqual(counts[0], 0)
        self.assertEqual(counts[-1], 11)
        self.assertEqual(counts, sorted(counts))

    def test_enhanced_lrc_types_each_word_in_its_window(self) -> None:
        line = {
            "start": 10.0,
            "end": 12.0,
            "text": "second line",
            "words": [(10.0, "second"), (10.5, "line")],
        }
        state = lyrics.typewriter_state(line, 10.6)
        self.assertTrue(state["typing"])
        self.assertTrue(state["text"].startswith("second"))
        done = lyrics.typewriter_state(line, 12.1)
        self.assertEqual(done["text"], "second line")
        self.assertFalse(done["typing"])


@unittest.skipIf(tui_mod is None, "textual is not installed")
class ArtModeOverrideTests(unittest.TestCase):
    def test_env_wins_over_settings(self) -> None:
        for wanted in ("blocks", "none"):
            with mock.patch.dict(os.environ, {"BITCHORD_ART": wanted}):
                self.assertEqual(tui_mod.effective_art_mode(), wanted)


@unittest.skipIf(tui_mod is None, "textual is not installed")
class SettingsRowsTests(unittest.TestCase):
    def test_lyrics_rows_replace_word_by_word(self) -> None:
        scr = tui_mod.SettingsScreen()
        ids = [row[0] for cat in scr.ROWS.values() for row in cat]
        for key in ("lyrics_style", "lyrics_speed", "show_upcoming"):
            self.assertIn(key, ids)
        self.assertNotIn("word_by_word", ids)

    def test_keybinds_start_on_first_real_key(self) -> None:
        scr = tui_mod.SettingsScreen()
        scr._cat = "Keybinds"
        rows = scr._rows_for("Keybinds")
        self.assertEqual(rows[scr._first_selectable_row()][3], "keybind")


if __name__ == "__main__":
    unittest.main()
