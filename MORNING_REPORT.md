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

## Round 2 — real-terminal fixes (2026-12-14)

### Step 0 — doctor (done, evidence below)
- `scripts/doctor.py` prints TERM, TERM_PROGRAM, COLORTERM,
  TEXTUAL_COLOR_SYSTEM, tmux/screen, Textual colour system, cell pixels,
  detected protocol; live-renders quadrant + gradient per method with
  labels; writes `~/.cache/bitchord/doctor.log`.
- `BITCHORD_DEBUG=1` logs per cover: URL, HTTP status, bytes, decode,
  protocol, colour system, exceptions (`art.debug_log`).

Doctor output from a real pty run on this machine (no graphics terminal
in the sandbox pty, so protocol=none -> half-blocks; kitty/sixel live
renders need YOUR terminal):

```
TERM=(not set)
TERM_PROGRAM=(not set)
COLORTERM=(not set)
TEXTUAL_COLOR_SYSTEM=(not set)
inside tmux: no
inside screen: no
stdout is a tty: True
Textual colour system: standard
terminal cell size in pixels: 10x20 (asked the terminal directly)
image protocol detected: none -> half-blocks
live render half-blocks 4-colour quadrant (red, green, blue, yellow): ok
live render half-blocks photo-like gradient: ok
live render bitchord-blocks 4-colour quadrant: ok
live render bitchord-blocks gradient: ok
```

### Step 1 — cover art (wired; headless evidence, real-terminal check below)
- `CoverImage` widget (textual-image TGP/Sixel, half-block fallback)
  wired for player bar, home pick cards and Now Playing. Queue rows
  keep text (screen shows autoplay tag instead of a fake thumb block).
- Order: kitty -> sixel -> blocks. In tmux sixel is skipped (tmux drops
  it when other text touches the cells); kitty survives via passthrough.
- Truecolor forcing: `_ensure_truecolor()` in `run()` sets
  `TEXTUAL_COLOR_SYSTEM=truecolor` only for known truecolor terminals
  (kitty/wezterm/alacritty/ghostty/contour/foot/rio/ptyxis/iTerm/vscode
  programs or terms) when the user has not chosen a system. This was
  the quantisation root cause: `COLORTERM` unset -> Rich falls to
  256/16 colours -> saturated primaries in big blocks.
- Placeholder: smooth radial gradient from the title hash, bright spot
  above the top edge so shade falls monotonically (no sin(x+y), no
  diagonal stripes). Dead sixel stub removed.
- Thumbnails upscaled to =w544-h544, disk-cached by video id.
- Evidence: `tests.test_cover_step1` + `tests.test_art` pass (21 tests);
  screenshot of Home shows real block covers in the player bar and cards
  (headless pty cannot do kitty/sixel — see checklist).

### Step 2 — Home (evidence: /tmp/shot_home.png, looked at)
- Sidebar highlights Home on Home (index 0); Settings row highlighted
  only on Settings (index 5).
- 10 clickable mood chips render in one row; clicking loads that mood.
- Player bar: cover thumbnail left, no empty box, current synced lyric
  line under the progress bar, one status line.
- `JUMP BACK IN` / `RECENTLY PLAYED` headers present; real durations in
  TIME on picks, no fake TIME where unknown.

### Step 3 — Settings (evidence: /tmp/shot_settings.png, looked at)
- Box measured 110x34 on a 140x45 screen (~80% both ways), centred.
- Gapless/Cache ahead/Autoplay render [x]/[ ]; Enter and Space toggle
  every boolean. YouTube Music row shows "on".
- Exactly one row highlighted; single dim description line kept.

### Step 4 — Now Playing (evidence: /tmp/shot_now.png, looked at)
- Real cover left (CoverImage), background tinted from dominant colour,
  active lyric line doubled/bold, window now scrolls one line at a time
  (no 9-line block jumps), visualiser small at bottom.

### Autoplay similar music (root cause + fix)
- Root cause: there was NO end-of-queue hook. `tick()` only advanced a
  finished song and printed "queue finished". Nothing ever asked for
  similar songs, so playback stopped.
- Fix: single hook `_maybe_autoplay()` called from `tick()`; fires when
  <=1 song remains. Source order: (a) `get_watch_playlist(videoId,
  radio=True, limit=25)` skipping current; (b) `get_song_related`;
  (c) search "<artist> songs". Retry once on empty/failure, toast
  "Autoplay: couldn't find similar songs", never raises.
- Appends 10-25, dedupes vs queue + last 50 played (history), tags
  tracks `autoplay=True` and QueueScreen shows an "— Autoplay —"
  separator. Manual queueing reseeds. Repeat-all/repeat-one and the
  Settings toggle turn it off. Prefetch via the existing cache-ahead.
- Config: `autoplay: on` default in store.DEFAULTS; Settings Playback
  toggle; palette "Toggle autoplay".
- Evidence: `tests/test_autoplay.py` (fake ytmusicapi): triggers at 1
  remaining, dedupes, respects toggle/repeat, empty/failed handled,
  headless smoke queues and plays. All 6 pass.

### Saturation root cause (Step 1 colour finding)
`COLORTERM` unset + a truecolor terminal -> Rich/Textual default to 256
colours -> covers collapse to a few saturated primaries. Fixed by
forcing truecolor for known truecolor terminals (see above).

## What to check on YOUR real terminal
1. Run `./.venv/bin/python scripts/doctor.py` in your terminal. Confirm
   it prints your real TERM/TERM_PROGRAM/COLORTERM, cell size, and
   kitty or sixel if your terminal supports it. The labelled kitty and
   sixel test images must appear (not just half-blocks).
2. `BITCHORD_DEBUG=1 bitchord tui`, play a song with real cover art.
   Colours must look photographic on home cards, the player bar and
   Now Playing (not red/black/cream blocks). Check
   `~/.cache/bitchord/doctor.log` for per-cover URL/status/bytes/decode.
3. Now Playing: no diagonal stripes; cover left, tinted background,
   big active lyric line, smooth scroll, small visualiser at bottom.
4. Home: sidebar highlights Home; mood chips visible and clickable;
   player bar shows cover + current lyric line under progress; headers
   and real TIME values.
5. Settings (`,`, open from sidebar): box centred ~80%, Gapless/Cache
   ahead/Autoplay show [x]/[ ], Space and Enter toggle, YouTube Music
   shows "on", exactly one row highlighted.
6. Autoplay: play one song with an empty queue (autoplay on). More
   songs must queue with an "— Autoplay —" separator in Queue (Shift+Q)
   and keep playing. Toggle it off in Settings; repeat-on must stop it.
7. Resize the terminal and open Settings/palette over covers: images
   must redraw cleanly, no leftovers.

## Round 3 — NEXT_TASK.md fixes (2026-12-14)

This round supersedes the old Step 3 Now Playing notes above. Per the
user's instruction no tests, screenshots or live playback were run in
this session; everything below was verified by reading the code and by
static import/compile checks only.

### Item 1 — covers are never empty
- Root cause of the gray Home boxes: `CoverImage` was a `Static`, and the
  kitty/sixel image widget was mounted as its child. A `Static` is not a
  container, so the child was never laid out and the slot stayed empty.
- Fix: `CoverImage` is now a `Vertical` with an inner `Static` for the
  half-blocks ("cover-blocks"). A real image is mounted as a sibling of
  the blocks; the blocks are hidden while the image is up.
- Fallback rules: real image (kitty/sixel) -> half-blocks from the bytes
  -> smooth title-hash gradient. An empty slot, or a picture that renders
  nothing, falls through to the gradient. While a Home card loads it
  shows the gradient immediately, then swaps to the picture.
- `BITCHORD_ART=kitty|sixel|blocks|none` now wins over Settings >
  Appearance > Art mode for one run, and is never saved. Settings still
  has `art_mode` (auto/kitty/sixel/blocks/none) and `cover_art` on/off.
- Cell size: the terminal probe result is kept, and an unanswered query
  uses 10x20 px instead of a zero/unknown size.
- `BITCHORD_DEBUG=1` logs the probe (protocol, cell, tmux, colours), every
  cover (mode, widget cell size, byte count, decode result, status
  image/blocks/gradient) and Now Playing's cover/lyrics box sizes.

### Item 2 — Now Playing rebuilt with fixed rows
- Layout is one fixed stack: top area (cover + title + artist on the
  left, lyrics + source on the right), then progress-with-knob, transport,
  small visualiser, hint. Nothing is absolutely positioned and no row
  shares space with another.
- The cover fills exactly its 30-cell left column; the lyrics pane gets
  the rest. Both are sized from their real widget boxes after layout and
  on resize.
- The cover is cleared/disposed on screen change so no image is left on
  the terminal. The old full-screen "hazy" background is gone; only the
  box gets the dark tint from the cover's dominant colour.
- Lyrics: current line bright, bold, `▸` marker; past lines full and dim;
  future lines very dim or hidden. Each row is padded to the pane width so
  text cannot reflow. Source label is right-aligned at the bottom of the
  lyrics column.
- The old `Text.append(..., no_wrap=..., overflow=...)` call was a Rich
  API error (swallowed by the surrounding try, which froze the title,
  artist, progress and visualiser). Removed; those rows now update.

### Item 3 — Settings > Keybinds cursor
- Info rows are dim and excluded from keyboard navigation, page up/down
  and mouse clicks (`_SettingsTable.skip_rows` + a `move_cursor` guard).
- The screen opens on the first real keybind row, not the hint/reset rows.

### Item 4 — Queue cover thumbnails
- Replaced the `DataTable` queue with `QueueRow` widgets in a
  `VerticalScroll`: each row has the same `CoverImage` widget and the same
  fallback rules as the rest of the app. The current row shows `▶`, real
  durations only, and autoplay rows keep the "— Autoplay —" separator and
  tag. Enter plays the focused row; up/down move the cursor.

### Item 5 — autoplay re-check
- Verified the existing end-of-queue hook (fires at <=1 remaining):
  radio -> related -> artist search, dedupe against the queue and the last
  50 played, `autoplay=True` tagging, the Settings toggle, palette entry,
  and repeat/repeat-one disabling it. No change was needed here.

### Lyrics — typewriter style
- `lyrics.py`: `graphemes()` splits with `regex` `\X` when available and a
  Unicode-category fallback otherwise; virama conjuncts and Matras are
  merged so Devanagari types whole (e.g. `क्षत्रिय` -> `क्ष · त्रि · य`),
  Hangul jamo sequences and ZWJ/VS emoji stay whole. `typing_duration`,
  `ease`, `reveal_count` and `typewriter_state` compute the shown length
  from the playback position every frame: no typing timer, so seeking and
  pausing show the correct state. Enhanced LRC word times type each word
  in its own window. No word highlighting.
- `tui.py`: fixed-row lyrics pane with wrap-before-typing, padding by
  wcwidth, `▌` cursor at 2 Hz while typing, soft blink on the finished
  line, `♪` for instrumental gaps. Styles: typewriter / fade-in / static.
  The Now Playing timer runs at 30 fps only while a line is typing and
  while playing, otherwise 10 fps.
- Settings > Lyrics: "Lyrics style", "Typing speed" (auto/faster/slower),
  "Show upcoming lines". Palette: "Cycle lyrics style".
- The player-bar lyric line uses the same style helpers.

### Tests and report
- Added `tests/test_round3.py` (graphemes, typing bounds, word windows,
  env art override, settings rows/start row).
- Updated `tests/test_now_playing.py` to read the inner half-block widget
  and the flexible cover height, and `tests/test_settings_step6.py` for the
  new Lyrics rows (word_by_word is gone).
- Per instruction the suite was not run. Run `pytest` yourself.

### What to check on your real terminal
1. Home cards and Queue (Shift+Q): every card/row shows art (or the title
   gradient), never a gray box. Try `BITCHORD_ART=blocks`, `=kitty`,
   `=sixel`, and Settings > Appearance > Art mode.
2. Now Playing at 120x35 and 80x24: cover in its left box, title/artist/
   progress/transport/visualiser/hint on separate rows, no overlap, no
   glitch fragments at the right edge, no haze behind the screen.
3. Play a song with synced lyrics: typewriter reveals from the playback
   position; seeking/pausing is correct; `▌` while typing; `▸` on the
   current line; source label bottom-right. Check a Devanagari song and a
   wrapped long line at 80 columns.
4. Settings > Keybinds opens on the first keybind; arrows/page keys never
   stop on the dim info rows.
5. Settings > Lyrics: cycle style/speed and toggle upcoming lines; palette
   Ctrl+K -> "Cycle lyrics style".
6. Autoplay still appends tagged songs when one is left, and stops with
   the toggle/repeat.

### Round 3 follow-up fixes (same day, after the commit above)

Found by re-reading the Round 3 code; still no tests run, per instruction.

- `LyricsScreen` and `SleepScreen` still used tuple-form `BINDINGS`;
  converted to `Binding(...)` like every other screen.
- Cover sizing: `CoverImage.on_resize` re-rendered at the cols/rows from
  the last `set_cover` call, so a resized widget drew its image at the
  old size. It now syncs cols/rows from the real widget size first.
  Queue thumbnails were drawn at 6x2 inside an 8x3 box; now 8x3.
- Per-track cover fetching: Now Playing reset its fetched-video guard on
  completion, so a failed/empty fetch restarted on every resize; the
  guard now sticks per video. Home pick cards no longer spawn a fetch
  worker when the art is already cached, duplicate videos get one card,
  and queue rows only fetch when the track has a thumbnail.
- Graphemes: Devanagari conjuncts written with ZWJ after the virama
  (e.g. क्‍ष) split in two, because the join check looked for a virama at
  the very end of the previous cluster. The check now ignores a trailing
  ZWJ, never merges across whitespace, and also covers the Myanmar and
  Khmer linkers.
- The finished-line dimming in the lyrics pane is now typewriter-only
  (it also fired in static style).
