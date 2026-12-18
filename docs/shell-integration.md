# Shell integration

These are paste-in examples; BitBar does not edit desktop or bar configuration. Set the binary path to the installed `~/.local/bin/bitbar` or to your absolute build path. In config formats that don't run a shell, replace `/home/you` with your home directory.

## Universal bar plugin — `bitbar bar`

`bitbar bar` prints one now-playing line for **any** bar or shell, and prints nothing while idle, so it can be polled once per second without leaving an empty widget:

```sh
bitbar bar                      # ▶ Artist — Title
bitbar bar --progress           # ▶ Artist — Title ████░░░░░░ 1:23/3:45
bitbar bar --follow             # stream updates on every state change (no 1s process polling)
bitbar bar --format json        # Waybar custom module / generic JSON
bitbar bar --format pango       # Pango markup (i3blocks, lemonbar -p)
bitbar bar --icons nerd         # Nerd Font glyphs
bitbar bar --icons ascii        # > and ||
bitbar bar --icons none         # text only
```

Options: `--follow` (keep running and emit a new line whenever playback changes, without spawning processes every second), `--format plain|json|pango` (aliases `text`, `waybar`, `markup`), `--icons unicode|nerd|ascii|none` (default `unicode`), `--progress`, and `--always`. Neither `bitbar bar` nor `bitbar bar --follow` ever starts the daemon or prints credentials; one-shot `bitbar bar` exits silently when nothing is loaded.

The same transport commands work from any bar's click handlers:

| Action | Command |
| :--- | :--- |
| Play/pause | `bitbar toggle` |
| Next / previous | `bitbar next` / `bitbar prev` |
| Open mini-player | `bitbar mini` |
| Stop | `bitbar stop` |
| Volume, seek, status via MPRIS | `playerctl -p bitbar …` |

### JSON format

`bar --format json` emits one object with `text` (with icon and optional progress bar), `tooltip` (title, artist, album, progress, state, volume, queue, up to three upcoming tracks), `class` (`playing`/`paused`), `alt`, `icon` (`music`/`pause`), `title`, `artist`, `album`, `progress`, `percentage`, `position`, `duration`, `duration_label`, `volume_percent`, `queue_length`, `queue_index`, `shuffle`, `repeat`, `up_next`, `next_track`, and `audio_backend`. Unknown keys are ignored by bars that only need `text`.

## Waybar

Add `custom/bitbar` to one of your `modules-*` lists, and add the corresponding entry using `--follow` so Waybar stays up to date without polling a new process every second:

```json
"custom/bitbar": {
  "exec": "$HOME/.local/bin/bitbar bar --follow --format json --progress",
  "return-type": "json",
  "format": "{text}",
  "tooltip": true,
  "escape": true,
  "on-click": "$HOME/.local/bin/bitbar mini",
  "on-click-middle": "$HOME/.local/bin/bitbar mini",
  "on-click-right": "$HOME/.local/bin/bitbar toggle",
  "on-scroll-up": "playerctl -p bitbar volume 0.05+",
  "on-scroll-down": "playerctl -p bitbar volume 0.05-"
}
```

For one-shot interval polling instead of streaming, remove `--follow` and set `"interval": 1`. For a bottom bar, set `BITBAR_BAR_POSITION=bottom` before the `mini` command. If you prefer Waybar's native MPRIS module (title/artist/album and cover art), use it instead — the player name is **`bitbar`**:

```json
"mpris": {
  "player": "bitbar",
  "format": "{status_icon} {artist} — {title}",
  "format-paused": "{status_icon} {artist} — {title}",
  "format-stopped": "",
  "status-icons": { "playing": "▶", "paused": "⏸" },
  "tooltip-format": "{player}\n{album}\n{title}",
  "on-click": "playerctl -p bitbar play-pause",
  "on-click-middle": "$HOME/.local/bin/bitbar mini",
  "on-click-right": "playerctl -p bitbar next",
  "on-scroll-up": "playerctl -p bitbar volume 0.05+",
  "on-scroll-down": "playerctl -p bitbar volume 0.05-"
}
```

## Polybar

```ini
[module/bitbar]
type = custom/script
exec = ~/.local/bin/bitbar bar --progress
interval = 1
click-left = ~/.local/bin/bitbar mini
click-right = ~/.local/bin/bitbar toggle
scroll-up = playerctl -p bitbar volume 0.05+
scroll-down = playerctl -p bitbar volume 0.05-
```

Add `bitbar` to your `modules-left`/`modules-right`/`modules-center`. Use `--icons none` or `--icons ascii` if your Polybar font lacks the transport glyphs.

## i3blocks, lemonbar, tmux and other command bars

Any status program that runs a command can call `bitbar bar` directly. For Pango-capable bars use `--format pango`:

```ini
# i3blocks / swaybar block
[bitbar]
command=~/.local/bin/bitbar bar --format pango --progress
interval=1
markup=pango
```

```sh
# lemonbar (poll once per second from your own loop or script)
~/.local/bin/bitbar bar --format pango --progress
```

```tmux
set -g status-interval 1
set -g status-right '#(~/.local/bin/bitbar bar --icons none)'
```

`--format plain` works with plain-text bars (dwm, xmobar with a custom command, lemonbar without `-p`, shell prompts). Click actions are defined by your bar's own command binding.

## Quickshell (including Ryoku)

Any Quickshell bar can poll `bar` with a `Process` and `Timer`. If you already run Ryoku's bar, its built-in `Media` widget consumes MPRIS and opens the cover/title/artist/transport card; enable it in the bar layout and no custom QML is required.

For a custom panel:

```qml
import QtQuick
import Quickshell
import Quickshell.Io

PanelWindow {
    id: panel
    implicitHeight: 28
    anchors { top: true; left: true; right: true }
    property string binary: "/home/you/.local/bin/bitbar"
    property string nowPlaying: ""

    Process {
        id: status
        command: [panel.binary, "bar", "--progress"]
        stdout: StdioCollector {
            onStreamFinished: panel.nowPlaying = text.trim()
        }
    }
    Timer {
        interval: 1000
        running: true
        repeat: true
        triggeredOnStart: true
        onTriggered: if (!status.running) status.running = true
    }
    Text {
        anchors.centerIn: parent
        visible: text !== ""
        textFormat: Text.PlainText
        text: panel.nowPlaying
        TapHandler { onTapped: Quickshell.execDetached([panel.binary, "mini"]) }
    }
}
```

To place a widget inside an existing Quickshell bar, reuse the `Process`/`Timer` above with your bar's label and click handler instead of creating another `PanelWindow`.

## GNOME Shell and KDE Plasma

Use MPRIS (`org.mpris.MediaPlayer2.bitbar`) from the desktop media controls, or point a command-polling extension at:

```sh
"$HOME/.local/bin/bitbar" bar
```

Stock GNOME/Mutter does not expose the `wlr-layer-shell` protocol used by the native mini-player, so `mini` has no GNOME fallback. KDE/Plasma can consume MPRIS directly.

## Upgrading the daemon

The installer changes only the binary on disk. After installing an update, check the running build:

```sh
~/.local/bin/bitbar daemon status
```

If it reports a different build, run `~/.local/bin/bitbar daemon restart` once playback is stopped and the queue is empty. Restart refuses if there is an active, paused, or queued track. If you choose to discard an unsaved queue, `bitbar stop` clears it; save it to a playlist first if you want to keep it.

A daemon from before the idle-shutdown command cannot be safely restarted by the new CLI. Stop it from its original terminal or user service, then run `~/.local/bin/bitbar daemon start`. If it was auto-started, `daemon status` shows its PID. Once you've stopped playback and verified that PID still belongs to your BitBar daemon, terminate that process specifically rather than using a name-wide kill command. Do not delete the socket while its daemon is running.

## Optional systemd user service

BitBar can start on demand, so a service isn't required. If you want it started with your user session, save this as `~/.config/systemd/user/bitbar.service` after installing the binary:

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

Stop any existing unmanaged daemon first. Run `systemctl --user daemon-reload`, then `systemctl --user start bitbar.service` to try the unit. Enable it only if you want it started automatically. Once a service owns the daemon, use `systemctl --user` to manage it instead of `bitbar daemon restart`. A service restart can interrupt playback.

## Status contract

`status --json` emits one line while playing or paused, and no output when idle. Poll it about once per second. It includes `text` (artist — title), `tooltip`, `class`, `alt` (`playing`/`paused`), `icon` (`music`/`pause`), `playing` (a track is loaded), `paused`, `title`, `artist`, `album`, `queue_index`, `queue_length`, `next_track`, `up_next` (up to four labels), `shuffle`, `repeat`, `position` and `duration` (seconds), `duration_label`, `progress` (0–1), `percentage` (0–100), `volume`, `volume_percent`, `audio_backend`, and `audio_backend_reason`. Stream URLs and login cookies are not part of the contract.

MPRIS is published under the player name **`bitbar`** (`org.mpris.MediaPlayer2.bitbar`; `playerctl -l` lists it) for bars and desktop media controls that need cover art, transport and seek directly.
