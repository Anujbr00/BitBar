"""Task 3: player panel status, queue position, responsive cover box."""

import unittest

from bitchord.queue import Track
from bitchord.tui import BitChordApp, Snapshot, _player_status
from tests.test_tui import SONGS, FakeEngine


def snap(**kw):
    base = dict(current=SONGS[0], position=10.0, duration=200.0, paused=False, idle=False)
    base.update(kw)
    return Snapshot(**base)


class PlayerStatusTests(unittest.TestCase):
    def test_playing_paused_buffering(self) -> None:
        self.assertEqual(_player_status(snap()), "playing")
        self.assertEqual(_player_status(snap(paused=True)), "paused")
        self.assertEqual(_player_status(snap(position=0.0, idle=True)), "buffering")
        self.assertEqual(_player_status(snap(current=None)), "")
        self.assertEqual(_player_status(None), "")


class ControlsTextTests(unittest.TestCase):
    def test_controls_show_transport_volume_eq_repeat_queue(self) -> None:
        app = BitChordApp(
            search_fn=lambda *a, **k: [],
            home_fn=lambda n=8: ("", []),
            engine=FakeEngine(),
        )
        app.engine.queue.add(Track(video_id="b", title="B", artist="X"))
        app.engine.queue.add(Track(video_id="c", title="C", artist="X"))
        text = app.controls_text(snap(queue_length=3, queue_index=1, volume=50, paused=True))
        self.assertIn("⏮", text)
        self.assertIn("▶", text)
        self.assertIn("⏭", text)
        self.assertIn("vol", text)
        self.assertIn("eq", text)
        self.assertIn("repeat", text)
        self.assertIn("queue 2/3", text)


class PanelLayoutTests(unittest.IsolatedAsyncioTestCase):
    async def test_panel_visible_and_status_shown(self) -> None:
        app = BitChordApp(
            search_fn=lambda *a, **k: [],
            home_fn=lambda n=8: ("", []),
            engine=FakeEngine(),
        )
        async with app.run_test(size=(110, 35)) as pilot:
            await pilot.pause()
            self.assertTrue(bool(app.query_one("#player")))
            self.assertTrue(bool(app.query_one("#player-side")))
            self.assertGreaterEqual(app.query_one("#player").size.height, 7)
            self.assertLessEqual(app.query_one("#player").size.height, 9)
            app.engine.play(SONGS[0])
            app.draw_now(app.engine.snapshot())
            await pilot.pause()
            now_text = str(app.query_one("#now").render())
            self.assertTrue("PLAYING" in now_text or "BUFFERING" in now_text, now_text)
            self.assertIn(clean_title(SONGS[0]), now_text)

    async def test_narrow_terminal_hides_cover_box(self) -> None:
        app = BitChordApp(
            search_fn=lambda *a, **k: [],
            home_fn=lambda n=8: ("", []),
            engine=FakeEngine(),
        )
        async with app.run_test(size=(50, 30)) as pilot:
            await pilot.pause()
            app._apply_width_rules()
            self.assertFalse(app.query_one("#cover-box").display)


def clean_title(track) -> str:
    from bitchord.ui import clean_text

    return clean_text(track.title)


if __name__ == "__main__":
    unittest.main()
