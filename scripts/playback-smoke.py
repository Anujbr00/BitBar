#!/usr/bin/env python3
"""Exercise BitBar, MPV and MPRIS with only loopback audio and null output."""

import contextlib
import http.server
import io
import json
import os
from pathlib import Path
import queue
import shlex
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
import urllib.parse
import wave


TRACKS = [
    {"title": "Fixture One", "artist": "Fixture Artist", "video_id": "fixtureOne", "duration": 2},
    {"title": "Fixture Two", "artist": "Fixture Artist", "video_id": "fixtureTwo", "duration": 3},
]


def silence(seconds):
    audio = io.BytesIO()
    with wave.open(audio, "wb") as wav:
        wav.setparams((1, 2, 8000, 0, "NONE", "not compressed"))
        wav.writeframes(b"\x00\x00" * (8000 * seconds))
    return audio.getvalue()


class AddonFixture(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        parts = urllib.parse.urlsplit(self.path)
        mime = "application/json"
        if parts.path == "/search":
            query = urllib.parse.parse_qs(parts.query).get("q", [""])[0]
            tracks = [dict(track, id=track["video_id"]) for track in TRACKS if track["title"] in query]
            body = json.dumps({"tracks": tracks}).encode()
        elif parts.path.startswith("/stream/"):
            name = parts.path.rsplit("/", 1)[-1]
            body = json.dumps({"url": f"http://127.0.0.1:{self.server.server_port}/audio/{name}", "codec": "flac"}).encode()
        elif parts.path.startswith("/audio/"):
            name = parts.path.rsplit("/", 1)[-1]
            track = next((track for track in TRACKS if track["video_id"] == name), None)
            if not track:
                self.send_error(404)
                return
            body, mime = silence(track["duration"]), "audio/wav"
        else:
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


def eventually(check, issue, seconds=12):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        try:
            value = check()
            if value:
                return value
        except (OSError, subprocess.CalledProcessError):
            pass
        time.sleep(0.05)
    raise AssertionError(issue)


def test_playback(binary, mpv):
    with tempfile.TemporaryDirectory(prefix="bc-playback-") as folder, contextlib.ExitStack() as stack:
        root = Path(folder)
        runtime = root / "run"
        runtime.mkdir(mode=0o700)
        config = root / "config" / "bitchord"
        config.mkdir(parents=True)
        server = stack.enter_context(http.server.HTTPServer(("127.0.0.1", 0), AddonFixture))
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        stack.callback(server.shutdown)
        (config / "addons.json").write_text(json.dumps({"addons": [
            {"name": "Local fixture", "base": f"http://127.0.0.1:{server.server_port}", "settings": {}}
        ]}))
        alsa = root / "alsa.conf"
        alsa.write_text("pcm.!default { type bc_fixture_invalid }\n")
        bindir = root / "bin"
        bindir.mkdir()
        wrapper = bindir / "mpv"
        wrapper.write_text(f'#!/bin/sh\nexec {shlex.quote(mpv)} --ao=null "$@"\n')
        wrapper.chmod(0o700)
        env = dict(os.environ, HOME=folder, XDG_RUNTIME_DIR=str(runtime), XDG_CONFIG_HOME=str(config.parent),
                   XDG_DATA_HOME=str(root / "data"), BITCHORD_KEYRING="off", ALSA_CONFIG_PATH=str(alsa),
                   NO_PROXY="localhost,127.0.0.1", no_proxy="localhost,127.0.0.1", PATH=f"{bindir}:{os.environ['PATH']}")
        for key in ("HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "http_proxy", "https_proxy", "all_proxy"):
            env[key] = "http://127.0.0.1:1"  # Fail closed if a fixture unexpectedly triggers YouTube fallback.
        daemon = subprocess.Popen([binary, "daemon", "run"], env=env,
                                  stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

        def request(cmd, **args):
            with socket.socket(socket.AF_UNIX) as sock:
                sock.settimeout(8)
                sock.connect(str(runtime / "bitchord/daemon.sock"))
                sock.sendall(json.dumps(dict(args, cmd=cmd)).encode() + b"\n")
                with sock.makefile() as stream:
                    return json.loads(stream.readline())

        def finish():
            with contextlib.suppress(OSError, ValueError):
                request("stop")
            if daemon.poll() is None:
                daemon.terminate()
            daemon.wait(timeout=5)

        def player(*args):
            return subprocess.check_output(["playerctl", "-p", "bitbar", *args], env=env,
                                           text=True, stderr=subprocess.DEVNULL, timeout=5).strip()

        stack.callback(finish)
        eventually(lambda: player("status") == "Stopped", "MPRIS did not appear")
        follower = subprocess.Popen(["playerctl", "-p", "bitbar", "--follow", "metadata", "title"],
                                    env=env, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
        stack.callback(follower.wait, 5)
        stack.callback(follower.terminate)
        events = queue.Queue()

        def read_events():
            for line in follower.stdout:
                if line.strip():
                    events.put(line.strip())

        threading.Thread(target=read_events, daemon=True).start()
        # Let the actual D-Bus monitor attach before starting playback.
        time.sleep(0.25)
        response = request("play-selection", tracks=TRACKS)
        assert response["ok"], response.get("error")
        assert response["status"]["audio_backend"] == "MPV fallback"
        assert events.get(timeout=5) == "Fixture One", "MPRIS did not announce the first track"
        player("pause")
        assert player("status") == "Paused"
        player("position", "1.0")
        assert 0.7 <= float(player("position")) <= 1.3
        player("play")
        assert events.get(timeout=10) == "Fixture Two", "natural EOF did not notify MPRIS"
        player("loop", "Playlist")
        assert events.get(timeout=10) == "Fixture One", "repeat did not notify MPRIS of the wrap"
        player("stop")
        assert player("status") == "Stopped"
        assert request("status")["status"]["queue_length"] == 0
        print("Silent playback passed: pause, seek, resume, auto-advance, repeat, stop, and MPRIS track-change signals.")


if __name__ == "__main__":
    path = (Path(__file__).resolve().parents[1] / "target/debug/bitbar").resolve()
    for tool in ("dbus-run-session", "mpv", "playerctl"):
        if not shutil.which(tool):
            sys.exit(f"Missing {tool}; this optional smoke test needs it.")
    if not path.is_file():
        sys.exit("Run cargo build before the smoke test.")
    if os.environ.get("BITBAR_SMOKE_BUS") != "isolated":
        os.execvp("dbus-run-session", ["dbus-run-session", "--", "env", "BITBAR_SMOKE_BUS=isolated",
                                      sys.executable, "-I", str(Path(__file__).resolve())])
    test_playback(str(path), shutil.which("mpv"))
