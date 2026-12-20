import unittest

from unittest import mock

from bitchord import ytm
from bitchord.lyrics import pick_result, render
from bitchord.ytm import parse_item, parse_search


def renderer(title, meta_runs, video_id="vid123"):
    return {
        "overlay": {
            "musicItemThumbnailOverlayRenderer": {
                "content": {
                    "musicPlayButtonRenderer": {
                        "playNavigationEndpoint": {"watchEndpoint": {"videoId": video_id}}
                    }
                }
            }
        },
        "flexColumns": [
            {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": title}]}}},
            {
                "musicResponsiveListItemFlexColumnRenderer": {
                    "text": {"runs": [{"text": part} for part in meta_runs]}
                }
            },
        ],
    }


def two_row(title, browse_id=None, video_id=None, subtitle="Artist"):
    endpoint: dict = {}
    if video_id:
        endpoint = {"watchEndpoint": {"videoId": video_id}}
    elif browse_id:
        endpoint = {"browseEndpoint": {"browseId": browse_id}}
    return {
        "title": {"runs": [{"text": title}]},
        "subtitle": {"runs": [{"text": subtitle}]},
        "navigationEndpoint": endpoint,
    }


def carousel(title, items):
    return {
        "musicCarouselShelfRenderer": {
            "header": {"musicCarouselShelfBasicHeaderRenderer": {"title": {"runs": [{"text": title}]}}},
            "contents": [{"musicTwoRowItemRenderer": item} for item in items],
        }
    }


class HomeTest(unittest.TestCase):
    def test_a_two_row_song_becomes_a_track(self):
        track = ytm.parse_two_row(two_row("Instant Crush", video_id="abc", subtitle="Daft Punk • 5:37"))
        self.assertEqual(track.video_id, "abc")
        self.assertEqual(track.artist, "Daft Punk")
        self.assertEqual(track.duration, 337)

    def test_a_playlist_row_is_not_a_song(self):
        self.assertIsNone(ytm.parse_two_row(two_row("Bridal Entry", browse_id="VLPL123")))

    def test_parse_home_reads_the_first_shelf_with_songs(self):
        data = {"contents": [carousel("Listen again", [two_row("Song", video_id="v1")])]}
        title, tracks = ytm.parse_home(data)
        self.assertEqual(title, "Listen again")
        self.assertEqual(tracks[0].video_id, "v1")

    def test_the_first_home_playlist_is_found(self):
        data = {"contents": [carousel("Quick picks", [two_row("Mix one", browse_id="VLPL1")])]}
        self.assertEqual(ytm.first_home_playlist(data), ("Mix one", "VLPL1"))

    def test_home_opens_the_first_playlist_when_shelves_hold_playlists(self):
        home_data = {"contents": [carousel("Quick picks", [two_row("Bridal Entry", browse_id="VLPL1")])]}
        playlist_data = {
            "contents": [
                {"musicResponsiveListItemRenderer": renderer("Guzarish", ["Satinder Sartaaj", " • ", "4:10"], video_id="g1")}
            ]
        }
        with mock.patch.object(ytm, "_post", side_effect=[home_data, playlist_data]) as post:
            title, tracks = ytm.home(8)
        self.assertEqual(title, "Bridal Entry")
        self.assertEqual([track.video_id for track in tracks], ["g1"])
        self.assertEqual(post.call_args_list[1].kwargs["url"], ytm.BROWSE_URL)
        self.assertEqual(post.call_args_list[1].args[0]["browseId"], "VLPL1")

    def test_home_gives_nothing_when_there_is_no_playlist(self):
        with mock.patch.object(ytm, "_post", return_value={"contents": []}):
            self.assertEqual(ytm.home(8), ("", []))


class FilterKindTest(unittest.TestCase):
    def test_songs_is_the_default_and_sends_the_songs_filter(self):
        with mock.patch.object(ytm, "_post", return_value={"contents": []}) as post:
            ytm.search("die with a smile")
        self.assertEqual(post.call_args.args[0]["params"], ytm.SEARCH_FILTERS["songs"])

    def test_each_kind_sends_its_own_filter(self):
        for kind, value in ytm.SEARCH_FILTERS.items():
            with mock.patch.object(ytm, "_post", return_value={"contents": []}) as post:
                ytm.search("kesariya", kind=kind)
            self.assertEqual(post.call_args.args[0]["params"], value)

    def test_an_unknown_kind_is_refused(self):
        with self.assertRaises(ytm.YtmError):
            ytm.search("kesariya", kind="podcasts")

    def test_a_song_row_keeps_album_thumbnail_and_video_id(self):
        item = renderer("Die With A Smile", ["Lady Gaga", " & ", "Bruno Mars", " • ", "MAYHEM", " • ", "4:12"])
        item["thumbnail"] = {
            "musicThumbnailRenderer": {"thumbnail": {"thumbnails": [{"url": "https://img/cover.jpg"}]}}
        }
        track = parse_item(item)
        self.assertEqual(track.album, "MAYHEM")
        self.assertEqual(track.thumbnail, "https://img/cover.jpg")
        self.assertEqual(track.video_id, "vid123")
        self.assertTrue(track.playable)

    def test_a_row_without_a_video_id_is_dropped_from_songs(self):
        item = renderer("An Artist", ["Artist"])
        item.pop("overlay", None)
        self.assertIsNone(parse_item(item))

    def test_a_browse_row_is_kept_when_browsing(self):
        item = renderer("An Artist", ["1.2B plays"])
        item.pop("overlay", None)
        item["navigationEndpoint"] = {"browseEndpoint": {"browseId": "UC123"}}
        track = parse_item(item, playable_only=False)
        self.assertEqual(track.video_id, "UC123")
        self.assertFalse(track.playable)

    def test_podcast_words_are_not_artist_or_album(self):
        track = parse_item(renderer("Episode 12", ["Some Channel", " • ", "podcast", " • ", "1:02:00"]))
        self.assertEqual(track.artist, "Some Channel")
        self.assertEqual(track.album, "")


class ParseItemTest(unittest.TestCase):
    def test_song(self):
        item = renderer("Instant Crush", ["Daft Punk", " • ", "Random Access Memories", " • ", "5:37"])
        track = parse_item(item)
        self.assertEqual(track.video_id, "vid123")
        self.assertEqual(track.title, "Instant Crush")
        self.assertEqual(track.artist, "Daft Punk")
        self.assertEqual(track.album, "Random Access Memories")
        self.assertEqual(track.duration, 337)

    def test_video_with_views(self):
        item = renderer("Live set", ["Some Channel", " • ", "779K views", " • ", "3:59"])
        track = parse_item(item)
        self.assertEqual(track.artist, "Some Channel")
        self.assertEqual(track.album, "")
        self.assertEqual(track.duration, 239)

    def test_song_row_without_artist(self):
        item = renderer("Instant Crush", ["Song", " • ", "5:38"])
        track = parse_item(item)
        self.assertEqual(track.title, "Instant Crush")
        self.assertEqual(track.artist, "")
        self.assertEqual(track.duration, 338)

    def test_row_type_word_is_not_the_artist(self):
        item = renderer("Instant Crush", ["Song", " • ", "Daft Punk", " • ", "Random Access Memories", " • ", "2013"])
        track = parse_item(item)
        self.assertEqual(track.artist, "Daft Punk")
        self.assertEqual(track.album, "Random Access Memories")

    def test_missing_video_id_is_skipped(self):
        item = renderer("Album", ["Artist", " • ", "2020"], video_id=None)
        self.assertIsNone(parse_item(item))

    def test_missing_columns(self):
        self.assertIsNone(parse_item({"overlay": {}, "flexColumns": []}))


class ParseSearchTest(unittest.TestCase):
    def test_dedupes_and_finds_nested_items(self):
        items = [renderer("One", ["X", " • ", "3:00"], "aaa"), renderer("One again", ["X"], "aaa")]
        data = {"contents": {"a": [{"musicResponsiveListItemRenderer": item} for item in items]}}
        tracks = parse_search(data)
        self.assertEqual(len(tracks), 1)
        self.assertEqual(tracks[0].title, "One")


class LyricsTest(unittest.TestCase):
    def test_prefers_matching_artist(self):
        results = [
            {"artistName": "Cover Band", "syncedLyrics": "[00:01] hi", "duration": 300},
            {"artistName": "Daft Punk", "plainLyrics": "words", "duration": 337},
        ]
        self.assertEqual(pick_result(results, "Daft Punk")["artistName"], "Daft Punk")

    def test_render_plain(self):
        text = render({"trackName": "T", "artistName": "A", "plainLyrics": "line"})
        self.assertIn("T — A", text)
        self.assertIn("line", text)

    def test_render_from_synced(self):
        text = render({"trackName": "T", "artistName": "A", "syncedLyrics": "[00:01]one\n[00:02]two"})
        self.assertIn("one", text)
        self.assertIn("two", text)


if __name__ == "__main__":
    unittest.main()
