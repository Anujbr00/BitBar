#!/usr/bin/env python3
"""Generate the BitBar wordmark and product-page hero images.

The colours mirror the native surfaces in src/ui.rs. Run this from the repo root:

    python3 assets/generate.py

It needs Pillow and fontTools, Inter, and JetBrains Mono Nerd Font. The generated
files are checked in; this script is here so the assets can be reproduced and
reviewed instead of being opaque binaries.
"""

from __future__ import annotations

from pathlib import Path

from fontTools.pens.boundsPen import BoundsPen
from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont
from PIL import Image, ImageDraw, ImageFilter, ImageFont

ROOT = Path(__file__).resolve().parent
S = 2  # Draw at 2x and downsample for clean edges.
W, H = 1600, 900

INTER = "/usr/share/fonts/inter/Inter.ttc"
INTER_VARIABLE = "/usr/share/fonts/inter/InterVariable.ttf"
MONO = "/usr/share/fonts/TTF/JetBrainsMonoNerdFontMono-Regular.ttf"

DARK = {
    "background": "#16171A",
    "surface": "#1E2024",
    "elevated": "#222429",
    "hover": "#26292F",
    "selected": "#2C3037",
    "border": "#2C2F35",
    "border_strong": "#3B3F47",
    "text": "#E8E6E3",
    "dim": "#8B8E94",
    "muted": "#6D7077",
    "accent": "#D08A5A",
    "accent_soft": "#3A2A22",
    "error": "#D9573F",
    "glow": "#D08A5A",
    "grid": "#FFFFFF",
}

LIGHT = {
    "background": "#F3F4F6",
    "surface": "#FFFFFF",
    "elevated": "#F8F9FA",
    "hover": "#EAECEF",
    "selected": "#E2E5EA",
    "border": "#D5D8DF",
    "border_strong": "#B7BCC6",
    "text": "#16181D",
    "dim": "#626773",
    "muted": "#8B8E94",
    "accent": "#B55F3C",
    "accent_soft": "#F1DED5",
    "error": "#C44932",
    "glow": "#E8B99F",
    "grid": "#16181D",
}

FONT_CACHE: dict[tuple[str, int, int], ImageFont.FreeTypeFont] = {}


def font(name: str, size: int, index: int = 0) -> ImageFont.FreeTypeFont:
    key = (name, size, index)
    if key not in FONT_CACHE:
        FONT_CACHE[key] = ImageFont.truetype(name, sc(size), index=index)
    return FONT_CACHE[key]


def sc(value: float) -> int:
    return int(round(value * S))


def mix(a: str, b: str, amount: float) -> tuple[int, int, int]:
    a = a.lstrip("#")
    b = b.lstrip("#")
    left = tuple(int(a[i : i + 2], 16) for i in (0, 2, 4))
    right = tuple(int(b[i : i + 2], 16) for i in (0, 2, 4))
    return tuple(round(x + (y - x) * amount) for x, y in zip(left, right))


def rgba(color: str, alpha: int = 255) -> tuple[int, int, int, int]:
    rgb = mix(color, color, 0)
    return (*rgb, alpha)


def rounded(draw: ImageDraw.ImageDraw, box, radius, fill=None, outline=None, width=1):
    draw.rounded_rectangle(
        [sc(box[0]), sc(box[1]), sc(box[2]), sc(box[3])],
        radius=sc(radius),
        fill=fill,
        outline=outline,
        width=max(1, sc(width)),
    )


def text(draw: ImageDraw.ImageDraw, xy, value, face, fill, anchor="la"):
    draw.text((sc(xy[0]), sc(xy[1])), value, font=face, fill=fill, anchor=anchor)


def measure(face: ImageFont.FreeTypeFont, value: str) -> float:
    return face.getlength(value) / S


def line(draw: ImageDraw.ImageDraw, points, fill, width=1):
    draw.line([(sc(x), sc(y)) for x, y in points], fill=fill, width=max(1, sc(width)), joint="curve")


def shadow(base: Image.Image, box, radius, blur=18, alpha=80):
    layer = Image.new("RGBA", base.size, (0, 0, 0, 0))
    draw = ImageDraw.Draw(layer)
    draw.rounded_rectangle(
        [sc(box[0]), sc(box[1]), sc(box[2]), sc(box[3])],
        radius=sc(radius),
        fill=(0, 0, 0, alpha),
    )
    layer = layer.filter(ImageFilter.GaussianBlur(sc(blur)))
    return Image.alpha_composite(base.convert("RGBA"), layer).convert("RGB")


def background(theme: dict[str, str]) -> Image.Image:
    image = Image.new("RGB", (W * S, H * S), theme["background"])
    # A quiet vertical wash keeps the page from looking like a flat swatch.
    wash = Image.new("RGB", (1, H * S))
    top = mix(theme["background"], theme["surface"], 0.42)
    for y in range(H * S):
        t = y / max(1, H * S - 1)
        color = mix(
            "#%02X%02X%02X" % top,
            theme["background"],
            0.45 + 0.55 * t,
        )
        wash.putpixel((0, y), color)
    image = wash.resize((W * S, H * S), Image.Resampling.BILINEAR)

    glow = Image.new("RGBA", (W * S, H * S), (0, 0, 0, 0))
    glow_draw = ImageDraw.Draw(glow)
    glow_draw.ellipse(
        [sc(720), sc(-220), sc(1780), sc(980)],
        fill=rgba(theme["glow"], 34 if theme is DARK else 46),
    )
    glow = glow.filter(ImageFilter.GaussianBlur(sc(150)))
    image = Image.alpha_composite(image.convert("RGBA"), glow).convert("RGB")

    grid = Image.new("RGBA", (W * S, H * S), (0, 0, 0, 0))
    grid_draw = ImageDraw.Draw(grid)
    for x in range(0, W + 1, 80):
        grid_draw.line([(sc(x), 0), (sc(x), H * S)], fill=rgba(theme["grid"], 4), width=1)
    for y in range(0, H + 1, 80):
        grid_draw.line([(0, sc(y)), (W * S, sc(y))], fill=rgba(theme["grid"], 4), width=1)
    return Image.alpha_composite(image.convert("RGBA"), grid).convert("RGB")


def cover(theme: dict[str, str], size: int, variant: int = 0) -> Image.Image:
    """A small, warm geometric cover used by the mock surfaces."""
    pixels = max(2, sc(size))
    image = Image.new("RGB", (pixels, pixels))
    draw = ImageDraw.Draw(image)
    palettes = [
        ("#E09A67", "#8B3F2C", "#F6E7D6"),
        ("#C7A36A", "#4F5C52", "#F2E7D4"),
        ("#B86D58", "#4A3038", "#F4DFD2"),
    ]
    top, bottom, cream = palettes[variant % len(palettes)]
    for y in range(pixels):
        t = y / max(1, pixels - 1)
        draw.line([(0, y), (pixels, y)], fill=mix(top, bottom, t))
    # Two overlapping circles and a diagonal cut make the art read at 58px.
    draw.ellipse(
        [pixels * 0.52, -pixels * 0.10, pixels * 1.20, pixels * 0.58],
        fill=mix(cream, top, 0.15),
    )
    draw.ellipse(
        [-pixels * 0.30, pixels * 0.52, pixels * 0.44, pixels * 1.26],
        fill=mix(bottom, cream, 0.18),
    )
    draw.line(
        [(pixels * 0.12, pixels * 0.84), (pixels * 0.88, pixels * 0.16)],
        fill=mix(cream, top, 0.05),
        width=max(2, int(pixels * 0.035)),
    )
    draw.ellipse(
        [pixels * 0.72, pixels * 0.70, pixels * 0.86, pixels * 0.84],
        fill=cream,
    )
    mask = Image.new("L", (pixels, pixels), 0)
    ImageDraw.Draw(mask).rounded_rectangle(
        [0, 0, pixels - 1, pixels - 1],
        radius=max(2, int(pixels * 0.12)),
        fill=255,
    )
    out = Image.new("RGBA", (pixels, pixels), (0, 0, 0, 0))
    out.paste(image, (0, 0), mask)
    return out


def paste_cover(base: Image.Image, xy, size, theme, variant=0):
    art = cover(theme, size, variant)
    base.paste(art, (sc(xy[0]), sc(xy[1])), art)


def icon(draw: ImageDraw.ImageDraw, kind: str, xy, size, color, width=1.6):
    """Small monochrome transport glyphs, close to src/ui.rs."""
    x, y = xy
    s = size
    w = max(1, sc(width))
    if kind == "search":
        r = s * 0.34
        draw.ellipse(
            [sc(x + s * 0.10), sc(y + s * 0.10), sc(x + s * 0.10 + 2 * r), sc(y + s * 0.10 + 2 * r)],
            outline=color,
            width=w,
        )
        line(draw, [(x + s * 0.58, y + s * 0.58), (x + s * 0.90, y + s * 0.90)], color, width)
    elif kind == "play":
        draw.polygon(
            [(sc(x + s * 0.28), sc(y + s * 0.16)), (sc(x + s * 0.28), sc(y + s * 0.84)), (sc(x + s * 0.84), sc(y + s * 0.50))],
            fill=color,
        )
    elif kind == "pause":
        rounded(draw, (x + s * 0.28, y + s * 0.18, x + s * 0.42, y + s * 0.82), s * 0.04, fill=color)
        rounded(draw, (x + s * 0.58, y + s * 0.18, x + s * 0.72, y + s * 0.82), s * 0.04, fill=color)
    elif kind == "prev":
        rounded(draw, (x + s * 0.22, y + s * 0.18, x + s * 0.29, y + s * 0.82), s * 0.02, fill=color)
        draw.polygon(
            [(sc(x + s * 0.78), sc(y + s * 0.18)), (sc(x + s * 0.78), sc(y + s * 0.82)), (sc(x + s * 0.34), sc(y + s * 0.50))],
            fill=color,
        )
    elif kind == "next":
        rounded(draw, (x + s * 0.71, y + s * 0.18, x + s * 0.78, y + s * 0.82), s * 0.02, fill=color)
        draw.polygon(
            [(sc(x + s * 0.22), sc(y + s * 0.18)), (sc(x + s * 0.22), sc(y + s * 0.82)), (sc(x + s * 0.66), sc(y + s * 0.50))],
            fill=color,
        )
    elif kind == "close":
        line(draw, [(x + s * 0.28, y + s * 0.28), (x + s * 0.72, y + s * 0.72)], color, width)
        line(draw, [(x + s * 0.72, y + s * 0.28), (x + s * 0.28, y + s * 0.72)], color, width)
    elif kind == "volume":
        draw.polygon(
            [(sc(x + s * 0.12), sc(y + s * 0.38)), (sc(x + s * 0.30), sc(y + s * 0.38)), (sc(x + s * 0.54), sc(y + s * 0.18)), (sc(x + s * 0.54), sc(y + s * 0.82)), (sc(x + s * 0.30), sc(y + s * 0.62)), (sc(x + s * 0.12), sc(y + s * 0.62))],
            fill=color,
        )
        draw.arc([sc(x + s * 0.44), sc(y + s * 0.24), sc(x + s * 0.86), sc(y + s * 0.76)], -55, 55, fill=color, width=w)
    elif kind == "shuffle":
        line(draw, [(x + s * 0.18, y + s * 0.26), (x + s * 0.42, y + s * 0.26), (x + s * 0.78, y + s * 0.74)], color, width)
        line(draw, [(x + s * 0.18, y + s * 0.74), (x + s * 0.42, y + s * 0.74), (x + s * 0.78, y + s * 0.26)], color, width)
    elif kind == "repeat":
        line(draw, [(x + s * 0.20, y + s * 0.30), (x + s * 0.76, y + s * 0.30), (x + s * 0.76, y + s * 0.52)], color, width)
        line(draw, [(x + s * 0.80, y + s * 0.70), (x + s * 0.24, y + s * 0.70), (x + s * 0.24, y + s * 0.48)], color, width)
    elif kind == "note":
        rounded(draw, (x + s * 0.18, y + s * 0.62, x + s * 0.38, y + s * 0.82), s * 0.08, fill=color)
        rounded(draw, (x + s * 0.62, y + s * 0.54, x + s * 0.82, y + s * 0.74), s * 0.08, fill=color)
        line(draw, [(x + s * 0.37, y + s * 0.72), (x + s * 0.37, y + s * 0.30), (x + s * 0.81, y + s * 0.22), (x + s * 0.81, y + s * 0.64)], color, width)


def draw_search_popup(base: Image.Image, theme: dict[str, str]):
    x, y, w, h = 1010, 85, 430, 690
    base = shadow(base, (x, y, x + w, y + h), 14, blur=26, alpha=96 if theme is DARK else 36)
    draw = ImageDraw.Draw(base)
    rounded(draw, (x, y, x + w, y + h), 14, fill=theme["surface"], outline=theme["border"], width=1)

    ui = font(INTER, 20, 0)
    ui_medium = font(INTER, 20, 10)
    ui_semibold = font(INTER, 20, 12)
    ui_small = font(INTER, 13, 0)
    ui_tiny = font(INTER, 10, 0)
    mono = font(MONO, 9, 0)
    mono_tiny = font(MONO, 8, 0)

    # Search field
    rounded(draw, (x + 1, y + 1, x + w - 1, y + 64), 13, fill=theme["elevated"])
    icon(draw, "search", (x + 18, y + 20), 22, theme["dim"], 1.5)
    text(draw, (x + 54, y + 20), "night drive", ui, theme["text"])
    caret_x = x + 54 + measure(ui, "night drive") + 2
    draw.rectangle([sc(caret_x), sc(y + 18), sc(caret_x) + max(1, sc(1.4)), sc(y + 48)], fill=theme["accent"])
    line(draw, [(x + 1, y + 64), (x + w - 1, y + 64)], theme["border"], 1)

    text(draw, (x + 18, y + 82), "Top result", ui_tiny, theme["dim"])
    card = (x + 14, y + 98, x + w - 14, y + 186)
    rounded(draw, card, 9, fill=theme["elevated"], outline=theme["accent"], width=1)
    paste_cover(base, (card[0] + 10, card[1] + 10), 68, theme, 0)
    text(draw, (card[0] + 92, card[1] + 16), "Night Drive", ui_semibold, theme["text"])
    text(draw, (card[0] + 92, card[1] + 42), "Aster", ui_small, theme["dim"])
    text(draw, (card[0] + 92, card[1] + 62), "Slow Motion", ui_tiny, theme["muted"])
    text(draw, (card[2] - 18, card[1] + 22), "3:48", mono, theme["muted"], anchor="ra")

    text(draw, (x + 18, y + 206), "Songs", ui_tiny, theme["dim"])
    rows = [
        ("Night Drive", "Aster", "3:48", 0),
        ("Slow Motion", "Aster", "4:12", 1),
        ("Afterglow", "Lumen", "3:27", 2),
        ("Coastline", "Vela", "2:58", 0),
        ("Low Tide", "Aster", "4:05", 1),
        ("Paper Planes", "Mira", "3:34", 2),
        ("Static Bloom", "Night Archive", "3:16", 0),
    ]
    row_y = y + 226
    for index, (title, artist, duration, variant) in enumerate(rows):
        top = row_y + index * 52
        if index == 0:
            rounded(draw, (x + 8, top - 7, x + w - 8, top + 39), 7, fill=theme["hover"])
        icon(draw, "note", (x + 22, top + 4), 14, theme["muted"], 1.2)
        text(draw, (x + 48, top + 1), title, ui_medium, theme["text"] if index == 0 else theme["text"])
        label = f"{title} — {artist}"
        # Draw the artist after the title in the same line, dimmer.
        title_width = measure(ui_medium, title)
        text(draw, (x + 48 + title_width + 6, top + 2), f"— {artist}", ui_small, theme["dim"])
        text(draw, (x + w - 20, top + 2), duration, mono_tiny, theme["muted"], anchor="ra")
        if index < len(rows) - 1:
            line(draw, [(x + 48, top + 46), (x + w - 18, top + 46)], theme["border"], 1)

    # Footer
    line(draw, [(x + 1, y + h - 78), (x + w - 1, y + h - 78)], theme["border"], 1)
    text(draw, (x + 18, y + h - 56), "ENTER PLAY", mono_tiny, theme["dim"])
    text(draw, (x + 118, y + h - 56), "SHIFT+ENTER QUEUE", mono_tiny, theme["dim"])
    text(draw, (x + 18, y + h - 32), "↑↓ NAV", mono_tiny, theme["dim"])
    text(draw, (x + 88, y + h - 32), "/ COMMANDS", mono_tiny, theme["accent"])
    text(draw, (x + 194, y + h - 32), "ESC CLOSE", mono_tiny, theme["dim"])
    return base


def draw_mini(base: Image.Image, theme: dict[str, str]):
    x, y, w, h = 90, 390, 360, 288
    base = shadow(base, (x, y, x + w, y + h), 12, blur=20, alpha=88 if theme is DARK else 30)
    draw = ImageDraw.Draw(base)
    rounded(draw, (x, y, x + w, y + h), 12, fill=theme["surface"], outline=theme["border"], width=1)

    ui = font(INTER, 15, 0)
    ui_small = font(INTER, 11, 0)
    ui_tiny = font(INTER, 10, 0)
    mono = font(MONO, 8, 0)
    paste_cover(base, (x + 12, y + 12), 58, theme, 1)
    rounded(draw, (x + 12, y + 12, x + 70, y + 70), 8, outline=theme["border"], width=1)
    text(draw, (x + 82, y + 14), "Night Drive", ui, theme["text"])
    text(draw, (x + 82, y + 36), "Aster", ui_small, theme["dim"])
    text(draw, (x + 82, y + 54), "Slow Motion", ui_tiny, theme["muted"])
    icon(draw, "close", (x + w - 26, y + 8), 14, theme["dim"], 1.2)

    text(draw, (x + 14, y + 76), "1:12", mono, theme["dim"])
    text(draw, (x + w - 14, y + 76), "3:48", mono, theme["dim"], anchor="ra")
    line(draw, [(x + 14, y + 93), (x + w - 14, y + 93)], theme["border_strong"], 2)
    line(draw, [(x + 14, y + 93), (x + 14 + (w - 28) * 0.32, y + 93)], theme["accent"], 2)
    draw.ellipse(
        [sc(x + 14 + (w - 28) * 0.32 - 4), sc(y + 89), sc(x + 14 + (w - 28) * 0.32 + 4), sc(y + 97)],
        fill=theme["accent"],
    )

    center_y = y + 119
    icon(draw, "prev", (x + w / 2 - 54, center_y - 13), 26, theme["dim"], 1.5)
    draw.ellipse([sc(x + w / 2 - 17), sc(center_y - 17), sc(x + w / 2 + 17), sc(center_y + 17)], outline=theme["border_strong"], width=max(1, sc(1)))
    icon(draw, "pause", (x + w / 2 - 12, center_y - 12), 24, theme["text"], 1.5)
    icon(draw, "next", (x + w / 2 + 28, center_y - 13), 26, theme["dim"], 1.5)
    icon(draw, "shuffle", (x + w - 76, center_y - 12), 24, theme["dim"], 1.4)
    icon(draw, "repeat", (x + w - 42, center_y - 12), 24, theme["dim"], 1.4)

    icon(draw, "volume", (x + 13, y + 144), 15, theme["dim"], 1.2)
    line(draw, [(x + 40, y + 151), (x + w - 54, y + 151)], theme["border_strong"], 2)
    line(draw, [(x + 40, y + 151), (x + 40 + (w - 94) * 0.62, y + 151)], theme["accent"], 2)
    draw.rectangle([sc(x + 40 + (w - 94) * 0.62), sc(y + 146), sc(x + 42 + (w - 94) * 0.62), sc(y + 156)], fill=theme["text"])
    text(draw, (x + w - 14, y + 145), "62%", mono, theme["dim"], anchor="ra")

    line(draw, [(x + 1, y + 164), (x + w - 1, y + 164)], theme["border"], 1)
    text(draw, (x + 14, y + 172), "Up next", ui_tiny, theme["dim"])
    text(draw, (x + w - 14, y + 172), "3 queued", mono, theme["muted"], anchor="ra")
    queue = [
        ("1", "Afterglow — Lumen", "3:27"),
        ("2", "Coastline — Vela", "2:58"),
        ("3", "Low Tide — Aster", "4:05"),
    ]
    for index, (number, label, duration) in enumerate(queue):
        top = y + 188 + index * 30
        text(draw, (x + 14, top), number, mono, theme["muted"])
        text(draw, (x + 36, top - 1), label, ui_tiny, theme["text"])
        text(draw, (x + w - 14, top), duration, mono, theme["muted"], anchor="ra")
        if index < len(queue) - 1:
            line(draw, [(x + 36, top + 23), (x + w - 14, top + 23)], theme["border"], 1)
    return base


def draw_bar_strip(base: Image.Image, theme: dict[str, str]):
    draw = ImageDraw.Draw(base)
    mono = font(MONO, 9, 0)
    ui = font(INTER, 12, 0)
    text(draw, (90, 724), "ONE LINE IN ANY BAR", mono, theme["muted"])
    rounded(draw, (90, 742, 610, 790), 24, fill=theme["surface"], outline=theme["border"], width=1)
    icon(draw, "play", (104, 752), 20, theme["accent"], 1.4)
    text(draw, (132, 756), "Night Drive", ui, theme["text"])
    text(draw, (132 + measure(ui, "Night Drive") + 8, 757), "— Aster", font(INTER, 11, 0), theme["dim"])
    # A tiny progress line at the right.
    line(draw, [(430, 766), (536, 766)], theme["border_strong"], 2)
    line(draw, [(430, 766), (464, 766)], theme["accent"], 2)
    text(draw, (548, 757), "1:12", mono, theme["muted"])
    text(draw, (578, 757), "3:48", mono, theme["muted"])


def draw_left_copy(base: Image.Image, theme: dict[str, str]):
    draw = ImageDraw.Draw(base)
    extra = font(INTER, 72, 16)
    semibold = font(INTER, 20, 12)
    body = font(INTER, 20, 0)
    small = font(INTER, 13, 0)
    mono = font(MONO, 10, 0)
    mono_small = font(MONO, 9, 0)

    text(draw, (90, 86), "Bit", extra, theme["text"])
    bit_width = measure(extra, "Bit")
    text(draw, (90 + bit_width, 86), "Bar", extra, theme["accent"])
    bar_width = measure(extra, "Bar")
    line(draw, [(90 + bit_width, 168), (90 + bit_width + bar_width, 168)], theme["accent"], 4)

    text(draw, (90, 206), "Music without the app.", font(INTER, 42, 12), theme["text"])
    text(draw, (90, 262), "Keyboard-first YouTube Music for Linux/Wayland.", body, theme["dim"])
    text(draw, (90, 290), "No window to switch to. No browser tab to hunt down.", small, theme["muted"])

    # Keycap chip
    rounded(draw, (90, 326, 330, 366), 9, fill=theme["elevated"], outline=theme["border"], width=1)
    text(draw, (104, 334), "Super", mono, theme["text"])
    text(draw, (154, 334), "+", mono, theme["muted"])
    text(draw, (166, 334), "M", mono, theme["text"])
    text(draw, (190, 335), "opens BitBar", small, theme["dim"])

    text(draw, (90, 696), "Space play/pause  ·  ←/→ track  ·  ↑/↓ volume  ·  Esc close", mono_small, theme["muted"])
    text(draw, (90, 826), "Rust  ·  Wayland native  ·  no Electron  ·  no telemetry", mono_small, theme["muted"])


def hero(theme: dict[str, str], path: Path):
    base = background(theme)
    base = draw_search_popup(base, theme)
    base = draw_mini(base, theme)
    draw_bar_strip(base, theme)
    draw_left_copy(base, theme)
    draw = ImageDraw.Draw(base)
    # A quiet right-side caption.
    text(draw, (1010, 804), "Search · play · queue without leaving the keyboard.", font(INTER, 13, 0), theme["dim"])
    base.resize((W, H), Image.Resampling.LANCZOS).save(path, optimize=True)
    print(f"wrote {path.relative_to(ROOT.parent)}")


def wordmark_svg(path: Path, text_color: str, accent: str):
    font_obj = TTFont(INTER_VARIABLE)
    instantiateVariableFont(font_obj, {"wght": 800, "opsz": 32}, inplace=True)
    upem = font_obj["head"].unitsPerEm
    cmap = font_obj.getBestCmap()
    glyph_set = font_obj.getGlyphSet()
    hmtx = font_obj["hmtx"]
    size = 1000
    scale = size / upem
    tracking = 4
    padding = 28

    groups: list[tuple[str, list[tuple[str, float]]]] = [("Bit", []), ("Bar", [])]
    cursor = 0.0
    for index, char in enumerate("BitBar"):
        glyph_name = cmap[ord(char)]
        group = 0 if index < 3 else 1
        groups[group][1].append((glyph_name, cursor))  # type: ignore[index]
        cursor += hmtx[glyph_name][0] + tracking

    y_min = None
    y_max = None
    for _, entries in groups:
        for glyph_name, _ in entries:
            bounds_pen = BoundsPen(glyph_set)
            glyph_set[glyph_name].draw(bounds_pen)
            if bounds_pen.bounds is None:
                continue
            _, glyph_y_min, _, glyph_y_max = bounds_pen.bounds
            y_min = glyph_y_min if y_min is None else min(y_min, glyph_y_min)
            y_max = glyph_y_max if y_max is None else max(y_max, glyph_y_max)
    assert y_min is not None and y_max is not None
    baseline = y_max * scale + padding
    width = cursor * scale + padding * 2
    height = (y_max - y_min) * scale + padding * 2

    parts = []
    for group_index, (label, entries) in enumerate(groups):
        fill = text_color if group_index == 0 else accent
        for glyph_name, x in entries:
            pen = SVGPathPen(glyph_set, ntos=lambda value: f"{value:.2f}")
            transform = TransformPen(pen, (scale, 0, 0, -scale, padding + x * scale, baseline))
            glyph_set[glyph_name].draw(transform)
            parts.append(f'<path d="{pen.getCommands()}" fill="{fill}"/>')
    underline_y = height - 10
    underline = (
        f'<rect x="{padding + cursor * scale * 0.55:.2f}" y="{underline_y:.2f}" '
        f'width="{cursor * scale * 0.45:.2f}" height="5" rx="2.5" fill="{accent}" opacity="0.9"/>'
    )
    svg = f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width:.2f} {height:.2f}" role="img" aria-label="BitBar">
  <title>BitBar</title>
  {''.join(parts)}
  {underline}
</svg>
'''
    path.write_text(svg)
    print(f"wrote {path.relative_to(ROOT.parent)}")


def logo_svg(path: Path, accent: str, ink: str):
    svg = f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" role="img" aria-label="BitBar">
  <title>BitBar</title>
  <rect width="256" height="256" rx="56" fill="{accent}"/>
  <path d="M92 72v112l82-56z" fill="{ink}"/>
  <rect x="70" y="196" width="116" height="8" rx="4" fill="{ink}" opacity="0.55"/>
</svg>
'''
    path.write_text(svg)
    print(f"wrote {path.relative_to(ROOT.parent)}")


def main():
    ROOT.mkdir(parents=True, exist_ok=True)
    hero(DARK, ROOT / "hero-dark.png")
    hero(LIGHT, ROOT / "hero-light.png")
    wordmark_svg(ROOT / "wordmark-dark.svg", DARK["text"], DARK["accent"])
    wordmark_svg(ROOT / "wordmark-light.svg", LIGHT["text"], LIGHT["accent"])
    (ROOT / "wordmark.svg").write_text((ROOT / "wordmark-dark.svg").read_text())
    print("wrote assets/wordmark.svg")
    logo_svg(ROOT / "logo.svg", DARK["accent"], DARK["background"])


if __name__ == "__main__":
    main()
