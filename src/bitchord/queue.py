"""Track model and the play queue. No I/O, no network, so it is easy to test."""

from __future__ import annotations

import json
import random
import re
from dataclasses import asdict, dataclass, field


@dataclass
class Track:
    """One playable song from YouTube Music."""

    video_id: str
    title: str
    artist: str = ""
    album: str = ""
    duration: int | None = None
    # "ytmusic" for YouTube Music; otherwise the name of the addon that found it.
    source: str = "ytmusic"
    # Filled in when an addon stream starts, such as "flac 16/44".
    quality: str = ""
    # The cover image, when the search answer has one.
    thumbnail: str = ""
    # False for rows from the Albums, Artists and Playlists tabs.
    playable: bool = True
    # True for tracks added by autoplay similar-music radio.
    autoplay: bool = False

    @property
    def url(self) -> str:
        return f"https://music.youtube.com/watch?v={self.video_id}"

    @property
    def is_addon(self) -> bool:
        return self.source != "ytmusic"

    @property
    def cache_key(self) -> str:
        """A file-safe key. Two sources can use the same track id."""
        raw = self.video_id if not self.is_addon else f"{self.source}__{self.video_id}"
        return re.sub(r"[^A-Za-z0-9_.-]", "_", raw)

    def label(self) -> str:
        if self.artist:
            return f"{self.title} — {self.artist}"
        return self.title

    def to_dict(self) -> dict:
        return asdict(self)

    @classmethod
    def from_dict(cls, data: dict) -> "Track":
        known = {
            f: data.get(f)
            for f in ("video_id", "title", "artist", "album", "duration", "source", "quality", "thumbnail", "playable", "autoplay")
        }
        known["source"] = known["source"] or "ytmusic"
        known["quality"] = known["quality"] or ""
        known["thumbnail"] = known["thumbnail"] or ""
        known["playable"] = True if known["playable"] is None else bool(known["playable"])
        known["autoplay"] = bool(known.get("autoplay") or False)
        if not known["video_id"] or not known["title"]:
            raise ValueError("track needs video_id and title")
        return cls(**known)


@dataclass
class Queue:
    """An ordered list of tracks with a cursor. `repeat` rewraps at the ends."""

    tracks: list[Track] = field(default_factory=list)
    index: int = -1
    repeat: bool = False
    repeat_one: bool = False

    def __len__(self) -> int:
        return len(self.tracks)

    @property
    def current(self) -> Track | None:
        if 0 <= self.index < len(self.tracks):
            return self.tracks[self.index]
        return None

    def add(self, track: Track) -> int:
        self.tracks.append(track)
        return len(self.tracks) - 1

    def extend(self, tracks: list[Track]) -> None:
        self.tracks.extend(tracks)

    def clear(self) -> None:
        self.tracks.clear()
        self.index = -1

    def jump(self, position: int) -> Track | None:
        """Jump to a 1-based position, as shown in the list."""
        if 1 <= position <= len(self.tracks):
            self.index = position - 1
            return self.current
        return None

    def next(self) -> Track | None:
        if not self.tracks:
            return None
        if self.index + 1 < len(self.tracks):
            self.index += 1
        elif self.repeat_one and 0 <= self.index < len(self.tracks):
            pass
        elif self.repeat:
            self.index = 0
        else:
            return None
        return self.current

    def prev(self) -> Track | None:
        if not self.tracks:
            return None
        if self.index > 0:
            self.index -= 1
        elif self.repeat_one and 0 <= self.index < len(self.tracks):
            pass
        elif self.repeat:
            self.index = len(self.tracks) - 1
        else:
            return None
        return self.current

    def remove(self, position: int) -> Track | None:
        """Remove a 1-based position and keep the cursor on the same song if possible."""
        if not 1 <= position <= len(self.tracks):
            return None
        removed = self.tracks.pop(position - 1)
        if position - 1 < self.index:
            self.index -= 1
        elif position - 1 == self.index and self.index >= len(self.tracks):
            self.index = len(self.tracks) - 1
        return removed

    def shuffle(self) -> None:
        current = self.current
        random.shuffle(self.tracks)
        if current is not None and current in self.tracks:
            self.index = self.tracks.index(current)

    def to_dict(self) -> dict:
        return {
            "tracks": [t.to_dict() for t in self.tracks],
            "index": self.index,
            "repeat": self.repeat,
            "repeat_one": self.repeat_one,
        }

    @classmethod
    def from_dict(cls, data: dict) -> "Queue":
        tracks = []
        for item in data.get("tracks", []):
            try:
                tracks.append(Track.from_dict(item))
            except (ValueError, TypeError):
                continue
        queue = cls(tracks=tracks, index=int(data.get("index", -1)), repeat=bool(data.get("repeat", False)), repeat_one=bool(data.get("repeat_one", False)))
        if queue.index >= len(tracks):
            queue.index = len(tracks) - 1
        return queue


def load_tracks(raw: str) -> list[Track]:
    """Read a JSON list of tracks, as saved by `bitchord search --json`."""
    data = json.loads(raw)
    if isinstance(data, dict) and "tracks" in data:
        data = data["tracks"]
    return [Track.from_dict(item) for item in data]
