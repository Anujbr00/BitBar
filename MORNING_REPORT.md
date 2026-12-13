# Morning report — BitChord TUI vs lastwave

Started. Decisions log below. I add to this file after each step.

## Reference check (done)
- LastWave source is in `LastWave-CLI/` on this PC. Its licence is GPL-3.0.
  Our licence is GPL-3.0 too. I read its approach only. I write our own code.
- LastWave draws art with kitty, sixel, iTerm2 or half-blocks by terminal
  detection. In tmux it keeps kitty but drops sixel/iTerm2 to blocks.
- LastWave tries YouTube timed lyrics, plain lyrics, then LRCLIB.
- I installed: pillow, wcwidth, ytmusicapi, syncedlyrics, textual-image.
  Decision: keep our own half-block renderer as the safe fallback.
  Decision: use textual-image only if it is safe in headless tests.
  Decision: try kitty/sixel payloads to the terminal driver only, never to a widget.
- `art_mode` default is still `blocks` in config. Decision: change to `auto`.
- `cover_art` default is already `auto`. Good.

## Step 1 — cover art (done)
- Bug found: `image.Resampling` does not exist on a Pillow image object.
  The old code fell back to a plain resize. Colours mixed across rows.
- Fix: `_lanczos()` uses `PIL.Image.Resampling.LANCZOS`. Resize is exactly
  (cols, rows*2). fg = top pixel, bg = bottom pixel per cell.
- Bug found: gradient used `sin(x*0.7+y)`. That makes diagonal stripes.
  Fix: shade by row only, smooth vertical.
- Hi-res: `=w60-h60` becomes `=w544-h544` before every fetch.
- Cache key helper: hash of the hi-res URL (`url_cache_key`).
- tmux: auto drops sixel to blocks. Kitty stays (cells survive tmux).
- Defaults: `art_mode=auto`, `cover_art=auto`.
- textual-image 0.14.4 installed. Decision: keep half-blocks as the
  fallback path; do not put payload strings in widgets. Headless tests
  stay on blocks.
- Check: `scripts/art_selftest.py` prints exact sizes and colours.
  `tests.test_cover_step1` + `tests.test_art`: 21 tests OK.
- Note: 6 old `#hints` failures appeared in a wider run. They check status
  text in `#hints`, but status now lives in `#toast` (earlier fix). Not
  caused by Step 1. I will note them; fix only if they are real app bugs.
