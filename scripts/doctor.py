#!/usr/bin/env python3
"""Diagnose the terminal: colours, cell size, image protocol, live test images.

Run this in your real terminal:

    .venv/bin/python scripts/doctor.py

It prints what the terminal reports, then draws a known test image
(a 4-colour quadrant picture and a smooth gradient) with each image
method it finds, one after another. Everything is also written to
~/.cache/bitchord/doctor.log.

Set BITCHORD_DEBUG=1 and the app logs every cover fetch to the same log:
URL, HTTP status, byte count, decode result, protocol chosen, colour
system, and any exception.
"""
from __future__ import annotations

import os
import sys
import time

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "src"))


def log_path() -> str:
    base = os.environ.get("XDG_CACHE_HOME") or os.path.expanduser("~/.cache")
    return os.path.join(base, "bitchord", "doctor.log")


def log_line(message: str) -> None:
    try:
        path = log_path()
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "a", encoding="utf-8") as handle:
            handle.write(f"[{time.strftime('%H:%M:%S')}] {message}\n")
    except OSError:
        pass


def env(name: str) -> str:
    value = os.environ.get(name, "")
    return value if value else "(not set)"


def ensure_pty_size() -> None:
    """Give a 0x0 pseudo-terminal a sane size, so probes do not divide by zero."""
    try:
        import fcntl
        import struct
        import termios
        packed = fcntl.ioctl(1, termios.TIOCGWINSZ, struct.pack("HHHH", 0, 0, 0, 0))
        rows, cols, _, _ = struct.unpack("HHHH", packed)
        if rows == 0 or cols == 0:
            fcntl.ioctl(1, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 120, 0, 0))
    except Exception:
        pass


def textual_colour_system() -> str:
    """The colour system Rich/Textual would use right now."""
    try:
        from rich.console import Console
        system = Console().color_system
        return system or "none (not a tty?)"
    except Exception as exc:  # pragma: no cover
        return f"unknown ({exc})"


def make_test_images():
    """Return (quadrant_path, gradient_path): known pictures in /tmp."""
    from PIL import Image

    quadrant = Image.new("RGB", (120, 120))
    for y in range(120):
        for x in range(120):
            if x < 60 and y < 60:
                quadrant.putpixel((x, y), (255, 0, 0))       # red top-left
            elif x >= 60 and y < 60:
                quadrant.putpixel((x, y), (0, 200, 0))       # green top-right
            elif x < 60:
                quadrant.putpixel((x, y), (0, 0, 255))       # blue bottom-left
            else:
                quadrant.putpixel((x, y), (255, 220, 0))     # yellow bottom-right
    quadrant_path = "/tmp/bitchord-doctor-quadrant.png"
    quadrant.save(quadrant_path)

    gradient = Image.new("RGB", (160, 90))
    for y in range(90):
        for x in range(160):
            # Smooth radial gradient: bright centre fading to dark corners.
            dx = (x - 80) / 80.0
            dy = (y - 45) / 45.0
            dist = min(1.0, (dx * dx + dy * dy) ** 0.5)
            gradient.putpixel((x, y), (int(255 * (1 - dist)), int(180 * (1 - dist)), int(240 * dist + 40)))
    gradient_path = "/tmp/bitchord-doctor-gradient.png"
    gradient.save(gradient_path)
    return quadrant_path, gradient_path


def live_render(console, quadrant_path: str, gradient_path: str, caps) -> None:
    """Draw the test images with each available method, labelled."""
    try:
        from textual_image.renderable.tgp import Image as TGPImage
        from textual_image.renderable.sixel import Image as SixelImage
        from textual_image.renderable.halfcell import Image as HalfcellImage
    except Exception as exc:
        print(f"textual-image is not available: {exc}")
        log_line(f"live render unavailable: {exc!r}")
        return

    from bitchord import art as art_mod

    methods = []
    if caps.get("tgp"):
        methods.append(("kitty graphics", "tgp"))
    if caps.get("sixel"):
        methods.append(("sixel", "sixel"))
    methods.append(("half-blocks", "blocks"))

    for label, kind in methods:
        print(f"\n--- {label} ---")
        log_line(f"live render: {label}")
        for name, path in (("4-colour quadrant (red, green, blue, yellow)", quadrant_path),
                           ("photo-like gradient", gradient_path)):
            print(f"[{label}] {name}:")
            try:
                if kind == "tgp":
                    renderable = TGPImage(path, width=24, height=12)
                    try:
                        console.print(renderable)
                    finally:
                        renderable.cleanup()
                elif kind == "sixel":
                    console.print(SixelImage(path, width=24, height=12))
                else:
                    console.print(HalfcellImage(path, width=24, height=12))
            except Exception as exc:
                print(f"  (failed: {exc!r})")
                log_line(f"live render {label} {name} FAILED: {exc!r}")
            else:
                log_line(f"live render {label} {name}: ok")

    # Our own half-block renderer, for direct comparison.
    print("\n--- bitchord half-block renderer ---")
    for name, path in (("4-colour quadrant", quadrant_path), ("gradient", gradient_path)):
        print(f"[bitchord blocks] {name}:")
        text = art_mod.render_image(path, 24, 12)
        if text is not None:
            console.print(text)
            log_line(f"live render bitchord-blocks {name}: ok")
        else:
            print("  (renderer returned None)")
            log_line(f"live render bitchord-blocks {name}: FAILED (None)")


def main() -> int:
    ensure_pty_size()
    is_tty = bool(sys.stdout.isatty())
    lines = [
        "BitChord terminal doctor",
        "=" * 40,
        f"TERM={env('TERM')}",
        f"TERM_PROGRAM={env('TERM_PROGRAM')}",
        f"COLORTERM={env('COLORTERM')}",
        f"TEXTUAL_COLOR_SYSTEM={env('TEXTUAL_COLOR_SYSTEM')}",
        f"inside tmux: {'yes' if os.environ.get('TMUX') else 'no'}",
        f"inside screen: {'yes' if os.environ.get('STY') else 'no'}",
        f"stdout is a tty: {is_tty}",
        f"Textual colour system: {textual_colour_system()}",
        f"BITCHORD_DEBUG={env('BITCHORD_DEBUG')}",
    ]

    caps = {"sixel": False, "tgp": False, "cell": (0, 0)}
    probe_note = "not probed (not a tty)"
    if is_tty:
        try:
            from textual_image._terminal import probe_terminal
            probed = probe_terminal()
            caps = {"sixel": probed.sixel, "tgp": probed.tgp,
                    "cell": (probed.cell_size.width, probed.cell_size.height)}
            probe_note = "asked the terminal directly"
        except Exception as exc:
            probe_note = f"probe failed: {exc!r}"
            # A failed probe (for example a 0x0 pty) must not stop the rest.
            try:
                from textual_image._terminal import get_cell_size
                cell = get_cell_size()
                caps["cell"] = (cell.width, cell.height)
            except Exception:
                pass

    if caps["tgp"]:
        protocol = "kitty graphics (TGP)"
    elif caps["sixel"]:
        protocol = "sixel"
    elif is_tty:
        protocol = "none -> half-blocks"
    else:
        protocol = "unknown (not a tty; run this in your terminal)"

    lines += [
        f"terminal cell size in pixels: {caps['cell'][0]}x{caps['cell'][1]} ({probe_note})",
        f"image protocol detected: {protocol}",
    ]
    if os.environ.get("TMUX"):
        lines.append("note: inside tmux, images need passthrough; kitty graphics work, "
                     "sixel usually falls back to half-blocks.")
    lines.append(f"log file: {log_path()}")

    for line in lines:
        print(line)
        log_line(line)

    if not is_tty:
        print("\nNot a tty, so no live images. Run this in your real terminal window.")
        log_line("live render skipped: not a tty")
        return 0

    try:
        from rich.console import Console
        console = Console()
        quadrant_path, gradient_path = make_test_images()
        live_render(console, quadrant_path, gradient_path, caps)
    except Exception as exc:
        print(f"live render failed: {exc!r}")
        log_line(f"live render failed: {exc!r}")
        return 1

    print("\nDone. If a method above showed nothing or garbage, that method does not "
          "work on this terminal. The log is at ~/.cache/bitchord/doctor.log")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
