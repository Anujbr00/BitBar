"""Tests for the offline audio cache: path, size limit and eviction order."""

from __future__ import annotations

import os
import shutil
import tempfile
import unittest
from pathlib import Path

from bitchord import cache as cache_mod
from bitchord import store
from bitchord.queue import Track


class CachePathTests(unittest.TestCase):
    def test_cache_folder_follows_xdg_cache_home(self) -> None:
        old = os.environ.get("XDG_CACHE_HOME")
        os.environ["XDG_CACHE_HOME"] = "/tmp/example-cache"
        try:
            self.assertEqual(store.cache_dir(), Path("/tmp/example-cache/bitchord/audio"))
        finally:
            if old is None:
                os.environ.pop("XDG_CACHE_HOME", None)
            else:
                os.environ["XDG_CACHE_HOME"] = old

    def test_default_limit_is_500_mb(self) -> None:
        self.assertEqual(store.DEFAULTS["cache_mb"], 500)

    def test_zero_limit_turns_the_cache_off(self) -> None:
        self.assertFalse(cache_mod.Cache(Path("/tmp/nowhere"), 0).enabled)
        self.assertTrue(cache_mod.Cache(Path("/tmp/nowhere"), 1).enabled)

    def test_format_size(self) -> None:
        self.assertEqual(cache_mod.format_size(512), "512 B")
        self.assertEqual(cache_mod.format_size(2048), "2 KB")
        self.assertEqual(cache_mod.format_size(3 * 1024 * 1024), "3.0 MB")


class CacheTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = Path(tempfile.mkdtemp())
        self.cache = cache_mod.Cache(self.tmp / "audio", max_bytes=2500)

    def tearDown(self) -> None:
        shutil.rmtree(self.tmp, ignore_errors=True)

    def add(self, video_id: str, size: int, when: float) -> Path:
        source = self.tmp / f"{video_id}.m4a"
        source.write_bytes(b"x" * size)
        return self.cache.add(Track(video_id=video_id, title=f"Song {video_id}", artist="Artist"), source, when=when)

    def test_added_song_can_be_found_again(self) -> None:
        self.add("aaa", 1000, 100)
        path = self.cache.get("aaa")
        self.assertIsNotNone(path)
        self.assertTrue(path.is_file())
        self.assertEqual(path.name, "aaa.m4a")
        self.assertEqual(self.cache.total_bytes(), 1000)

    def test_a_new_cache_object_sees_the_same_index(self) -> None:
        self.add("aaa", 400, 100)
        other = cache_mod.Cache(self.tmp / "audio", max_bytes=2500)
        self.assertIsNotNone(other.get("aaa"))
        self.assertEqual(len(other.entries()), 1)

    def test_unknown_song_is_none(self) -> None:
        self.assertIsNone(self.cache.get("nope"))

    def test_missing_file_is_not_offered(self) -> None:
        path = self.add("aaa", 100, 1)
        path.unlink()
        self.assertIsNone(self.cache.get("aaa"))
        self.assertEqual(self.cache.entries(), [])

    def test_touch_moves_a_song_to_the_front(self) -> None:
        self.add("aaa", 100, 100)
        self.add("bbb", 100, 200)
        self.assertEqual(self.cache.entries()[0].video_id, "bbb")
        self.cache.touch("aaa", when=300)
        self.assertEqual(self.cache.entries()[0].video_id, "aaa")

    def test_eviction_removes_the_least_recently_played_first(self) -> None:
        self.add("old", 1000, 100)
        self.add("middle", 1000, 200)
        self.add("new", 1000, 300)
        removed = self.cache.evict()
        self.assertEqual(removed, ["old"])
        self.assertIsNone(self.cache.get("old"))
        self.assertIsNotNone(self.cache.get("new"))

    def test_eviction_stops_below_the_limit(self) -> None:
        for index, name in enumerate(("a", "b", "c", "d")):
            self.add(name, 1000, when=100 + index)
        self.cache.evict()
        self.assertLessEqual(self.cache.total_bytes(), 2500)
        self.assertEqual(len(self.cache.entries()), 2)

    def test_the_playing_song_is_never_removed(self) -> None:
        self.add("playing", 1000, 100)  # oldest, so eviction would pick it first
        self.add("other-1", 1000, 200)
        self.add("other-2", 1000, 300)
        removed = self.cache.evict(keep="playing")
        self.assertNotIn("playing", removed)
        self.assertIsNotNone(self.cache.get("playing"))

    def test_clear_removes_files_and_index(self) -> None:
        self.add("aaa", 100, 1)
        self.add("bbb", 100, 2)
        self.assertEqual(self.cache.clear(), 2)
        self.assertEqual(self.cache.entries(), [])
        self.assertEqual(self.cache.total_bytes(), 0)
        self.assertIsNone(self.cache.get("aaa"))

    def test_stream_entries_survive_a_file_entry(self) -> None:
        self.add("aaa", 100, 1)
        self.cache.set_stream("tidal:1", "http://x/stream.mpd", expires_at=1e12, quality="HiRes 24/96")
        self.add("bbb", 100, 2)
        entry = self.cache.get_stream("tidal:1")
        self.assertIsNotNone(entry)
        self.assertEqual(entry["url"], "http://x/stream.mpd")
        self.assertEqual(entry["quality"], "HiRes 24/96")

    def test_an_expired_stream_is_not_returned(self) -> None:
        self.cache.set_stream("tidal:1", "http://x/stream.mpd", expires_at=1.0)
        self.assertIsNone(self.cache.get_stream("tidal:1"))

    def test_a_stream_without_expiry_stays(self) -> None:
        self.cache.set_stream("key", "http://x/stream.mpd")
        self.assertIsNotNone(self.cache.get_stream("key"))

    def test_streams_do_not_count_towards_the_size_limit(self) -> None:
        self.cache.set_stream("key", "http://x/stream.mpd", expires_at=1e12)
        self.assertEqual(self.cache.total_bytes(), 0)

    def test_clear_also_drops_streams(self) -> None:
        self.add("aaa", 100, 1)
        self.cache.set_stream("key", "http://x/stream.mpd")
        self.cache.clear()
        self.assertIsNone(self.cache.get_stream("key"))

    def test_a_bad_index_file_is_ignored(self) -> None:
        self.cache.directory.mkdir(parents=True)
        (self.cache.directory / cache_mod.INDEX_NAME).write_text("{not json", encoding="utf-8")
        self.assertEqual(self.cache.entries(), [])
        self.add("aaa", 100, 1)
        self.assertIsNotNone(self.cache.get("aaa"))


if __name__ == "__main__":
    unittest.main()
