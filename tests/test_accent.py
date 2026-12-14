"""Step 4 tests: dynamic accent from the cover's dominant colour."""

import unittest

from bitchord import art
from bitchord import store, theme
from tests.test_tui import SONGS, TuiTests


def _text(widget) -> str:
    rendered = widget.render()
    plain = getattr(rendered, "plain", None)
    return plain if plain is not None else str(rendered)


class DominantColourTests(unittest.TestCase):
    def test_red_cover_gives_red_accent(self) -> None:
        pixels = [[(200, 30, 30)] * 8 for _ in range(8)]
        colour = art.dominant_colour(pixels)
        self.assertTrue(colour.startswith("#"))
        red = int(colour[1:3], 16)
        green = int(colour[3:5], 16)
        blue = int(colour[5:7], 16)
        self.assertGreater(red, green)
        self.assertGreater(red, blue)

    def test_empty_pixels_fall_back_to_theme_mauve(self) -> None:
        self.assertEqual(art.dominant_colour([]), theme.color("bitchord-mocha", "accent"))
        self.assertEqual(art.dominant_colour(None), theme.color("bitchord-mocha", "accent"))

    def test_placeholder_accent_is_stable_per_title(self) -> None:
        one = art.placeholder("Paisa Duryodhan", 16, 4)
        two = art.placeholder("Paisa Duryodhan", 16, 4)
        self.assertEqual([str(s.style) for s in one.spans], [str(s.style) for s in two.spans])


class DynamicAccentAppTests(TuiTests):
    async def test_accent_changes_with_a_red_cover(self) -> None:
        app = self.app()
        app.engine.play(SONGS[0])
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            app.tick()
            await pilot.pause()
            before = app.dynamic_accent
            # Feed a solid red cover through the real apply path.
            red = art.render_pixels([[(200, 30, 30)] * 16 for _ in range(8)], 16, 4)
            app._apply_cover(app.engine.current.cache_key, red)
            await pilot.pause()
            self.assertNotEqual(app.dynamic_accent, before)
            red_value = int(app.dynamic_accent[1:3], 16)
            other = max(int(app.dynamic_accent[3:5], 16), int(app.dynamic_accent[5:7], 16))
            self.assertGreater(red_value, other)

    async def test_fixed_accent_mode_keeps_theme_colour(self) -> None:
        store.set_config("accent_mode", "fixed")
        app = self.app()
        app.engine.play(SONGS[0])
        async with app.run_test(size=(110, 40)) as pilot:
            await pilot.pause()
            red = art.render_pixels([[(200, 30, 30)] * 16 for _ in range(8)], 16, 4)
            app._apply_cover(app.engine.current.cache_key, red)
            await pilot.pause()
            self.assertEqual(app.dynamic_accent, theme.color("bitchord-mocha", "accent"))


if __name__ == "__main__":
    unittest.main()
