"""Every selectable theme maps the same seven UI tokens."""

import unittest

from bitchord import theme


class ThemeTokenTests(unittest.TestCase):
    def test_every_palette_has_the_same_token_names(self):
        expected = {"bg", "panel", "text", "dim", "accent", "border", "track"}
        for palette in theme.THEME_TOKENS.values():
            self.assertEqual(set(palette), expected)

    def test_reference_palette_matches_design_tokens(self):
        self.assertEqual(theme.tokens_for("bitchord-mocha"), {
            "bg": "#1e1d2b",
            "panel": "#2a2938",
            "text": "#e8e6f0",
            "dim": "#a9a6bd",
            "accent": "#e0b8f5",
            "border": "#f2b79a",
            "track": "#44425a",
        })

    def test_textual_slots_keep_accent_and_border_distinct(self):
        colors = theme.textual_theme_colors("bitchord-mocha")
        self.assertEqual(colors["primary"], theme.color("bitchord-mocha", "accent"))
        self.assertEqual(colors["accent"], theme.color("bitchord-mocha", "border"))


if __name__ == "__main__":
    unittest.main()
