"""Shared BitChord terminal palette tokens.

Every theme supplies the same seven semantic colors. Textual maps them to its
semantic CSS variables so cycling themes recolors the whole interface without
screen-specific hex literals.
"""

from __future__ import annotations

from typing import Final


THEME_TOKENS: Final[dict[str, dict[str, str]]] = {
    "bitchord-mocha": {
        "bg": "#1e1d2b",
        "panel": "#2a2938",
        "text": "#e8e6f0",
        "dim": "#a9a6bd",
        "accent": "#e0b8f5",
        "border": "#f2b79a",
        "track": "#44425a",
    },
    "bitchord-ink": {
        "bg": "#0b0d12",
        "panel": "#171b25",
        "text": "#e8ecf8",
        "dim": "#8892a8",
        "accent": "#9d8cff",
        "border": "#56c8d8",
        "track": "#5b647a",
    },
    "bitchord-black": {
        "bg": "#000000",
        "panel": "#0d0f13",
        "text": "#f2f4fa",
        "dim": "#9098aa",
        "accent": "#b0a0ff",
        "border": "#5fd0e0",
        "track": "#5d6474",
    },
    "bitchord-ember": {
        "bg": "#14100d",
        "panel": "#241d17",
        "text": "#f6ece2",
        "dim": "#b09a88",
        "accent": "#ffb877",
        "border": "#e2705f",
        "track": "#7a6a5d",
    },
    "bitchord-daylight": {
        "bg": "#f4f5fa",
        "panel": "#e7e9f4",
        "text": "#1a1d24",
        "dim": "#5c6376",
        "accent": "#6b4bd8",
        "border": "#0f8f9c",
        "track": "#8a91a2",
    },
}


def tokens_for(theme_name: str | None) -> dict[str, str]:
    """Return a copy of a known theme's token map, defaulting to the design."""
    return dict(THEME_TOKENS.get(str(theme_name or ""), THEME_TOKENS["bitchord-mocha"]))


def textual_theme_colors(theme_name: str) -> dict[str, str]:
    """Map shared tokens onto Textual's built-in semantic color slots."""
    token = tokens_for(theme_name)
    return {
        "primary": token["accent"],
        "secondary": token["dim"],
        "accent": token["border"],
        "foreground": token["text"],
        "background": token["bg"],
        "surface": token["track"],
        "panel": token["panel"],
    }


def color(theme_name: str | None, token_name: str) -> str:
    """Resolve one UI color token for Rich text and inline widget styles."""
    return tokens_for(theme_name).get(token_name, THEME_TOKENS["bitchord-mocha"]["text"])
