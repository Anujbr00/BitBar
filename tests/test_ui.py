import unittest

from bitchord.ui import clean_text, codec_label, escape_markup, format_duration, parse_duration, table, track_rows, truncate
from bitchord.queue import Track


class DurationTest(unittest.TestCase):
    def test_parse(self):
        self.assertEqual(parse_duration("3:59"), 239)
        self.assertEqual(parse_duration(" 1:03:44 "), 3824)
        self.assertIsNone(parse_duration("1.2M views"))
        self.assertIsNone(parse_duration(""))

    def test_format(self):
        self.assertEqual(format_duration(239), "3:59")
        self.assertEqual(format_duration(3824), "1:03:44")
        self.assertEqual(format_duration(None), "--:--")
        self.assertEqual(format_duration(-1), "--:--")


class TextTest(unittest.TestCase):
    def test_truncate(self):
        self.assertEqual(truncate("abcdef", 3), "ab…")
        self.assertEqual(truncate("ab", 3), "ab")
        self.assertEqual(truncate("ab", 0), "")

    def test_table_has_header_and_rows(self):
        out = table(["#", "TIME"], [["1", "3:59"]])
        lines = out.splitlines()
        self.assertEqual(len(lines), 2)
        self.assertIn("TIME", lines[0])
        self.assertIn("3:59", lines[1])

    def test_track_rows(self):
        rows = track_rows([Track("a", "T", "A", duration=10)], start=1)
        self.assertEqual(rows, [["1", "T", "A", "0:10"]])

    def test_clean_text_removes_escape_codes(self):
        raw = "\x1b[0;5;34;40mS\x1b[0m\r\n\x1b[31mred\x1b[0m"
        cleaned = clean_text(raw)
        self.assertNotIn("\x1b", cleaned)
        self.assertNotIn("\r", cleaned)
        self.assertEqual(cleaned, "S\nred")

    def test_escape_markup_escapes_brackets(self):
        self.assertEqual(escape_markup("Paisa \x1b[31m[Lossless]\x1b[0m"), "Paisa \\[Lossless]")

    def test_truncate_cleans_first(self):
        out = truncate("\x1b[31mabcdef\x1b[0m", 3)
        self.assertNotIn("\x1b", out)
        self.assertEqual(out, "ab…")


if __name__ == "__main__":
    unittest.main()


class CodecLabelTest(unittest.TestCase):
    def test_codec_names(self):
        self.assertEqual(codec_label("opus"), "Opus")
        self.assertEqual(codec_label("aac"), "AAC")
        self.assertEqual(codec_label("mp3"), "MP3")
        self.assertEqual(codec_label("vorbis"), "Vorbis")

    def test_lossless_by_codec(self):
        self.assertEqual(codec_label("flac"), "Lossless")
        self.assertEqual(codec_label("flac", 96000), "Hi-Res Lossless")
        self.assertEqual(codec_label("alac", 44100), "Lossless")
        self.assertEqual(codec_label("pcm", 48000), "Lossless")

    def test_quality_string(self):
        self.assertEqual(codec_label(quality="flac 16/44"), "Lossless")
        self.assertEqual(codec_label(quality="HiRes 24/96"), "Hi-Res Lossless")
        self.assertEqual(codec_label(quality="max"), "max")
        self.assertEqual(codec_label(quality="lossless"), "Lossless")

    def test_empty(self):
        self.assertEqual(codec_label(), "audio")
        self.assertEqual(codec_label(""), "audio")
