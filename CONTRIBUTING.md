# Contributing to BitBar

Thanks for helping improve BitBar.

## Prerequisites

- **Rust** (MSRV defined by `rust-version` in `Cargo.toml`) with `rustfmt` and `clippy`
- **Linux system libraries** (for native ALSA audio via `cpal` and XKB keymaps via Wayland):
  - Debian / Ubuntu: `sudo apt-get install libasound2-dev libxkbcommon-dev pkg-config`
  - Arch Linux: `sudo pacman -S alsa-lib libxkbcommon pkgconf`

## Local Checks

Every change should pass the same checks enforced by CI:

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

You can also run `bitbar doctor` to verify runtime audio, keyring, and portal integrations on your machine.

## Live Network Checks

End-to-end checks against live YouTube Music endpoints are marked `#[ignore]` so PR CI never depends on external network availability:

```bash
# Search -> native audio URL resolution (run on schedule in .github/workflows/live-check.yml)
cargo test live_search_resolves_audio_url -- --ignored --nocapture

# Live HTTP Range streaming probe + forward/backward seek on DASH M4A & WebM/Opus
cargo test live_symphonia_streams_and_seeks_dash_m4a_and_webm -- --ignored --nocapture
```

## Architecture & Guidelines

- **Plain threads, no async runtime:** BitBar uses `std::thread` and blocking I/O to keep binary size, idle RSS (~7.5 MiB), and cold-start overhead minimal.
- **No telemetry:** BitBar never sends analytics, telemetry, or crash reports.
- **Protect secrets:** Never log, persist to playlists, expose on IPC/MPRIS/bar output, or pass on `argv` any signed stream URLs, cookies, passwords, API keys, or tokens.
- **Backwards compatibility:** Preserve CLI commands, the `bitbar` MPRIS identity, the UNIX/Win32 socket protocol, and `~/.config/bitchord` paths.
- **Licensing:** BitBar is licensed under **GPL-3.0-only**. New dependencies must be GPL-3.0 compatible (MIT, Apache-2.0, BSD, ISC, Zlib, MPL-2.0, etc. — never proprietary or GPL-incompatible).
