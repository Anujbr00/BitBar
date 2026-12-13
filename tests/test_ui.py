import unittest

from bitchord.ui import format_duration, parse_duration, table, track_rows, truncate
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


if __name__ == "__main__":
    unittest.main()
