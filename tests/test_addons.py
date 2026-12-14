"""Addon tests against a small fake server on localhost: no internet needed."""

from __future__ import annotations

import contextlib
import http.server
import io
import json
import os
import shutil
import tempfile
import threading
import time
import unittest
import urllib.parse
from pathlib import Path
from unittest import mock

from bitchord import addons, cli, store
from bitchord.queue import Track

try:
    from bitchord import tui as tui_mod
except ImportError:  # textual is an optional extra
    tui_mod = None

TOKEN = "SECRET-TOKEN-1234567890"
MANIFEST = {
    "id": "test.addon",
    "name": "Test Addon",
    "version": "1.0.0",
    "description": "A small fake addon",
    "types": ["track", "album", "artist", "playlist"],
    "resources": ["search", "stream", "settings", "catalog", "isrc", "notifications"],
    "settings": [
        {"id": "quality", "type": "select", "options": ["max", "hires", "lossless", "high"], "default": "max"},
        {"id": "atmos", "type": "toggle", "options": [True, False], "default": False},
    ],
    "catalogs": [{"id": "top_tracks", "name": "Top tracks"}],
}
DASH_MANIFEST = {
    "id": "unified.addon",
    "name": "Unified",
    "version": "2.0.0",
    "types": ["track"],
    "resources": ["search", "stream", "settings"],
    "settings": [
        {"key": "atmos_codec", "type": "select", "options": ["off", "eac3_joc", "ac4"], "default": "off"}
    ],
    "catalogs": [],
}
DASH_TRACK = {
    "id": "tidal:29722847",
    "sourceId": "29722847",
    "title": "One More Time",
    "artist": "Daft Punk",
    "album": "Discovery",
    "duration": 320,
    "format": "flac",
    "audioQuality": "LOSSLESS",
    "provider": "Tidal",
}
DASH_STREAM = {
    "url": "http://127.0.0.1/audio/stream.mpd?token=abc",
    "format": "dash",
    "quality": "Tidal · Hi-Res FLAC (DASH)",
    "streamQuality": "[Tidal] HI_RES_LOSSLESS",
    "provider": "Tidal",
    "codec": "flac",
    "container": "mp4",
    "manifest": "dash",
    "bitDepth": 24,
    "encrypted": False,
}
TRACK = {
    "id": "tr-1",
    "title": "Get Lucky",
    "artist": "Daft Punk",
    "album": "Random Access Memories",
    "duration": 369,
    "isrc": "USQX91300105",
    "artworkURL": "http://example/cover.jpg",
    "isHiRes": False,
    "isAtmos": False,
    "isAtmosOnly": False,
    "infotext": "16bit/44.1khz",
}
STREAM = {
    "url": "http://127.0.0.1/audio.flac",
    "title": "Get Lucky",
    "format": "flac",
    "quality": "16bit/44.1khz",
    "codec": "flac",
    "container": "flac",
    "sampleRate": 44100,
    "bitDepth": 16,
    "isrc": "USQX91300105",
}


class Handler(http.server.BaseHTTPRequestHandler):
    requests: list[str] = []

    def log_message(self, *args) -> None:  # keep the test output quiet
        pass

    def reply(self, body: object, content_type: str = "application/json") -> None:
        raw = body if isinstance(body, bytes) else json.dumps(body).encode()
        self.send_response(200)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)

    def do_GET(self) -> None:
        parsed = urllib.parse.urlparse(self.path)
        Handler.requests.append(self.path)
        path = urllib.parse.unquote(parsed.path)
        prefix = f"/{TOKEN}"
        if path.startswith(prefix):
            path = path[len(prefix) :]
        if path == "/quality/manifest.json":
            self.reply(DASH_MANIFEST)
        elif path.startswith("/quality/stream/"):
            track_id = path.rsplit("/", 1)[-1]
            if track_id == DASH_TRACK["id"]:
                answer = dict(DASH_STREAM)
                answer["expiresAt"] = int((__import__("time").time() + 3600) * 1000)
                self.reply(answer)
            else:
                self.reply({"error": "Unknown source for track", "code": "UPSTREAM_FAILED"})
        elif path == "/quality/search":
            query = urllib.parse.parse_qs(parsed.query)
            if "q" in query:
                self.reply({"tracks": [DASH_TRACK], "albums": [], "artists": [], "playlists": []})
            else:
                self.reply({"tracks": [], "albums": [], "artists": [], "playlists": []})
        elif path == "/manifest.json":
            self.reply(MANIFEST)
        elif path == "/search":
            query = urllib.parse.parse_qs(parsed.query)
            if "q" not in query:
                self.reply({"tracks": [], "albums": [], "artists": [], "playlists": []})
            else:
                self.reply({"tracks": [TRACK], "albums": [], "artists": [], "playlists": []})
        elif path == "/stream/tr-1":
            self.reply(STREAM)
        elif path.startswith("/catalog/track/"):
            self.reply({"items": [TRACK]})
        elif path == "/audio.flac":
            self.reply(b"fLaC" + b"0" * 2048, "audio/flac")
        else:
            # Like the real addon: a wrong path gives the landing page with 200.
            self.reply(b"<html>landing page</html>", "text/html")


class AddonTestBase(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.mkdtemp()
        self.old_env = {
            key: os.environ.get(key)
            for key in ("XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME")
        }
        os.environ["XDG_CONFIG_HOME"] = os.path.join(self.tmp, "config")
        os.environ["XDG_DATA_HOME"] = os.path.join(self.tmp, "data")
        os.environ["XDG_CACHE_HOME"] = os.path.join(self.tmp, "cache")
        Handler.requests = []
        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()
        port = self.server.server_address[1]
        self.base = f"http://127.0.0.1:{port}/{TOKEN}"

    def tearDown(self) -> None:
        self.server.shutdown()
        self.server.server_close()
        for key, value in self.old_env.items():
            if value is None:
                os.environ.pop(key, None)
            else:
                os.environ[key] = value
        shutil.rmtree(self.tmp, ignore_errors=True)

    def saved(self) -> addons.Addon:
        addon = addons.add_from_url(self.base)
        addons.save_addons([addon])
        return addon


class ManifestTests(AddonTestBase):
    def test_manifest_gives_name_id_and_default_settings(self) -> None:
        addon = addons.add_from_url(self.base)
        self.assertEqual(addon.name, "Test Addon")
        self.assertEqual(addon.id, "test.addon")
        self.assertEqual(addon.settings, {"quality": "max", "atmos": False})
        self.assertIn("stream", addon.resources)
        self.assertEqual([item["id"] for item in addon.catalogs], ["top_tracks"])

    def test_the_token_is_masked(self) -> None:
        addon = addons.add_from_url(self.base)
        self.assertNotIn(TOKEN, addon.masked)
        self.assertIn("…", addon.masked)
        self.assertIn("127.0.0.1", addon.masked)

    def test_a_wrong_url_that_answers_html_is_refused(self) -> None:
        with self.assertRaises(addons.AddonError) as caught:
            addons.add_from_url(self.base + "/nope")
        self.assertIn("JSON", str(caught.exception))
        self.assertNotIn(TOKEN, str(caught.exception))

    def test_a_dead_addon_gives_a_short_error_without_the_url(self) -> None:
        with self.assertRaises(addons.AddonError) as caught:
            addons.add_from_url("http://127.0.0.1:1/" + TOKEN)
        message = str(caught.exception)
        self.assertNotIn(TOKEN, message)
        self.assertNotIn("http", message)

    def test_masked_base_without_a_path(self) -> None:
        self.assertEqual(addons.mask("https://example.com"), "example.com")

    def test_a_long_part_in_the_middle_is_masked(self) -> None:
        masked = addons.mask("https://zerounified.example/fake-token-value-abcdefghij/quality")
        self.assertNotIn("fake-token-value-abcdefghij", masked)
        self.assertIn("fake…", masked)
        self.assertIn("quality", masked)

    def test_find_accepts_part_of_a_name(self) -> None:
        addon = addons.Addon(name="Unified (P anujbr00)", id="u", base="https://h.example/longtokenvalue123")
        addons.save_addons([addon])
        self.assertEqual(addons.find("Unified").name, addon.name)
        self.assertEqual(addons.find("unified").name, addon.name)

    def test_redact_cuts_a_long_id(self) -> None:
        addon = addons.Addon(
            name="Unified", id="com.unified.fake-token-value-abcdefghij", base="https://h.example/fake-token-value-abcdefghij/quality"
        )
        self.assertNotIn("fake-token-value-abcdefghij", addon.redact(addon.id))


class SearchTests(AddonTestBase):
    def test_search_returns_tracks_from_the_addon(self) -> None:
        addon = addons.add_from_url(self.base)
        tracks = addons.search_tracks(addon, "daft punk")
        self.assertEqual(len(tracks), 1)
        track = tracks[0]
        self.assertEqual(track.title, "Get Lucky")
        self.assertEqual(track.artist, "Daft Punk")
        self.assertEqual(track.duration, 369)
        self.assertTrue(track.is_addon)
        self.assertEqual(track.source, "Test Addon")

    def test_search_uses_the_name_q(self) -> None:
        addon = addons.add_from_url(self.base)
        addons.search_tracks(addon, "daft punk")
        self.assertTrue(any("/search" in path and "q=daft+punk" in path for path in Handler.requests))

    def test_quality_setting_goes_into_the_query(self) -> None:
        addon = addons.add_from_url(self.base)
        addons.search_tracks(addon, "x")
        self.assertTrue(any("quality=max" in path for path in Handler.requests))
        Handler.requests = []
        addon.settings["quality"] = "hires"
        addons.search_tracks(addon, "x")
        self.assertTrue(any("quality=hires" in path for path in Handler.requests))

    def test_atmos_is_only_sent_when_on(self) -> None:
        addon = addons.add_from_url(self.base)
        addons.search_tracks(addon, "x")
        self.assertFalse(any("atmos" in path for path in Handler.requests))
        Handler.requests = []
        addon.settings["atmos"] = True
        addons.search_tracks(addon, "x")
        self.assertTrue(any("atmos=true" in path for path in Handler.requests))

    def test_empty_answer_without_q(self) -> None:
        addon = addons.add_from_url(self.base)
        self.assertEqual(addons.search_tracks(addon, ""), [])


class StreamTests(AddonTestBase):
    def test_stream_returns_the_url_and_metadata(self) -> None:
        addon = addons.add_from_url(self.base)
        info = addons.stream(addon, "tr-1")
        self.assertEqual(info["url"], "http://127.0.0.1/audio.flac")
        self.assertEqual(info["format"], "flac")
        self.assertEqual(addons.quality_label(info), "flac 16/44")

    def test_hires_stream_label(self) -> None:
        self.assertEqual(addons.quality_label({"codec": "flac", "bitDepth": 24, "sampleRate": 96000}), "HiRes 24/96")

    def test_label_without_rate_still_works(self) -> None:
        self.assertEqual(addons.quality_label({"codec": "flac"}), "flac")
        self.assertEqual(addons.quality_label({}), "")

    def test_catalog_returns_tracks(self) -> None:
        addon = addons.add_from_url(self.base)
        self.assertEqual(len(addons.catalog(addon, "top_tracks")), 1)


class BaseShapeTests(unittest.TestCase):
    def test_a_manifest_url_loses_manifest_json_and_keeps_the_query(self) -> None:
        base = addons.base_from_url("https://host.example/SECRET/quality/manifest.json?sources=tidal")
        self.assertEqual(base, "https://host.example/SECRET/quality?sources=tidal")

    def test_a_token_url_stays_as_it_is(self) -> None:
        self.assertEqual(addons.base_from_url("https://host.example/SECRET"), "https://host.example/SECRET")
        self.assertEqual(addons.base_from_url("https://host.example/SECRET/"), "https://host.example/SECRET")

    def test_urls_keep_the_base_query_next_to_the_new_parameters(self) -> None:
        base = "https://host.example/SECRET/quality?sources=tidal"
        url = addons._url(base, "/search", {"q": "daft punk"})
        self.assertIn("/SECRET/quality/search", url)
        self.assertIn("sources=tidal", url)
        self.assertIn("q=daft+punk", url)


class DashTests(AddonTestBase):
    def dash_url(self) -> str:
        return f"{self.base}/quality/manifest.json?sources=tidal"

    def dash_addon(self) -> addons.Addon:
        addon = addons.add_from_url(self.dash_url())
        addons.save_addons([addon])
        return addon

    def test_manifest_is_read_at_the_mode_path(self) -> None:
        addon = addons.add_from_url(self.dash_url())
        self.assertEqual(addon.name, "Unified")
        self.assertEqual(addon.settings, {"atmos_codec": "off"})
        self.assertIn("sources=tidal", addon.base)
        self.assertIn("quality/manifest.json", " ".join(Handler.requests))

    def test_colon_id_survives_search(self) -> None:
        addon = addons.add_from_url(self.dash_url())
        tracks = addons.search_tracks(addon, "daft punk")
        self.assertEqual(tracks[0].video_id, "tidal:29722847")
        # The cache key stays file-safe: the colon becomes an underscore, and the
        # source name keeps two addons with the same id apart.
        self.assertTrue(tracks[0].cache_key.endswith("tidal_29722847"))
        self.assertNotIn(":", tracks[0].cache_key)
        self.assertEqual(tracks[0].source, "Unified")

    def test_stream_answer_is_dash(self) -> None:
        addon = addons.add_from_url(self.dash_url())
        info = addons.stream(addon, "tidal:29722847")
        self.assertTrue(addons.is_dash(info))
        self.assertIn("manifest", info)
        self.assertEqual(info["bitDepth"], 24)
        self.assertIsNone(info.get("sampleRate"))

    def test_an_mpd_url_alone_counts_as_dash(self) -> None:
        self.assertTrue(addons.is_dash({"url": "https://x/y/stream.mpd?token=1"}))
        self.assertFalse(addons.is_dash({"url": "https://x/y/song.flac"}))

    def test_quality_uses_stream_quality_when_numbers_are_missing(self) -> None:
        self.assertEqual(addons.quality_label(DASH_STREAM), "hi res lossless")
        self.assertEqual(addons.quality_label({"codec": "flac", "bitDepth": 24, "sampleRate": 48000}), "flac 24/48")

    def test_expiry_accepts_seconds_and_milliseconds(self) -> None:
        self.assertEqual(addons.expiry_of({"expiresAt": 1_800_000_000}), 1_800_000_000)
        self.assertEqual(addons.expiry_of({"expiresAt": 1_800_000_000_000}), 1_800_000_000)
        self.assertIsNone(addons.expiry_of({}))

    def test_atmos_codec_becomes_atmos_auto(self) -> None:
        addon = addons.add_from_url(self.dash_url())
        self.assertNotIn("atmos", addons.params(addon))
        addon.settings["atmos_codec"] = "eac3_joc"
        self.assertEqual(addons.params(addon)["atmos"], "auto")
        addon.settings["atmos_codec"] = "off"
        self.assertNotIn("atmos", addons.params(addon))

    def test_no_quality_setting_means_no_quality_parameter(self) -> None:
        addon = addons.add_from_url(self.dash_url())
        self.assertNotIn("quality", addons.params(addon))


class EngineDashTests(AddonTestBase):
    """The engine must hand the .mpd url to mpv, and keep the url with its expiry."""

    class FakeMpv:
        volume = 50

        def __init__(self) -> None:
            self.loaded: list[str] = []

        def load(self, url: str) -> None:
            self.loaded.append(url)

    def setUp(self) -> None:
        super().setUp()
        if tui_mod is None:
            self.skipTest("textual is not installed")
        self.addon = addons.add_from_url(f"{self.base}/quality/manifest.json?sources=tidal")
        addons.save_addons([self.addon])
        self.track = addons.search_tracks(self.addon, "daft punk")[0]
        self.engine = tui_mod.Engine({"volume": 50, "cache_mb": 500})
        self.engine.mpv = self.FakeMpv()

    def test_mpv_gets_the_mpd_url_unchanged(self) -> None:
        self.engine._load(self.track)
        self.assertEqual(self.engine.mpv.loaded[-1], DASH_STREAM["url"])
        self.assertEqual(self.track.quality, "hi res lossless")

    def test_no_plain_file_is_saved_for_dash(self) -> None:
        self.engine._load(self.track)
        self.assertIsNone(self.engine.cache.get(self.track.cache_key))
        self.assertEqual(self.engine._saving, set())  # no download thread for DASH

    def test_the_stream_url_and_expiry_are_saved(self) -> None:
        self.engine._load(self.track)
        entry = self.engine.cache.get_stream(self.track.cache_key)
        self.assertIsNotNone(entry)
        self.assertEqual(entry["url"], DASH_STREAM["url"])
        self.assertGreater(entry["expires_at"], __import__("time").time())

    def test_a_fresh_saved_url_is_used_without_asking_again(self) -> None:
        self.engine._load(self.track)
        before = len([path for path in Handler.requests if "/quality/stream/" in path])
        second = tui_mod.Engine({"volume": 50, "cache_mb": 500})
        second.mpv = self.FakeMpv()
        second._load(self.track)
        after = len([path for path in Handler.requests if "/quality/stream/" in path])
        self.assertEqual(before, after)
        self.assertEqual(second.mpv.loaded[-1], DASH_STREAM["url"])

    def test_an_expired_url_is_fetched_again(self) -> None:
        self.engine.cache.set_stream(self.track.cache_key, "http://old/stream.mpd", expires_at=1.0)
        before = len([path for path in Handler.requests if "/quality/stream/" in path])
        self.engine._load(self.track)
        after = len([path for path in Handler.requests if "/quality/stream/" in path])
        self.assertEqual(after, before + 1)
        self.assertEqual(self.engine.mpv.loaded[-1], DASH_STREAM["url"])

    def test_a_direct_file_addon_still_gives_another_url_to_mpv(self) -> None:
        direct = addons.add_from_url(self.base)
        addons.save_addons([direct])
        track = addons.search_tracks(direct, "daft punk")[0]
        self.engine._load(track)
        self.assertEqual(self.engine.mpv.loaded[-1], STREAM["url"])
        self.assertFalse(addons.is_dash(addons.stream(direct, "tr-1")))


class UpgradeTests(AddonTestBase):
    """YouTube plays first; an addon may replace the stream in the background."""

    class FakeMpv:
        volume = 50

        def __init__(self, position: float = 42.5, paused: bool = False) -> None:
            self.loaded: list[str] = []
            self.calls: list[tuple] = []
            self.position = position
            self.paused = paused

        def load(self, url: str, start: float | None = None, pause: bool | None = None) -> None:
            self.loaded.append(url)
            self.calls.append((url, start, pause))

        def state(self) -> dict:
            return {"position": self.position, "duration": 300.0, "paused": self.paused}

    def setUp(self) -> None:
        super().setUp()
        if tui_mod is None:
            self.skipTest("textual is not installed")
        self.addon = addons.add_from_url(self.base)
        addons.save_addons([self.addon])
        self.engine = tui_mod.Engine({"volume": 50, "cache_mb": 0})
        self.engine.mpv = self.FakeMpv()
        self.track = Track("yt-1", "Get Lucky", "Daft Punk", duration=369)

    def wait_for_upgrade(self, timeout: float = 2.0) -> str:
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            state = self.engine.upgrade_state
            if state != "asking":
                return state
            threading.Event().wait(0.01)
        return self.engine.upgrade_state

    def test_youtube_plays_first_then_the_addon_stream_is_ready(self) -> None:
        self.engine._load(self.track)
        self.assertEqual(self.engine.mpv.loaded[0], self.track.url)
        self.assertEqual(self.wait_for_upgrade(), "ready")
        self.assertIsNotNone(self.engine.pending)
        self.assertEqual(self.engine.pending["addon"], self.addon.name)
        self.assertEqual(self.engine.pending["url"], STREAM["url"])

    def test_the_swap_keeps_the_position_and_the_pause_state(self) -> None:
        self.engine.queue.add(self.track)
        self.engine.queue.index = 0
        self.engine.mpv.position = 123.4
        self.engine.mpv.paused = True
        self.engine.playback_started = True
        self.engine.pending = {"url": STREAM["url"], "quality": "flac 16/44", "addon": "Test Addon"}
        self.assertTrue(self.engine.apply_pending_upgrade())
        self.assertFalse(self.engine.playback_started)
        self.assertEqual(self.engine.mpv.calls[-1], (STREAM["url"], 123.4, True))
        self.assertEqual(self.track.quality, "flac 16/44")
        self.assertEqual(self.engine.source_label(), "YouTube + Test Addon")

    def test_a_slow_addon_does_not_block_playback(self) -> None:
        started_work = threading.Event()
        release_work = threading.Event()

        def slow(addon, query, limit=10):
            started_work.set()
            release_work.wait(1.0)
            return []

        with mock.patch.object(tui_mod.addons, "search_tracks", side_effect=slow):
            started = time.monotonic()
            self.engine._load(self.track)
            took = time.monotonic() - started
            self.assertLess(took, 0.5)
            self.assertTrue(started_work.wait(1.0), "background add-on lookup did not start")
            self.assertEqual(self.engine.mpv.loaded, [self.track.url])
            self.assertEqual(self.engine.upgrade_state, "asking")
            release_work.set()
            self.assertEqual(self.wait_for_upgrade(1.0), "failed")
        self.assertEqual(self.engine.mpv.loaded, [self.track.url])
        self.assertIsNone(self.engine.pending)

    def test_a_failed_addon_leaves_youtube_playing(self) -> None:
        with mock.patch.object(tui_mod.addons, "search_tracks", side_effect=addons.AddonError("down")):
            self.engine._load(self.track)
            self.assertEqual(self.wait_for_upgrade(), "failed")
        self.assertEqual(self.engine.mpv.loaded[-1], self.track.url)
        self.assertIsNone(self.engine.pending)
        self.assertEqual(self.engine.take_note(), "")

    def test_a_bad_swap_goes_back_to_youtube_quietly(self) -> None:
        calls = {"count": 0}
        real_load = self.engine.mpv.load

        def flaky(url, start=None, pause=None):
            calls["count"] += 1
            if calls["count"] == 1:
                raise tui_mod.player_mod.PlayerError("cannot load")
            return real_load(url, start=start, pause=pause)

        self.engine.queue.add(self.track)
        self.engine.queue.index = 0
        self.engine.mpv.load = flaky
        self.engine.mpv.position = 33.0
        self.engine.pending = {"url": STREAM["url"], "quality": "flac 16/44", "addon": "Test Addon"}
        self.assertFalse(self.engine.apply_pending_upgrade())
        self.assertEqual(self.engine.mpv.loaded[-1], self.track.url)
        self.assertEqual(self.engine.upgrade_state, "failed")
        self.assertEqual(self.engine.take_note(), "")

    def test_a_skip_cancels_the_addon_request(self) -> None:
        started = threading.Event()
        release = threading.Event()

        def slow(addon, query, limit=10):
            started.set()
            release.wait(1.0)
            return [Track("tr-1", "Get Lucky", "Daft Punk", duration=369)]

        second = Track("yt-2", "Instant Crush", "Daft Punk", duration=337)
        with mock.patch.object(tui_mod.addons, "search_tracks", side_effect=slow):
            self.engine._load(self.track)
            self.assertTrue(started.wait(1.0), "background add-on lookup did not start")
            self.engine._load(second)
            release.set()
            self.assertEqual(self.wait_for_upgrade(1.0), "failed")
        self.assertIsNone(self.engine.pending)
        self.assertEqual(self.engine.mpv.loaded, [self.track.url, second.url])

    def test_upgrade_off_never_asks_the_addon(self) -> None:
        self.engine.upgrade_mode = "off"
        with mock.patch.object(tui_mod.addons, "search_tracks") as search:
            self.engine._load(self.track)
            search.assert_not_called()
        self.assertEqual(self.engine.upgrade_state, "")
        self.assertEqual(self.engine.mpv.loaded, [self.track.url])

    def test_toggle_upgrade_starts_an_upgrade_for_the_current_song(self) -> None:
        self.engine.upgrade_mode = "off"
        self.engine.queue.add(self.track)
        self.engine.queue.index = 0
        self.engine._load(self.track)
        self.assertEqual(self.engine.toggle_upgrade(), "on")
        self.assertEqual(self.wait_for_upgrade(), "ready")

    def test_matching_needs_a_close_duration(self) -> None:
        close = Track("tr-1", "Get Lucky", "Daft Punk", duration=371)
        far = Track("tr-1", "Get Lucky", "Daft Punk", duration=376)
        self.assertIs(addons.pick_match(self.track, [far]), None)
        self.assertEqual(addons.pick_match(self.track, [close]).video_id, "tr-1")

    def test_matching_ignores_punctuation_and_extra_words(self) -> None:
        candidate = Track("tr-1", "Get Lucky (feat. Pharrell Williams)", "Daft Punk feat. Pharrell", duration=369)
        self.assertIsNotNone(addons.pick_match(self.track, [candidate]))

    def test_the_addon_query_drops_brackets_and_quotes(self) -> None:
        track = Track("x", 'Kesariya (From "Brahmastra")', "Arijit Singh", album='Kesariya (From "Brahmastra")')
        self.assertEqual(addons.search_query(track), "Kesariya Arijit Singh")

    def test_the_addon_query_keeps_a_useful_album(self) -> None:
        track = Track("x", "Die With A Smile", "Lady Gaga & Bruno Mars", album="MAYHEM")
        self.assertEqual(addons.search_query(track), "Die With A Smile Lady Gaga & Bruno Mars MAYHEM")

    def test_the_addon_query_skips_an_album_that_repeats_the_title(self) -> None:
        track = Track("x", "Blinding Lights", "The Weeknd", album="Blinding Lights")
        self.assertEqual(addons.search_query(track), "Blinding Lights The Weeknd")

    def test_is_lossless(self) -> None:
        self.assertTrue(addons.is_lossless(STREAM))
        self.assertTrue(addons.is_lossless(DASH_STREAM))
        self.assertFalse(addons.is_lossless({"codec": "aac", "bitDepth": 16}))
        self.assertFalse(addons.is_lossless({"codec": "opus", "streamQuality": "HIGH"}))


class DirectDownloadTests(AddonTestBase):
    def test_a_stream_link_is_saved_with_its_extension(self) -> None:
        from bitchord import cache as cache_mod

        work = Path(self.tmp) / "work"
        work.mkdir()
        path = cache_mod.download_direct(f"{self.base}/audio.flac", work, "song")
        self.assertEqual(path.suffix, ".flac")
        self.assertGreater(path.stat().st_size, 0)

    def test_a_broken_stream_raises_without_the_url(self) -> None:
        from bitchord import cache as cache_mod

        with self.assertRaises(cache_mod.CacheError) as caught:
            cache_mod.download_direct("http://127.0.0.1:1/" + TOKEN, Path(self.tmp), "song")
        self.assertNotIn(TOKEN, str(caught.exception))


class FileTests(AddonTestBase):
    def test_addon_file_is_private_and_holds_the_token(self) -> None:
        addon = self.saved()
        path = addons.addons_path()
        self.assertTrue(path.is_file())
        mode = path.stat().st_mode & 0o777
        self.assertEqual(mode & 0o077, 0, f"file mode {oct(mode)} lets other users read it")
        loaded = addons.load_addons()
        self.assertEqual(loaded[0].base, addon.base)
        self.assertIn(TOKEN, path.read_text(encoding="utf-8"))

    def test_active_addon_comes_from_the_config(self) -> None:
        addon = self.saved()
        self.assertIsNone(addons.active())
        store.set_config("addon", addon.name)
        self.assertEqual(addons.active().name, addon.name)

    def test_list_output_hides_the_token(self) -> None:
        addon = self.saved()
        store.set_config("addon", addon.name)
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            code = cli.main(["addon", "list"])
        text = out.getvalue()
        self.assertEqual(code, 0)
        self.assertIn(addon.name, text)
        self.assertIn("quality=max", text)
        self.assertNotIn(TOKEN, text)
        self.assertIn("…", text)

    def test_show_output_hides_the_token(self) -> None:
        addon = self.saved()
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            cli.main(["addon", "show", addon.name])
        self.assertNotIn(TOKEN, out.getvalue())

    def test_set_checks_the_manifest_options(self) -> None:
        addon = self.saved()
        self.assertEqual(cli.main(["addon", "set", addon.name, "quality", "hires"]), 0)
        self.assertEqual(addons.find(addon.name).settings["quality"], "hires")
        self.assertEqual(cli.main(["addon", "set", addon.name, "quality", "nonsense"]), 2)
        self.assertEqual(cli.main(["addon", "set", addon.name, "nope", "1"]), 2)

    def test_atmos_is_saved_as_a_boolean(self) -> None:
        addon = self.saved()
        self.assertEqual(cli.main(["addon", "set", addon.name, "atmos", "true"]), 0)
        self.assertIs(addons.find(addon.name).settings["atmos"], True)

    def test_use_moves_an_addon_first_in_the_upgrade_order(self) -> None:
        addon = self.saved()
        other = addons.Addon(name="Other", id="o", base="http://127.0.0.1:1/othertoken", order=5)
        addons.save_addons([addon, other])
        self.assertEqual(cli.main(["addon", "use", other.name]), 0)
        self.assertEqual(addons.find(other.name).order, min(item.order for item in addons.load_addons()))
        self.assertEqual(addons.upgrade_order()[0].name, other.name)
        self.assertEqual(cli.main(["addon", "remove", other.name]), 0)
        self.assertEqual([item.name for item in addons.load_addons()], [addon.name])


class TrackTests(unittest.TestCase):
    def test_addon_cache_key_is_file_safe_and_unique(self) -> None:
        track = Track("tr/1", "Song", source="NullBeat · Max")
        self.assertEqual(track.cache_key, "NullBeat___Max__tr_1")
        youtube = Track("tr/1", "Song")
        self.assertNotEqual(track.cache_key, youtube.cache_key)

    def test_track_round_trip_keeps_the_source(self) -> None:
        track = Track("tr-1", "Song", "Artist", "Album", 10, source="Test Addon", quality="flac 16/44")
        again = Track.from_dict(track.to_dict())
        self.assertEqual(again.source, "Test Addon")
        self.assertEqual(again.quality, "flac 16/44")

    def test_old_saved_tracks_default_to_youtube(self) -> None:
        again = Track.from_dict({"video_id": "abc", "title": "Song"})
        self.assertEqual(again.source, "ytmusic")
        self.assertFalse(again.is_addon)


@unittest.skipIf(tui_mod is None, "textual is not installed (optional tui extra)")
class FallbackTests(unittest.TestCase):
    """A broken addon must not stop the music."""

    def setUp(self) -> None:
        self.tmp = tempfile.mkdtemp()
        self.old_env = {key: os.environ.get(key) for key in ("XDG_CONFIG_HOME", "XDG_DATA_HOME")}
        os.environ["XDG_CONFIG_HOME"] = os.path.join(self.tmp, "config")
        os.environ["XDG_DATA_HOME"] = os.path.join(self.tmp, "data")

    def tearDown(self) -> None:
        for key, value in self.old_env.items():
            if value is None:
                os.environ.pop(key, None)
            else:
                os.environ[key] = value
        shutil.rmtree(self.tmp, ignore_errors=True)

    class FakeMpv:
        volume = 100

        def __init__(self) -> None:
            self.loaded: list[str] = []

        def load(self, url: str) -> None:
            self.loaded.append(url)

    def engine(self) -> "tui_mod.Engine":
        engine = tui_mod.Engine({"volume": 50, "cache_mb": 0})
        engine.mpv = self.FakeMpv()
        return engine

    def test_a_missing_addon_plays_from_youtube(self) -> None:
        engine = self.engine()
        track = Track("tr-1", "Get Lucky", "Daft Punk", source="Gone Addon")
        with mock.patch.object(tui_mod.ytm, "search", return_value=[Track("yt-1", "Get Lucky", "Daft Punk")]):
            engine._load(track)
        self.assertEqual(engine.mpv.loaded[-1], "https://music.youtube.com/watch?v=yt-1")
        note = engine.take_note()
        self.assertIn("YouTube Music", note)
        self.assertNotIn("http", note)

    def test_a_down_addon_plays_from_youtube(self) -> None:
        addon = addons.Addon(name="Gone Addon", id="t", base="http://127.0.0.1:1/token")
        addons.save_addons([addon])
        engine = self.engine()
        track = Track("tr-1", "Get Lucky", "Daft Punk", source="Gone Addon")
        with mock.patch.object(tui_mod.ytm, "search", return_value=[Track("yt-1", "Get Lucky", "Daft Punk")]):
            engine._load(track)
        self.assertEqual(engine.mpv.loaded[-1], "https://music.youtube.com/watch?v=yt-1")
        self.assertIn("addon failed", engine.take_note())
        self.assertEqual(track.quality, "")

    def test_no_youtube_match_still_reports_one_line(self) -> None:
        engine = self.engine()
        track = Track("tr-1", "Nothing", "Nobody", source="Gone Addon")
        with mock.patch.object(tui_mod.ytm, "search", return_value=[]):
            engine._load(track)
        self.assertEqual(engine.mpv.loaded, [])
        self.assertIn("No YouTube Music match", engine.take_note())


if __name__ == "__main__":
    unittest.main()
