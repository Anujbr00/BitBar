"""mpv control over its JSON IPC socket."""

from __future__ import annotations

import json
import os
import shutil
import socket
import subprocess
import tempfile
import time


class PlayerError(RuntimeError):
    """mpv is missing or refused a command."""


def _require(name: str) -> str:
    path = shutil.which(name)
    if not path:
        raise PlayerError(f"{name} not found in PATH")
    return path


class Mpv:
    """One idle mpv process that loads tracks on demand."""

    def __init__(self, socket_path: str | None = None, volume: int = 100, extra_args: list[str] | None = None) -> None:
        self._socket_path = socket_path or os.path.join(tempfile.gettempdir(), f"bitchord-mpv-{os.getpid()}.sock")
        self._extra_args = list(extra_args or [])
        self._process: subprocess.Popen | None = None
        self._socket: socket.socket | None = None
        self._request_id = 0
        self._volume = max(0, min(130, volume))

    # -- lifecycle ---------------------------------------------------------
    def start(self) -> None:
        if self._process is not None:
            return
        mpv = _require("mpv")
        if os.path.exists(self._socket_path):
            os.unlink(self._socket_path)
        args = [
            mpv,
            "--idle=yes",
            "--no-video",
            "--no-terminal",
            "--really-quiet",
            "--msg-level=all=no",
            "--ytdl-format=bestaudio/best",
            f"--input-ipc-server={self._socket_path}",
            f"--volume={self._volume}",
            *self._extra_args,
        ]
        self._process = subprocess.Popen(args, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline:
            if os.path.exists(self._socket_path):
                try:
                    sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
                    sock.connect(self._socket_path)
                    sock.settimeout(5)
                    self._socket = sock
                    return
                except OSError:
                    pass
            time.sleep(0.05)
        self.close()
        raise PlayerError("mpv did not open its control socket")

    def close(self) -> None:
        if self._socket is not None:
            try:
                self._socket.close()
            except OSError:
                pass
            self._socket = None
        if self._process is not None:
            self._process.terminate()
            try:
                self._process.wait(timeout=3)
            except subprocess.TimeoutExpired:
                self._process.kill()
                self._process.wait()
            self._process = None
        if os.path.exists(self._socket_path):
            try:
                os.unlink(self._socket_path)
            except OSError:
                pass

    def __enter__(self) -> "Mpv":
        self.start()
        return self

    def __exit__(self, *exc_info) -> None:
        self.close()

    # -- commands ----------------------------------------------------------
    def _command(self, *parts) -> object:
        if self._socket is None:
            raise PlayerError("player is not running")
        self._request_id += 1
        request_id = self._request_id
        payload = json.dumps({"command": list(parts), "request_id": request_id}) + "\n"
        self._socket.sendall(payload.encode("utf-8"))

        buffer = b""
        while True:
            chunk = self._socket.recv(65536)
            if not chunk:
                raise PlayerError("mpv closed the connection")
            buffer += chunk
            while b"\n" in buffer:
                line, buffer = buffer.split(b"\n", 1)
                if not line.strip():
                    continue
                message = json.loads(line)
                if message.get("request_id") != request_id:
                    continue
                if message.get("error") != "success":
                    raise PlayerError(str(message.get("error")))
                return message.get("data")

    @property
    def volume(self) -> int:
        return self._volume

    def get(self, prop: str) -> object:
        try:
            return self._command("get_property", prop)
        except PlayerError:
            return None

    def load(self, url: str, start: float | None = None, pause: bool | None = None) -> None:
        """Load a file or stream. `start` and `pause` keep a stream swap seamless.

        This mpv build takes no file-local options on `loadfile`, so the seek and
        the pause state are set right after the new file starts to load.
        """
        if start is None and pause is None:
            self._command("loadfile", url, "replace")
            return
        was_paused = bool(self.get("pause"))
        self._command("loadfile", url, "replace")
        if start is not None and start > 0.2 and not self._seek_after_load(float(start)):
            raise PlayerError("the new stream did not reach the same position")
        self._command("set_property", "pause", was_paused if pause is None else bool(pause))

    def _seek_after_load(self, target: float, timeout: float = 4.0) -> bool:
        """Seek once the new file is readable, and check that the seek landed."""
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            try:
                if (self.get("duration") or 0) > 0:
                    self._command("seek", target, "absolute")
                    time.sleep(0.05)
                    if abs(float(self.get("time-pos") or 0) - target) < 2.0:
                        return True
            except PlayerError:
                pass
            time.sleep(0.05)
        return False

    def pause_toggle(self) -> bool:
        paused = bool(self.get("pause"))
        self._command("set_property", "pause", not paused)
        return not paused

    def seek(self, seconds: float) -> None:
        self._command("seek", float(seconds), "relative")

    def set_volume(self, volume: int) -> None:
        self._volume = max(0, min(130, int(volume)))
        self._command("set_property", "volume", self._volume)

    def set_filters(self, filters: str) -> None:
        """Replace the audio filter chain, such as `equalizer=...` bands."""
        self._command("set_property", "af", filters)

    def stop(self) -> None:
        self._command("stop")

    def state(self) -> dict:
        return {
            "position": self.get("time-pos") or 0.0,
            "duration": self.get("duration") or 0.0,
            "paused": bool(self.get("pause")),
            "idle": bool(self.get("idle-active")),
        }


def play_blocking(url: str, volume: int = 100) -> int:
    """Hand the terminal to mpv. Returns mpv's exit code."""
    mpv = _require("mpv")
    args = [
        mpv,
        "--no-video",
        "--ytdl-format=bestaudio/best",
        "--msg-level=all=status",
        f"--volume={max(0, min(130, volume))}",
        url,
    ]
    try:
        return subprocess.call(args)
    except KeyboardInterrupt:
        return 0
