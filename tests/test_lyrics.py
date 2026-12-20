import unittest

from bitchord.lyrics import parse_synced, current_lyric_index, render_lyrics


class ParseSyncedTest(unittest.TestCase):
    def test_line_by_line(self):
        text = "[00:05.00] hello world\n[00:10.00] second line\n"
        lines = parse_synced(text)
        self.assertEqual(len(lines), 2)
        self.assertEqual(lines[0]["text"], "hello world")
        self.assertEqual(lines[0]["start"], 5.0)
        self.assertEqual(lines[0]["words"], [])
        self.assertEqual(lines[1]["text"], "second line")

    def test_word_by_word(self):
        text = "[00:10.00] <00:10.00>second <00:10.50>line\n"
        lines = parse_synced(text)
        self.assertEqual(lines[0]["text"], "second line")
        self.assertEqual(lines[0]["words"], [(10.0, "second"), (10.5, "line")])

    def test_empty(self):
        self.assertEqual(parse_synced(""), [])
        self.assertEqual(parse_synced("no timestamps here"), [])

    def test_end_times(self):
        text = "[00:05.00] a\n[00:10.00] b\n"
        lines = parse_synced(text)
        self.assertEqual(lines[0]["end"], 10.0)


class CurrentIndexTest(unittest.TestCase):
    def setUp(self):
        self.lines = parse_synced("[00:05.00] a\n[00:10.00] b\n")

    def test_before_first(self):
        self.assertIsNone(current_lyric_index(self.lines, 1.0))

    def test_during_first(self):
        self.assertEqual(current_lyric_index(self.lines, 7.0), 0)

    def test_during_second(self):
        self.assertEqual(current_lyric_index(self.lines, 12.0), 1)

    def test_empty(self):
        self.assertIsNone(current_lyric_index([], 5.0))


class RenderLyricsTest(unittest.TestCase):
    def test_word_reveal(self):
        text = "[00:10.00] <00:10.00>second <00:10.50>line\n"
        lines = parse_synced(text)
        out = render_lyrics(lines, 10.2)
        self.assertIn("second", out)
        self.assertIn("[dim]", out)

    def test_empty(self):
        self.assertEqual(render_lyrics([], 5.0), "")

    def test_before_first_faint(self):
        lines = parse_synced("[00:05.00] hello\n")
        out = render_lyrics(lines, 1.0)
        self.assertIn("[dim]", out)


if __name__ == "__main__":
    unittest.main()
