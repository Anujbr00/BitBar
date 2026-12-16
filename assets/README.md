# Assets

The product-page art is generated from the same dark/light tokens as the native surfaces in `src/ui.rs`.

| File | Use |
| :--- | :--- |
| `hero-dark.png`, `hero-light.png` | 1600×900 README hero, selected with `prefers-color-scheme` |
| `wordmark-dark.svg`, `wordmark-light.svg` | README wordmark, selected with `prefers-color-scheme` |
| `wordmark.svg` | Dark wordmark fallback for contexts without a colour-scheme switch |
| `logo.svg` | Standalone app/repository mark |
| `generate.py` | Reproduces every file above |

## Regenerate

```sh
python3 assets/generate.py
```

The generator needs Pillow, fontTools, Inter, and JetBrains Mono Nerd Font. It is a development-only dependency; building BitBar does not need Python or these packages.

## Capture rules

The hero is a composited product illustration, not a live screenshot. It uses the real surface geometry, spacing, key hints, and theme tokens, with fictional sample metadata (`Night Drive`, `Aster`, `Slow Motion`). Keep it that way: do not add real account names, cookies, private add-on hosts, stream URLs, or personal library content.

If you replace the hero with real captures:

- Capture the search popup and mini-player separately at 2× scale, then composite them on a 1600×900 canvas.
- Keep the popup width close to 410 logical pixels and the mini-player width close to 360 logical pixels.
- Use the dark and light themes from `src/ui.rs`; do not introduce a third accent palette.
- Leave at least 80 px of margin around the composition.
- Export PNG with sRGB, no alpha, and a file size under 400 KB.

The current hero intentionally shows the popup, mini-player, and a bar line together. That is a product illustration; the real surfaces do not overlap.
