"""Offline audio cache.

Each saved song is one audio file plus a line in `index.json`. The index keeps
the title, size and the time the song last played, which is what the size limit
uses to decide what to remove first.
"""

from __future__ import annotations

import json
import shutil
import subprocess
import tempfile
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from dataclasses import dataclass
from pathlib import Path

from .queue import Track

INDEX_NAME = "index.json"
DEFAULT_MAX_MB = 500
AUDIO_SUFFIXES = (".m4a", ".webm", ".opus", ".mp3", ".ogg", ".aac", ".mp4", ".flac")
CONTENT_SUFFIXES = {
    "audio/flac": ".flac",
    "audio/x-flac": ".flac",
    "audio/mpeg": ".mp3",
    "audio/mp4": ".m4a",
    "audio/x-m4a": ".m4a",
    "audio/ogg": ".ogg",
    "audio/webm": ".webm",
}


class CacheError(RuntimeError):
    """The song could not be saved to the cache."""


@dataclass
class Entry:
    """One saved song."""

    video_id: str
    file: str
    title: str
    artist: str
    duration: int | None
    size: int
    last_played: float


def format_size(size: int) -> str:
    """`812 KB` or `14.2 MB`."""
    if size >= 1024 * 1024:
        return f"{size / (1024 * 1024):.1f} MB"
    if size >= 1024:
        return f"{size / 1024:.0f} KB"
    return f"{size} B"


class Cache:
    """A folder of audio files with a size limit. Safe to use from threads."""

    def __init__(self, directory: Path, max_bytes: int = DEFAULT_MAX_MB * 1024 * 1024) -> None:
        self.directory = Path(directory)
        self.max_bytes = max(0, int(max_bytes))
        self._lock = threading.RLock()

    @property
    def enabled(self) -> bool:
        """A limit of zero turns the cache off."""
        return self.max_bytes > 0

    # -- index -------------------------------------------------------------
    def _index_path(self) -> Path:
        return self.directory / INDEX_NAME

    def _read_document(self) -> dict:
        try:
            data = json.loads(self._index_path().read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError):
            return {"version": 1, "items": {}, "streams": {}}
        if not isinstance(data, dict):
            return {"version": 1, "items": {}, "streams": {}}
        if not isinstance(data.get("items"), dict):
            data["items"] = {}
        if not isinstance(data.get("streams"), dict):
            data["streams"] = {}
        return data

    def _read(self) -> dict[str, dict]:
        return self._read_document()["items"]

    def _write_document(self, items: dict, streams: dict | None = None) -> None:
        self.directory.mkdir(parents=True, exist_ok=True)
        target = self._index_path()
        temporary = target.with_suffix(".tmp")
        body = {"version": 1, "items": items, "streams": streams or {}}
        temporary.write_text(json.dumps(body, indent=1), encoding="utf-8")
        temporary.replace(target)

    def _write(self, items: dict) -> None:
        # Keep the stream entries: they are not audio files and have no size.
        self._write_document(items, self._read_document().get("streams") or {})

    # -- queries -----------------------------------------------------------
    def entries(self) -> list[Entry]:
        """Every saved song whose file still exists, most recently played first."""
        with self._lock:
            found = []
            for video_id, item in self._read().items():
                file_name = str(item.get("file") or "")
                path = self.directory / file_name
                try:
                    size = path.stat().st_size
                except OSError:
                    continue
                found.append(
                    Entry(
                        video_id=video_id,
                        file=file_name,
                        title=str(item.get("title") or ""),
                        artist=str(item.get("artist") or ""),
                        duration=item.get("duration"),
                        size=size,
                        last_played=float(item.get("last_played") or 0.0),
                    )
                )
            return sorted(found, key=lambda entry: entry.last_played, reverse=True)

    def total_bytes(self) -> int:
        return sum(entry.size for entry in self.entries())

    def get(self, video_id: str) -> Path | None:
        """The cached file for a song, or None."""
        with self._lock:
            item = self._read().get(video_id)
            if not item:
                return None
            path = self.directory / str(item.get("file") or "")
            return path if path.is_file() else None

    # -- changes -----------------------------------------------------------
    def touch(self, video_id: str, when: float | None = None) -> None:
        """Mark a song as played now, so it goes last when space is needed."""
        with self._lock:
            items = self._read()
            item = items.get(video_id)
            if item is None:
                return
            item["last_played"] = time.time() if when is None else float(when)
            self._write(items)

    def add(self, track: Track, source: Path, when: float | None = None) -> Path:
        """Move a downloaded file into the cache and index it."""
        with self._lock:
            self.directory.mkdir(parents=True, exist_ok=True)
            suffix = source.suffix.lower() or ".m4a"
            destination = self.directory / f"{track.cache_key}{suffix}"
            if source.resolve() != destination.resolve():
                shutil.move(str(source), destination)
            items = self._read()
            items[track.cache_key] = {
                "file": destination.name,
                "title": track.title,
                "artist": track.artist,
                "duration": track.duration,
                "last_played": time.time() if when is None else float(when),
            }
            self._write(items)
            return destination

    def evict(self, keep: str | None = None) -> list[str]:
        """Delete least recently played songs until the folder fits. `keep` is never deleted."""
        with self._lock:
            removed: list[str] = []
            entries = self.entries()
            total = sum(entry.size for entry in entries)
            for entry in sorted(entries, key=lambda item: item.last_played):
                if total <= self.max_bytes:
                    break
                if entry.video_id == keep:
                    continue
                try:
                    (self.directory / entry.file).unlink()
                except OSError:
                    pass
                items = self._read()
                items.pop(entry.video_id, None)
                self._write(items)
                total -= entry.size
                removed.append(entry.video_id)
            return removed

    def clear(self) -> int:
        """Delete every saved song and stream entry. Returns how many files went away."""
        with self._lock:
            count = 0
            for entry in self.entries():
                try:
                    (self.directory / entry.file).unlink()
                    count += 1
                except OSError:
                    pass
            self._write_document({}, {})
            return count

    # -- stream entries (DASH manifests) ---------------------------------
    # A DASH url is a playlist of segments, not one file. Saving it as a file
    # would break, so the cache keeps the url and its expiry instead.
    def set_stream(
        self,
        key: str,
        url: str,
        expires_at: float | None = None,
        quality: str = "",
        title: str = "",
        addon: str = "",
    ) -> None:
        with self._lock:
            document = self._read_document()
            document["streams"][key] = {
                "url": url,
                "expires_at": expires_at,
                "quality": quality,
                "title": title,
                "addon": addon,
                "added": time.time(),
            }
            self._write_document(document["items"], document["streams"])

    def get_stream(self, key: str, margin: float = 60.0) -> dict | None:
        """The saved stream for a song, if its url is still fresh."""
        with self._lock:
            entry = (self._read_document().get("streams") or {}).get(key)
            if not isinstance(entry, dict) or not entry.get("url"):
                return None
            expires = entry.get("expires_at")
            if isinstance(expires, (int, float)) and expires - margin <= time.time():
                return None
            return entry

    def drop_stream(self, key: str) -> None:
        with self._lock:
            document = self._read_document()
            if document["streams"].pop(key, None) is not None:
                self._write_document(document["items"], document["streams"])


def fetch_audio(url: str, workdir: Path, name: str) -> Path:
    """Download audio with yt-dlp into `workdir` and return the new file."""
    template = workdir / f"{name}.%(ext)s"
    command = [
        "yt-dlp",
        "-f",
        "bestaudio/best",
        "--no-playlist",
        "--quiet",
        "--no-warnings",
        "-o",
        str(template),
        url,
    ]
    try:
        result = subprocess.run(command, capture_output=True, text=True, timeout=300)
    except FileNotFoundError as error:
        raise CacheError("yt-dlp not found in PATH") from error
    except subprocess.TimeoutExpired as error:
        raise CacheError("yt-dlp took too long") from error
    if result.returncode != 0:
        message = (result.stderr or result.stdout or "").strip().splitlines()
        raise CacheError(message[-1] if message else f"yt-dlp exited {result.returncode}")
    for path in sorted(workdir.glob(f"{name}.*")):
        if path.suffix.lower() in AUDIO_SUFFIXES and path.stat().st_size > 0:
            return path
    raise CacheError("yt-dlp made no audio file")


def download_direct(url: str, workdir: Path, name: str) -> Path:
    """Save a plain audio link (an addon stream) with one HTTP GET."""
    request = urllib.request.Request(url, headers={"User-Agent": "bitchord-cli"})
    try:
        with urllib.request.urlopen(request, timeout=120) as response:
            content_type = (response.headers.get("Content-Type") or "").split(";")[0].strip().lower()
            suffix = CONTENT_SUFFIXES.get(content_type, "")
            if not suffix:
                suffix = Path(urllib.parse.urlparse(response.geturl()).path).suffix or ".flac"
            if suffix.lower() not in AUDIO_SUFFIXES:
                suffix = ".flac"
            target = workdir / f"{name}{suffix}"
            with target.open("wb") as handle:
                shutil.copyfileobj(response, handle)
    except (urllib.error.URLError, TimeoutError, OSError):
        raise CacheError("the stream could not be saved") from None
    if not target.is_file() or target.stat().st_size == 0:
        raise CacheError("the stream was empty")
    return target


def download_to_cache(track: Track, cache: Cache, url: str | None = None, direct: bool = False) -> Path:
    """Fetch a song and put it in the cache. `url` overrides the YouTube link."""
    with tempfile.TemporaryDirectory(prefix="bitchord-dl-") as temporary:
        if direct:
            audio = download_direct(url or track.url, Path(temporary), track.cache_key)
        else:
            audio = fetch_audio(url or track.url, Path(temporary), track.cache_key)
        return cache.add(track, audio)
