# bitchord-cli

**BitChord for the terminal.** Search YouTube Music and play it, without a browser.

This is a CLI port of [BitChord](https://github.com/kushagrasinghx/BitChord), the
open-source YouTube Music client. It keeps the core flow of the app — search,
pick a song, play the audio stream, keep a queue, show lyrics, save for offline —
and drops the graphical parts.

Python 3.10+, no Python packages for the command-line commands, GPL-3.0. The
full-screen view needs `textual` and `rich`.

## What you need

* `mpv` — plays the audio
* `yt-dlp` — resolves the YouTube Music stream (mpv uses it automatically)

```sh
# Debian / Ubuntu
sudo apt install mpv yt-dlp
```

## Install

```sh
uv tool install .        # or: pipx install .
bitchord --help
```

Or run it from the source tree:

```sh
PYTHONPATH=src python3 -m bitchord search "daft punk"
```

Search uses the YouTube Music search endpoint with the **Songs** filter on by
default. Every result keeps its title, artist, album, duration, thumbnail and
video id, so the Album column is filled and the addons get clean metadata. The
other filters are one key away: Videos, Albums, Artists and Playlists. Podcast
episodes never appear unless a tab for them is added.

## Full-screen player (alpha)

The `tui` command opens a full-screen view. It starts on a home page: a search
box that is ready to type, recently played songs, a "Made for you" list from the
YouTube Music home page, and a key hint line. It needs two extra packages.

```sh
uv venv .venv
uv pip install --python .venv/bin/python -e ".[tui]"
.venv/bin/bitchord tui
```

| Key | Action |
| :--- | :--- |
| `/` | Search box |
| `enter` | Search, or play the selected song |
| `esc` | Back to the home page (or clear the box) |
| `←` `→` or `1`–`5` | Filter tab: Songs, Videos, Albums, Artists, Playlists |
| `q` | Back to the home page |
| `shift+q` | Queue |
| `s` | Upgrade on or off for this session |
| `u` | Accept a waiting upgrade (`upgrade ask`) |
| `space` | Pause / resume |
| `]` `[` | Next / previous |
| `shift+→` `shift+←` or `>` `<` | Seek 10 seconds |
| `+` `-` | Volume |
| `e` | Equalizer preset: flat, bass, vocal, loud |
| `t` | Sleep timer: 15, 30, 45 or 60 minutes, or stop it |
| `a` | Add to queue |
| `q` | Queue |
| `z` | Lyrics |
| `r` | Repeat |
| `,` | Theme |
| `ctrl+q` | Quit |

Start with a timer already running:

```sh
.venv/bin/bitchord tui --sleep 30
```

See [ALPHA.md](ALPHA.md) for what is checked and what is still rough.

### Sleep timer

`bitchord tui --sleep 30` stops playback after 30 minutes. Inside the app, press
`t` to pick 15, 30, 45 or 60 minutes, or to stop the timer. The player bar shows
the time left. When the timer ends, the volume goes down over about 4 seconds,
then playback stops and the volume goes back to where it was.

### Equalizer

Press `e` to cycle the sound presets: **flat**, **bass**, **vocal**, **loud**.
The preset uses mpv's `equalizer` audio filter. The app saves your choice as `eq`
in the config file, so the same preset comes back next time.

```sh
bitchord config set eq=vocal
```

### Addons (lossless audio)

An addon is a small web service that offers better audio for a song, for example
lossless FLAC from Tidal. YouTube Music is always the source: search and the
first play come from YouTube. The addon is only a quality upgrade for the song
that is already playing. The addon URL ends with a private token. BitChord keeps
the token in
`~/.config/bitchord/addons.json` (readable only by you) and shows it as
`host/MDll…` everywhere else.

```sh
bitchord addon add "https://your-addon-host/your-private-token"
bitchord addon list
bitchord addon show "NullBeat · Max (Auto)"
bitchord addon use "NullBeat · Max (Auto)"     # try this addon first
bitchord addon order "Unified" 2                # set the try order
bitchord addon set "NullBeat · Max (Auto)" quality hires
bitchord addon set "NullBeat · Max (Auto)" atmos true
bitchord addon remove "NullBeat · Max (Auto)"
```

Two URL shapes work. `.../<token>` (a token path) stays as it is.
`.../<mode>/manifest.json?sources=tidal` loses `manifest.json`, but keeps the
mode folder and the query.

Settings come from the addon's own manifest. A `quality` setting becomes
`?quality=hires`. A boolean `atmos` becomes `?atmos=true`. A codec setting such
as `atmos_codec` becomes `?atmos=auto` unless it is `off`.

Some addons send a DASH stream: an `.mpd` playlist, not one audio file. BitChord
gives that url to mpv and lets mpv stream it, so seeking still works. Such a song
cannot be saved as one file. The cache keeps its url and expiry instead, and asks
the addon for a fresh url when the old one is about to die. `download --cache`
says so and does not try. Addons that send one audio file still save a normal
file, like YouTube songs.

### Quality upgrade

A song always starts on YouTube Music. In the background BitChord asks each saved
addon, in order, for the same song. It matches the title, the artist and the
duration (within 3 seconds). The first lossless answer replaces the stream,
without a stop: the same position, volume and pause state. The bar shows
`upgrading…` and then the new quality, for example `flac 16/44`. The tagline says
`YouTube` and becomes `YouTube + NullBeat · Max (Auto)` after the swap. If no
addon answers, answers slowly, or gives nothing better, you hear no error and the
song keeps playing from YouTube.

The `upgrade` setting controls this: `on` (default), `off` (YouTube only) or
`ask` (the bar shows `upgrade ready · u`; press `u`). In the app, `s` turns it on
or off for the session.

```sh
bitchord config set upgrade=off
bitchord search "daft punk" --no-upgrade     # plain YouTube for these results
bitchord tui --no-upgrade                    # start with upgrades off
bitchord download "daft punk"                # YouTube audio, the best one
bitchord download "daft punk" --addon        # the addon file instead
```

When an addon is slow or down, BitChord prints one line and plays the same song
from YouTube Music. Addon songs also go into the offline cache, like YouTube
songs.

### Offline cache

The app saves each song to `~/.cache/bitchord/audio` the first time it plays,
then plays the saved file next time, so a repeat play needs no network. Songs
play while they save, so nothing waits. The player bar shows `[cached]` when the
current song comes from disk.

```sh
bitchord config set cache_mb=500        # size limit in MB; 0 turns the cache off
bitchord cache list                     # what is saved, with sizes
bitchord cache clear                    # asks before it removes anything
bitchord download "get lucky" --cache   # save on purpose, before a flight
```

When the folder is over the limit, the least recently played songs go first. The
song that is playing is never removed.

Search still needs the network. With no connection, play the songs you saved.

### Now playing in your prompt

`bitchord status --line` prints one short line, and prints nothing when no song
plays. The `bitchord tui` app keeps the player state fresh while it runs.

```text
♫ Daft Punk - Get Lucky 1:24/6:09
```

bash, in `~/.bashrc` (use the full path to `bitchord` if it is not on PATH):

```bash
PS1='$(bitchord status --line) \w \$ '
```

zsh, in `~/.zshrc`:

```zsh
PROMPT='$(bitchord status --line) %~ $ '
```

tmux, in `~/.tmux.conf`:

```tmux
set -g status-right '#(bitchord status --line)'
```

State older than 15 seconds is ignored, so the line goes away when the app
stops. Change that limit with `--max-age`.

## Use

```sh
bitchord search "instant crush"        # YouTube Music Songs, saved for later
bitchord search "instant crush" --kind videos   # another filter tab
bitchord play 1                        # play result 1
bitchord play "daft punk instant crush"  # search and play the best match
bitchord player "daft punk"            # 20 results as a queue, with controls
bitchord player --last                 # reuse the last search
bitchord lyrics "instant crush"        # lyrics from LRCLIB
bitchord download 1                    # save to ~/Music/BitChord
bitchord history                       # what you played
bitchord config set volume=80
bitchord config set mpv_args=--audio-device=pipewire   # extra flags for mpv
```

A link such as `https://music.youtube.com/watch?v=...` works everywhere a
search does.

Inside `bitchord player`:

```
pause            pause or resume
next | prev      change song
seek +10         jump seconds (seek 90 jumps to 1:30)
vol 70           volume, 0-130
play <query>     add and play now
add <query>      add to the queue
queue            show the queue
lyrics           lyrics for this song
shuffle          shuffle
repeat           toggle repeat
quit             leave
```

## Where things are kept

* settings: `~/.config/bitchord/config.json`
* history and the last search: `~/.local/share/bitchord/`
* saved audio for offline play: `~/.cache/bitchord/audio`
* downloads: `~/Music/BitChord` (change with `bitchord config set download_dir`)

## Not ported

The CLI has no sign-in. It plays the public YouTube Music catalogue, so your
liked songs, personal mixes and library need the Android app or the desktop
build. Also absent: local file playback, crossfade and automix, Discord Rich
Presence, Last.fm scrobbling, Listen Together, and the animated UI.

## Tests

```sh
PYTHONPATH=src python3 -m unittest discover -s tests -v
```

## License

GPL-3.0, like BitChord. Not affiliated with YouTube or Google.
