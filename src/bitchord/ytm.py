"""YouTube Music search through the public youtubei endpoint, with no API key or login."""

from __future__ import annotations

import json
import re
import time
import urllib.error
import urllib.request

from .queue import Track
from .ui import parse_duration

SEARCH_URL = "https://music.youtube.com/youtubei/v1/search?prettyPrint=false"
BROWSE_URL = "https://music.youtube.com/youtubei/v1/browse?prettyPrint=false"
WATCH_URL = "https://music.youtube.com/watch?v={}"

CONTEXT = {
    "client": {
        "clientName": "WEB_REMIX",
        "clientVersion": "1.20241201.01.00",
        "hl": "en",
        "gl": "US",
    }
}
# YouTube Music search filters. The params value tells the server which chip is on.
SEARCH_FILTERS: dict[str, str] = {
    "songs": "EgWKAQIIAWoKEAkQBRAKEAMQBA%3D%3D",
    "videos": "EgWKAQIQAWoKEAkQChAFEAMQBA%3D%3D",
    "albums": "EgWKAQIYAWoKEAkQChAFEAMQBA%3D%3D",
    "artists": "EgWKAQIgAWoKEAkQChAFEAMQBA%3D%3D",
    "playlists": "EgWKAQIoAWoKEAkQChAFEAMQBA%3D%3D",
}
KINDS = list(SEARCH_FILTERS)
TYPE_WORDS = {"song", "video", "album", "single", "ep", "playlist", "artist", "podcast", "episode"}
RELEASE_YEAR = re.compile(r"^\d{4}$")
# "1.2B plays", "779K views" and years are not artist or album names.
NOISE = re.compile(r"(?:\d[\d.,]*\s*[KMB]?\s*(?:plays|views))|^(?:19|20)\d\d$", re.IGNORECASE)

HEADERS = {
    "Content-Type": "application/json",
    "Origin": "https://music.youtube.com",
    "User-Agent": "Mozilla/5.0 (X11; Linux x86_64) bitchord-cli",
}


class YtmError(RuntimeError):
    """The search request failed."""


def _post(payload: dict, timeout: float = 20.0, url: str = SEARCH_URL) -> dict:
    request = urllib.request.Request(
        url,
        data=json.dumps(payload).encode("utf-8"),
        headers=HEADERS,
        method="POST",
    )
    last: Exception | None = None
    for attempt in range(2):
        try:
            with urllib.request.urlopen(request, timeout=timeout) as response:
                return json.load(response)
        except (urllib.error.URLError, TimeoutError, json.JSONDecodeError) as exc:
            last = exc
            if attempt == 0:
                time.sleep(0.6)  # a reset connection often works on the second try
    raise YtmError(f"request failed: {last}") from last


def _walk(node, key: str, found: list[dict]) -> None:
    if isinstance(node, dict):
        if key in node:
            found.append(node[key])
            return
        for value in node.values():
            _walk(value, key, found)
    elif isinstance(node, list):
        for value in node:
            _walk(value, key, found)


def _column_text(column: dict) -> list[str]:
    runs = column.get("musicResponsiveListItemFlexColumnRenderer", {}).get("text", {}).get("runs", [])
    return [run.get("text", "") for run in runs if run.get("text")]


def _video_id(item: dict) -> str | None:
    overlay = item.get("overlay", {})
    play = overlay.get("musicItemThumbnailOverlayRenderer", {}).get("content", {}).get("musicPlayButtonRenderer", {})
    endpoint = play.get("playNavigationEndpoint", {}).get("watchEndpoint", {})
    if endpoint.get("videoId"):
        return endpoint["videoId"]
    for column in item.get("flexColumns", []):
        for run in column.get("musicResponsiveListItemFlexColumnRenderer", {}).get("text", {}).get("runs", []):
            watch = run.get("navigationEndpoint", {}).get("watchEndpoint", {})
            if watch.get("videoId"):
                return watch["videoId"]
    return None


def _thumbnail(item: dict) -> str:
    thumbs = (
        item.get("thumbnail", {})
        .get("musicThumbnailRenderer", {})
        .get("thumbnail", {})
        .get("thumbnails", [])
    )
    return str(thumbs[-1].get("url") or "") if thumbs else ""


def _browse_id(item: dict) -> str | None:
    browse = item.get("navigationEndpoint", {}).get("browseEndpoint", {})
    if browse.get("browseId"):
        return browse["browseId"]
    for column in item.get("flexColumns", []):
        for run in column.get("musicResponsiveListItemFlexColumnRenderer", {}).get("text", {}).get("runs", []):
            found = run.get("navigationEndpoint", {}).get("browseEndpoint", {})
            if found.get("browseId"):
                return found["browseId"]
    return None


def parse_item(item: dict, playable_only: bool = True) -> Track | None:
    """Turn one `musicResponsiveListItemRenderer` into a Track.

    With `playable_only` false, an album, artist or playlist row is kept too.
    It gets its browse id and `playable=False`, so the table can show it.
    """
    video_id = _video_id(item)
    columns = [_column_text(c) for c in item.get("flexColumns", [])]
    if not columns or not columns[0]:
        return None
    if not video_id:
        if playable_only:
            return None
        video_id = _browse_id(item)
        if not video_id:
            return None

    title = columns[0][0]
    duration = None
    names: list[str] = []
    for column in columns[1:]:
        # Runs already carry their own spacing and separators, so join them as is.
        for part in "".join(column).split("•"):
            part = part.strip()
            if not part or part.lower() in TYPE_WORDS or NOISE.search(part):
                continue
            seconds = parse_duration(part)
            if seconds is not None:
                duration = seconds
            else:
                names.append(part)
    artist = names[0] if names else ""
    album = names[1] if len(names) > 1 else ""
    return Track(
        video_id=video_id,
        title=title,
        artist=artist,
        album=album,
        duration=duration,
        thumbnail=_thumbnail(item),
        playable=bool(_video_id(item)),
    )


def parse_search(data: dict, playable_only: bool = True) -> list[Track]:
    items: list[dict] = []
    _walk(data, "musicResponsiveListItemRenderer", items)
    tracks: list[Track] = []
    seen: set[str] = set()
    for item in items:
        track = parse_item(item, playable_only=playable_only)
        if track is None or track.video_id in seen:
            continue
        seen.add(track.video_id)
        tracks.append(track)
    return tracks


def search(query: str, limit: int = 20, kind: str = "songs") -> list[Track]:
    """Search YouTube Music. `kind` is one of KINDS; the default is Songs only."""
    if not query.strip():
        raise YtmError("empty search")
    if kind not in SEARCH_FILTERS:
        raise YtmError(f"unknown search kind: {kind}")
    data = _post({"context": CONTEXT, "query": query, "params": SEARCH_FILTERS[kind]})
    playable_only = kind in ("songs", "videos")
    return parse_search(data, playable_only=playable_only)[:limit]


def parse_two_row(item: dict) -> Track | None:
    """A home shelf item (`musicTwoRowItemRenderer`) as a Track, or None."""
    title = "".join(run.get("text", "") for run in item.get("title", {}).get("runs", [])).strip()
    watch = item.get("navigationEndpoint", {}).get("watchEndpoint", {})
    video_id = watch.get("videoId")
    if not title or not video_id:
        return None
    subtitle = "".join(run.get("text", "") for run in item.get("subtitle", {}).get("runs", []))
    artist = ""
    duration = None
    for part in (bit.strip() for bit in subtitle.split("•")):
        if not part or part.lower() in TYPE_WORDS or NOISE.search(part):
            continue
        seconds = parse_duration(part)
        if seconds is not None:
            duration = seconds
        elif not artist:
            artist = part
    return Track(video_id=video_id, title=title, artist=artist, duration=duration)


def parse_home(data: dict) -> tuple[str, list[Track]]:
    """The title and songs of the first home shelf that holds playable songs."""
    shelves: list[dict] = []
    _walk(data, "musicCarouselShelfRenderer", shelves)
    for shelf in shelves:
        header = shelf.get("header", {}).get("musicCarouselShelfBasicHeaderRenderer", {})
        title = "".join(run.get("text", "") for run in header.get("title", {}).get("runs", [])).strip()
        items: list[dict] = []
        _walk(shelf, "musicTwoRowItemRenderer", items)
        tracks: list[Track] = []
        seen: set[str] = set()
        for item in items:
            track = parse_two_row(item)
            if track is None or track.video_id in seen:
                continue
            seen.add(track.video_id)
            tracks.append(track)
        if tracks:
            return title or "Made for you", tracks
    return "", []


def first_home_playlist(data: dict) -> tuple[str, str] | None:
    """The first playlist on the home page: its name and its browse id."""
    items: list[dict] = []
    _walk(data, "musicTwoRowItemRenderer", items)
    for item in items:
        browse = item.get("navigationEndpoint", {}).get("browseEndpoint", {})
        playlist_id = str(browse.get("browseId") or "")
        if not playlist_id.startswith("VL"):
            continue
        title = "".join(run.get("text", "") for run in item.get("title", {}).get("runs", [])).strip()
        if title:
            return title, playlist_id
    return None


def playlist_tracks(playlist_id: str, limit: int = 20) -> list[Track]:
    """The songs of a playlist or mix, from its browse id."""
    data = _post({"context": CONTEXT, "browseId": playlist_id}, url=BROWSE_URL)
    return parse_search(data)[:limit]


def home(limit: int = 8) -> tuple[str, list[Track]]:
    """A few songs from the YouTube Music home page. Title is empty when there are none.

    The home page usually offers playlists. In that case the first one is opened,
    so the list still holds songs you can play.
    """
    data = _post({"context": CONTEXT, "browseId": "FEmusic_home"}, url=BROWSE_URL)
    title, tracks = parse_home(data)
    if tracks:
        return title, tracks[:limit]
    playlist = first_home_playlist(data)
    if playlist is None:
        return "", []
    name, playlist_id = playlist
    try:
        songs = playlist_tracks(playlist_id)
    except YtmError:
        return "", []
    return name, songs[:limit]


def watch_url(video_id: str) -> str:
    return WATCH_URL.format(video_id)
