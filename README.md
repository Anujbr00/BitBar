<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/wordmark-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="assets/wordmark-light.svg">
    <img src="assets/wordmark-dark.svg" alt="BitBar" width="360">
  </picture>
</p>

<p align="center">
  <strong>Music without the app.</strong><br>
  Keyboard-first YouTube Music for Linux/Wayland and Windows 10/11.
</p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="#keys">Keys</a> ·
  <a href="#bar">Bar</a> ·
  <a href="docs/shell-integration.md">Shell integration</a>
</p>

<p align="center">
  <a href="https://github.com/Anujbr00/BitBar/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/Anujbr00/BitBar/ci.yml?branch=main&style=flat-square&label=CI"></a>
  <a href="LICENSE"><img alt="GPL-3.0" src="https://img.shields.io/badge/license-GPL--3.0-8B8E94?style=flat-square"></a>
  <a href="https://www.rust-lang.org/"><img alt="Rust" src="https://img.shields.io/badge/rust-stable-CE422B?style=flat-square&logo=rust&logoColor=white"></a>
  <a href="https://wayland.freedesktop.org/"><img alt="Wayland" src="https://img.shields.io/badge/Wayland-native-2D7D46?style=flat-square&logo=wayland&logoColor=white"></a>
  <img alt="No telemetry" src="https://img.shields.io/badge/telemetry-none-6D7077?style=flat-square">
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/hero-dark.png">
    <source media="(prefers-color-scheme: light)" srcset="assets/hero-light.png">
    <img src="assets/hero-dark.png" alt="BitBar search popup, mini-player, and bar line" width="100%">
  </picture>
</p>

## Music without the app

You shouldn't have to open a heavyweight app, find a tab, or switch windows just to change a song.

BitBar is a small Rust player that lives where you already are. One keybind opens a fast keyboard search. The bar shows what is playing. The mini-player handles the rest. Close the popup and the music keeps going.

No Electron. No webview. No full-screen app to manage.

## What it does

| Surface | What it gives you | Open it with |
| :--- | :--- | :--- |
| **Search popup** | Type a song, artist, or album (`Tab` accepts ghost completion). Play with `Enter`, play next with `Shift+Enter`, act with `Ctrl+K`, install updates inline with `Ctrl+Enter`. | `bitbar popup` |
| **Bar line** | One now-playing line for Waybar, Polybar, Quickshell, i3blocks, tmux, or any command bar. Silent when idle. | `bitbar bar` |
| **Mini-player** | Spinning disc art, transport, scrub/volume, Queue (`Q`), Playlists with one-click `+` & `New playlist` (`L`), 5-stage Audio Pipeline (`P`), and Autoplay toggle (`A`). | `bitbar mini` |
| **MPRIS** | Media keys, `playerctl`, desktop media controls, and native bar widgets. Player name: `bitbar`. | automatic |

BitBar is built for the small, frequent moments: skip a track while you are reading, queue something without losing focus, or check what is playing without opening anything.

## Install

### One line (Linux/Wayland)

```sh
curl -fsSL https://raw.githubusercontent.com/Anujbr00/BitBar/main/install.sh | sh
```

> **Prebuilt requirements:** Linux x86_64 with glibc 2.39+ and the `libasound` and `libxkbcommon` runtime libraries. The installer checks that the binary runs; on older systems it falls back to a source build.

### One line (Windows 10/11)

```powershell
irm https://raw.githubusercontent.com/Anujbr00/BitBar/main/install.ps1 | iex
```

`install.ps1` downloads `bitbar-windows-x86_64.exe`, verifies `SHA256SUMS`, installs to `%LOCALAPPDATA%\Programs\BitBar\bitbar.exe`, adds it to your user `PATH`, registers Start Menu shortcuts, and starts the system tray host (`Alt+M` opens search, left-clicking the tray icon toggles the mini-player). Pass `-FromSource .` inside a checkout to build locally with MSVC Rust.

### From a checkout

```sh
git clone https://github.com/Anujbr00/BitBar.git
cd BitBar
sh install.sh                  # fast prebuilt install
sh install.sh --from-source .  # build this checkout locally
```

The installer installs `~/.local/bin/bitbar`, keeps an existing `bitchord-spotlight` binding working, and adds a global keybind on Hyprland, KDE Plasma, or Sway when the chosen chord (`Super+M` by default) is free — or prompts for another chord if it is taken. On other shells, it prints a setup command for your selected chord. It does not use `sudo`, edit bar configuration, or start a service.

### Manual build

You need a Rust toolchain, `pkg-config`, and the ALSA and libxkbcommon development libraries. On Debian/Ubuntu:

```sh
sudo apt install build-essential pkg-config libasound2-dev libxkbcommon-dev
```

On Arch:

```sh
sudo pacman -S base-devel pkgconf alsa-lib libxkbcommon
```

Then:

```sh
cargo build --release --locked
install -Dm755 target/release/bitbar ~/.local/bin/bitbar
bitbar --version
bitbar doctor
```

`doctor` checks the daemon, the Wayland globals used by the native surfaces, and optional tools. It does not play or download anything.

## Bind one key

On **Hyprland** (`hyprland.conf` or Lua/Ryoku `user.lua`), **KDE Plasma**, and **Sway**, `install.sh` checks whether `Super+M` (or `--keybind CHORD`) is free, adds the binding automatically if it is, and asks you to pick another keybind if it is taken.

On other shells and compositors, the installer prints a setup command tailored to the keybind you choose at install time.

Manual examples (if you passed `--no-keybind` or want to edit it yourself):

For Hyprland (`hyprland.conf`):

```ini
bind = SUPER, M, exec, $HOME/.local/bin/bitbar popup
```

For a Lua-based Hyprland/Ryoku config (`~/.config/hypr/user.lua`):

```lua
hl.bind("SUPER + M", hl.dsp.exec_cmd("$HOME/.local/bin/bitbar popup"))
```

For KDE Plasma (System Settings → Keyboard → Shortcuts, or Plasma 6 `kwriteconfig6`), bind `Meta+M` to `~/.local/bin/bitbar popup`.

For Sway:

```ini
bindsym $mod+m exec ~/.local/bin/bitbar popup
```

Then reload your compositor (`hyprctl reload` on Hyprland).

Then try it:

```sh
bitbar popup    # search, play, queue
bitbar bar      # one line in your bar
bitbar mini     # floating controls
```

## Keys

### Search popup

| Key | Action |
| :--- | :--- |
| Type | Search YouTube Music |
| `Tab` | Accept ghost autocomplete suggestion |
| `↑` / `↓` | Move through results |
| `Enter` | Play the selected result |
| `Shift+Enter` | Play next (insert right after the current track) |
| `Ctrl+K` | Open the track actions menu (Play now / Play next / Add to queue / Add to playlist) |
| `Ctrl+Enter` | Install or restart when the update strip is shown |
| `/` | Open the command palette from an empty search |
| `Ctrl+A` | Clear the search |
| `Esc` | Back (close the actions menu, help, or grid / clear the query), then close the popup |

Clicking a result plays it. `Shift+click` plays it next. With the actions menu open, `Q` adds to queue and `P` adds to a playlist.

### Mini-player

| Key | Action |
| :--- | :--- |
| `Space` | Play / pause |
| `←` / `→` | Previous / next track |
| `↑` / `↓` | Volume up / down |
| `A` | Toggle autoplay |
| `Esc` | Close the mini-player |

The transport, waveform seek bar, up-next rows, and pinned playlist pills are clickable.

The progress bar, volume bar, transport buttons, drawer tabs, up-next rows, and playlist play / `+` / `New playlist` buttons are clickable.

### Command palette

Open it with `/` from an empty search.

| Command | What it opens |
| :--- | :--- |
| `/settings` | Playback and interface settings |
| `/theme` | Dark, warm light, or translucent Liquid Glass |
| `/quality` | Audio quality |
| `/eq` | Five-band equalizer with presets and custom gains |
| `/playlist` | Local playlists and YouTube Music account playlists |
| `/addons` | Optional stream add-ons |
| `/login` | Optional YouTube Music sign-in |
| `/scrobble` | Resonance scrobbling & now playing |

Inside a settings page, use `↑`/`↓` and `Enter`, type a slash command to filter, or press `Esc` to go back. In the EQ, use `←`/`→` for presets, `Tab` to select a band, and `↑`/`↓` to edit it.

## The bar

`bitbar bar` prints one line and exits. It never starts a daemon, never prints credentials, and prints nothing when no track is loaded.

```sh
bitbar bar
# ▶ Night Drive — Aster

bitbar bar --progress
# ▶ Night Drive — Aster ████░░░░░░ 1:12/3:48

bitbar bar --follow --format json
# Stream bar updates over the daemon socket without 1s polling

bitbar bar --format json
# Waybar custom module / generic JSON

bitbar bar --format pango
# Pango markup for i3blocks, lemonbar -p, and similar bars
```

Options: `--follow`, `--format plain|json|pango`, `--icons unicode|nerd|ascii|none`, `--progress`, and `--always`.

A minimal Waybar module:

```json
"custom/bitbar": {
  "exec": "$HOME/.local/bin/bitbar bar --format json --progress",
  "return-type": "json",
  "interval": 1,
  "format": "{text}",
  "tooltip": true,
  "on-click": "$HOME/.local/bin/bitbar mini",
  "on-click-right": "$HOME/.local/bin/bitbar toggle"
}
```

Add `custom/bitbar` to one of your `modules-*` lists. For Polybar, Quickshell, i3blocks, tmux, GNOME, KDE, and a bottom-bar setup, see [shell integration](docs/shell-integration.md).

If you prefer your bar's native MPRIS module, the player name is **`bitbar`**:

```sh
playerctl -p bitbar status
playerctl -p bitbar play-pause
playerctl -p bitbar next
```

## Settings, login, and playlists

- **Theme**: dark, warm light, or translucent Liquid Glass (`bitbar theme glass`), with cover-derived accents contrast-clamped per theme.
- **Quality**: `auto` (prefers AAC/M4A 140/139, then Opus/WebM 774/251), `high` (highest bitrate across AAC/Opus — typically 160 kbps Opus/WebM), or `low` (lowest bitrate across AAC/Opus — typically ~48 kbps AAC/M4A). Changes apply when the next track is resolved.
- **EQ**: five bands with Flat, Bass, Vocal, and Custom presets.
- **Playlists**: save the current queue locally; open playlists from the signed-in YouTube Music account read-only.
- **Add-ons**: optional lossless or alternate stream sources. The token is stored in a private file and is never shown in the UI or logs.
- **Login**: optional. Import a YouTube Music session from Firefox, Chromium, Chrome, or Brave, or paste a `Cookie` header from DevTools. Cookies go to Secret Service/keyring first; otherwise BitBar writes a `0600` file. Sign out from `/login` or `bitbar logout`.
- **Scrobbling**: optional [Resonance](https://resonance.env.pm/docs) support (`bitbar scrobble connect <user> <api-key>`, `login`, or `/scrobble` in the palette) for live now-playing updates (`/nowplaying`) and automatic listen scrobbling (`/listens` at 50% or 4 minutes). Credentials are stored in a `0600` file.

BitBar has no telemetry. Stream URLs and login cookies are never part of the bar or status output. Playlist files never store temporary signed stream URLs.

## How it works

BitBar is a Rust daemon plus native Wayland surfaces:

- **Daemon**: a persistent warm CPAL stream, private Unix/named-pipe socket, local queue, in-memory URL LRU cache, and playback control.
- **Resolver chain**: `native ready-URL` (`VISIONOS` → `ANDROID_VR` with visitor data, optional cookie fallback) → `native with deciphering` (lazy pure-Rust `signatureCipher` fallback) → `yt-dlp` → `mpv`.
- **Audio**: Symphonia 0.6 + CPAL native streaming (AAC/M4A, ALAC, FLAC, MP3, Vorbis, WAV, and Opus/WebM via `libopus` by default or pure-Rust `--no-default-features --features opus-rust`). Audio streams over chunked HTTP `Range` requests through an incremental resampler and lock-free SPSC ring buffer (`mpv` remains last-resort fallback).
- **Surfaces**: layer-shell popup and mini-player with fractional scaling, viewporter, and cover-derived accents.
- **Fallback**: if native layer-shell is unavailable, Fuzzel can still handle search and play. It does not provide the native palette or mini-player.
- **MPRIS**: the daemon publishes `org.mpris.MediaPlayer2.bitbar`, so media keys and `playerctl` work without a bar integration.

The daemon starts on demand when you play, queue, or change a track. `bitbar status` and `bitbar bar` stay silent instead of starting it.

## Resource usage

Measured locally with `bitbar 0.1.9` on Linux (`Intel Core i5-8350U @ 1.70GHz`, `PipeWire`, RSS/PSS from `/proc/<pid>/smaps_rollup` and delta CPU% over 3.5s windows; Wayland UI overlays were last measured on `0.1.8` under `Hyprland`):

| Component / Mode | RAM (RSS / PSS) | CPU / Time | Lifetime |
| :--- | :--- | :--- | :--- |
| **Idle daemon (boot)** | **11.1 MiB** / 5.7 MiB | **0.57%** | Persistent warm CPAL stream + socket + cache |
| **Idle daemon (after stop)** | **29.8 MiB** / 23.6 MiB | **0.00%** | Warm audio device + retained cache/buffers |
| **Live streaming playback** (`Symphonia + CPAL`, AAC) | **29.8–35.6 MiB** / 23.6–29.4 MiB | **0.86%–1.14%** | Streaming chunked `Range` source + SPSC ring |
| **Playback start (cold / warm)** | — | **728 ms** / **180–356 ms** | `Enter -> first audio sample` (`yt-dlp` `0.1.8` baseline: `7,538 ms`) |
| **Bar probe** (`bitbar bar --format json --progress`) | ephemeral CLI | **4.1 ms** avg | One-shot poll (or `0` spawns with `bar --follow`) |
| **Search popup** (`bitbar popup`, measured `0.1.8`) | **45.7 MiB** / 40.8 MiB | **2.00%** | Exits immediately on `Esc` or play (`0 MiB` closed) |
| **Mini-player** (`bitbar mini`, measured `0.1.8`) | **48.8 MiB** / 44.1 MiB | **4.50%** | Exits immediately on `Esc` or outside click (`0 MiB` closed) |
| **Stripped binary size** (`v0.1.9`) | **9.5 MiB** on disk | — | Single native Rust executable |

### Comparison with full desktop music apps

Full desktop clients for Spotify and YouTube Music on Linux (`Spotify` / `ytmdesktop` / Chromium PWAs) embed Electron or the Chromium Embedded Framework (CEF) plus a persistent Blink/V8 runtime:

| Aspect | BitBar (Rust + Wayland) | Full desktop apps (Electron / CEF) |
| :--- | :--- | :--- |
| **Idle background footprint** | **11.1 MiB RSS** at boot / **29.8 MiB RSS, 0.00% CPU** after stop | **150–250+ MiB RSS** (bundled Chromium/V8 runtime stays loaded) |
| **Active playback (daemon)** | **29.8–35.6 MiB RSS**, **~0.9–1.1% CPU** (`~80–85 MiB` while overlay open) | **300–800+ MiB RSS** across renderer/GPU/utility processes; grows over session |
| **Playback start latency** | **~0.7 s cold / ~0.2–0.4 s warm** (`Range` streaming + URL cache) | Full Electron shell + web player load |
| **Search & quick controls** | On-demand overlay (`~46 MiB` in `0.1.8`, closes to `0 MiB`) | Full desktop window kept resident in tray/workspace |
| **Install footprint** | Single **9.5 MiB** binary | **150–350+ MB** packaged browser + Node runtime |

*Note: Switching from whole-track pre-decoded PCM (`204.8 MiB RSS` in `0.1.8`) to chunked HTTP `Range` streaming + a ~4 s SPSC ring buffer cuts active playback daemon RAM to `~30–36 MiB RSS`.*

## Platform support

- **Linux / Wayland (x86_64)**: Full native layer-shell popup, bar integration, MPRIS, Liquid Glass compositor blur, and Symphonia + CPAL (ALSA/PipeWire) audio (`mpv` fallback).
- **Windows 10 / 11 (x86_64)**: Native Win32 layered Spotlight search popup, floating taskbar-anchored mini-player, system tray icon + `Alt+M` global hotkey (`bitbar tray`), Windows 11 rounded corners + Acrylic blur for Liquid Glass, WASAPI playback via Symphonia + CPAL, native Win32 clipboard import, and verified `.exe` self-update (`bitbar update` / `/update`).
- **macOS**: Planned for later.

## Requirements

- **Linux/Wayland**: compositor with `wlr-layer-shell` (Hyprland, Sway, etc.), `libasound`, `libxkbcommon`, plus optional `yt-dlp`, `mpv`, `playerctl`, `secret-tool`, `fuzzel`.
- **Windows 10/11**: 64-bit Windows with WASAPI audio (`yt-dlp` optional fallback for streams that require JS player extraction; MSVC Rust toolchain only if building from source).

## Updating and removing

```sh
# install or update from the latest prebuilt release
sh install.sh

# build and install the current checkout instead
sh install.sh --from-source .

# or install an already-built binary
sh install.sh --local-binary target/release/bitbar

# check what is installed and what is missing
sh install.sh --status

# remove the binaries; settings, playlists, and queue stay
sh install.sh --uninstall
```

The installer replaces the binary atomically. If a `bitchord-spotlight` binary exists, it backs it up and points the old path at `bitbar`, so an existing keybind keeps working. New bindings should use `bitbar`.

After an update, the running daemon may still be the old build:

```sh
bitbar daemon status
bitbar daemon restart   # only when playback is stopped and the queue is empty
```

Settings and local data remain under the existing `bitchord` paths for compatibility (`~/.config/bitchord`, `~/.local/share/bitchord`, `~/.cache/bitchord`). The command, MPRIS name, and docs are BitBar.

<details>
<summary><strong>Install script options</strong></summary>

```text
sh install.sh [options]

  --bin-dir DIR        install to DIR (default: ~/.local/bin)
  --from-source DIR    build from a local checkout instead of downloading
  --local-binary PATH  install an already-built binary (offline)
  --ref REF            source ref to build (disables the prebuilt download)
  --offline            pass --offline to Cargo; build from source
  --keybind CHORD      compositor chord to add (default: SUPER + M)
  --no-keybind         do not add a compositor keybind
  --no-legacy-alias    do not touch an existing bitchord-spotlight path
  --no-bar-patch       accepted for compatibility; BitBar never edits bar configs
  --uninstall          remove the installed binaries
  --status             show installed version and dependency status
  --doctor             run bitbar doctor after installing
  --help
```

Environment: `BITBAR_RELEASE_URL` overrides the prebuilt asset base URL, `BITBAR_PREBUILT=0` forces a source build, and `BITBAR_KEYBIND` sets the default keybind chord. The script never runs `sudo`, never changes shell startup files, never edits bar configs, and never starts a service.

</details>

<details>
<summary><strong>Optional systemd user service</strong></summary>

BitBar can start on demand, so a service is not required. If you want the daemon started with your session, save this as `~/.config/systemd/user/bitbar.service` after installing:

```ini
[Unit]
Description=BitBar playback daemon

[Service]
ExecStart=%h/.local/bin/bitbar daemon run
Restart=on-failure
RestartSec=2

[Install]
WantedBy=default.target
```

Stop any unmanaged daemon first, then run `systemctl --user daemon-reload` and `systemctl --user start bitbar.service`. Once a service owns the daemon, use `systemctl --user` to manage it instead of `bitbar daemon restart`.

</details>

<details>
<summary><strong>Alpha status and verification</strong></summary>

BitBar is an alpha. The native surfaces are tested on Hyprland at fractional scale, and the offline suite covers search parsing, playback control, the daemon socket, playlists, settings, EQ bounds, private login storage, bar formats, and MPRIS behavior.

What is not verified: physical audio output on every device, every YouTube Music source, every compositor, and every bar.

</details>

## Credits

Inspired by the original BitChord project and the people who wanted music without another app to manage. GPL-3.0. Not affiliated with YouTube or Google.

<p align="center">
  <sub>Built for Linux/Wayland. No window, no tab, no telemetry.</sub>
</p>
