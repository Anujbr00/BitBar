"""Tests for the equalizer presets, sleep timer maths and the status command."""

from __future__ import annotations

import contextlib
import io
import os
import shutil
import tempfile
import time
import unittest

from bitchord import cli, extras, store


class PresetTests(unittest.TestCase):
    def test_flat_is_an_empty_filter_chain(self) -> None:
        self.assertEqual(extras.af_string("flat"), "")

    def test_bass_names_mpv_equalizer_bands(self) -> None:
        chain = extras.af_string("bass")
        self.assertIn("equalizer=f=60:t=q:w=1:g=6", chain)
        self.assertEqual(chain.count("equalizer="), len(extras.EQ_PRESETS["bass"]))

    def test_unknown_preset_is_treated_as_flat(self) -> None:
        self.assertEqual(extras.af_string("nonsense"), "")

    def test_cycle_wraps_round(self) -> None:
        self.assertEqual(extras.next_preset("flat"), "bass")
        self.assertEqual(extras.next_preset("loud"), "flat")
        self.assertEqual(extras.next_preset("made-up"), "flat")


class SleepTests(unittest.TestCase):
    def test_seconds_left_counts_down_and_stops_at_zero(self) -> None:
        self.assertEqual(extras.sleep_left(1060.0, 1000.0), 60)
        self.assertEqual(extras.sleep_left(1000.0, 1000.0), 0)
        self.assertEqual(extras.sleep_left(900.0, 1000.0), 0)
        self.assertEqual(extras.sleep_left(None, 1000.0), 0)

    def test_format_left(self) -> None:
        self.assertEqual(extras.format_left(45), "45s")
        self.assertEqual(extras.format_left(125), "2m 05s")
        self.assertEqual(extras.format_left(0), "0s")

    def test_fade_goes_down_to_silence(self) -> None:
        levels = extras.fade_steps(100)
        self.assertEqual(len(levels), extras.FADE_STEPS)
        self.assertEqual(levels[-1], 0)
        self.assertLess(levels[0], 100)
        self.assertEqual(levels, sorted(levels, reverse=True))


class StatusLineTests(unittest.TestCase):
    def test_line_has_mark_artist_title_and_times(self) -> None:
        state = {"title": "Get Lucky", "artist": "Daft Punk", "position": 84, "duration": 369, "paused": False}
        self.assertEqual(extras.status_line(state), "♫ Daft Punk - Get Lucky 1:24/6:09")

    def test_paused_uses_a_pause_mark(self) -> None:
        state = {"title": "Get Lucky", "artist": "Daft Punk", "position": 84, "duration": 369, "paused": True}
        self.assertTrue(extras.status_line(state).startswith("⏸"))

    def test_no_state_is_no_line(self) -> None:
        self.assertIsNone(extras.status_line(None))
        self.assertIsNone(extras.status_line({}))
        self.assertIsNone(extras.status_line({"title": "", "artist": "x"}))


class StatusCommandTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.mkdtemp()
        self.old = {key: os.environ.get(key) for key in ("XDG_CONFIG_HOME", "XDG_DATA_HOME")}
        os.environ["XDG_CONFIG_HOME"] = os.path.join(self.tmp, "config")
        os.environ["XDG_DATA_HOME"] = os.path.join(self.tmp, "data")

    def tearDown(self) -> None:
        for key, value in self.old.items():
            if value is None:
                os.environ.pop(key, None)
            else:
                os.environ[key] = value
        shutil.rmtree(self.tmp, ignore_errors=True)

    def run_cli(self, *args: str) -> tuple[int, str]:
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            code = cli.main(list(args))
        return code, out.getvalue()

    def test_prints_one_line_when_a_song_plays(self) -> None:
        store.save_now(
            {"title": "Instant Crush", "artist": "Daft Punk", "position": 5, "duration": 337, "at": time.time()}
        )
        code, out = self.run_cli("status", "--line")
        self.assertEqual(code, 0)
        self.assertEqual(len(out.strip().splitlines()), 1)

    def test_quiet_when_nothing_is_playing(self) -> None:
        store.clear_now()
        code, out = self.run_cli("status", "--line")
        self.assertEqual(code, 0)
        self.assertEqual(out, "")

    def test_quiet_when_the_file_is_old(self) -> None:
        store.save_now({"title": "Old Song", "artist": "x", "position": 1, "duration": 2, "at": 0})
        code, out = self.run_cli("status", "--line")
        self.assertEqual(code, 0)
        self.assertEqual(out, "")

    def test_eq_preset_is_saved_in_the_config(self) -> None:
        store.set_config("eq", "vocal")
        self.assertEqual(store.load_config()["eq"], "vocal")

    def test_no_saved_keys_gives_the_defaults(self) -> None:
        self.assertEqual(store.load_keybinds(), store.DEFAULT_KEYBINDS)

    def test_a_saved_key_overrides_only_that_action(self) -> None:
        store.save_keybind("toggle", "p")
        effective = store.load_keybinds()
        self.assertEqual(effective["toggle"], "p")
        self.assertEqual(effective["next_track"], store.DEFAULT_KEYBINDS["next_track"])
        self.assertEqual(store.load_config()["keybinds"], {"toggle": "p"})

    def test_reset_forgets_the_saved_keys(self) -> None:
        store.save_keybind("toggle", "p")
        store.reset_keybinds()
        self.assertEqual(store.load_keybinds()["toggle"], store.DEFAULT_KEYBINDS["toggle"])
        self.assertEqual(store.load_config()["keybinds"], {})

    def test_bad_saved_keys_fall_back_to_the_defaults(self) -> None:
        store.save_config({"keybinds": {"toggle": 5, "bogus": "x", "next_track": "p,q"}})  # type: ignore[arg-type]
        effective = store.load_keybinds()
        self.assertEqual(effective["toggle"], store.DEFAULT_KEYBINDS["toggle"])
        self.assertEqual(effective["next_track"], store.DEFAULT_KEYBINDS["next_track"])
        self.assertNotIn("bogus", effective)

    def test_keybinds_can_be_set_as_json_from_the_cli(self) -> None:
        store.set_config("keybinds", '{"toggle": "p"}')
        self.assertEqual(store.load_keybinds()["toggle"], "p")


if __name__ == "__main__":
    unittest.main()
