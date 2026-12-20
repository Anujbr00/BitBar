# Bitchord CLI — next task

Give this file to your CLI agent: "Read NEXT_TASK.md and do it. Push to alpha only."

Repo: https://github.com/Anujbr00/Bitchord-Cli  Branch: `alpha`. Work and push ONLY to `alpha`. Never force-push. Never touch `main`.

## SETUP

1. Read `MORNING_REPORT.md` first. Then skim `src/bitchord/tui.py`, `ui.py`, `lyrics.py`, `store.py` and `scripts/doctor.py`.
2. BitChord is a Python Textual terminal music player: YouTube Music search and first play, addons for lossless, mpv for sound. Screens: Home, Search, Queue, Library, Lyrics, Settings, Now Playing (`z`), command palette (`Ctrl+K`). Cover art goes through a `CoverImage` widget: textual-image with kitty or sixel, half-blocks as fallback.
3. Never commit secrets: no `addons.json`, no tokens, no cookies, no personal URLs.
4. Commit after each numbered item with a clear message. Add a test for each fix. Keep runs short: run only the tests for the files you touched, and the full suite once at the end.

## FIXES

1. Home cards show EMPTY GRAY BOXES. A cover slot must never be empty. If the image path draws nothing, fall back to truecolor half-blocks. While loading, show a smooth gradient from the title hash. Add an `art_mode` override: env `BITCHORD_ART=kitty|sixel|blocks`, and an Appearance setting. Use a fallback cell size of 10x20 px when the terminal does not answer the cell-size query. Log detection, widget size and load status when `BITCHORD_DEBUG=1`.
2. Now Playing is broken: no cover, a hazy image behind the whole screen, controls overlapping the artist line and visualiser, glitch fragments at the right edge, the source label over the first lyric line. Rebuild it with fixed rows: title, artist, progress with knob, transport row, small visualiser. Cover exactly in its left box. Clear images on screen change. Nothing may overlap at 120x35 or 80x24. Lyrics: current line bright and bold with a `▸` marker, neighbours medium, far lines dim. Devanagari must be readable. Source label ("Lyrics · LRCLIB") at the bottom right of the lyrics pane.
3. Settings > Keybinds: the cursor starts on an info row. Make info rows dim and not selectable, and start on the first real key row.
4. Queue rows must show real cover thumbnails, with the same `CoverImage` widget and the same fallback rules.
5. Re-check autoplay: with one song left, more songs are added from `get_watch_playlist(radio=True)`, then `get_song_related`. They must dedupe, be marked "Autoplay", and obey the toggle and repeat modes.

## LYRICS: TYPEWRITER STYLE

This replaces word highlighting. Do NOT highlight words.

- Type the current line character by character, with a cursor.
- Compute the shown length from the playback position every frame: `revealed = ease(clamp((pos - line_start) / typing_duration)) * total_graphemes`. Seeking and pausing then show the right state with no timer.
- `typing_duration = min(line_duration * 0.8, 4s)`, at least 0.3s.
- If enhanced LRC word times exist, type each word across its own time window.
- Show a blinking `▌` in the accent colour while typing. Hide it when the line is complete; keep a soft 2 Hz blink on the finished line while the song plays.
- Past lines: full and dim. Current line: bright, bold, with `▸`. Upcoming lines: hidden or very dim (setting). On a new line the old one goes dim and the view scrolls one row so the current line stays centred.
- Instrumental gaps: a dim `♪` that fades in, no typing.
- Never split by code point. Split into grapheme clusters (`regex` with `\X`, or the `grapheme` package) so Devanagari conjuncts and Matras, and Hangul, reveal whole. Use `wcwidth` for widths and pad each line to its full width so text does not reflow.
- Wrap long lines before typing starts.
- Settings (Lyrics): "Lyrics style" typewriter / fade-in / static; "Typing speed" auto / faster / slower; "Show upcoming lines" on/off. Palette entry: "Cycle lyrics style".
- Redraw only the current line, about 30 fps while typing, and stop when paused or when the line is complete.

## DONE CRITERIA

- Full test suite passes.
- PNG screenshots of Home, Now Playing at 120x35 and 80x24, Settings > Keybinds and Queue. Look at them yourself before you say a screen is fixed.
- Update `MORNING_REPORT.md`: what changed, root causes, test results, and a short list of what the user must check on their real terminal.
- Push to `alpha` and give the final commit hash.
