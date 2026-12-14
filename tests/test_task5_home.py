"""Task 5: home sections — labels, dedupe (Recent wins), TIME, truncation."""

import os
import shutil
import tempfile
import unittest

from bitchord import lyrics as lyrics_mod
from bitchord import store
from bitchord.queue import Track
from bitchord.tui import BitChordApp, _ellipsize_display, _home_table_widths
from bitchord.ui import format_duration
from tests.test_tui import SONGS, FakeEngine


class EllipsizeDisplayTests(unittest.TestCase):
    def test_short_text_unchanged(self) -> None:
        self.assertEqual(_ellipsize_display("Instant Crush", 30), "Instant Crush")

    def test_long_title_ends_with_ellipsis_at_width(self) -> None:
        out = _ellipsize_display("A very long song title that goes on and on", 12)
        self.assertTrue(out.endswith("…"))
        self.assertEqual(lyrics_mod.display_width(out), 12)

    def test_wide_chars_count_by_display_width(self) -> None:
        out = _ellipsize_display("가나다라마바사아자차카", 8)
        self.assertTrue(out.endswith("…"))
        self.assertLessEqual(lyrics_mod.display_width(out), 8)

    def test_table_widths_fit_terminal(self) -> None:
        title_w, artist_w, time_w = _home_table_widths(110)
        self.assertEqual(time_w, 8)
        self.assertLess(title_w + artist_w + time_w, 110)
        self.assertGreater(title_w, artist_w)


class HomeSectionsTests(unittest.IsolatedAsyncioTestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.mkdtemp()
        self.old = {k: os.environ.get(k) for k in ("XDG_CONFIG_HOME", "XDG_DATA_HOME")}
        os.environ["XDG_CONFIG_HOME"] = os.path.join(self.tmp, "config")
        os.environ["XDG_DATA_HOME"] = os.path.join(self.tmp, "data")

    def tearDown(self) -> None:
        for key, value in self.old.items():
            if value is None:
                os.environ.pop(key, None)
            else:
                os.environ[key] = value
        shutil.rmtree(self.tmp, ignore_errors=True)

    def _app(self):
        return BitChordApp(
            search_fn=lambda *a, **k: [],
            home_fn=lambda n=8: ("", []),
            engine=FakeEngine(),
        )

    async def test_recent_time_is_duration_and_columns_exist(self) -> None:
        store.add_history(SONGS[0])
        store.add_history(SONGS[1])
        app = self._app()
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            table = app.query_one("#recent")
            labels = [str(c.label.plain if hasattr(c.label, "plain") else c.label) for c in table.columns.values()]
            self.assertEqual(labels, ["ART", "TITLE", "ARTIST", "TIME"])
            self.assertEqual(table.row_count, 2)
            self.assertEqual(table.get_row_at(0)[3], format_duration(SONGS[1].duration))
            self.assertEqual(table.get_row_at(1)[3], format_duration(SONGS[0].duration))

    async def test_recommendations_exclude_recent_songs(self) -> None:
        store.add_history(SONGS[0])
        app = self._app()
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            fresh = Track(video_id="zzz", title="Fresh Song", artist="Someone", duration=100)
            app.show_made("For you", [SONGS[0], fresh, fresh])
            await pilot.pause()
            self.assertEqual([t.video_id for t in app.made_tracks], ["zzz"])
            self.assertEqual(len(app.query("#picks-cards .pick-card")), 1)

    async def test_long_recent_title_truncated_with_ellipsis(self) -> None:
        long_track = Track(
            video_id="long1",
            title="A Really Quite Extraordinarily Long Song Title Indeed",
            artist="Some Artist With A Long Name Too",
            duration=200,
        )
        store.add_history(long_track)
        app = self._app()
        async with app.run_test(size=(80, 35)) as pilot:
            await pilot.pause()
            table = app.query_one("#recent")
            title_w, artist_w, _ = _home_table_widths(80)
            self.assertTrue(table.get_row_at(0)[1].endswith("…"))
            self.assertLessEqual(lyrics_mod.display_width(table.get_row_at(0)[1]), title_w)
            self.assertLessEqual(lyrics_mod.display_width(table.get_row_at(0)[2]), artist_w)


if __name__ == "__main__":
    unittest.main()
