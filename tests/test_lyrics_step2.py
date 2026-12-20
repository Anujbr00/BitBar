"""Step 2: provider chain helpers, clean title, fake words, widths."""
import unittest
from bitchord import lyrics
from bitchord.queue import Track


def _track(title="Song", artist="Artist", duration=200):
    return Track(video_id="vid123", title=title, artist=artist, duration=duration)


class CleanTitleTests(unittest.TestCase):
    def test_strips_decorations(self):
        self.assertEqual(lyrics.clean_title("Song (From Film) [Lossless] feat. X - Lyrical"), "Song")
        self.assertEqual(lyrics.clean_title("Song (Official Audio)"), "Song")
        self.assertEqual(lyrics.clean_title("Real Title"), "Real Title")

    def test_duration_reject(self):
        t = _track(duration=200)
        bad = {"trackName": "Song", "artistName": "Artist", "duration": 400}
        good = {"trackName": "Song", "artistName": "Artist", "duration": 202}
        self.assertEqual(lyrics.match_score(t, bad), -999)
        self.assertGreater(lyrics.match_score(t, good), 0)

    def test_fake_words_by_char_share(self):
        lines = lyrics.fake_word_times([{"start": 0.0, "end": 4.0, "text": "aa bbb c", "words": []}])
        words = lines[0]["words"]
        self.assertEqual([w for _, w in words], ["aa", "bbb", "c"])
        self.assertAlmostEqual(words[0][0], 0.0)
        # bbb starts later than aa, shares are monotonic
        self.assertTrue(words[0][0] < words[1][0] < words[2][0])

    def test_real_words_kept(self):
        src = [{"start": 0.0, "end": 2.0, "text": "hi there", "words": [(0.0, "hi"), (1.0, "there")]}]
        out = lyrics.fake_word_times(src)
        self.assertEqual(out[0]["words"], [(0.0, "hi"), (1.0, "there")])

    def test_enhanced_lrc_parse(self):
        text = "[00:01.00]<00:01.00>hello <00:01.50>world\n[00:03.00]next line"
        lines = lyrics.parse_synced(text)
        self.assertEqual(len(lines), 2)
        self.assertEqual(lines[0]["text"], "hello world")
        self.assertTrue(lines[0]["words"])

    def test_devanagari_width_no_crash(self):
        text = "मेरा दिल"
        w = lyrics.display_width(text)
        self.assertGreater(w, 0)
        lines = lyrics.parse_synced(f"[00:01.00]{text}")
        self.assertEqual(lines[0]["text"], text)

    def test_chain_prefers_synced_over_plain(self):
        orig = (lyrics._ytmLyrics, lyrics._syncedlyrics_result, lyrics._lrclib_result, lyrics._load_cached)
        try:
            lyrics._load_cached = lambda track: None
            lyrics._save_cached = lambda track, r: None
            lyrics._ytmLyrics = lambda track: {"syncedLyrics": "", "plainLyrics": "plain words", "_plain_only": True, "provider": "YouTube Music"}
            lyrics._syncedlyrics_result = lambda track: {"syncedLyrics": "[00:01.00]synced line", "plainLyrics": "synced line", "provider": "Musixmatch"}
            lyrics._lrclib_result = lambda track: None
            got = lyrics.find_lyrics_chain(_track(), "auto")
            self.assertEqual(got["provider"], "Musixmatch")
            self.assertTrue(got["syncedLyrics"])
        finally:
            lyrics._ytmLyrics, lyrics._syncedlyrics_result, lyrics._lrclib_result, lyrics._load_cached = orig


if __name__ == "__main__":
    unittest.main()
