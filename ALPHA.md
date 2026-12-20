# BitChord CLI — alpha

A terminal music player inspired by the BitChord app: YouTube Music, a queue,
lyrics and themes, in one full-screen view.

This is an alpha. It plays music, but parts are rough. Nothing here is a promise
that a feature works on your machine: see **What I checked**.

![BitChord CLI screen](docs/alpha-screen.png)

## What you need

* Python 3.10 or newer
* `mpv` — makes the sound
* `yt-dlp` — gives mpv the audio stream
* `textual` and `rich` — only for the full-screen view (`bitchord tui`)

On CachyOS / Arch:

```sh
sudo pacman -S mpv yt-dlp
```

## Build and run

From this folder:

```sh
uv venv .venv                                  # once
uv pip install --python .venv/bin/python -e ".[tui]"
.venv/bin/bitchord tui
```

Without uv:

```sh
python3 -m venv .venv
.venv/bin/pip install -e ".[tui]"
.venv/bin/bitchord tui
```

The old command-line commands still work and need no extra packages:

```sh
PYTHONPATH=src python3 -m bitchord search "daft punk"
PYTHONPATH=src python3 -m bitchord play 1
```

## Keys in `bitchord tui`

| Key | Action |
| :--- | :--- |
| `/` | Jump to the search box |
| `enter` | In the box: search. In the list: play the song |
| `space` | Pause or resume |
| `]` / `[` | Next / previous song |
| `shift+→` / `shift+←` or `>` / `<` | Seek forward / back 10 seconds |
| `+` / `-` | Volume up / down |
| `e` | Equalizer preset: flat, bass, vocal, loud |
| `t` | Sleep timer: 15, 30, 45 or 60 minutes, or stop it |
| `s` | Upgrade on or off for this session (YouTube only when off) |
| `u` | Accept a waiting upgrade (`upgrade ask`) |
| `a` | Add the selected song to the queue |
| `q` | Back to the home page |
| `shift+q` | Show the queue (`enter` jumps to a song) |
| `z` | Lyrics for the current song |
| `r` | Repeat on or off |
| `,` | Next theme |
| `esc` | Back to the home page, clear the box, or close an overlay |
| `ctrl+q` | Quit |

## Themes

Four palettes ship with the alpha, and `,` cycles them:

* `bitchord-ink` — ink blue with a violet accent (default)
* `bitchord-black` — pure black for OLED screens
* `bitchord-ember` — warm dark brown with amber
* `bitchord-daylight` — light background with dark text

## What works

* Home page first: a search box with the cursor, recently played songs, a "Made
  for you" list from the YouTube Music home page when it gives one, and a key
  hint line. With no history it shows one line and nothing breaks.
* Search YouTube Music with the Songs filter by default. Each result keeps title,
  artist(s), album, duration, thumbnail and video id. The Album column shows `-`
  when a song has no album. Results are saved for the next start.
* Five filter tabs above the results: Songs, Videos, Albums, Artists, Playlists.
  `←` `→` or the number keys switch; Albums, Artists and Playlists are for
  browsing and do not start playback. Podcast episodes are not shown.
* Play a song in the terminal. The queue moves on by itself when a song ends.
* Pause, skip, seek, volume, repeat.
* Queue overlay with jump-to-song.
* Lyrics from LRCLIB in an overlay.
* Four themes.
* Sleep timer from `--sleep MINUTES` or the `t` key, with time left in the bar and
  a 4-second fade before the stop.
* Equalizer presets on mpv's `equalizer` filter, saved as `eq` in the config.
* `bitchord status --line` for a bash, zsh or tmux status line.
* Addons are a quality upgrade only. YouTube Music is the source for search and
  for the first play, with or without an addon. In the background the app asks
  each addon in order for the same song, matches title, artist and duration, and
  swaps to the first lossless stream at the same position, volume and pause
  state. A slow or dead addon never stops the song.
* `bitchord addon add <url>` saves an addon, `addon use` tries it first,
  `addon order` sets the order, and `addon set <name> quality hires` changes its
  settings. The token is masked everywhere except the config file.
* Two addon URL shapes work: a token path (`.../<token>`), and a mode path
  (`.../<mode>/manifest.json?sources=tidal`).
* Two stream shapes work: one audio file (mpv plays it and the cache saves it),
  and a DASH `.mpd` manifest (mpv streams it; the cache keeps the url and its
  expiry and asks again when it is old).
* Addon streams play in mpv with the same pause and seek as YouTube Music, and
  the player bar shows the real quality, such as `flac 16/44`, `flac 24/48`,
  `HiRes 24/96` or `hi res lossless`.
* Addon ids with a colon (`tidal:29722847`) work through search, play and cache.
* The `upgrade` setting is `on` (default), `off` or `ask`. `s` changes it for the
  session. `search --no-upgrade`, `tui --no-upgrade` and `download --addon`
  cover the other cases.
* The tagline and the bar say `YouTube`, then `YouTube + <addon>` after a swap.
* Offline cache in `~/.cache/bitchord/audio`: each song is saved on first play,
  played from disk next time, and the player bar shows `[cached]`.
* `bitchord cache list`, `bitchord cache clear` (asks first) and
  `bitchord download --cache`. The limit is `cache_mb`, 500 by default.
* Every old command: `search`, `play`, `player`, `lyrics`, `download`, `history`,
  `config`.

## What I checked

Checked on this machine (CachyOS, mpv 0.42.0, yt-dlp 2026.12.06):

* 166 unit tests pass. They cover the Songs filter and the other kinds, album
  and thumbnail fields, browse rows, tab switching, the sleep countdown, the fade, preset saving,
  the status line, the cache path, the size limit, the eviction order, and the
  addon protocol against a small fake server (manifest, search, stream, quality,
  token masking, private file mode, DASH answers, colon ids, stream expiry), plus
  the upgrade: YouTube first, slow addon does not block, failed addon leaves
  YouTube, the swap keeps position and pause, a skip cancels the request,
  `upgrade off` never asks, and the bar text before and after. Headless screen
  tests cover the home page with and without history, search, play, pause, next,
  previous, seek, queue, theme, equalizer, sleep and the `[cached]` marker.
* A real session in a pseudo-terminal with real keys: typed a search, pressed
  enter on a result, and the song played (mpv reported 6:10 duration).
* A real search plus real mpv playback through the new player code: mpv reported
  position 1.7s of a 238s song, then shut down cleanly. Output was muted
  (`--ao=null`) for that check.
* The equalizer in real mpv: mpv listed the four `equalizer` bands for bass, the
  vocal preset replaced them, and flat cleared the chain.
* `bitchord status --line` during that live session printed one line, exit 0:
  `♫ Nile Rodgers, Pharrell & Daft Punk - Get Lucky ... 0:00/6:10`.
* The cache with real files: `download --cache` saved 5.9 MB, `cache list`
  showed it, and an empty cache filled itself during the first play. The second
  play made mpv open the file in `~/.cache/bitchord/audio` (mpv reported that
  path, 0.9s into the song).
* A real upgrade with the first addon: YouTube started (slow on this network, 10
  to 14 seconds to first sound), the addon answered `flac 16/44`, the swap kept
  the position (2.1s to 2.1s) and the bar then said `YouTube + NullBeat · Max
  (Auto)`. The swap call took about 1.4s. mpv then needed about 5 seconds to
  refill the new stream before the position moved again.
* The first addon, for real: search returned tracks, the stream answer gave a
  FLAC url, mpv played it (seek worked), the bar label was `flac 16/44`, and a
  38.7 MB FLAC went into the cache as `NullBeat___Max__Auto___1550546.flac`.
* The second addon, for real: search returned Tidal tracks, the stream answer was
  DASH (`manifest: dash`), mpv streamed the `.mpd` file (2.1s, seek +20 reached
  22.8s), the bar label was `hi res lossless`, and the cache kept the url with an
  expiry of about 20 minutes and no plain file. The id `tidal:29722847` stayed
  whole.
* Both tokens stayed out of the cache index, the file names and the project.
* The screen render in this file was made headless with sample songs, not from
  a live session.

**Not checked:**

* I could not open the screen in a real terminal window here, so the live
  colours, mouse feel and redraw smoothness are unseen. Compare them with the
  picture above.
* Audio through your speakers from inside `bitchord tui`. Older blocking playback
  did play sound earlier.
* Windows and macOS.
* Small terminals below about 80×24.

## Known bugs and limits

* Search ranking is plain: a remix can come first for a remix-free query.
* No sign-in, so no liked songs, personal mixes or library.
* No cover art in the terminal; the player bar shows text only.
* A song that ends while the queue is empty leaves "queue finished" in the hint row.
* Lyrics are plain text; they do not scroll with the music.
* `a` and `r` are not in the hint row, to keep it on one line.
* The sleep fade always takes about 4 seconds, whatever the volume.
* The equalizer has four fixed presets and no sliders. A preset applies to the
  running song at once.
* `bitchord status` only knows the song while `bitchord tui` runs. The line goes
  quiet 15 seconds after the app closes, or at once on a clean close.
* The status line can be long for long titles. Cut it in your prompt if needed.
* Search needs the network. On a flight, only saved songs work.
* The cache keeps the raw audio file (`webm` or `m4a`). It does not convert.
* A song bigger than `cache_mb` stays only while it plays. A `download --cache`
  of such a song is removed at once and reports an error.
* The cache has no expiry date and no checksum. `cache clear` is the only reset.
* An addon needs its service to be reachable. With no network you get YouTube
  Music, or the songs already saved in the cache.
* The addon token is stored as plain text in `~/.config/bitchord/addons.json`,
  with mode 600 (only you can read it). Anyone who can read that file can use
  the token.
* `addons.catalog()` reads the addon catalogue, but no screen shows it yet.
* An addon song is downloaded a second time to fill the cache, so a 40 MB FLAC
  uses that much extra bandwidth once.
* `addon add` trusts the manifest it reads. A wrong path that answers the HTML
  landing page is refused, but a hostile service is still a risk.
* A DASH song is not saved for a flight. Only its url is kept, and that url dies.
  A direct-file addon saves a real file, like YouTube songs.
* The addon client sends a browser user agent. One addon refused the name
  "bitchord" with `UA_BLOCKED`.
* `addon show`, `use`, `set` and `remove` also accept part of a name, such as
  `Unified`.
* The swap keeps the position, but the new stream needs a moment to buffer. On
  this network the audio gap was about 1.4 seconds, and up to about 5 seconds
  before the position moved again. A DASH stream may differ.
* Match is by title, artist and duration. YouTube search gives no ISRC, so ISRC
  matching is not done yet.
* The home page on this account offers playlists, not songs. BitChord opens the
  first home playlist and lists its songs; the heading shows its name.
* The search box has the cursor on the home page. Single-key shortcuts work after
  `esc` or when a list has the cursor.

## Next steps

1. Cover art as block art or a sixel/kitty image, like the reference app.
2. Synced lyrics that follow the song position.
3. Better search: filter songs, albums and artists, and rank official uploads first.
4. A small settings screen (`bitchord tui ,` is a theme cycle only for now).
5. A Spotify source. The code has one seam for it: `search_fn` in `BitChordApp`
   and the `Track` model. A plan is not written yet.

## Credits

Features and layout take inspiration from
[LastWave-CLI](https://github.com/Clash-Projects/LastWave-CLI) (GPL-3.0) and the
[BitChord](https://github.com/kushagrasinghx/BitChord) Android app (GPL-3.0). No
code is copied from either project; both are read for behaviour and layout only.

Licence: GPL-3.0. Not affiliated with YouTube or Google.
