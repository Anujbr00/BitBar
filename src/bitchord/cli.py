"""Command line entry point for bitchord."""

from __future__ import annotations

import argparse
import json
import queue as thread_queue
import re
import shlex
import shutil
import subprocess
import sys
import threading
import time
import urllib.request
from pathlib import Path
from urllib.parse import parse_qs, urlparse

from . import addons
from . import cache as cache_mod
from . import extras
from . import lyrics as lyrics_mod
from . import player as player_mod
from . import store
from . import ytm
from .queue import Queue, Track
from .ui import paint, progress_line, table, track_rows

VERSION = "0.1.0"

HELP = """commands:
  pause              pause or resume
  next | prev        change song
  seek +10 | seek -5 jump seconds (seek 90 jumps to 1:30)
  vol 70             set volume, 0-130
  play <query|id>    add a song and play it now
  add <query|id>     add a song to the end of the queue
  queue              show the queue
  lyrics             lyrics for the current song
  shuffle            shuffle the queue
  repeat             toggle repeat
  quit               leave the player
"""


# -- targets ---------------------------------------------------------------
def video_id_from(text: str) -> str | None:
    if re.fullmatch(r"[\w-]{11}", text):
        return text
    parsed = urlparse(text)
    if parsed.hostname and "youtu" in parsed.hostname:
        if parsed.hostname == "youtu.be":
            return parsed.path.strip("/") or None
        values = parse_qs(parsed.query).get("v")
        if values:
            return values[0]
    return None


def make_track(target: str) -> Track:
    """Resolve an index into the last search, a link, or a search query."""
    target = target.strip()
    if target.isdigit():
        cached = store.load_last_search()
        number = int(target)
        if 1 <= number <= len(cached):
            return cached[number - 1]
        raise SystemExit(f"no result {number}. Run `bitchord search` first.")

    video_id = video_id_from(target)
    if video_id:
        return Track(video_id=video_id, title=f"YouTube Music {video_id}")

    tracks = ytm.search(target, limit=1)
    if not tracks:
        raise SystemExit(f"nothing found for: {target}")
    return tracks[0]


# -- commands --------------------------------------------------------------
def cmd_search(args: argparse.Namespace) -> int:
    """Search is always YouTube Music; addons only upgrade the playing song."""
    kind = getattr(args, "kind", "songs")
    tracks = ytm.search(args.query, limit=args.limit, kind=kind)
    if not tracks:
        print("No results.")
        return 1
    upgrade = not getattr(args, "no_upgrade", False)
    store.save_last_search(tracks, upgrade=upgrade)
    if args.json:
        print(json.dumps([t.to_dict() for t in tracks], indent=2))
        return 0
    rows = track_rows(tracks, album=True)
    for row, track in zip(rows, tracks):
        row.append("YouTube" if track.playable else kind.rstrip("s").title())
    print(table(["#", "TITLE", "ARTIST", "ALBUM", "TIME", "SRC"], rows))
    print(
        paint(
            f"\nYouTube Music · {kind}. Upgrade {'on' if upgrade else 'off'}."
            " Play one with: bitchord play <number>",
            "36",
        )
    )
    return 0


def addon_stream_info(track: Track) -> dict:
    """The addon's stream answer for a track. Raises AddonError."""
    addon = addons.find(track.source)
    if addon is None:
        raise addons.AddonError(f"the addon “{track.source}” is not saved")
    return addons.stream(addon, track.video_id)


def find_addon_stream(track: Track) -> tuple[addons.Addon, Track, dict]:
    """The first saved addon that has this YouTube song. Raises AddonError."""
    query = f"{track.title} {track.artist}".strip()
    for addon in addons.upgrade_order():
        try:
            found = addons.search_tracks(addon, query, 10)
        except addons.AddonError:
            continue
        match = addons.pick_match(track, found)
        if match is None:
            continue
        try:
            info = addons.stream(addon, match.video_id)
        except addons.AddonError:
            continue
        return addon, match, info
    raise addons.AddonError("no saved addon has this song")


def save_direct_file(url: str, track: Track, out_dir: Path) -> Path:
    """Save one addon file without yt-dlp, which cannot read these URLs."""
    out_dir.mkdir(parents=True, exist_ok=True)
    safe = re.sub(r"[^\w\-. ]+", "_", f"{track.artist} - {track.title}").strip(" -_")[:100] or "song"
    suffix = Path(urlparse(url).path).suffix
    path = out_dir / f"{safe}{suffix if suffix and len(suffix) <= 5 else '.flac'}"
    request = urllib.request.Request(url, headers={"User-Agent": addons.USER_AGENT})
    with urllib.request.urlopen(request, timeout=120) as response, path.open("wb") as handle:
        shutil.copyfileobj(response, handle)
    return path


def addon_stream_url(track: Track) -> tuple[str, str]:
    """The stream url for an addon track, plus its quality label. Raises AddonError."""
    info = addon_stream_info(track)
    return str(info["url"]), addons.quality_label(info)


def cmd_play(args: argparse.Namespace) -> int:
    config = store.load_config()
    track = make_track(args.target)
    store.add_history(track)
    url = track.url
    quality = ""
    if track.is_addon:
        try:
            url, quality = addon_stream_url(track)
        except addons.AddonError as exc:
            print(f"addon failed: {exc}. Trying YouTube Music.", file=sys.stderr)
            found = ytm.search(f"{track.title} {track.artist}".strip(), limit=1)
            if not found:
                print("no YouTube Music match either", file=sys.stderr)
                return 1
            track = found[0]
            url = track.url
    print(f"Playing {track.label()}" + (f" ({quality})" if quality else ""))
    try:
        code = player_mod.play_blocking(url, volume=args.volume or config["volume"])
    except player_mod.PlayerError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1
    return code if code in (0, 2, 4) else 1


def cmd_player(args: argparse.Namespace) -> int:
    config = store.load_config()
    play_queue = Queue(repeat=args.repeat)

    if args.target:
        play_queue.extend(ytm.search(args.target, limit=args.limit))
        if not play_queue:
            print(f"nothing found for: {args.target}", file=sys.stderr)
            return 1
    elif args.load_last:
        play_queue.extend(store.load_last_search())
        if not play_queue:
            print("no saved search. Try: bitchord player <query>", file=sys.stderr)
            return 1
    else:
        print("give a query: bitchord player <query>", file=sys.stderr)
        return 1

    return session(play_queue, config)


def session(play_queue: Queue, config: dict) -> int:
    try:
        mpv = player_mod.Mpv(volume=config["volume"], extra_args=shlex.split(config["mpv_args"]))
        mpv.start()
    except player_mod.PlayerError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1

    commands: thread_queue.Queue[str] = thread_queue.Queue()
    threading.Thread(target=_read_commands, args=(commands,), daemon=True).start()

    current = play_queue.next()
    _load(mpv, current)
    playing = current is not None
    print(paint(HELP, "2"))

    try:
        while True:
            try:
                line = commands.get(timeout=0.5)
            except thread_queue.Empty:
                state = mpv.state()
                status = progress_line(current, state["position"], state["duration"], state["paused"])
                print("\r\x1b[2K" + status, end="", flush=True)
                if playing and mpv.state()["idle"]:
                    current = play_queue.next()
                    if current is None:
                        playing = False
                        print("\r\x1b[2K" + "Queue finished. Type quit.", flush=True)
                    else:
                        _load(mpv, current)
                        playing = True
                continue

            print("\r\x1b[2K", end="")
            finished = _handle(line, mpv, play_queue, config)
            if finished:
                break
            if line.strip() in ("play", "add", "next", "prev"):
                current = play_queue.current
                playing = current is not None
    except KeyboardInterrupt:
        pass
    finally:
        print()
        mpv.close()
    return 0


def _read_commands(sink: thread_queue.Queue[str]) -> None:
    for line in sys.stdin:
        sink.put(line.strip())


def _load(mpv: player_mod.Mpv, track: Track | None) -> None:
    if track is None:
        return
    store.add_history(track)
    mpv.load(track.url)


def _handle(line: str, mpv: player_mod.Mpv, play_queue: Queue, config: dict) -> bool:
    """Run one player command. Returns True on quit. A bad command never ends the session."""
    try:
        return _dispatch(line, mpv, play_queue, config)
    except player_mod.PlayerError as exc:
        print(f"player error: {exc}")
        return False


def _dispatch(line: str, mpv: player_mod.Mpv, play_queue: Queue, config: dict) -> bool:
    """The command table itself."""
    parts = line.split(maxsplit=1)
    command = parts[0].lower() if parts else ""
    rest = parts[1] if len(parts) > 1 else ""

    if command in ("quit", "q", "exit"):
        return True
    if command in ("help", "?"):
        print(HELP)
    elif command in ("pause", "p", ""):
        print("Paused" if mpv.pause_toggle() else "Playing")
    elif command == "next":
        track = play_queue.next()
        _load(mpv, track)
        print(f"Next: {track.label() if track else 'end of queue'}")
    elif command == "prev":
        track = play_queue.prev()
        _load(mpv, track)
        print(f"Previous: {track.label() if track else 'start of queue'}")
    elif command == "seek":
        try:
            value = float(rest.replace("+", ""))
            mpv.seek(value if rest.startswith(("+", "-")) else value - (mpv.state()["position"] or 0))
        except ValueError:
            print("usage: seek +10 | seek 90")
    elif command == "vol":
        try:
            mpv.set_volume(int(rest))
            print(f"Volume {rest}")
        except ValueError:
            print("usage: vol 70")
    elif command in ("play", "add"):
        if not rest:
            print(f"usage: {command} <query>")
        else:
            try:
                track = make_track(rest)
            except SystemExit as exc:
                print(exc)
                return False
            play_queue.add(track)
            print(f"Added {track.label()}")
            if command == "play":
                play_queue.index = len(play_queue) - 1
                _load(mpv, track)
    elif command == "queue":
        if not play_queue:
            print("Queue is empty.")
        else:
            rows = track_rows(play_queue.tracks)
            for i, row in enumerate(rows):
                if i == play_queue.index:
                    rows[i][0] = f"*{row[0]}"
            print(table(["#", "TITLE", "ARTIST", "TIME"], rows))
    elif command == "lyrics":
        _print_lyrics(play_queue.current)
    elif command == "shuffle":
        play_queue.shuffle()
        print("Shuffled.")
    elif command == "repeat":
        play_queue.repeat = not play_queue.repeat
        print(f"Repeat {'on' if play_queue.repeat else 'off'}.")
    else:
        print(f"unknown command: {command}. Type help.")
    config["volume"] = mpv.volume
    return False


def _print_lyrics(track: Track | None) -> None:
    if track is None:
        print("Nothing is playing.")
        return
    try:
        result = lyrics_mod.find_lyrics(track)
    except lyrics_mod.LyricsError as exc:
        print(exc)
        return
    print(lyrics_mod.render(result) if result else "No lyrics found.")


def cmd_lyrics(args: argparse.Namespace) -> int:
    track = make_track(args.target)
    try:
        result = lyrics_mod.find_lyrics(track)
    except lyrics_mod.LyricsError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1
    print(lyrics_mod.render(result) if result else f"No lyrics found for {track.label()}")
    return 0 if result else 1


def cmd_addon(args: argparse.Namespace) -> int:
    action = args.action
    if action == "add":
        try:
            addon = addons.add_from_url((args.name or "").strip())
        except addons.AddonError as exc:
            print(f"error: {exc}", file=sys.stderr)
            return 1
        saved = [item for item in addons.load_addons() if item.name.lower() != addon.name.lower()]
        addon.order = max((item.order for item in saved), default=-1) + 1
        saved.append(addon)
        addons.save_addons(saved)
        settings = ", ".join(f"{key}={value}" for key, value in addon.settings.items()) or "none"
        print(f"Saved addon “{addon.name}” ({addon.masked})")
        print(f"Settings: {settings}")
        print("It is tried after the addons you saved before it, to upgrade your songs.")
        return 0

    if action == "order":
        addon = addons.find(args.name)
        if addon is None:
            print(f"error: no addon called “{args.name}”", file=sys.stderr)
            return 1
        try:
            addon.order = int(str(args.value))
        except ValueError:
            print("error: the order must be a number, such as 1", file=sys.stderr)
            return 2
        addons.save_addons([addon if item.name == addon.name else item for item in addons.load_addons()])
        print(f"{addon.name}: order {addon.order}. Upgrade tries the lowest number first.")
        return 0

    if action == "list":
        items = addons.load_addons()
        if not items:
            print("No addons saved. Add one: bitchord addon add <url>")
            return 0
        rows = []
        for item in addons.upgrade_order():
            settings = ", ".join(f"{key}={value}" for key, value in item.settings.items()) or "-"
            rows.append([str(item.order), item.name, item.masked, settings])
        print(table(["ORDER", "NAME", "SOURCE", "SETTINGS"], rows))
        print("\nUpgrade tries the addons in this order. YouTube Music is always the source.")
        return 0

    if action == "show":
        addon = addons.find(args.name)
        if addon is None:
            print(f"error: no addon called “{args.name}”", file=sys.stderr)
            return 1
        catalogs = ", ".join(str(item.get("id") or item.get("name") or "?") for item in addon.catalogs) or "-"
        print(f"name      {addon.name}")
        print(f"id        {addon.redact(addon.id)}")
        print(f"source    {addon.masked}")
        print(f"version   {addon.version or '-'}")
        print(f"types     {', '.join(addon.types) or '-'}")
        print(f"settings  {', '.join(f'{key}={value}' for key, value in addon.settings.items()) or '-'}")
        print(f"catalogs  {catalogs}")
        return 0

    if action == "remove":
        addon = addons.find(args.name)
        if addon is None:
            print(f"error: no addon called “{args.name}”", file=sys.stderr)
            return 1
        addons.save_addons([item for item in addons.load_addons() if item.name != addon.name])
        if str(store.load_config().get("addon") or "") == addon.name:
            store.set_config("addon", "")
        print(f"Removed addon “{addon.name}”.")
        return 0

    if action == "set":
        addon = addons.find(args.name)
        if addon is None:
            print(f"error: no addon called “{args.name}”", file=sys.stderr)
            return 1
        spec = next((item for item in addon.spec if str(item.get("id")) == args.key), None)
        if spec is None:
            known = ", ".join(str(item.get("id")) for item in addon.spec) or "none"
            print(f"error: {addon.name} has no setting “{args.key}”. Settings: {known}", file=sys.stderr)
            return 2
        kind = str(spec.get("type") or "").lower()
        value: object = args.value
        if kind in ("bool", "boolean", "toggle", "switch"):
            word = args.value.strip().lower()
            if word not in ("1", "0", "true", "false", "yes", "no", "on", "off"):
                print(f"error: {args.key} must be true or false", file=sys.stderr)
                return 2
            value = word in ("1", "true", "yes", "on")
        else:
            options = spec.get("options") or []
            choices = [str(item.get("value", item)) if isinstance(item, dict) else str(item) for item in options]
            if choices and args.value not in choices:
                print(f"error: {args.key} must be one of: {', '.join(choices)}", file=sys.stderr)
                return 2
        addon.settings[args.key] = value
        addons.save_addons(
            [addon if item.name == addon.name else item for item in addons.load_addons()]
        )
        print(f"{addon.name}: {args.key} = {value}")
        return 0

    # use: put this addon first in the upgrade order
    addon = addons.find(args.name)
    if addon is None:
        print(f"error: no addon called “{args.name}”", file=sys.stderr)
        return 1
    addon.order = min((item.order for item in addons.load_addons()), default=0) - 1
    addons.save_addons([addon if item.name == addon.name else item for item in addons.load_addons()])
    print(f"{addon.name} is tried first ({addon.masked}). YouTube Music stays the source.")
    return 0


def make_cache(config: dict | None = None) -> cache_mod.Cache:
    """The offline cache, sized from the `cache_mb` setting."""
    config = config or store.load_config()
    megabytes = int(config.get("cache_mb", cache_mod.DEFAULT_MAX_MB))
    return cache_mod.Cache(store.cache_dir(), megabytes * 1024 * 1024)


def cmd_cache(args: argparse.Namespace) -> int:
    cache = make_cache()
    if args.action == "list":
        entries = cache.entries()
        if not entries:
            print(f"Cache is empty ({store.cache_dir()}).")
            return 0
        rows = []
        for entry in entries:
            played = time.strftime("%Y-%m-%d %H:%M", time.localtime(entry.last_played)) if entry.last_played else "-"
            rows.append([entry.title, entry.artist, cache_mod.format_size(entry.size), played])
        print(table(["TITLE", "ARTIST", "SIZE", "LAST PLAYED"], rows))
        print(
            f"\n{len(entries)} songs · {cache_mod.format_size(cache.total_bytes())} "
            f"of {cache_mod.format_size(cache.max_bytes)} "
            f"({'off' if not cache.enabled else store.cache_dir()})"
        )
        return 0

    # clear
    entries = cache.entries()
    if not entries:
        print("Cache is empty. Nothing to remove.")
        return 0
    total = cache.total_bytes()
    if not args.yes:
        if not sys.stdin.isatty():
            print("not a terminal: run it with --yes to clear the cache", file=sys.stderr)
            return 2
        answer = input(f"Remove {len(entries)} songs ({cache_mod.format_size(total)}) from the cache? [y/N] ")
        if answer.strip().lower() not in ("y", "yes"):
            print("Nothing removed.")
            return 0
    removed = cache.clear()
    print(f"Removed {removed} songs ({cache_mod.format_size(total)}).")
    return 0


def cmd_download(args: argparse.Namespace) -> int:
    config = store.load_config()
    track = make_track(args.target)
    url = track.url
    info: dict | None = None
    if args.addon and not track.is_addon:
        try:
            addon, match, info = find_addon_stream(track)
        except addons.AddonError as exc:
            print(f"error: {exc}. Nothing downloaded.", file=sys.stderr)
            return 1
        print(f"Addon: {addon.name} — {match.title} ({addons.quality_label(info)})")
        track = match
        url = str(info["url"])
    elif track.is_addon:
        try:
            info = addon_stream_info(track)
        except addons.AddonError as exc:
            print(f"error: addon failed: {exc}", file=sys.stderr)
            return 1
        url = str(info["url"])
    if args.cache:
        if info is not None and addons.is_dash(info):
            print(
                "error: this addon streams a DASH manifest, not one file. The app keeps its url "
                "and streams it instead. Play the song once to save that entry.",
                file=sys.stderr,
            )
            return 1
        cache = make_cache(config)
        if not cache.enabled:
            print("the cache is off. Set a size first: bitchord config set cache_mb=500", file=sys.stderr)
            return 1
        print(f"Saving {track.label()} to the cache")
        try:
            saved = cache_mod.download_to_cache(track, cache, url=url, direct=info is not None)
        except cache_mod.CacheError as exc:
            print(f"error: {exc}", file=sys.stderr)
            return 1
        size = saved.stat().st_size if saved.exists() else 0
        cache.evict(keep=None)
        if saved.exists():
            print(f"Saved {saved.name} ({cache_mod.format_size(size)}) to {cache.directory}")
        else:
            print(
                f"error: the song ({cache_mod.format_size(size)}) is bigger than cache_mb={config.get('cache_mb')}; nothing was kept",
                file=sys.stderr,
            )
            return 1
        return 0
    out_dir: Path = Path(args.output).expanduser() if args.output else store.downloads_dir(config)
    out_dir.mkdir(parents=True, exist_ok=True)
    if info is not None:
        print(f"Downloading {track.label()} to {out_dir}")
        try:
            saved = save_direct_file(url, track, out_dir)
        except OSError as exc:
            print(f"error: {exc}", file=sys.stderr)
            return 1
        print(f"Saved {saved.name}")
        return 0
    template = str(out_dir / "%(artist,uploader)s - %(title)s [%(id)s].%(ext)s")
    cmd = [
        "yt-dlp",
        "-f", "bestaudio/best",
        "-x",
        "--audio-format", config["audio_format"],
        "--embed-metadata",
        "--embed-thumbnail",
        "--convert-thumbnails", "jpg",
        "--no-playlist",
        "-o", template,
        url,
    ]
    print(f"Downloading {track.label()} to {out_dir}")
    try:
        return subprocess.call(cmd)
    except FileNotFoundError:
        print("error: yt-dlp not found in PATH", file=sys.stderr)
        return 1


def cmd_tui(args: argparse.Namespace) -> int:
    """Start the full-screen interface; it needs the optional textual packages."""
    try:
        from . import tui
    except ImportError:
        print(
            "the full-screen interface needs textual. Install it with:\n"
            "  uv pip install textual rich      (or: pip install 'bitchord-cli[tui]')",
            file=sys.stderr,
        )
        return 1
    return tui.run(args.query, sleep_minutes=args.sleep, upgrade=not args.no_upgrade)


def cmd_status(args: argparse.Namespace) -> int:
    """One short line about the current song. Silent when nothing plays."""
    state = store.load_now(max_age=args.max_age)
    line = extras.status_line(state)
    if not line:
        return 0
    print(line)
    if not args.line:
        print("paused" if state and state.get("paused") else "playing")
    return 0


def cmd_history(args: argparse.Namespace) -> int:
    entries = store.load_history(limit=args.limit)
    if not entries:
        print("No history yet.")
        return 0
    rows = []
    for entry in entries:
        track = entry.get("track", {})
        stamp = time.strftime("%Y-%m-%d %H:%M", time.localtime(entry.get("played_at", 0)))
        rows.append([stamp, str(track.get("title", "")), str(track.get("artist", ""))])
    print(table(["WHEN", "TITLE", "ARTIST"], rows))
    return 0


def cmd_config(args: argparse.Namespace) -> int:
    if args.action == "set":
        raw = args.key or ""
        if "=" in raw and args.value is None:
            key, _, value = raw.partition("=")
        elif raw and args.value is not None:
            key, value = raw, args.value
        else:
            print("usage: bitchord config set <key>=<value>", file=sys.stderr)
            return 2
        try:
            store.set_config(key, value)
        except KeyError:
            print(f"unknown key {key}. Keys: {', '.join(store.DEFAULTS)}", file=sys.stderr)
            return 2
        except ValueError as exc:
            print(f"error: {exc}", file=sys.stderr)
            return 2
        print(f"{key} = {value}")
        return 0
    for key, value in store.load_config().items():
        print(f"{key} = {value}")
    return 0


# -- parser ----------------------------------------------------------------
def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="bitchord",
        description="BitChord for the terminal: search and play YouTube Music.",
    )
    parser.add_argument("--version", action="version", version=f"bitchord {VERSION}")
    sub = parser.add_subparsers(dest="command", required=True)

    p_search = sub.add_parser("search", help="search YouTube Music")
    p_search.add_argument("query", nargs="+")
    p_search.add_argument("-n", "--limit", type=int, default=20)
    p_search.add_argument("--json", action="store_true")
    p_search.add_argument(
        "--kind",
        default="songs",
        choices=ytm.KINDS,
        help="YouTube Music filter tab (default: songs)",
    )
    p_search.add_argument("--no-upgrade", dest="no_upgrade", action="store_true", help="keep YouTube for these results")
    p_search.set_defaults(func=cmd_search, command="search")

    p_play = sub.add_parser("play", help="play one song")
    p_play.add_argument("target", nargs="+", help="search words, result number or link")
    p_play.add_argument("--volume", type=int, default=0)
    p_play.add_argument("--no-upgrade", dest="no_upgrade", action="store_true", help="keep YouTube only")
    p_play.set_defaults(func=cmd_play, command="play")

    p_player = sub.add_parser("player", help="play a queue with keyboard control")
    p_player.add_argument("target", nargs="*", help="search words or link")
    p_player.add_argument("-n", "--limit", type=int, default=20)
    p_player.add_argument("--repeat", action="store_true")
    p_player.add_argument("--last", dest="load_last", action="store_true", help="reuse the last search")
    p_player.set_defaults(func=cmd_player, command="player")

    p_tui = sub.add_parser("tui", help="full-screen player (needs textual)")
    p_tui.add_argument("query", nargs="*", help="start with this search")
    p_tui.add_argument("--sleep", type=int, metavar="MINUTES", help="fade out and stop after this many minutes")
    p_tui.add_argument("--no-upgrade", dest="no_upgrade", action="store_true", help="start with upgrades off")
    p_tui.set_defaults(func=cmd_tui, command="tui")

    p_status = sub.add_parser("status", help="one line about the current song")
    p_status.add_argument("--line", action="store_true", help="one short line, for a shell prompt")
    p_status.add_argument(
        "--max-age",
        dest="max_age",
        type=float,
        default=15.0,
        metavar="SECONDS",
        help="ignore player state older than this (default 15)",
    )
    p_status.set_defaults(func=cmd_status, command="status")

    p_lyrics = sub.add_parser("lyrics", help="show lyrics")
    p_lyrics.add_argument("target", nargs="+")
    p_lyrics.set_defaults(func=cmd_lyrics, command="lyrics")

    p_download = sub.add_parser("download", help="save a song with yt-dlp")
    p_download.add_argument("target", nargs="+")
    p_download.add_argument("-o", "--output")
    p_download.add_argument("--cache", action="store_true", help="save into the offline cache instead")
    p_download.add_argument("--addon", action="store_true", help="download the addon file instead of YouTube audio")
    p_download.set_defaults(func=cmd_download, command="download")

    p_addon = sub.add_parser("addon", help="addons that add sources, such as lossless audio")
    p_addon.add_argument("action", choices=["add", "list", "show", "remove", "set", "use", "order"])
    p_addon.add_argument("name", nargs="?", help="addon name, or the URL for add")
    p_addon.add_argument("key", nargs="?", help="setting name for set")
    p_addon.add_argument("value", nargs="?", help="setting value for set")
    p_addon.set_defaults(func=cmd_addon, command="addon")

    p_cache = sub.add_parser("cache", help="saved songs for offline play")
    p_cache.add_argument("action", choices=["list", "clear"])
    p_cache.add_argument("--yes", action="store_true", help="clear without the question")
    p_cache.set_defaults(func=cmd_cache, command="cache")

    p_history = sub.add_parser("history", help="recently played")
    p_history.add_argument("-n", "--limit", type=int, default=20)
    p_history.set_defaults(func=cmd_history, command="history")

    p_config = sub.add_parser("config", help="show or change settings")
    p_config.add_argument("action", nargs="?", default="show", choices=["show", "set"])
    p_config.add_argument("key", nargs="?")
    p_config.add_argument("value", nargs="?")
    p_config.set_defaults(func=cmd_config, command="config")
    return parser


def _join_words(values: list[str]) -> str:
    return " ".join(values).strip()


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)

    if getattr(args, "query", None):
        args.query = _join_words(args.query)
    if getattr(args, "target", None) is not None and isinstance(args.target, list):
        args.target = _join_words(args.target)

    try:
        return int(args.func(args))
    except ytm.YtmError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
