"""Lyrics from LRCLIB, the same free provider BitChord falls back to."""

from __future__ import annotations

import json
import urllib.parse
import urllib.request

from .queue import Track
from .ui import clean_text, escape_markup

SEARCH_URL = "https://lrclib.net/api/search"
HEADERS = {"User-Agent": "bitchord-cli (https://github.com/kushagrasinghx/BitChord)"}


class LyricsError(RuntimeError):
    """No lyrics could be fetched."""


def _get(url: str, timeout: float = 15.0) -> object:
    request = urllib.request.Request(url, headers=HEADERS)
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            return json.load(response)
    except Exception as exc:  # network and JSON errors are all "cannot show lyrics"
        raise LyricsError(f"lyrics lookup failed: {exc}") from exc


def _tag_time(raw: str) -> float:
    parts = raw.strip().split(":")
    try:
        if len(parts) == 2:
            return int(parts[0]) * 60 + float(parts[1])
        if len(parts) == 3:
            return int(parts[0]) * 3600 + int(parts[1]) * 60 + float(parts[2])
    except ValueError:
        return 0.0
    return 0.0


import re as _re

_LINE_RE = _re.compile(r"^\s*(?:\[([^\]]+)\])+\s*(.*)$")
_WORD_RE = _re.compile(r"<([^>]+)>([^<]*)")


def parse_synced(text) -> list[dict]:
    """Parse LRC into [{start, end, text, words: [(t, word)]}]."""
    if not text:
        return []
    lines: list[dict] = []
    for raw in str(text).splitlines():
        match = _LINE_RE.match(raw)
        if not match:
            continue
        body = match.group(2) or ""
        # Re-find all leading tags (the regex above keeps only the last group).
        tags = _re.findall(r"\[([^\]]+)\]", raw)
        times = [_tag_time(t) for t in tags if ":" in t]
        if not times:
            continue
        start = times[0]
        words = [( _tag_time(m.group(1)), m.group(2).strip()) for m in _WORD_RE.finditer(body) if m.group(2).strip() != ""]
        plain = _WORD_RE.sub(lambda m: m.group(2), body).strip()
        lines.append({"start": float(start), "end": 0.0, "text": clean_text(plain), "words": words})
    lines.sort(key=lambda item: item["start"])
    for i, item in enumerate(lines):
        item["end"] = float(lines[i + 1]["start"]) if i + 1 < len(lines) else float(item["start"] + 10.0)
    return lines


def current_lyric_index(lines: list[dict], position: float) -> int | None:
    if not lines:
        return None
    index = None
    for i, item in enumerate(lines):
        if float(item.get("start", 0)) <= float(position or 0):
            index = i
        else:
            break
    return index


def render_lyrics(lines: list[dict], position: float) -> str:
    """Rich-markup string for the player bar: dim past/future, bright current."""
    if not lines:
        return ""
    current = current_lyric_index(lines, position)
    out: list[str] = []
    for i, item in enumerate(lines):
        text = escape_markup(item.get("text", ""))
        if current is None:
            out.append(f"[dim]{text}[/dim]")
        elif i == current:
            # Word reveal: show words up to position bright, rest dim.
            words = item.get("words") or []
            if words:
                plain_words = []
                for when, word in words:
                    plain_words.append(escape_markup(word) if float(when) <= float(position or 0) else f"[dim]{escape_markup(word)}[/dim]")
                shown = " ".join(plain_words)
                out.append(f"[b]{shown}[/b]")
            else:
                out.append(f"[b]{text}[/b]")
        elif i < current:
            out.append(f"[dim]{text}[/dim]")
        else:
            out.append(f"[dim]{text}[/dim]")
    return "\n".join(out)


def find_lyrics(track: Track) -> dict | None:
    provider = "auto"
    try:
        from . import store as _st
        provider = str(_st.load_config().get("lyrics_provider", "auto") or "auto")
    except Exception:
        provider = "auto"
    if provider == "lrclib":
        cached = _load_cached(track)
        if cached is not None:
            return cached
        query = " ".join(part for part in (track.title, track.artist) if part)
        url = f"{SEARCH_URL}?{urllib.parse.urlencode({'q': query})}"
        results = _get(url)
        if not isinstance(results, list) or not results:
            return None
        picked = pick_result(results, track.artist)
        picked = dict(picked)
        picked.setdefault("provider", "LRCLIB")
        picked.setdefault("source", "LRCLIB")
        _save_cached(track, picked)
        return picked
    got = find_lyrics_chain(track, provider)
    return got


def _cache_path(track: Track):
    from . import store as _store
    safe = "".join(ch if ch.isalnum() or ch in "_.-" else "_" for ch in (track.cache_key or "x"))
    return _store.art_cache_dir() / f"lyrics-{safe}.json"


def _load_cached(track: Track):
    try:
        path = _cache_path(track)
        if path.exists():
            with path.open(encoding="utf-8") as handle:
                data = json.load(handle)
            return data if isinstance(data, dict) else None
    except Exception:
        return None
    return None


def _save_cached(track: Track, result) -> None:
    try:
        path = _cache_path(track)
        path.parent.mkdir(parents=True, exist_ok=True)
        with path.open("w", encoding="utf-8") as handle:
            json.dump(result, handle)
    except Exception:
        pass


def pick_result(results: list[dict], artist: str) -> dict:
    """Prefer a result whose artist matches, then one with synced lyrics."""
    wanted = artist.lower()

    def score(item: dict) -> tuple[int, int, int]:
        match = int(wanted and wanted in str(item.get("artistName", "")).lower())
        synced = int(bool(item.get("syncedLyrics")))
        return (match, synced, int(item.get("duration") or 0))

    return max(results, key=score)


def render(result: dict) -> str:
    body = result.get("plainLyrics") or ""
    if not body and result.get("syncedLyrics"):
        lines = []
        for line in str(result["syncedLyrics"]).splitlines():
            text = line.split("]", 1)[-1].strip()
            if text:
                lines.append(text)
        body = "\n".join(lines)
    header = f"{result.get('trackName', '')} — {result.get('artistName', '')}".strip(" —")
    return f"{header}\n{'-' * len(header)}\n{body}".strip()


# -- provider chain (Step 2) ------------------------------------------------
# Order: YouTube timed -> syncedlyrics (enhanced) -> LRCLIB direct -> plain last.
# Every result is normalised to: {syncedLyrics, plainLyrics, source, provider}
# plus parsed lines via provider_result().

import re
import re as _re2

_CLEAN_PATTERNS = [
    _re2.compile(r"\s*\(from[^)]*\)", _re2.I),
    _re2.compile(r"\s*\[[^\]]*\]"),
    _re2.compile(r"\s*-\s*lyrical.*$", _re2.I),
    _re2.compile(r"\b(feat\.|ft\.)[^\-\(\[]*", _re2.I),
    _re2.compile(r"\s*\((official|audio|video|lyrics?|hd|4k)[^)]*\)\s*$", _re2.I),
    _re2.compile(r"\s+#+\s*$"),
]


def clean_title(title: str) -> str:
    """Strip decorations so providers match the same song."""
    out = clean_text(title or "")
    for pat in _CLEAN_PATTERNS:
        out = pat.sub("", out)
    return " ".join(out.split()).strip(" -")


def _norm(text: str) -> str:
    return re.sub(r"[^a-z0-9]+", " ", clean_text(text or "").lower()).strip()


def duration_ok(track, cand_duration) -> bool:
    try:
        want = int(track.duration or 0)
        got = int(cand_duration or 0)
    except Exception:
        return True
    if not want or not got:
        return True
    return abs(want - got) <= 5


def match_score(track, cand: dict) -> int:
    """Higher is better. Duration far off is a hard reject (-999)."""
    if not duration_ok(track, cand.get("duration")):
        return -999
    title_hit = int(_norm(clean_title(track.title or "")) and _norm(clean_title(track.title or "")) in _norm(cand.get("trackName") or cand.get("title") or ""))
    artist_hit = int(_norm(track.artist or "") and _norm(track.artist or "") in _norm(cand.get("artistName") or cand.get("artist") or ""))
    synced = int(bool(cand.get("syncedLyrics")))
    return title_hit * 4 + artist_hit * 2 + synced


def _get_json(url: str, timeout: float = 15.0):
    request = urllib.request.Request(url, headers=HEADERS)
    with urllib.request.urlopen(request, timeout=timeout) as response:
        return json.load(response)


def _find_mplyt(node, out=None):
    if out is None:
        out = []
    if isinstance(node, dict):
        bid = ""
        try:
            bid = str(node.get("browseEndpoint", {}).get("browseId") or "")
        except Exception:
            bid = ""
        if bid.startswith("MPLYt"):
            out.append(bid)
        for v in node.values():
            _find_mplyt(v, out)
    elif isinstance(node, list):
        for v in node:
            _find_mplyt(v, out)
    return out


def _ytmLyrics(track):
    """YouTube Music timed lyrics via ytmusicapi, or None. Never raises."""
    try:
        from ytmusicapi import YTMusic
        yt = YTMusic()
        watch = yt.get_watch_playlist(videoId=track.video_id, limit=1)
        browse_id = ""
        # ytmusicapi watch playlist carries lyrics browse id in tracks[0] or lyrics key
        if isinstance(watch, dict):
            browse_id = str(watch.get("lyrics") or "")
            if not browse_id:
                tracks = watch.get("tracks") or []
                for t in tracks:
                    for k in ("lyrics", "browseId"):
                        if t.get(k):
                            browse_id = str(t[k]); break
                    if browse_id: break
            if not browse_id:
                ids = _find_mplyt(watch)
                browse_id = ids[0] if ids else ""
        if not browse_id.startswith("MPLYt"):
            return None
        timed = yt.get_lyrics(browse_id, timestamps=True)
        if timed and timed.get("hasTimestamps") and timed.get("lyrics"):
            lines = []
            for ln in timed["lyrics"]:
                try:
                    start = int(ln.start_time) / 1000.0 if hasattr(ln, "start_time") else float(ln["start_time"]) / 1000.0
                    text = ln.text if hasattr(ln, "text") else ln.get("text", "")
                    end = int(ln.end_time) / 1000.0 if hasattr(ln, "end_time") else float(ln.get("end_time", 0)) / 1000.0
                except Exception:
                    continue
                lines.append({"start": float(start), "end": float(end or 0), "text": clean_text(text), "words": []})
            lines.sort(key=lambda x: x["start"])
            for i, item in enumerate(lines):
                if not item["end"]:
                    item["end"] = float(lines[i+1]["start"]) if i+1 < len(lines) else float(item["start"] + 10)
            if lines:
                lrc = "\n".join(f"[{int(x['start']//60):02d}:{int(x['start']%60):02d}.{int((x['start']%1)*100):02d}] {x['text']}" for x in lines)
                return {"syncedLyrics": lrc, "plainLyrics": "\n".join(x["text"] for x in lines),
                        "source": str(timed.get("source") or "YouTube Music"), "provider": "YouTube Music", "instrumental": False}
        plain = yt.get_lyrics(browse_id, timestamps=False)
        if plain and plain.get("lyrics"):
            return {"syncedLyrics": "", "plainLyrics": str(plain["lyrics"]), "source": str(plain.get("source") or "YouTube Music"), "provider": "YouTube Music", "instrumental": False, "_plain_only": True}
    except Exception:
        return None
    return None


def _syncedlyrics_result(track):
    try:
        import syncedlyrics  # type: ignore
        term = " ".join(p for p in (clean_title(track.title or ""), clean_text(track.artist or "")) if p).strip()
        text = syncedlyrics.search(term, enhanced=True)
        if not text:
            return None
        lines = parse_synced(text)
        if lines:
            prov = "Musixmatch" if "[" in text[:200] else "syncedlyrics"
            # syncedlyrics enhanced LRC has <mm:ss.xx> word tags; source guess stays honest:
            prov = "Musixmatch"
            return {"syncedLyrics": str(text), "plainLyrics": "\n".join(x["text"] for x in lines), "source": prov, "provider": prov, "instrumental": False}
        return {"syncedLyrics": "", "plainLyrics": str(text), "source": "syncedlyrics", "provider": "syncedlyrics", "instrumental": False, "_plain_only": True}
    except Exception:
        return None


def _lrclib_result(track):
    try:
        params = {"track_name": clean_title(track.title or ""), "artist_name": clean_text(track.artist or "")}
        if getattr(track, "album", ""):
            params["album_name"] = clean_text(track.album)
        if track.duration:
            params["duration"] = int(track.duration)
        url = "https://lrclib.net/api/get?" + urllib.parse.urlencode(params)
        data = _get_json(url)
        if isinstance(data, dict) and (data.get("syncedLyrics") or data.get("plainLyrics")):
            if not duration_ok(track, data.get("duration")):
                pass  # /get is exact by duration already; keep but do not reject hard
            return {"syncedLyrics": data.get("syncedLyrics") or "", "plainLyrics": data.get("plainLyrics") or "", "source": "LRCLIB", "provider": "LRCLIB", "instrumental": bool(data.get("instrumental"))}
        # fall back to search and pick best match
        q = " ".join(p for p in (track.title, track.artist) if p)
        results = _get_json(f"{SEARCH_URL}?{urllib.parse.urlencode({'q': q})}")
        if isinstance(results, list) and results:
            best = max(results, key=lambda r: match_score(track, r))
            if match_score(track, best) > -999:
                return {"syncedLyrics": best.get("syncedLyrics") or "", "plainLyrics": best.get("plainLyrics") or "", "source": "LRCLIB", "provider": "LRCLIB", "instrumental": bool(best.get("instrumental")), "trackName": best.get("trackName", ""), "artistName": best.get("artistName", "")}
    except Exception:
        return None
    return None


def find_lyrics_chain(track, provider: str = "auto"):
    """Provider chain. Returns dict with source/provider, or None.
    Plain lyrics are returned last and marked _plain_only."""
    cached = _load_cached(track)
    if cached is not None and cached.get("source") != "_neg":
        return cached
    plain_fallback = None
    order = ["ytmusic", "syncedlyrics", "lrclib"]
    want = str(provider or "auto").lower()
    if want in ("ytmusic", "syncedlyrics", "lrclib"):
        order = [want] + [p for p in order if p != want]
    for name in order:
        fn = {"ytmusic": _ytmLyrics, "syncedlyrics": _syncedlyrics_result, "lrclib": _lrclib_result}[name]
        got = fn(track)
        if got is None:
            continue
        if got.get("_plain_only"):
            if plain_fallback is None:
                plain_fallback = got
            continue
        if got.get("syncedLyrics"):
            _save_cached(track, got)
            return got
        if plain_fallback is None:
            plain_fallback = got
    if plain_fallback is not None:
        _save_cached(track, plain_fallback)
        return plain_fallback
    return None


def fake_word_times(lines, position=None):
    """Share each line duration across words by character count.
    Returns lines with words filled when missing. Pure helper for tests/UI."""
    out = []
    for item in lines:
        new = dict(item)
        if not new.get("words"):
            words = str(new.get("text", "")).split()
            total = sum(len(w) + 1 for w in words) or 1
            start = float(new.get("start", 0) or 0)
            end = float(new.get("end", start + 5) or (start + 5))
            if end <= start:
                end = start + 5
            span = end - start
            timed = []
            cur = start
            for w in words:
                timed.append((cur, w))
                cur += span * (len(w) + 1) / total
            new["words"] = timed
        out.append(new)
    return out


def display_width(text: str) -> int:
    try:
        from wcwidth import wcswidth
        return max(0, wcswidth(clean_text(text)))
    except Exception:
        return len(clean_text(text))


# -- typewriter style -------------------------------------------------------
# The current line is typed character by character from the playback
# position. No timer is used: a seek or a pause shows the correct state
# on the next frame. Text is split into grapheme clusters, never code
# points, so Devanagari conjuncts and Matras, and Hangul, reveal whole.

_GRAPHEME_RE = None
# Viramas (the "halant" that joins two consonants). UAX #29 keeps the
# virama with the first consonant but starts a new cluster at the next
# one, so a conjunct like क्ष would type in two pieces. Merge those here.
_VIRAMAS = "\u094d\u09cd\u0a4d\u0acd\u0b4d\u0bcd\u0c4d\u0ccd\u0d4d\u0dca\u1039\u17d2"
_VIRAMA_SET = frozenset(_VIRAMAS)


def _ends_with_linker(cluster: str) -> bool:
    core = cluster.rstrip("\u200d")
    return bool(core) and core[-1] in _VIRAMA_SET


def _join_viramas(clusters: list[str]) -> list[str]:
    out: list[str] = []
    for cluster in clusters:
        if out and cluster and not cluster[0].isspace() and _ends_with_linker(out[-1]):
            out[-1] += cluster
        else:
            out.append(cluster)
    return out


def graphemes(text: str) -> list[str]:
    """Split text into user-perceived characters (grapheme clusters)."""
    global _GRAPHEME_RE
    text = clean_text(text or "")
    if not text:
        return []
    if _GRAPHEME_RE is None:
        try:
            import regex as _regex  # type: ignore
            _GRAPHEME_RE = _regex.compile(r"\X")
        except Exception:
            _GRAPHEME_RE = False
    if _GRAPHEME_RE:
        return _join_viramas(_GRAPHEME_RE.findall(text))
    # Fallback without the regex package: keep all marks (Mn, Mc, Me) with
    # their base so Devanagari Matras and similar vowel signs reveal whole,
    # plus ZWJ/VS/emoji modifiers and Hangul jamo sequences.
    import unicodedata as _uni

    def _extend(ch: str) -> bool:
        return (
            _uni.combining(ch) != 0
            or _uni.category(ch) in ("Mn", "Mc", "Me")
            or ch in ("\ufe0e", "\ufe0f", "\u200d")
            or 0x1F3FB <= ord(ch) <= 0x1F3FF
        )

    def _hangul(prev: str, ch: str) -> bool:
        p, c = ord(prev), ord(ch)
        if 0x1100 <= p <= 0x115F and 0x1160 <= c <= 0x11A7:
            return True  # L + V
        if 0x1100 <= p <= 0x11A7 and 0x11A8 <= c <= 0x11FF:
            return True  # V + T
        if 0xAC00 <= p <= 0xD7A3 and 0x11A8 <= c <= 0x11FF:
            return True  # LV syllable + T
        return False

    out: list[str] = []
    for ch in text:
        if out and (_extend(ch) or out[-1].endswith("\u200d") or _hangul(out[-1][-1], ch)):
            out[-1] += ch
        else:
            out.append(ch)
    return _join_viramas(out)


def total_graphemes(text: str) -> int:
    return len(graphemes(text))


def ease(x: float) -> float:
    """Smoothstep from 0 to 1; zero velocity at both ends."""
    x = max(0.0, min(1.0, float(x or 0.0)))
    return x * x * (3.0 - 2.0 * x)


def speed_factor(speed: str = "auto") -> float:
    return {"fast": 0.6, "faster": 0.6, "slow": 1.6, "slower": 1.6}.get(str(speed or "auto").lower(), 1.0)


def typing_duration(line: dict, speed: str = "auto") -> float:
    """Line typing time: 80% of the line, at most 4s and at least 0.3s."""
    try:
        start = float(line.get("start", 0) or 0)
        end = float(line.get("end", 0) or 0)
    except Exception:
        start, end = 0.0, 0.0
    span = max(0.0, end - start)
    if span <= 0:
        span = 3.0
    return max(0.3, min(span * 0.8, 4.0)) * speed_factor(speed)


def _word_windows(line: dict) -> list[tuple[float, float]]:
    """Word time windows from enhanced LRC tags, or [] when absent."""
    words = line.get("words") or []
    if not words:
        return []
    starts = []
    for item in words:
        try:
            starts.append(float(item[0]))
        except Exception:
            return []
    end = float(line.get("end", 0) or 0) or (starts[-1] + 1.0)
    windows = []
    for i, begin in enumerate(starts):
        stop = starts[i + 1] if i + 1 < len(starts) else max(begin + 0.2, end)
        windows.append((begin, max(begin + 0.2, stop)))
    return windows


def reveal_count(line: dict, position: float, speed: str = "auto") -> tuple[int, int]:
    """(revealed graphemes, total graphemes) for this line at ``position``.

    With enhanced LRC word times each word is typed across its own
    window; otherwise the whole line is typed across one duration.
    """
    text = str(line.get("text", "") or "")
    clusters = graphemes(text)
    total = len(clusters)
    if total == 0:
        return 0, 0
    start = float(line.get("start", 0) or 0)
    try:
        pos = float(position or 0)
    except Exception:
        pos = 0.0
    windows = _word_windows(line)
    if windows:
        words = [str(w) for _t, w in (line.get("words") or [])]
        revealed = 0
        counted = 0
        for idx, (begin, stop) in enumerate(windows):
            word_clusters = len(graphemes(words[idx])) if idx < len(words) else 0
            # Spaces between typed words are revealed with the word that follows.
            gap = 1 if idx else 0
            if pos >= stop:
                revealed = counted + gap + word_clusters
                counted += gap + word_clusters
            elif pos > begin:
                ratio = ease((pos - begin) / max(0.2, stop - begin))
                revealed = counted + gap + int(round(ratio * word_clusters))
                counted += gap + word_clusters
                break
            else:
                break
        return max(0, min(total, revealed)), total
    duration = typing_duration(line, speed)
    if pos <= start:
        return 0, total
    ratio = ease((pos - start) / duration)
    return max(0, min(total, int(round(ratio * total)))), total


def typewriter_state(line: dict, position: float, speed: str = "auto") -> dict:
    """One line's state: shown text, typing flag, complete flag."""
    revealed, total = reveal_count(line, position, speed)
    clusters = graphemes(str(line.get("text", "") or ""))
    shown = "".join(clusters[:revealed])
    try:
        pos = float(position or 0)
    except Exception:
        pos = 0.0
    start = float(line.get("start", 0) or 0)
    finish = start + typing_duration(line, speed) if total else start
    if _word_windows(line):
        finish = _word_windows(line)[-1][1]
    typing = pos >= start and total > 0 and pos < finish
    return {
        "text": shown,
        "typing": bool(typing),
        "complete": bool(total > 0 and pos >= finish),
        "revealed": revealed,
        "total": total,
    }

