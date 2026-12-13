import json
import unittest

from bitchord.queue import Queue, Track, load_tracks


def make(video_id: str) -> Track:
    return Track(video_id=video_id, title=f"Song {video_id}")


class TrackTest(unittest.TestCase):
    def test_url(self):
        self.assertEqual(make("abc").url, "https://music.youtube.com/watch?v=abc")

    def test_label(self):
        self.assertEqual(Track("abc", "Title", artist="Artist").label(), "Title — Artist")
        self.assertEqual(Track("abc", "Title").label(), "Title")

    def test_roundtrip(self):
        track = Track("abc", "Title", "Artist", "Album", 200)
        self.assertEqual(Track.from_dict(track.to_dict()), track)

    def test_from_dict_rejects_incomplete(self):
        with self.assertRaises(ValueError):
            Track.from_dict({"title": "no id"})

    def test_load_tracks_accepts_list_and_object(self):
        payload = [make("a").to_dict()]
        self.assertEqual(load_tracks(json.dumps(payload))[0].video_id, "a")
        self.assertEqual(load_tracks(json.dumps({"tracks": payload}))[0].video_id, "a")


class QueueTest(unittest.TestCase):
    def setUp(self):
        self.queue = Queue(tracks=[make("a"), make("b"), make("c")])

    def test_starts_with_no_current(self):
        self.assertIsNone(self.queue.current)

    def test_walk_forward_and_stop(self):
        self.assertEqual(self.queue.next().video_id, "a")
        self.assertEqual(self.queue.next().video_id, "b")
        self.assertEqual(self.queue.next().video_id, "c")
        self.assertIsNone(self.queue.next())
        self.assertEqual(self.queue.current.video_id, "c")

    def test_repeat_wraps(self):
        self.queue.repeat = True
        for _ in range(3):
            self.queue.next()
        self.assertEqual(self.queue.next().video_id, "a")

    def test_prev(self):
        self.queue.next()
        self.assertIsNone(self.queue.prev())
        self.queue.jump(2)
        self.assertEqual(self.queue.prev().video_id, "a")

    def test_jump_is_one_based(self):
        self.assertEqual(self.queue.jump(3).video_id, "c")
        self.assertIsNone(self.queue.jump(4))
        self.assertIsNone(self.queue.jump(0))

    def test_add_and_len(self):
        self.assertEqual(self.queue.add(make("d")), 3)
        self.assertEqual(len(self.queue), 4)

    def test_remove_keeps_cursor_on_same_song(self):
        self.queue.jump(2)
        removed = self.queue.remove(1)
        self.assertEqual(removed.video_id, "a")
        self.assertEqual(self.queue.current.video_id, "b")

    def test_remove_last_when_current(self):
        self.queue.jump(3)
        self.queue.remove(3)
        self.assertEqual(self.queue.current.video_id, "b")

    def test_clear(self):
        self.queue.jump(1)
        self.queue.clear()
        self.assertIsNone(self.queue.current)
        self.assertEqual(len(self.queue), 0)

    def test_roundtrip(self):
        self.queue.jump(2)
        restored = Queue.from_dict(self.queue.to_dict())
        self.assertEqual(restored.current.video_id, "b")
        self.assertEqual(len(restored), 3)

    def test_roundtrip_drops_bad_entries(self):
        data = {"tracks": [{"title": "bad"}, make("a").to_dict()], "index": 9}
        restored = Queue.from_dict(data)
        self.assertEqual(len(restored), 1)
        self.assertEqual(restored.index, 0)

    def test_shuffle_keeps_current(self):
        self.queue.jump(2)
        self.queue.shuffle()
        self.assertEqual(self.queue.current.video_id, "b")
        self.assertEqual(sorted(t.video_id for t in self.queue.tracks), ["a", "b", "c"])


if __name__ == "__main__":
    unittest.main()
