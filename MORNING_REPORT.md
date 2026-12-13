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

## Step 2 — lyrics provider chain (done)
- Chain order: YouTube timed -> syncedlyrics(enhanced) -> LRCLIB direct -> plain last.
- YouTube: `get_watch_playlist` -> find `MPLYt...` browseId -> `get_lyrics(browseId, timestamps=True)`.
- Match: cleaned title (strip "(From ...)", brackets, "feat.", "- Lyrical", "(Official Audio)"),
  artist in result, duration within 5s else reject (-999).
- Fake word timing by character share when a line has no word times.
- Source label "Lyrics · <provider>" in main box and Now Playing. Plain lyrics labelled "(unsynced)".
- Settings: `lyrics_provider` (auto/ytmusic/syncedlyrics/lrclib), `word_by_word` on/off.
- Disk cache reused (lyrics-<key>.json next to art cache).
- Check: tests.test_lyrics_step2 + test_lyrics: 18 OK. Live LRCLIB probe recorded above if run.

## Step 3 — Now Playing screen (done)
- Layout: big art left (30x15), title under it, dim artist line, progress with knob,
  transport row ([ play ]/[ pause ], prev/next hint), small viz (max 40 cells).
- Lyrics right: current line marked with ▸ (was ▌), bright accent, word reveal per word time,
  others dimmed. Source label on top when known.
- Background tint: dominant colour of the cover, darkened (r//5+10 ...) on #nowplaying-box.
- `z` closes Now Playing (added binding). `z`/`l`/click on player bar / Enter on player opens it.
- Pre-existing test drift fixed: 3 tests read status from #hints, but status lives in #toast
  since the earlier batch fix. Tests now check #toast+#hints. Verified the failures exist on
  the pre-Step-3 code too (stashed step 3 and reran).
- Check: tests.test_now_playing_step3 OK; full now-playing suite rerun in final check.

## Step 4 — home and chrome (done)
- Mood chips row on Home: Feel good, Romance, Relax, Energize, Party, Workout, Commute, Sad, Focus, Sleep.
  Clicking loads "<mood> playlist" via the search worker and shows tracks.
- One persistent bottom player bar already existed (thumb, title/artist, one progress row with knob,
  volume in controls line, elapsed/total once). Verified: exactly one #player, #elapsed, #total.
- Sidebar highlights current screen via _set_sidebar_current (home/search/queue/lyrics/settings).
- Queue rows: small thumb slot when the track has art; TIME blank when duration is unknown.
- Section headers (JUMP BACK IN / RECENTLY PLAYED / Made for you) already present.

## Step 5 — command palette (done)
- Ctrl+K opens CommandPaletteScreen (ModalScreen, centred). Fuzzy substring filter on input.
- Items: Home, Search, Library, Play/Pause, Next, Previous, Now playing/lyrics, Queue, Like,
  Add to queue, Add to playlist, Search, Shuffle, Repeat, Volume up/down, Settings,
  Sleep timer, Equalizer, Quit, plus any playlists from store.
- Shortcut shown on the right of each row. Esc closes. Enter runs action.
- Intercepted at app level via on_key so the focused search input cannot swallow it.
- Check: tests.test_palette_step5: 2 OK.

## Step 6 — settings (done)
- Every row shows a value: toggles as [x]/[ ], choices as ‹ value ›, info as —.
- Categories kept: Playback, Sources, Audio, Appearance, Lyrics, Keybinds, Advanced.
- One dim description line per option in #settings-desc (inline desc removed from OPTION cell).
- Exactly one row marked: table cursor starts at row 0 on mount.
- Box centred and terminal-sized: 96% wide (max 110), 94% high (max 48), screen aligns centre middle.
- cover_art (auto/on/off) and art_mode (auto/kitty/sixel/blocks/none) in Appearance.
- lyrics_provider (auto/ytmusic/syncedlyrics/lrclib) and word_by_word (on/off) in Lyrics.
- Check: tests.test_settings_step6 OK.

## Final check
- Headless smoke (scripts/smoke_final.py): play 3 songs, skip fast (next), resize 120->80->120,
  open Now Playing (z opens, z closes), Settings, Ctrl+K palette (Esc closes). No escape-code
  text leaks in any widget render.
- Full suite: 501 tests. First run: 2 errors, both in old test_batch_fixes helpers
  (`Span.text`, `Row._value_cells` do not exist in this Textual version). Fixed the test
  helpers only; rerun of test_batch_fixes: 70 OK. No app code changed for those two.
- Dependencies added to pyproject tui extra: pillow, wcwidth, ytmusicapi, syncedlyrics.
- Token scan before push: no addons.json, no token/URL in committed files (checked with grep).

## What works
- Step 1 cover art: LANCZOS exact-size half-blocks, no gradient stripes, hi-res thumbs, tmux rule.
- Step 2 lyrics chain with source label and fake word timing.
- Step 3 Now Playing: ▸ marker, transport row, tint, small viz, z close.
- Step 4 mood chips, one player bar, sidebar highlight, queue thumb slot.
- Step 5 Ctrl+K palette.
- Step 6 settings values/desc/centred box.

## What could not be verified headlessly
- Real kitty/sixel image rendering on your terminal (headless TERM=dumb falls back to blocks).
  textual-image is installed but not wired as a widget; half-blocks are the path used everywhere.
- YouTube timed lyrics live (needs network + a song with MPLYt browse id). LRCLIB live probe passed:
  "Never Gonna Give You Up" returned synced lines at 18.83s etc.
- Real playback audio (mpv) — smoke used FakeEngine only. Playback code paths were not changed.
- Devanagari visual width — wcwidth helper tested with a sample string, not eyeballed.

## Exactly what to look at on your real terminal
1. `bitchord tui` -> Home cards: real covers, not cream/black blocks, no diagonal stripes in placeholders.
2. Play a song, press Enter/z on the player bar: big art left, lyrics right with ▸, tinted background.
3. Settings: every row shows [x]/[ ] or ‹ value ›; one dim line under the table describes the row.
4. Ctrl+K palette: type "vol", Enter runs Volume up; Esc closes.
5. If your terminal is kitty/wezterm/ghostty and art still looks blocky, tell me — that means the
   sixel/kitty widget path needs wiring (currently blocks). If in tmux, blocks are expected.
