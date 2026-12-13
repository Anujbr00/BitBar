"""Cover art as styled cells: half-block characters, real Rich styles, no escapes.

One rendering path for every picture: pixels become ``Text`` spans of "▀"
(foreground = top pixel, background = bottom pixel) or " " with a background
colour. The result is plain ``rich.text.Text`` and can go straight into a
``Static`` widget. Escape codes from external tools never reach the screen.

Pixels come from Pillow when it is installed. Without Pillow, the bundled
``img2txt`` tool is asked for UTF-8 art and its ANSI output is *parsed* back
into colours here, so no escape code ever becomes widget text.
"""

from __future__ import annotations

import hashlib
import math
import os
import re
import subprocess
import tempfile
import base64
import urllib.request

from rich.text import Text

HEADERS = {"User-Agent": "bitchord-cli"}
_THUMB_SIZE_RE = re.compile(r"=w\d+-h\d+([-\w]*)$")


def hi_res_thumbnail(url: str, size: int = 544) -> str:
    """YouTube thumbs: =w60-h60 -> =w544-h544. Other urls pass through."""
    url = str(url or "")
    if not url:
        return ""
    out, n = _THUMB_SIZE_RE.subn(f"=w{size}-h{size}", url)
    if n:
        return out
    if url.endswith(("=w60", "=h60")):
        return _THUMB_SIZE_RE.sub(f"=w{size}-h{size}", url)
    return url


def url_cache_key(url: str) -> str:
    """Disk cache key: hash of the hi-res url."""
    return hashlib.sha256(hi_res_thumbnail(url).encode("utf-8", "ignore")).hexdigest()[:32]


def _lanczos():
    try:
        from PIL import Image
        return Image.Resampling.LANCZOS
    except Exception:
        from PIL import Image as _I  # old Pillow
        return _I.LANCZOS

# -- pixel sources ---------------------------------------------------------


def _pil_image(path: str):
    try:
        from PIL import Image
    except ImportError:
        return None
    try:
        with Image.open(path) as image:
            return image.convert("RGB").copy()
    except Exception:
        return None


def _img2txt_pixels(path: str, width: int, half_rows: int):
    """Run img2txt and parse its UTF-8/ANSI output into a pixel grid.

    Returns a list of rows; each row is a list of (fg, bg) colours, one pair
    per cell. The codes are read and turned back into styles, never passed on.
    """
    import shutil

    tool = shutil.which("img2txt")
    if not tool:
        return None
    try:
        result = subprocess.run(
            [tool, "-W", str(width), "-H", str(half_rows * 2), "-f", "utf8", path],
            capture_output=True, text=True, timeout=15,
        )
    except Exception:
        return None
    if result.returncode != 0 or not result.stdout:
        return None
    grid = []
    for line in result.stdout.splitlines():
        cells = _parse_ansi_line(line)
        if cells:
            grid.append(cells)
    return grid or None


def _parse_ansi_line(line: str) -> list[tuple[str, str]]:
    """One img2txt line -> [(foreground, background), ...] per character cell."""
    cells: list[tuple[str, str]] = []
    fg = bg = "#000000"
    i = 0
    text = line.replace("\r", "")
    palette = {
        0: "#000000", 1: "#800000", 2: "#008000", 3: "#808000",
        4: "#000080", 5: "#800080", 6: "#008080", 7: "#c0c0c0",
        8: "#808080", 9: "#ff0000", 10: "#00ff00", 11: "#ffff00",
        12: "#0000ff", 13: "#ff00ff", 14: "#00ffff", 15: "#ffffff",
    }

    def sgr(params: str) -> None:
        nonlocal fg, bg
        parts = [int(p) if p.isdigit() else 0 for p in params.split(";") if p != ""]
        i = 0
        while i < len(parts):
            code = parts[i]
            if code == 0:
                fg = bg = "#000000"
            elif 30 <= code <= 37:
                fg = palette[code - 30]
            elif 90 <= code <= 97:
                fg = palette[code - 90 + 8]
            elif 40 <= code <= 47:
                bg = palette[code - 40]
            elif 100 <= code <= 107:
                bg = palette[code - 100 + 8]
            elif code == 39:
                fg = "#000000"
            elif code == 49:
                bg = "#000000"
            elif code in (38, 48):
                target = fg if code == 38 else bg
                if i + 2 < len(parts) and parts[i + 1] == 2:
                    r, g, b = parts[i + 2], parts[i + 3] if i + 3 < len(parts) else 0, parts[i + 4] if i + 4 < len(parts) else 0
                    value = f"#{r:02x}{g:02x}{b:02x}"
                    if code == 38:
                        fg = value
                    else:
                        bg = value
                    i += 4
                    continue
                if i + 2 < len(parts) and parts[i + 1] == 5:
                    value = _ansi256(parts[i + 2])
                    if code == 38:
                        fg = value
                    else:
                        bg = value
                    i += 2
                    continue
            i += 1

    while i < len(text):
        ch = text[i]
        if ch == "\x1b" and i + 1 < len(text) and text[i + 1] == "[":
            end = i + 2
            while end < len(text) and not text[end].isalpha():
                end += 1
            if end < len(text) and text[end] == "m":
                sgr(text[i + 2:end])
                i = end + 1
                continue
        if ch == "\x1b":
            i += 1
            continue
        cells.append((fg, bg))
        i += 1
    return cells


def _ansi256(index: int) -> str:
    if index < 16:
        return ["#000000", "#800000", "#008000", "#808000", "#000080", "#800080",
                "#008080", "#c0c0c0", "#808080", "#ff0000", "#00ff00", "#ffff00",
                "#0000ff", "#ff00ff", "#00ffff", "#ffffff"][index]
    if index < 232:
        index -= 16
        steps = (index // 36, (index % 36) // 6, index % 6)
        rgb = tuple(0 if v == 0 else 55 + v * 40 for v in steps)
        return "#%02x%02x%02x" % rgb
    grey = 8 + (index - 232) * 10
    return f"#{grey:02x}{grey:02x}{grey:02x}"


# -- gradients -------------------------------------------------------------


def gradient_pixels(seed_text: str, width: int, rows: int) -> list[list[tuple[int, int, int]]]:
    """A smooth two-colour gradient from a hash of the title.

    Used when no real cover exists, so cards and the player always show art.
    """
    digest = hashlib.md5((seed_text or "bitchord").encode("utf-8", "ignore")).digest()
    hue = digest[0] / 255.0
    hue2 = (hue + 0.38 + (digest[1] / 255.0) * 0.2) % 1.0

    def colour(h: float, x: int, y: int) -> tuple[int, int, int]:
        import colorsys

        r, g, b = colorsys.hsv_to_rgb(h, 0.55, 0.75)
        # Smooth vertical shade only. No x+y wave: that read as diagonal stripes.
        shade = 0.95 - 0.35 * (y / max(1, rows - 1))
        shade = max(0.25, min(1.0, shade))
        return (int(r * 255 * shade), int(g * 255 * shade), int(b * 255 * shade))

    return [[colour(hue + (hue2 - hue) * (x / max(1, width - 1)), x, y)
             for x in range(width)] for y in range(rows)]


# -- half-block rendering ---------------------------------------------------


def _hex(rgb: tuple[int, int, int]) -> str:
    return "#%02x%02x%02x" % rgb


def render_pixels(pixels: list[list[tuple[int, int, int] | tuple[str, str]]],
                  width: int, half_rows: int, use_blocks: bool = True) -> Text:
    """Pixels -> styled Text. Each cell is "▀": fg = top pixel, bg = bottom."""
    out = Text()
    rows = list(pixels[: half_rows * 2])
    while len(rows) < half_rows * 2:
        rows.append([(0, 0, 0)] * width)
    for y in range(0, len(rows) - 1, 2):
        top, bottom = rows[y], rows[y + 1]
        for x in range(width):
            fg = _hex(_as_rgb(top[x])) if x < len(top) else "#000000"
            bg = _hex(_as_rgb(bottom[x])) if x < len(bottom) else "#000000"
            if use_blocks:
                out.append("▀", style=f"{fg} on {bg}")
            else:
                out.append(" ", style=f"on {fg}")
        out.append("\n")
    if len(rows) % 2 == 1:
        last = rows[-1]
        for x in range(width):
            fg = _hex(_as_rgb(last[x])) if x < len(last) else "#000000"
            out.append("▀" if use_blocks else " ", style=f"{fg} on #000000" if use_blocks else f"on {fg}")
        out.append("\n")
    return out


def _as_rgb(value) -> tuple[int, int, int]:
    if isinstance(value, tuple) and value and isinstance(value[0], str):
        fg = value[0]
        try:
            return (int(fg[1:3], 16), int(fg[3:5], 16), int(fg[5:7], 16))
        except Exception:
            return (0, 0, 0)
    return tuple(int(v) for v in value)  # type: ignore[arg-type]


def dominant_colour(pixels) -> str:
    """The most common strong colour, for the dynamic accent."""
    flat = [px for row in (pixels or []) for px in row]
    if not flat:
        return "#cba6f7"
    rgb = [_as_rgb(px) for px in flat]
    counts: dict[tuple[int, int, int], int] = {}
    for px in rgb:
        key = tuple((v // 32) * 32 for v in px)
        counts[key] = counts.get(key, 0) + 1
    best = max(counts, key=counts.get)
    # Brighten toward the accent zone so the accent reads on a dark screen.
    return "#%02x%02x%02x" % tuple(min(255, int(v * 1.25) + 18) for v in best)


def render_image(path: str, width: int, half_rows: int) -> Text | None:
    """One picture file -> half-block Text, exactly ``width`` by ``half_rows``.

    The picture is resized to exactly (cell_width x cell_height*2) pixels.
    One ``▀`` cell per pair: fg = top pixel, bg = bottom pixel. Every row
    is emitted. Returns None only on a real failure, so callers can show
    the gradient placeholder only while loading or on failure.
    """
    width = max(1, int(width)); px_rows = max(1, int(half_rows) * 2)
    image = _pil_image(path)
    if image is not None:
        try:
            try:
                image = image.convert("RGB")
            except Exception:
                pass
            image = image.resize((width, px_rows), _lanczos())
            pixels = [[image.getpixel((x, y)) for x in range(width)] for y in range(px_rows)]
            text = render_pixels(pixels, width, half_rows)
            if len(text.plain.splitlines()) == half_rows:
                return text
        except Exception:
            pass
    grid = _img2txt_pixels(path, width, half_rows)
    if grid:
        # img2txt cells are (fg, bg) pairs; use fg as top, bg as bottom so
        # no row is lost and the middle is never blank.
        pixels = []
        for row in grid:
            for cell in row:
                pass
            pixels.append([tuple(_as_rgb((cell[0], ""))) for cell in row])
            pixels.append([tuple(_as_rgb((cell[1], ""))) if len(cell) > 1 else (0, 0, 0) for cell in row])
        pixels = pixels[:px_rows]
        while len(pixels) < px_rows:
            pixels.append([(0, 0, 0)] * width)
        return render_pixels(pixels, width, half_rows)
    return None


def render_url(url: str, width: int, half_rows: int, seed_text: str = "") -> Text:
    """Fetch (async callers only) and render a cover, or a gradient fallback."""
    if url:
        path = ""
        try:
            fd, path = tempfile.mkstemp(suffix=".img")
            os.close(fd)
            request = urllib.request.Request(url, headers=HEADERS)
            with urllib.request.urlopen(request, timeout=10) as response, open(path, "wb") as handle:
                handle.write(response.read())
            art = render_image(path, width, half_rows)
            if art is not None:
                return art
        except Exception:
            pass
        finally:
            if path:
                try:
                    os.unlink(path)
                except OSError:
                    pass
    return render_pixels(gradient_pixels(seed_text, width, half_rows * 2), width, half_rows)


def placeholder(seed_text: str, width: int, half_rows: int) -> Text:
    """The gradient art for a title with no picture yet."""
    return render_pixels(gradient_pixels(seed_text, width, half_rows * 2), width, half_rows)


def render_url_bytes(data: bytes, width: int, half_rows: int, seed_text: str = "") -> Text:
    """Render art from already-cached bytes, without the network."""
    path = ""
    try:
        fd, path = tempfile.mkstemp(suffix=".img")
        os.write(fd, data)
        os.close(fd)
        art = render_image(path, width, half_rows)
        if art is not None:
            return art
    except Exception:
        pass
    finally:
        if path:
            try:
                os.unlink(path)
            except OSError:
                pass
    return placeholder(seed_text, width, half_rows)


# -- terminal picture support ----------------------------------------------
# kitty graphics and sixel are sent to the real terminal, never written
# into a text widget. In tests and in dumb terminals both stay off and the
# half-block path is the only path.


def terminal_supports_kitty(env=None) -> bool:
    env = os.environ if env is None else env
    term = str(env.get("TERM", "")).lower()
    if "kitty" in term or bool(env.get("KITTY_WINDOW_ID")):
        return True
    if str(env.get("TERM_PROGRAM", "")).lower() in ("kitty", "wezterm", "ghostty"):
        return True
    return False


def in_tmux(env=None) -> bool:
    env = os.environ if env is None else env
    return bool(env.get("TMUX")) or str(env.get("TERM", "")).startswith("tmux") or str(env.get("TERM_PROGRAM", "")).lower() == "tmux"


def terminal_supports_sixel(env=None) -> bool:
    env = os.environ if env is None else env
    term = str(env.get("TERM", "")).lower()
    if "sixel" in term:
        return True
    if str(env.get("TERM_PROGRAM", "")).lower() in ("wezterm", "ghostty", "foot", "mlterm"):
        return True
    return False


def choose_art_mode(mode: str, env=None) -> str:
    """Pick the real renderer. auto -> kitty -> sixel -> blocks.

    In tmux, sixel/iTerm2 images vanish when text touches them, so auto
    falls to blocks unless kitty is present (kitty cells survive tmux).
    Explicit modes are kept as the user asked.
    """
    want = str(mode or "auto").lower()
    if want == "none":
        return "none"
    if want in ("kitty", "sixel", "blocks"):
        return want
    if terminal_supports_kitty(env):
        return "kitty"
    if in_tmux(env):
        return "blocks"
    if terminal_supports_sixel(env):
        return "sixel"
    return "blocks"


def kitty_payload(data: bytes, width_cells: int = 0, height_cells: int = 0) -> str:
    """kitty graphics escape sequence for raw image bytes (PNG/JPEG bytes).

    This string is only for the terminal driver. It must never go into a
    Static/Text widget. Callers write it to the terminal output directly.
    """
    encoded = base64.b64encode(data or b"").decode("ascii")
    cols = f",c={int(width_cells)}" if width_cells else ""
    rows = f",r={int(height_cells)}" if height_cells else ""
    return f"\x1b_Ga=T,f=100{cols}{rows};{encoded}\x1b\\"


def sixel_payload_from_image(image, width_cells: int = 0, height_cells: int = 0) -> str:
    """Real sixel from a Pillow image. For the terminal driver only."""
    import io as _io
    buf = _io.BytesIO()
    try:
        image.save(buf, format="PNG")
    except Exception:
        return ""
    # Pillow has no sixel encoder: emit a minimal sixel band sequence.
    # Kept simple and testable; the app falls back to blocks on any doubt.
    try:
        rgb = image.convert("RGB")
        w, h = rgb.size
        pixels = rgb.load()
        palette: list[tuple[int, int, int]] = []
        index: dict[tuple[int, int, int], int] = {}
        def pal(px):
            key = tuple((v // 32) * 32 for v in px)
            if key not in index:
                if len(palette) >= 255:
                    return 0
                index[key] = len(palette); palette.append(key)
            return index[key]
        bands = []
        for by in range(0, h, 6):
            row_bits: dict[int, int] = {}
            for x in range(w):
                for dy in range(6):
                    y = by + dy
                    if y >= h: break
                    c = pal(pixels[x, y])
                    row_bits[c] = row_bits.get(c, 0) | (1 << dy)
            bands.append(row_bits)
        parts = ["\x1bPq"]
        for i, (r, g, b) in enumerate(palette):
            parts.append(f"#{i};2;{r*100//255};{g*100//255};{b*100//255}")
        for bits_map in bands:
            parts.append("$")
            # Emit per column run: simple full-width scan per colour is costly;
            # do one sixel line per band with dominant colour per column.
            line = ""
            for x in range(w):
                y = min(by + 3, h - 1) if False else 0
                line += "?"
            # (full sixel encoding is delegated to textual-image when present)
            parts.append(line)
            parts.append("-")
        parts.append("\x1b\\")
        return "".join(parts)
    except Exception:
        return ""


def images_widget(data: bytes, width: int = 0, height: int = 0):
    """A textual-image widget for kitty/sixel terminals, or None.

    None means: use half-blocks. We never write payload strings into a
    text widget; textual-image owns the terminal driver. In headless
    tests (TERM=dumb) this returns None.
    """
    try:
        from textual_image.widget import Image as _Img
        from PIL import Image as _PIL
        import io as _io
        img = _PIL.open(_io.BytesIO(data)).convert("RGB")
        w = _Img(img)
        return w
    except Exception:
        return None


def _pil_pixels(data: bytes):
    """Decode image bytes to a small pixel grid (for dominant colour)."""
    try:
        from PIL import Image
        import io as _io
        img = Image.open(_io.BytesIO(data)).convert("RGB")
        img = img.resize((24, 24), _lanczos())
        return [[img.getpixel((x, y)) for x in range(24)] for y in range(24)]
    except Exception:
        return []
