"""Autoplay similar music: fake radio client, no network.

Covers: triggers at 1 remaining, dedupes vs queue + last 50 played,
respects the autoplay toggle and repeat, handles empty/failed answers,
and a headless smoke (empty queue -> songs get queued and play).
"""

from __future__ import annotations

import os
import sys
import tempfile
import types
import unittest

from bitchord import store, tui as tui_mod
from bitchord.queue import Queue, Track
from bitchord.tui import BitChordApp
from tests.test_tui import FakeEngine


def _watch(vid: str, title: str = "Song", artist: str = "Artist") -> dict:
    return {
        "videoId": vid,
        "title": title,
        "artists": [{"name": artist}],
        "thumbnails": [{"url": f"https://img/{vid}.jpg"}],
        "length": 200,
    }


class FakeYTMusic:
    """Minimal ytmusicapi stand-in with a known radio list."""

    calls: list = []
    mode = "ok"  # ok | empty | fail

    def __init__(self, *a, **k) -> None:
        pass

    def get_watch_playlist(self, videoId=None, radio=False, limit=25, **kw):
        FakeYTMusic.calls.append(("watch", videoId, radio, limit))
        if FakeYTMusic.mode == "fail":
            raise RuntimeError("network down")
        if FakeYTMusic.mode == "empty":
            return {"tracks": []}
        tracks = [_watch(videoId, "Current Song", "Current Artist")]
        tracks += [_watch(f"r{i}", f"Radio {i}", "Radio Artist") for i in range(1, 8)]
        return {"tracks": tracks}

    def get_song_related(self, videoId=None, **kw):
        FakeYTMusic.calls.append(("related", videoId))
        if FakeYTMusic.mode == "fail":
            raise RuntimeError("network down")
        if FakeYTMusic.mode == "empty":
            return {}
        return {"songs": {"contents": [_watch("x1", "Related 1"), _watch("x2", "Related 2")]}}


def _install_fake() -> None:
    mod = types.ModuleType("ytmusicapi")
    mod.YTMusic = FakeYTMusic  # type: ignore[attr-defined]
    sys.modules["ytmusicapi"] = mod
    return mod


def _radio_calls() -> list:
    return [c for c in FakeYTMusic.calls if c[0] == "watch" and c[2] is True]


class AutoplayTests(unittest.IsolatedAsyncioTestCase):
    def setUp(self) -> None:
        # Same temp-env isolation as tests.test_tui.TuiTests.
        self.tmp = tempfile.mkdtemp()
        self.old = {key: os.environ.get(key) for key in ("XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME")}
        os.environ["XDG_CONFIG_HOME"] = os.path.join(self.tmp, "config")
        os.environ["XDG_DATA_HOME"] = os.path.join(self.tmp, "data")
        os.environ["XDG_CACHE_HOME"] = os.path.join(self.tmp, "cache")
        FakeYTMusic.calls = []
        FakeYTMusic.mode = "ok"
        self._mod = _install_fake()

    def tearDown(self) -> None:
        for key, val in self.old.items():
            if val is None:
                os.environ.pop(key, None)
            else:
                os.environ[key] = val
        sys.modules.pop("ytmusicapi", None)

    def _app_with(self, tracks):
        app = BitChordApp(
            search_fn=lambda *a, **k: [],
            home_fn=lambda n=8: ("", []),
            engine=FakeEngine(),
        )
        for t in tracks:
            app.engine.queue.add(t)
        return app

    async def test_triggers_at_one_remaining_and_appends(self) -> None:
        app = self._app_with([
            Track("cur", "Current", "A", duration=10),
            Track("next1", "Next", "A", duration=10),
        ])
        app.engine.queue.index = 0  # 1 remaining
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            app._maybe_autoplay()
            await pilot.pause()
            # worker runs in a thread; give it a moment via the app loop
            for _ in range(20):
                await pilot.pause()
                if len(app.engine.queue.tracks) > 2:
                    break
            await pilot.pause()
            self.assertTrue(_radio_calls(), "radio request was made")
            vids = [t.video_id for t in app.engine.queue.tracks]
            self.assertIn("r1", vids)
            self.assertNotIn("cur", [t.video_id for t in app.engine.queue.tracks[2:]])
            appended = app.engine.queue.tracks[2:]
            self.assertTrue(all(t.autoplay for t in appended))

    async def test_no_trigger_when_more_than_one_remaining(self) -> None:
        app = self._app_with([
            Track("cur", "Current", "A", duration=10),
            Track("n2", "Two", "A", duration=10),
            Track("n3", "Three", "A", duration=10),
        ])
        app.engine.queue.index = 0  # 2 remaining
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            app._maybe_autoplay()
            await pilot.pause()
            self.assertEqual(_radio_calls(), [])

    async def test_dedupes_against_queue_and_history(self) -> None:
        store.set_config("autoplay", "on")
        # r1 already in queue tail beyond the cursor; r2 in history (played).
        hist = Track("r2", "Radio 2", "Radio Artist")
        store.add_history(hist)
        app = self._app_with([
            Track("cur", "Current", "A", duration=10),
            Track("r1", "Radio 1", "Radio Artist", duration=10),
        ])
        app.engine.queue.index = 0  # 1 remaining; r1 already queued
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            app._maybe_autoplay()
            for _ in range(20):
                await pilot.pause()
                if len(app.engine.queue.tracks) > 2:
                    break
            vids = [t.video_id for t in app.engine.queue.tracks]
            self.assertEqual(vids.count("r1"), 1)
            self.assertNotIn("r2", vids)
            self.assertIn("r3", vids)

    async def test_respects_toggle_and_repeat(self) -> None:
        # Set the toggle before the app starts ticking on its own.
        store.set_config("autoplay", "off")
        app = self._app_with([Track("cur", "Current", "A", duration=10)])
        app.engine.queue.index = 0
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            FakeYTMusic.calls.clear()
            app._maybe_autoplay()
            await pilot.pause()
            await pilot.pause()
            self.assertEqual(_radio_calls(), [], "toggle off")
            store.set_config("autoplay", "on")
            app.engine.queue.repeat = True
            app._maybe_autoplay()
            await pilot.pause()
            self.assertEqual(_radio_calls(), [], "repeat-all")
            app.engine.queue.repeat = False
            app.engine.queue.repeat_one = True
            app._maybe_autoplay()
            await pilot.pause()
            self.assertEqual(_radio_calls(), [], "repeat-one")

    async def test_empty_and_failed_do_not_crash(self) -> None:
        app = self._app_with([Track("cur", "Current", "A", duration=10)])
        app.engine.queue.index = 0
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            store.set_config("autoplay", "on")
            # The mount-time tick may already have topped the queue up;
            # reset to a single-song queue so the empty answer is hit.
            del app.engine.queue.tracks[1:]
            app.engine.queue.index = 0
            app._autoplay_failed_vid = ""
            app._autoplay_inflight = False
            FakeYTMusic.mode = "empty"
            FakeYTMusic.calls.clear()
            app._maybe_autoplay()
            for _ in range(20):
                await pilot.pause()
                if app._note and "Autoplay" in app._note:
                    break
            self.assertIn("Autoplay", app._note)
            FakeYTMusic.mode = "fail"
            app._autoplay_failed_vid = ""
            app._autoplay_inflight = False
            app._maybe_autoplay()
            for _ in range(20):
                await pilot.pause()
                if not app._autoplay_inflight:
                    break
            # still alive; tick must not stall or raise
            app.tick()
            await pilot.pause()

    async def test_headless_smoke_empty_queue_queues_and_plays(self) -> None:
        app = self._app_with([Track("cur", "Current", "A", duration=10)])
        app.engine.queue.index = 0
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            app.tick()
            for _ in range(30):
                await pilot.pause()
                if len(app.engine.queue.tracks) > 1:
                    break
            self.assertGreater(len(app.engine.queue.tracks), 1)
            nxt = app.engine.queue.next()
            self.assertIsNotNone(nxt)
            self.assertTrue(bool(getattr(nxt, "autoplay", False)))


if __name__ == "__main__":
    unittest.main()
