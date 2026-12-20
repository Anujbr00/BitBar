"""A stream that has not started must not be treated as a finished song."""

import os
import shutil
import tempfile
import time
import unittest

from bitchord import store, tui as tui_mod
from bitchord.queue import Queue
from tests.test_tui import SONGS


class IdleMpv:
    """Minimal mpv double that remains idle after accepting a load request."""

    volume = 100

    def __init__(self, *, position=0.0, duration=0.0, idle=True):
        self.position = position
        self.duration = duration
        self.idle = idle
        self.loaded = []

    def load(self, url, start=None, pause=None):
        self.loaded.append(url)

    def state(self):
        return {
            "position": self.position,
            "duration": self.duration,
            "paused": False,
            "idle": self.idle,
        }

    def close(self):
        pass


class StartupPlaybackTests(unittest.IsolatedAsyncioTestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp()
        self.old = {key: os.environ.get(key) for key in ("XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME")}
        os.environ["XDG_CONFIG_HOME"] = os.path.join(self.tmp, "config")
        os.environ["XDG_DATA_HOME"] = os.path.join(self.tmp, "data")
        os.environ["XDG_CACHE_HOME"] = os.path.join(self.tmp, "cache")
        store.set_config("autoplay", "off")

    def tearDown(self):
        for key, value in self.old.items():
            if value is None:
                os.environ.pop(key, None)
            else:
                os.environ[key] = value
        shutil.rmtree(self.tmp, ignore_errors=True)

    def _app_with_idle_stream(self):
        engine = tui_mod.Engine({
            "volume": 100,
            "eq": "flat",
            "cache_mb": 0,
            "upgrade": "off",
            "autoplay": "off",
        })
        engine.mpv = IdleMpv()
        engine.queue.extend(SONGS)
        engine.queue.index = 0
        engine._load(SONGS[0])
        # Force the startup-idle timeout path without sleeping.
        engine.loaded_at = time.monotonic() - 3.0
        app = tui_mod.BitChordApp(
            search_fn=lambda *a, **k: [],
            home_fn=lambda n=8: ("", []),
            engine=engine,
            upgrade=False,
        )
        return app, engine

    async def test_idle_before_first_audio_does_not_advance_queue(self):
        app, engine = self._app_with_idle_stream()
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            app.tick()
            await pilot.pause()
            self.assertEqual(engine.current.video_id, SONGS[0].video_id)
            self.assertEqual(engine.queue.index, 0)
            self.assertFalse(engine.finished)

    async def test_idle_after_audio_started_still_advances_queue(self):
        app, engine = self._app_with_idle_stream()
        engine.mpv.idle = False
        engine.mpv.position = 1.0
        engine.mpv.duration = 180.0
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            app.tick()
            engine.mpv.idle = True
            engine.mpv.duration = 0.0
            engine.loaded_at = time.monotonic() - 3.0
            app.tick()
            await pilot.pause()
            self.assertEqual(engine.current.video_id, SONGS[1].video_id)
            self.assertEqual(engine.queue.index, 1)


if __name__ == "__main__":
    unittest.main()
