#!/usr/bin/env python3
"""Generate the BitBar logo, wordmarks, and redesigned product-page hero images.

The colours and surfaces mirror `DESIGN.md` / `src/ui.rs` plus the lime-green BitBar mark.
Run from the repo root:

    python3 assets/generate.py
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
S = 2
W, H = 1600, 900

INTER = "/usr/share/fonts/inter/Inter.ttc"
INTER_VARIABLE = "/usr/share/fonts/inter/InterVariable.ttf"
MONO = "/usr/share/fonts/TTF/JetBrainsMonoNerdFontMono-Regular.ttf"

BRAND_LIME = "#96F700"
BRAND_LIME_LIGHT = "#4D8A00"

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
    "accent": "#C9C4B8",
    "accent_on": "#1E2024",
    "brand": BRAND_LIME,
    "error": "#D9573F",
    "glow": "#96F700",
    "grid": "#FFFFFF",
}

LIGHT = {
    "background": "#E8E6E1",
    "surface": "#FAF9F6",
    "elevated": "#F2F0EB",
    "hover": "#EFEDE8",
    "selected": "#EAE7E0",
    "border": "#DCD9D2",
    "border_strong": "#C2BEB5",
    "text": "#1B1A18",
    "dim": "#55524C",
    "muted": "#767268",
    "accent": "#7E5F2A",
    "accent_on": "#FAF9F6",
    "brand": BRAND_LIME_LIGHT,
    "error": "#B23A22",
    "glow": "#D4C8A8",
    "grid": "#1B1A18",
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
    wash = Image.new("RGB", (1, H * S))
    top = mix(theme["background"], theme["surface"], 0.40)
    for y in range(H * S):
        t = y / max(1, H * S - 1)
        color = mix("#%02X%02X%02X" % top, theme["background"], 0.45 + 0.55 * t)
        wash.putpixel((0, y), color)
    image = wash.resize((W * S, H * S), Image.Resampling.BILINEAR)

    glow = Image.new("RGBA", (W * S, H * S), (0, 0, 0, 0))
    glow_draw = ImageDraw.Draw(glow)
    glow_draw.ellipse(
        [sc(800), sc(-180), sc(1780), sc(860)],
        fill=rgba(theme["glow"], 18 if theme is DARK else 44),
    )
    glow = glow.filter(ImageFilter.GaussianBlur(sc(160)))
    image = Image.alpha_composite(image.convert("RGBA"), glow).convert("RGB")

    grid = Image.new("RGBA", (W * S, H * S), (0, 0, 0, 0))
    grid_draw = ImageDraw.Draw(grid)
    for x in range(0, W + 1, 80):
        grid_draw.line([(sc(x), 0), (sc(x), H * S)], fill=rgba(theme["grid"], 4), width=1)
    for y in range(0, H + 1, 80):
        grid_draw.line([(0, sc(y)), (W * S, sc(y))], fill=rgba(theme["grid"], 4), width=1)
    return Image.alpha_composite(image.convert("RGBA"), grid).convert("RGB")


def cover(size: int, variant: int = 0) -> Image.Image:
    pixels = max(2, sc(size))
    image = Image.new("RGB", (pixels, pixels))
    draw = ImageDraw.Draw(image)
    palettes = [
        ("#E09A67", "#8B3F2C", "#F6E7D6"),
        ("#C7A36A", "#4F5C52", "#F2E7D4"),
        ("#B86D58", "#4A3038", "#F4DFD2"),
        ("#7C9BB0", "#2E3A46", "#E5EEF4"),
        ("#A688B0", "#3D2B4A", "#EFE4F2"),
        ("#94A879", "#3B4A2E", "#ECF2E4"),
    ]
    top, bottom, cream = palettes[variant % len(palettes)]
    for y in range(pixels):
        t = y / max(1, pixels - 1)
        draw.line([(0, y), (pixels, y)], fill=mix(top, bottom, t))
    draw.ellipse([pixels * 0.52, -pixels * 0.10, pixels * 1.20, pixels * 0.58], fill=mix(cream, top, 0.15))
    draw.ellipse([-pixels * 0.30, pixels * 0.52, pixels * 0.44, pixels * 1.26], fill=mix(bottom, cream, 0.18))
    draw.line([(pixels * 0.12, pixels * 0.84), (pixels * 0.88, pixels * 0.16)], fill=mix(cream, top, 0.05), width=max(2, int(pixels * 0.035)))
    draw.ellipse([pixels * 0.72, pixels * 0.70, pixels * 0.86, pixels * 0.84], fill=cream)
    return image


def paste_rounded_cover(base: Image.Image, xy, size: int, radius: int, variant: int = 0):
    art = cover(size, variant)
    pixels = art.size[0]
    mask = Image.new("L", (pixels, pixels), 0)
    ImageDraw.Draw(mask).rounded_rectangle([0, 0, pixels - 1, pixels - 1], radius=max(1, sc(radius)), fill=255)
    base.paste(art, (sc(xy[0]), sc(xy[1])), mask)


def icon(draw: ImageDraw.ImageDraw, kind: str, xy, size, color, width=1.6):
    x, y = xy
    s = size
    w = max(1, sc(width))
    if kind == "play":
        draw.polygon(
            [(sc(x + s * 0.28), sc(y + s * 0.18)), (sc(x + s * 0.28), sc(y + s * 0.82)), (sc(x + s * 0.80), sc(y + s * 0.50))],
            fill=color,
        )
    elif kind == "pause":
        rounded(draw, (x + s * 0.28, y + s * 0.18, x + s * 0.42, y + s * 0.82), s * 0.04, fill=color)
        rounded(draw, (x + s * 0.58, y + s * 0.18, x + s * 0.72, y + s * 0.82), s * 0.04, fill=color)
    elif kind == "prev":
        rounded(draw, (x + s * 0.18, y + s * 0.18, x + s * 0.29, y + s * 0.82), s * 0.02, fill=color)
        draw.polygon(
            [(sc(x + s * 0.82), sc(y + s * 0.18)), (sc(x + s * 0.82), sc(y + s * 0.82)), (sc(x + s * 0.34), sc(y + s * 0.50))],
            fill=color,
        )
    elif kind == "next":
        rounded(draw, (x + s * 0.71, y + s * 0.18, x + s * 0.82, y + s * 0.82), s * 0.02, fill=color)
        draw.polygon(
            [(sc(x + s * 0.18), sc(y + s * 0.18)), (sc(x + s * 0.18), sc(y + s * 0.82)), (sc(x + s * 0.66), sc(y + s * 0.50))],
            fill=color,
        )
    elif kind == "volume":
        draw.polygon(
            [(sc(x + s * 0.14), sc(y + s * 0.38)), (sc(x + s * 0.30), sc(y + s * 0.38)), (sc(x + s * 0.52), sc(y + s * 0.20)), (sc(x + s * 0.52), sc(y + s * 0.80)), (sc(x + s * 0.30), sc(y + s * 0.62)), (sc(x + s * 0.14), sc(y + s * 0.62))],
            fill=color,
        )
        draw.arc([sc(x + s * 0.44), sc(y + s * 0.26), sc(x + s * 0.84), sc(y + s * 0.74)], -55, 55, fill=color, width=w)
    elif kind == "shuffle":
        line(draw, [(x + s * 0.18, y + s * 0.26), (x + s * 0.42, y + s * 0.26), (x + s * 0.78, y + s * 0.74)], color, width)
        line(draw, [(x + s * 0.18, y + s * 0.74), (x + s * 0.42, y + s * 0.74), (x + s * 0.78, y + s * 0.26)], color, width)
    elif kind == "repeat":
        line(draw, [(x + s * 0.20, y + s * 0.30), (x + s * 0.76, y + s * 0.30), (x + s * 0.76, y + s * 0.52)], color, width)
        line(draw, [(x + s * 0.80, y + s * 0.70), (x + s * 0.24, y + s * 0.70), (x + s * 0.24, y + s * 0.48)], color, width)
    elif kind == "plus":
        line(draw, [(x + s * 0.50, y + s * 0.20), (x + s * 0.50, y + s * 0.80)], color, width)
        line(draw, [(x + s * 0.20, y + s * 0.50), (x + s * 0.80, y + s * 0.50)], color, width)


def draw_brand_mark(draw: ImageDraw.ImageDraw, x: float, y: float, size: float, fg: str, fill_bg: str):
    """Draw the new rounded-square equalizer + player bar icon mark."""
    s = size
    sw = max(1.5, s * 0.045)
    rounded(draw, (x, y, x + s, y + s), s * 0.21, fill=fill_bg, outline=fg, width=sw)
    bars = [
        (0.20, 0.40, 0.07, 0.14),
        (0.33, 0.32, 0.07, 0.22),
        (0.465, 0.19, 0.07, 0.41),
        (0.60, 0.32, 0.07, 0.22),
        (0.73, 0.40, 0.07, 0.14),
    ]
    for bx, by, bw, bh in bars:
        rounded(draw, (x + bx * s, y + by * s, x + (bx + bw) * s, y + (by + bh) * s), bw * s * 0.45, fill=fg)
    line(draw, [(x + sw * 0.6, y + s * 0.70), (x + s - sw * 0.6, y + s * 0.70)], fg, width=max(1.0, s * 0.018))
    dot_r = s * 0.042
    dot_cx, dot_cy = x + s * 0.21, y + s * 0.82
    draw.ellipse([sc(dot_cx - dot_r), sc(dot_cy - dot_r), sc(dot_cx + dot_r), sc(dot_cy + dot_r)], fill=fg)
    rounded(draw, (x + s * 0.34, y + s * 0.795, x + s * 0.76, y + s * 0.845), s * 0.025, fill="#72757C")


def draw_search_popup(base: Image.Image, theme: dict[str, str]):
    # Redesigned 560px search popup (`DESIGN.md` 5.1-5.3, radius 16, 46px field, 6 x 44px rows + 26px footer)
    x, y, w, h = 950, 74, 560, 339
    base = shadow(base, (x, y, x + w, y + h), 16, blur=24, alpha=105 if theme is DARK else 36)
    draw = ImageDraw.Draw(base)
    rounded(draw, (x, y, x + w, y + h), 16, fill=theme["surface"], outline=theme["border"], width=1)

    ui_14 = font(INTER, 14, 0)
    ui_12 = font(INTER, 12, 0)
    mono_11 = font(MONO, 11, 0)
    mono_10 = font(MONO, 10, 0)

    # Top field (46 tall): typed "night" + caret + ghost " drive" + hints
    text(draw, (x + 12, y + 17), "night", ui_14, theme["text"])
    qw = measure(ui_14, "night")
    caret_x = x + 12 + qw + 2
    draw.rectangle([sc(caret_x), sc(y + 16), sc(caret_x) + max(1, sc(1.5)), sc(y + 32)], fill=theme["accent"])
    ghost_col = mix(theme["surface"], theme["text"], 0.45 if theme is DARK else 0.55)
    text(draw, (caret_x + 3.5, y + 17), " drive", ui_14, ghost_col)

    hints = [("tab", "accept"), ("enter", "play"), ("/", "commands"), ("esc", "close")]
    hx = x + w - 12
    # Compute hints left to right first
    hint_spans = [(measure(mono_10, k), measure(mono_10, l)) for k, l in hints]
    total_hw = sum(kw + 4 + lw for kw, lw in hint_spans) + 14 * (len(hints) - 1)
    start_hx = hx - total_hw
    line(draw, [(start_hx - 14, y + 15), (start_hx - 14, y + 31)], theme["border_strong"], 1)
    cx = start_hx
    for (k, l), (kw, lw) in zip(hints, hint_spans):
        text(draw, (cx, y + 19), k, mono_10, theme["dim"])
        text(draw, (cx + kw + 4, y + 19), l, mono_10, theme["muted"])
        cx += kw + 4 + lw + 14

    line(draw, [(x + 1, y + 47), (x + w - 1, y + 47)], theme["border"], 1)

    rows = [
        ("Night Drive", "Aster", "Slow Motion", "3:48", 0),
        ("Night Drive (Live)", "Aster", "Session Tape", "4:12", 1),
        ("Afterglow", "Lumen", "Late Hours", "3:27", 2),
        ("Coastline", "Vela", "Coastline - Single", "2:58", 3),
        ("Low Tide", "Aster", "Slow Motion", "4:05", 4),
        ("Static Bloom", "Night Archive", "Tapes", "3:16", 5),
    ]
    list_y = y + 48
    for idx, (title, artist, album, dur, var) in enumerate(rows):
        ry = list_y + idx * 44
        sel = idx == 0
        if sel:
            draw.rectangle([sc(x + 1), sc(ry), sc(x + w - 1), sc(ry + 44)], fill=theme["selected"])
        paste_rounded_cover(base, (x + 12, ry + 6), 32, 4, var)
        rounded(draw, (x + 12, ry + 6, x + 44, ry + 38), 4, outline=theme["border"], width=1)
        mx = x + 54
        text(draw, (mx, ry + 15), title, ui_14, theme["text"] if sel else theme["dim"])
        tw = measure(ui_14, title)
        text(draw, (mx + tw + 6, ry + 16), "·", ui_12, theme["border_strong"])
        aw_off = mx + tw + 16
        text(draw, (aw_off, ry + 16), artist, ui_12, theme["dim"] if sel else theme["muted"])
        aw = measure(ui_12, artist)
        text(draw, (aw_off + aw + 6, ry + 16), "·", ui_12, theme["border_strong"])
        text(draw, (aw_off + aw + 16, ry + 16), album, ui_12, theme["muted"])
        text(draw, (x + w - 16, ry + 17), dur, mono_11, theme["dim"] if sel else theme["muted"], anchor="ra")

    # 2px scrollbar
    rounded(draw, (x + w - 6, list_y + 6, x + w - 4, list_y + 258), 1, fill=theme["border"])
    rounded(draw, (x + w - 6, list_y + 6, x + w - 4, list_y + 107), 1, fill=theme["muted"])

    # Footer 26 tall
    foot_y = list_y + 264
    line(draw, [(x + 1, foot_y), (x + w - 1, foot_y)], theme["border"], 1)
    text(draw, (x + w / 2, foot_y + 8), "9 more", mono_10, theme["muted"], anchor="ma")
    return base


def draw_mini(base: Image.Image, theme: dict[str, str]):
    # Redesigned 360px circular vinyl disc mini-player with Playlists `+` drawer (475 tall)
    x, y, w, h = 500, 355, 360, 475
    base = shadow(base, (x, y, x + w, y + h), 8, blur=18, alpha=88 if theme is DARK else 28)
    draw = ImageDraw.Draw(base)
    rounded(draw, (x, y, x + w, y + h), 8, fill=theme["surface"], outline=theme["border"], width=1)

    ui_15 = font(INTER, 15, 0)
    ui_11 = font(INTER, 11, 0)
    ui_10 = font(INTER, 10, 0)
    ui_95 = font(INTER, 9, 0)
    mono_10 = font(MONO, 10, 0)
    mono_9 = font(MONO, 9, 0)
    mono_75 = font(MONO, 8, 0)

    # 120px vinyl disc centered
    disc_cx, disc_cy = x + 180, y + 71
    paste_rounded_cover(base, (disc_cx - 60, disc_cy - 60), 120, 60, 0)
    draw.ellipse([sc(disc_cx - 22), sc(disc_cy - 22), sc(disc_cx + 22), sc(disc_cy + 22)], outline=theme["border_strong"], width=max(1, sc(1)))
    draw.ellipse([sc(disc_cx - 60), sc(disc_cy - 60), sc(disc_cx + 60), sc(disc_cy + 60)], outline=theme["border"], width=max(1, sc(1)))
    draw.ellipse([sc(disc_cx - 7), sc(disc_cy - 7), sc(disc_cx + 7), sc(disc_cy + 7)], fill=theme["surface"], outline=theme["border_strong"], width=max(1, sc(1)))

    # Metadata centered
    text(draw, (disc_cx, y + 140), "Night Drive", ui_15, theme["text"], anchor="ma")
    text(draw, (disc_cx, y + 159), "Aster", ui_11, theme["dim"], anchor="ma")
    text(draw, (disc_cx, y + 174), "Slow Motion", ui_10, theme["muted"], anchor="ma")

    # Scrub row
    text(draw, (x + 14, y + 193), "1:12", mono_10, theme["dim"])
    text(draw, (x + w - 14, y + 193), "3:48", mono_10, theme["dim"], anchor="ra")
    line(draw, [(x + 48, y + 198), (x + w - 48, y + 198)], theme["border_strong"], 2)
    fill_end = x + 48 + (w - 96) * 0.34
    line(draw, [(x + 48, y + 198), (fill_end, y + 198)], theme["accent"], 2)
    draw.ellipse([sc(fill_end - 4), sc(y + 194), sc(fill_end + 4), sc(y + 202)], fill=theme["accent"])

    # Transport centres [68, 137, 180, 223, 293]
    cy = y + 229
    icon(draw, "shuffle", (x + 68 - 7.5, cy - 7.5), 15, theme["muted"], 1.3)
    icon(draw, "prev", (x + 137 - 9, cy - 9), 18, theme["dim"], 1.5)
    draw.ellipse([sc(x + 180 - 17), sc(cy - 17), sc(x + 180 + 17), sc(cy + 17)], outline=theme["border_strong"], width=max(1, sc(1)))
    icon(draw, "pause", (x + 180 - 7.5, cy - 7.5), 15, theme["text"], 1.5)
    icon(draw, "next", (x + 223 - 9, cy - 9), 18, theme["dim"], 1.5)
    icon(draw, "repeat", (x + 293 - 7.5, cy - 7.5), 15, theme["accent"], 1.3)

    # Volume row
    icon(draw, "volume", (x + 14, y + 253), 15, theme["dim"], 1.2)
    vx0, vx1 = x + 39, x + w - 52
    line(draw, [(vx0, y + 260), (vx1, y + 260)], theme["border_strong"], 2)
    vfill = vx0 + (vx1 - vx0) * 0.77
    line(draw, [(vx0, y + 260), (vfill, y + 260)], theme["accent"], 2)
    draw.rectangle([sc(vfill - 1), sc(y + 255), sc(vfill + 1), sc(y + 265)], fill=theme["text"])
    text(draw, (x + w - 14, y + 255), "100%", mono_10, theme["dim"], anchor="ra")

    # Tabs (88 / 88 / 88 / 58)
    tabs = [(10, 88, "Queue (7)", False), (104, 88, "Playlists", True), (198, 88, "Pipeline", False)]
    for tx, tw, lbl, active in tabs:
        rounded(draw, (x + tx, y + 274, x + tx + tw, y + 296), 4, fill=theme["selected"] if active else None, outline=theme["accent"] if active else theme["border"], width=1)
        text(draw, (x + tx + tw / 2, y + 281), lbl, mono_75, theme["accent"] if active else theme["dim"], anchor="ma")
    # Auto pill switch
    rounded(draw, (x + 292, y + 274, x + 350, y + 296), 4, outline=theme["border"], width=1)
    text(draw, (x + 297, y + 281), "Auto", mono_75, theme["dim"])
    rounded(draw, (x + 324, y + 279, x + 346, y + 291), 6, fill=theme["accent"], outline=theme["accent"], width=1)
    draw.ellipse([sc(x + 335), sc(y + 280), sc(x + 345), sc(y + 290)], fill=theme["accent_on"])

    # Playlists drawer (`Add Night Drive to a playlist`)
    line(draw, [(x + 1, y + 304), (x + w - 1, y + 304)], theme["border"], 1)
    text(draw, (x + 12, y + 314), "Add ", ui_95, theme["dim"])
    addw = measure(ui_95, "Add ")
    text(draw, (x + 12 + addw, y + 314), "Night Drive", ui_95, theme["text"])
    nw = measure(ui_95, "Night Drive")
    text(draw, (x + 12 + addw + nw, y + 314), " to a playlist", ui_95, theme["dim"])
    text(draw, (x + w - 12, y + 315), "4 total", mono_9, theme["muted"], anchor="ra")

    prows = [
        ("Late night drive", "42 tracks", True, True),
        ("Slow Motion mixes", "12 tracks", True, False),
        ("Coding tapes", "8 tracks", True, False),
        ("Discover Weekly", "YTM", False, False),
    ]
    for idx, (pname, pval, is_local, hov) in enumerate(prows):
        ry = y + 334 + idx * 26
        if hov:
            draw.rectangle([sc(x + 1), sc(ry), sc(x + w - 1), sc(ry + 26)], fill=theme["hover"])
        icon(draw, "play", (x + 12, ry + 7), 12, theme["accent"] if is_local else theme["muted"], 1.3)
        text(draw, (x + 32, ry + 8), pname, ui_10, theme["text"])
        text(draw, (x + 324, ry + 9), pval, mono_9, theme["muted"], anchor="ra")
        icon(draw, "plus", (x + 336, ry + 7), 12, theme["text"] if hov else theme["muted"], 1.4)

    new_y = y + 334 + 4 * 26
    icon(draw, "plus", (x + 12, new_y + 7), 12, theme["muted"], 1.4)
    text(draw, (x + 32, new_y + 8), "New playlist", ui_10, theme["dim"])

    # Bottom 2px hairline
    line(draw, [(x + 8, y + h - 3), (x + w - 8, y + h - 3)], theme["accent"], 2)
    return base


def draw_bar_strip(base: Image.Image, theme: dict[str, str]):
    draw = ImageDraw.Draw(base)
    mono = font(MONO, 9, 0)
    ui = font(INTER, 12, 0)
    text(draw, (64, 728), "ONE LINE IN ANY BAR", mono, theme["muted"])
    rounded(draw, (64, 746, 456, 792), 23, fill=theme["surface"], outline=theme["border"], width=1)
    icon(draw, "play", (80, 757), 18, theme["accent"], 1.4)
    text(draw, (108, 761), "Night Drive", ui, theme["text"])
    text(draw, (108 + measure(ui, "Night Drive") + 8, 762), "— Aster", font(INTER, 11, 0), theme["dim"])
    line(draw, [(310, 769), (388, 769)], theme["border_strong"], 2)
    line(draw, [(310, 769), (338, 769)], theme["accent"], 2)
    text(draw, (400, 762), "1:12", mono, theme["muted"])


def draw_left_copy(base: Image.Image, theme: dict[str, str]):
    draw = ImageDraw.Draw(base)
    extra = font(INTER, 68, 16)
    body = font(INTER, 20, 0)
    small = font(INTER, 13, 0)
    mono = font(MONO, 10, 0)
    mono_small = font(MONO, 9, 0)

    draw_brand_mark(draw, 64, 86, 74, theme["brand"], "#121418")
    text(draw, (156, 86), "Bit", extra, theme["text"])
    bit_w = measure(extra, "Bit")
    text(draw, (156 + bit_w, 86), "Bar", extra, theme["brand"])

    text(draw, (64, 198), "Music without the app.", font(INTER, 40, 12), theme["text"])
    text(draw, (64, 252), "Keyboard-first YouTube Music for Linux/Wayland.", body, theme["dim"])
    text(draw, (64, 280), "Dark, warm light, and translucent Liquid Glass themes.", small, theme["muted"])

    rounded(draw, (64, 316, 304, 356), 9, fill=theme["elevated"], outline=theme["border"], width=1)
    text(draw, (78, 326), "Super", mono, theme["text"])
    text(draw, (124, 326), "+", mono, theme["muted"])
    text(draw, (138, 326), "M", mono, theme["text"])
    text(draw, (164, 326), "opens BitBar", small, theme["dim"])

    text(draw, (64, 676), "Tab accept  ·  Q queue  ·  L add to playlist  ·  P pipeline", mono_small, theme["muted"])
    text(draw, (64, 834), "Rust  ·  Wayland native  ·  Liquid Glass  ·  no telemetry", mono_small, theme["muted"])


def hero(theme: dict[str, str], path: Path):
    base = background(theme)
    base = draw_search_popup(base, theme)
    base = draw_mini(base, theme)
    draw_bar_strip(base, theme)
    draw_left_copy(base, theme)
    draw = ImageDraw.Draw(base)
    text(draw, (950, 434), "560px search popup  ·  6 results  ·  ghost completion  ·  inline /update strip.", font(INTER, 12, 0), theme["dim"])
    base.resize((W, H), Image.Resampling.LANCZOS).save(path, optimize=True)
    print(f"wrote {path.relative_to(ROOT.parent)}")


def build_wordmark_paths(text_val: str, start_group_split: int, color_left: str, color_right: str, x_offset: float, baseline: float, size: float = 1000.0):
    font_obj = TTFont(INTER_VARIABLE)
    instantiateVariableFont(font_obj, {"wght": 800, "opsz": 32}, inplace=True)
    upem = font_obj["head"].unitsPerEm
    cmap = font_obj.getBestCmap()
    glyph_set = font_obj.getGlyphSet()
    hmtx = font_obj["hmtx"]
    scale = size / upem
    tracking = 4

    parts = []
    cursor = 0.0
    for idx, ch in enumerate(text_val):
        glyph_name = cmap[ord(ch)]
        fill = color_left if idx < start_group_split else color_right
        pen = SVGPathPen(glyph_set, ntos=lambda value: f"{value:.2f}")
        transform = TransformPen(pen, (scale, 0, 0, -scale, x_offset + cursor * scale, baseline))
        glyph_set[glyph_name].draw(transform)
        parts.append(f'<path d="{pen.getCommands()}" fill="{fill}"/>')
        cursor += hmtx[glyph_name][0] + tracking
    return "".join(parts), cursor * scale


def wordmark_svg(path: Path, text_color: str, accent_color: str, sub_color: str, icon_bg: str):
    glyphs, title_w = build_wordmark_paths("BitBar", 3, text_color, accent_color, 286.0, 178.0, 220.0)
    total_w = max(720.0, 286.0 + title_w + 24.0)
    # Build tagline paths in JetBrains Mono so GitHub renders crisp identical type everywhere.
    mono_obj = TTFont(MONO)
    upem = mono_obj["head"].unitsPerEm
    cmap = mono_obj.getBestCmap()
    gset = mono_obj.getGlyphSet()
    hmtx = mono_obj["hmtx"]
    m_scale = 34.0 / upem
    cx = 290.0
    sub_parts = []
    for ch in "Music without the app.":
        gname = cmap[ord(ch)]
        pen = SVGPathPen(gset, ntos=lambda v: f"{v:.2f}")
        transform = TransformPen(pen, (m_scale, 0, 0, -m_scale, cx, 232.0))
        gset[gname].draw(transform)
        if cmds := pen.getCommands():
            sub_parts.append(f'<path d="{cmds}" fill="{sub_color}"/>')
        cx += hmtx[gname][0] * m_scale

    svg = f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {total_w:.1f} 264" role="img" aria-label="BitBar — Music without the app.">
  <title>BitBar</title>
  <rect x="8" y="8" width="248" height="248" rx="54" fill="{icon_bg}" stroke="{accent_color}" stroke-width="11"/>
  <rect x="48" y="102" width="18" height="32" rx="9" fill="{accent_color}"/>
  <rect x="84" y="80" width="18" height="54" rx="9" fill="{accent_color}"/>
  <rect x="123" y="48" width="18" height="104" rx="9" fill="{accent_color}"/>
  <rect x="162" y="80" width="18" height="54" rx="9" fill="{accent_color}"/>
  <rect x="198" y="102" width="18" height="32" rx="9" fill="{accent_color}"/>
  <line x1="14" y1="180" x2="250" y2="180" stroke="{accent_color}" stroke-width="4"/>
  <circle cx="54" cy="212" r="10.5" fill="{accent_color}"/>
  <rect x="88" y="206" width="108" height="12" rx="6" fill="#72757C"/>
  {glyphs}
  {"".join(sub_parts)}
</svg>
'''
    path.write_text(svg)
    print(f"wrote {path.relative_to(ROOT.parent)}")


def logo_svg(path: Path):
    svg = f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" role="img" aria-label="BitBar">
  <title>BitBar</title>
  <defs>
    <linearGradient id="bg" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0%" stop-color="#191B20"/>
      <stop offset="100%" stop-color="#0E0F13"/>
    </linearGradient>
  </defs>
  <rect x="10" y="10" width="236" height="236" rx="52" fill="url(#bg)" stroke="{BRAND_LIME}" stroke-width="11"/>
  <rect x="46" y="98" width="18" height="32" rx="9" fill="{BRAND_LIME}"/>
  <rect x="82" y="76" width="18" height="54" rx="9" fill="{BRAND_LIME}"/>
  <rect x="119" y="46" width="18" height="100" rx="9" fill="{BRAND_LIME}"/>
  <rect x="156" y="76" width="18" height="54" rx="9" fill="{BRAND_LIME}"/>
  <rect x="192" y="98" width="18" height="32" rx="9" fill="{BRAND_LIME}"/>
  <line x1="16" y1="174" x2="240" y2="174" stroke="{BRAND_LIME}" stroke-width="4"/>
  <circle cx="52" cy="204" r="10" fill="{BRAND_LIME}"/>
  <rect x="86" y="198" width="106" height="12" rx="6" fill="#72757C"/>
</svg>
'''
    path.write_text(svg)
    print(f"wrote {path.relative_to(ROOT.parent)}")


def main():
    ROOT.mkdir(parents=True, exist_ok=True)
    hero(DARK, ROOT / "hero-dark.png")
    hero(LIGHT, ROOT / "hero-light.png")
    wordmark_svg(ROOT / "wordmark-dark.svg", "#F1EFEB", BRAND_LIME, "#8B8E94", "#0E0F13")
    wordmark_svg(ROOT / "wordmark-light.svg", "#1B1A18", BRAND_LIME_LIGHT, "#55524C", "#F2F0EB")
    (ROOT / "wordmark.svg").write_text((ROOT / "wordmark-dark.svg").read_text())
    print("wrote assets/wordmark.svg")
    logo_svg(ROOT / "logo.svg")


if __name__ == "__main__":
    main()
