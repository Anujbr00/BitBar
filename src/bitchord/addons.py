"""Addons: a small HTTP protocol that adds sources, such as lossless Tidal audio.

An addon is one base URL that ends with a private token. The token lives in the
addon file only. Every error message here is built by hand, so a URL never
reaches a log or the screen.
"""

from __future__ import annotations

import json
import os
import re
import time
import urllib.error
import urllib.parse
import urllib.request
from dataclasses import dataclass, field
from pathlib import Path

from . import store
from .queue import Track

ADDONS_FILE = "addons.json"
TIMEOUT = 12.0
# Some addon hosts refuse unknown client names. A normal browser user agent is
# accepted by every addon seen so far, including ones that block our own name.
USER_AGENT = (
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) "
    "Chrome/131.0.0.0 Safari/537.36"
)
HEADERS = {"Accept": "application/json", "User-Agent": USER_AGENT}


class AddonError(RuntimeError):
    """The addon is down, slow, or sent something unexpected."""


def addons_path() -> Path:
    return store.config_dir() / ADDONS_FILE


LONG_PART = 12


def _path_parts(base: str) -> list[str]:
    return [part for part in urllib.parse.urlparse(base).path.split("/") if part]


def mask(base: str) -> str:
    """`nullbeat.example/MDll…`. Any long path part, wherever it sits, is cut."""
    parsed = urllib.parse.urlparse(base)
    host = parsed.netloc or base
    parts = _path_parts(base)
    if not parts:
        return host
    shown = [part if len(part) <= LONG_PART else part[:4] + "…" for part in parts]
    return "/".join([host, *shown])


@dataclass
class Addon:
    """One saved addon: where it is, what it can do, and its settings."""

    name: str
    id: str
    base: str
    version: str = ""
    types: list[str] = field(default_factory=list)
    resources: list[str] = field(default_factory=list)
    catalogs: list[dict] = field(default_factory=list)
    spec: list[dict] = field(default_factory=list)
    settings: dict = field(default_factory=dict)
    # Addons are tried in this order, lowest first.
    order: int = 0

    @property
    def masked(self) -> str:
        return mask(self.base)

    @property
    def token(self) -> str:
        """The longest path part: the private token, in either URL shape."""
        parts = _path_parts(self.base)
        return max(parts, key=len) if parts else ""

    def redact(self, text: str) -> str:
        """Cut every long path part out of text before it reaches the screen."""
        for part in _path_parts(self.base):
            if len(part) > LONG_PART and part in text:
                text = text.replace(part, part[:4] + "…")
        return text

    def quality(self) -> str:
        return str(self.settings.get("quality") or "max")

    def atmos(self) -> bool:
        value = self.settings.get("atmos", False)
        if isinstance(value, bool):
            return value
        return str(value).strip().lower() in ("1", "true", "yes", "on")

    def to_dict(self) -> dict:
        return {
            "name": self.name,
            "id": self.id,
            "base": self.base,
            "version": self.version,
            "types": self.types,
            "resources": self.resources,
            "catalogs": self.catalogs,
            "spec": self.spec,
            "settings": self.settings,
            "order": self.order,
        }

    @classmethod
    def from_dict(cls, data: dict) -> "Addon":
        if not data.get("name") or not data.get("base"):
            raise ValueError("addon needs a name and a base")
        return cls(
            name=str(data["name"]),
            id=str(data.get("id") or ""),
            base=str(data["base"]),
            version=str(data.get("version") or ""),
            types=list(data.get("types") or []),
            resources=list(data.get("resources") or []),
            catalogs=list(data.get("catalogs") or []),
            spec=list(data.get("spec") or []),
            settings=dict(data.get("settings") or {}),
            order=int(data.get("order") or 0),
        )


# -- file ------------------------------------------------------------------
def load_addons() -> list[Addon]:
    try:
        data = json.loads(addons_path().read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        return []
    items = data.get("addons") if isinstance(data, dict) else None
    addons: list[Addon] = []
    for item in items or []:
        try:
            addons.append(Addon.from_dict(item))
        except (ValueError, TypeError):
            continue
    return addons


def save_addons(addons: list[Addon]) -> None:
    path = addons_path()
    path.parent.mkdir(parents=True, exist_ok=True)
    temporary = path.with_suffix(".tmp")
    temporary.write_text(json.dumps({"version": 1, "addons": [a.to_dict() for a in addons]}, indent=1), encoding="utf-8")
    # The file holds a token: only this user may read it.
    try:
        os.chmod(temporary, 0o600)
    except OSError:
        pass
    temporary.replace(path)
    try:
        os.chmod(path, 0o600)
    except OSError:
        pass


def find(name: str) -> Addon | None:
    """An addon by exact name or id, then by a part of the name (`Unified`)."""
    wanted = name.strip().lower()
    items = load_addons()
    for addon in items:
        if addon.name.lower() == wanted or addon.id.lower() == wanted:
            return addon
    for addon in items:
        if wanted and wanted in addon.name.lower():
            return addon
    return None


def active() -> Addon | None:
    """The addon `bitchord addon use` picked, if it is still saved."""
    name = str(store.load_config().get("addon") or "")
    return find(name) if name else None


def upgrade_order() -> list[Addon]:
    """Every saved addon, in the order to try them."""
    return sorted(load_addons(), key=lambda addon: (addon.order, addon.name.lower()))


# -- HTTP ------------------------------------------------------------------
def base_from_url(url: str) -> str:
    """The base of an addon URL.

    Two shapes exist. `.../token` stays as it is. `.../quality/manifest.json?sources=tidal`
    loses `manifest.json` but keeps the folder and the query.
    """
    parsed = urllib.parse.urlsplit(url.strip())
    path = parsed.path.rstrip("/")
    if path.endswith("/manifest.json"):
        path = path[: -len("/manifest.json")]
    return urllib.parse.urlunsplit((parsed.scheme, parsed.netloc, path, parsed.query, ""))


def _url(addon_or_base: str, path: str, params: dict | None = None) -> str:
    """Join a base and a path, keeping any query the base already has."""
    parsed = urllib.parse.urlsplit(str(addon_or_base))
    joined = parsed.path.rstrip("/") + path
    query = dict(urllib.parse.parse_qsl(parsed.query))
    for key, value in (params or {}).items():
        query[str(key)] = str(value)
    return urllib.parse.urlunsplit((parsed.scheme, parsed.netloc, joined, urllib.parse.urlencode(query), ""))


def _get_json(url: str) -> object:
    request = urllib.request.Request(url, headers=HEADERS)
    try:
        with urllib.request.urlopen(request, timeout=TIMEOUT) as response:
            # A wrong path answers the HTML landing page with status 200.
            content_type = response.headers.get("Content-Type", "")
            if "json" not in content_type.lower():
                raise AddonError("the addon did not send JSON; check the URL")
            body = response.read()
    except urllib.error.HTTPError as error:
        raise AddonError(f"the addon answered HTTP {error.code}") from None
    except (urllib.error.URLError, TimeoutError, OSError):
        # The message must not name the URL: it holds the token.
        raise AddonError("cannot reach the addon") from None
    try:
        return json.loads(body.decode("utf-8", "replace"))
    except json.JSONDecodeError:
        raise AddonError("the addon sent broken JSON") from None


def params(addon: Addon) -> dict[str, str]:
    """The settings as query values, in the shape this addon understands.

    A boolean `atmos` setting becomes `atmos=true`. A codec setting such as
    `atmos_codec` becomes `atmos=auto` unless it is off. `quality` goes only to
    addons that list a quality setting.
    """
    values: dict[str, str] = {}
    if "quality" in addon.settings:
        values["quality"] = addon.quality()
    if addon.atmos():
        values["atmos"] = "true"
    elif isinstance(addon.settings.get("atmos_codec"), str):
        codec = str(addon.settings["atmos_codec"]).strip().lower()
        if codec and codec != "off":
            values["atmos"] = "auto"
    return values


def fetch_manifest(base: str) -> dict:
    data = _get_json(_url(base, "/manifest.json"))
    if not isinstance(data, dict) or not data.get("name") or not data.get("id"):
        raise AddonError("the manifest has no name or id")
    return data


def addon_from_manifest(base: str, manifest: dict) -> Addon:
    # Settings are a list; a setting may call its name "id" or "key".
    spec: list[dict] = []
    for item in manifest.get("settings") or []:
        if not isinstance(item, dict):
            continue
        key = item.get("id") or item.get("key")
        if not key:
            continue
        normalised = dict(item)
        normalised["id"] = str(key)
        spec.append(normalised)
    settings = {item["id"]: item["default"] for item in spec if item.get("default") is not None}
    return Addon(
        name=str(manifest["name"]),
        id=str(manifest["id"]),
        base=base.rstrip("/"),
        version=str(manifest.get("version") or ""),
        types=[str(value) for value in (manifest.get("types") or [])],
        resources=[str(value) for value in (manifest.get("resources") or [])],
        catalogs=[item for item in (manifest.get("catalogs") or []) if isinstance(item, dict)],
        spec=spec,
        settings=settings,
    )


def add_from_url(url: str) -> Addon:
    """Read the manifest and build the addon, without saving it."""
    if not url.startswith(("http://", "https://")):
        raise AddonError("the addon URL must start with http:// or https://")
    base = base_from_url(url)
    return addon_from_manifest(base, fetch_manifest(base))


def track_from_item(addon: Addon, item: dict) -> Track | None:
    if not isinstance(item, dict) or not item.get("id"):
        return None
    duration = item.get("duration")
    try:
        seconds = int(duration) if duration is not None else None
    except (TypeError, ValueError):
        seconds = None
    return Track(
        video_id=str(item["id"]),
        title=str(item.get("title") or "Unknown"),
        artist=str(item.get("artist") or ""),
        album=str(item.get("album") or ""),
        duration=seconds,
        source=addon.name,
    )


def search_tracks(addon: Addon, query: str, limit: int = 20) -> list[Track]:
    """Search the addon. The name `q` matters: `query` returns empty lists."""
    data = _get_json(_url(addon.base, "/search", {"q": query, **params(addon)}))
    if not isinstance(data, dict):
        raise AddonError("the addon sent an unexpected search answer")
    tracks = []
    for item in data.get("tracks") or []:
        track = track_from_item(addon, item)
        if track is not None:
            tracks.append(track)
    return tracks[:limit]


def catalog(addon: Addon, catalog_id: str) -> list[Track]:
    data = _get_json(_url(addon.base, f"/catalog/track/{urllib.parse.quote(catalog_id, safe='')}", params(addon)))
    items = data.get("items") if isinstance(data, dict) else None
    tracks = [track_from_item(addon, item) for item in items or []]
    return [track for track in tracks if track is not None]


def stream(addon: Addon, track_id: str) -> dict:
    """The addon's stream description for one track: url, format, quality and so on."""
    data = _get_json(_url(addon.base, f"/stream/{urllib.parse.quote(str(track_id), safe='')}", params(addon)))
    if not isinstance(data, dict):
        raise AddonError("the addon sent an unexpected stream answer")
    url = data.get("url")
    if not isinstance(url, str) or not url.startswith(("http://", "https://")):
        raise AddonError("the addon gave no playable stream url")
    return data


def is_lossless(info: dict) -> bool:
    """True when the stream beats YouTube: FLAC, or a lossless stream tag."""
    codec = str(info.get("codec") or info.get("format") or "").lower()
    if "flac" in codec or "alac" in codec:
        return True
    for key in ("streamQuality", "audioQuality", "quality"):
        text = str(info.get(key) or "").lower()
        if "lossless" in text and "hi_res" not in text.replace("hi-res", "hi_res"):
            pass
        if "lossless" in text:
            return True
    try:
        depth = int(info.get("bitDepth") or 0)
    except (TypeError, ValueError):
        depth = 0
    return depth >= 16 and "flac" in str(info.get("container") or "").lower()


def _clean(text: str) -> str:
    """Drop brackets, quotes and extra spaces. Some addon searches fail on quotes."""
    text = re.sub(r"\([^)]*\)|\[[^\]]*\]", " ", text or "")
    text = text.replace('"', " ")
    return " ".join(text.split())


def search_query(track: Track) -> str:
    """The words to give an addon: clean title, artist, and the album when it adds value."""
    title = _clean(track.title)
    artist = _clean(track.artist)
    album = _clean(track.album)
    parts = [title, artist]
    if album and album.lower() not in (title.lower(), artist.lower()):
        parts.append(album)
    return " ".join(part for part in parts if part)


def _normal(text: str) -> str:
    """Lower case, letters and digits only, for a loose title match."""
    return re.sub(r"[^a-z0-9]+", " ", text.lower()).strip()


def same_song(wanted: Track, candidate: Track, tolerance: float = 3.0) -> bool:
    """True when two tracks are the same song. Duration must be close."""
    """Title and artist alike, and the duration within a few seconds."""
    a, b = _normal(wanted.title), _normal(candidate.title)
    if not a or not b:
        return False
    if a != b and a not in b and b not in a:
        return False
    artists = [part for part in _normal(wanted.artist).replace("feat", " ").split() if len(part) > 2]
    other = _normal(candidate.artist)
    if artists and not any(part in other for part in artists):
        return False
    if wanted.duration and candidate.duration:
        if abs(int(wanted.duration) - int(candidate.duration)) > tolerance:
            return False
    return True


def pick_match(wanted: Track, candidates: list[Track]) -> Track | None:
    """The best addon track for a YouTube track, if one is close enough."""
    for candidate in candidates:
        if same_song(wanted, candidate):
            return candidate
    return None


def is_dash(info: dict) -> bool:
    """A DASH answer is an .mpd manifest, not one audio file."""
    if str(info.get("manifest") or "").strip().lower() == "dash":
        return True
    url = str(info.get("url") or "")
    return urllib.parse.urlparse(url).path.lower().endswith(".mpd")


def expiry_of(info: dict, now: float | None = None) -> float | None:
    """`expiresAt` as epoch seconds; milliseconds are converted."""
    value = info.get("expiresAt")
    try:
        expires = float(value)
    except (TypeError, ValueError):
        return None
    if expires <= 0:
        return None
    if expires > 10_000_000_000:  # milliseconds
        expires /= 1000.0
    return expires


def quality_label(info: dict) -> str:
    """`flac 24/48`, `HiRes 24/96`, or a short text from `streamQuality`."""
    codec = str(info.get("codec") or info.get("format") or "").strip().lower()
    try:
        depth = int(info.get("bitDepth") or 0)
        rate = int(info.get("sampleRate") or 0)
    except (TypeError, ValueError):
        depth = rate = 0
    if depth > 0 and rate > 0:
        short = f"{depth}/{round(rate / 1000)}"
        # Above 48 kHz is hi-res; 24/48 still shows as `flac 24/48`.
        if rate > 48000:
            return f"HiRes {short}"
        return f"{codec or 'flac'} {short}"
    # Some addons describe the stream with text instead of numbers.
    stream = str(info.get("streamQuality") or "").strip()
    if stream:
        text = re.sub(r"^\s*\[[^\]]*\]\s*", "", stream)
        return re.sub(r"\s+", " ", text.replace("_", " ")).strip().lower()
    return codec
