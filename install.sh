#!/bin/sh
# BitBar installer for Linux/Wayland.
#
# Installs the prebuilt GitHub release binary for Linux x86_64 when available,
# falling back to a source build. It never runs sudo, edits compositor or bar
# configuration, or starts a service.
set -eu

repo=${BITBAR_REPO:-Anujbr00/BitBar}
ref=${BITBAR_REF:-main}
bin_dir=${BITBAR_BIN_DIR:-}
source_dir=
local_binary=
offline=false
prebuilt=true
ref_set=false
legacy_alias=true
show_hints=true
uninstall=false
status_only=false
run_doctor=false
tmp=
staged=

usage() {
    cat <<'EOF'
Usage: sh install.sh [options]

  --bin-dir DIR        install to DIR (default: ~/.local/bin)
  --from-source DIR    build from a local checkout instead of downloading
  --local-binary PATH  install an already-built binary (offline)
  --ref REF            source ref to build (disables the prebuilt download)
  --offline            pass --offline to Cargo; build from source
  --no-legacy-alias    do not touch an existing bitchord-spotlight path
  --no-bar-patch       accepted for compatibility; BitBar never edits bar configs
  --uninstall          remove the installed binaries
  --status             show installed version and dependency status
  --doctor             run bitbar doctor after installing
  --help, -h           show this help

Environment:
  BITBAR_BIN_DIR, BITBAR_REF, BITBAR_REPO, BITBAR_TARBALL_URL
  BITBAR_RELEASE_URL   base URL for prebuilt assets
  BITBAR_PREBUILT=0    skip the prebuilt binary and build from source
  BITBAR_GITHUB_TOKEN or GITHUB_TOKEN for a private source download
  BITBAR_OFFLINE=1     build from source with Cargo offline
EOF
}

say() { printf '%s\n' "$*"; }
warn() { printf 'install.sh: %s\n' "$*" >&2; }
die() { warn "$*"; exit 1; }
have() { command -v "$1" >/dev/null 2>&1; }

cleanup() {
    if [ -n "$staged" ] && [ -e "$staged" ]; then
        rm -f -- "$staged"
    fi
    if [ -n "$tmp" ] && [ -d "$tmp" ]; then
        rm -rf -- "$tmp"
    fi
}
trap cleanup 0 1 2 15

need_home() {
    [ -n "${HOME:-}" ] || die "HOME is required; set it or use --bin-dir"
    if [ -z "$bin_dir" ]; then
        bin_dir=$HOME/.local/bin
    fi
}

parse_args() {
    while [ "$#" -gt 0 ]; do
        case "$1" in
            --bin-dir)
                [ "$#" -ge 2 ] || die "--bin-dir needs a directory"
                bin_dir=$2
                shift 2
                ;;
            --from-source)
                [ "$#" -ge 2 ] || die "--from-source needs a directory"
                source_dir=$2
                shift 2
                ;;
            --local-binary)
                [ "$#" -ge 2 ] || die "--local-binary needs a file"
                local_binary=$2
                shift 2
                ;;
            --ref)
                [ "$#" -ge 2 ] || die "--ref needs a value"
                ref=$2
                ref_set=true
                shift 2
                ;;
            --offline)
                offline=true
                shift
                ;;
            --no-legacy-alias)
                legacy_alias=false
                shift
                ;;
            --no-bar-patch)
                show_hints=false
                shift
                ;;
            --uninstall)
                uninstall=true
                shift
                ;;
            --status)
                status_only=true
                shift
                ;;
            --doctor)
                run_doctor=true
                shift
                ;;
            --help|-h)
                usage
                exit 0
                ;;
            *)
                warn "unknown option: $1"
                usage >&2
                exit 2
                ;;
        esac
    done
}

installed_version() {
    if [ -x "$1" ]; then
        "$1" --version 2>/dev/null | head -n 1 || true
    fi
}

show_status() {
    need_home
    dest=$bin_dir/bitbar
    say "BitBar installer status"
    say "  binary directory: $bin_dir"
    if [ -x "$dest" ]; then
        say "  installed: $(installed_version "$dest")"
    else
        say "  installed: no (expected $dest)"
    fi
    say "  release: https://github.com/$repo/releases/latest"
    say "  source: https://github.com/$repo ($ref)"
    say ""
    say "Build tools (optional with a prebuilt release):"
    for tool in cargo pkg-config cc; do
        if have "$tool"; then say "  $tool: found"; else say "  $tool: missing"; fi
    done
    if have pkg-config; then
        for lib in alsa xkbcommon; do
            if pkg-config --exists "$lib" 2>/dev/null; then
                say "  $lib headers: found"
            else
                say "  $lib headers: missing"
            fi
        done
    fi
    say ""
    say "Runtime tools:"
    for tool in mpv yt-dlp fuzzel playerctl secret-tool wl-paste fc-match; do
        if have "$tool"; then say "  $tool: found"; else say "  $tool: not found (optional or fallback)"; fi
    done
    if [ -n "${WAYLAND_DISPLAY:-}" ]; then
        say "  Wayland display: $WAYLAND_DISPLAY"
    else
        say "  Wayland display: not set"
    fi
    if [ -x "$dest" ]; then
        say ""
        say "Daemon:"
        "$dest" daemon status 2>&1 || true
        if [ "$run_doctor" = true ]; then
            say ""
            "$dest" doctor 2>&1 || true
        fi
    fi
    return 0
}

uninstall_bitbar() {
    need_home
    dest=$bin_dir/bitbar
    legacy=$bin_dir/bitchord-spotlight
    removed=false
    if [ -e "$dest" ] || [ -L "$dest" ]; then
        if [ -d "$dest" ] && [ ! -L "$dest" ]; then
            die "refusing to remove directory $dest"
        fi
        rm -f -- "$dest"
        say "Removed $dest"
        removed=true
    fi
    if [ -L "$legacy" ]; then
        target=$(readlink -- "$legacy" 2>/dev/null || true)
        case "$target" in
            bitbar|*/bitbar)
                rm -f -- "$legacy"
                say "Removed legacy alias $legacy"
                removed=true
                ;;
        esac
    fi
    if [ "$removed" = false ]; then
        say "Nothing to remove in $bin_dir"
    fi
    say "Settings, playlists, cache, and the queue were left in place."
}

download_file() {
    if have curl; then
        curl -fsSL --retry 2 -o "$2" "$1"
    elif have wget; then
        wget -qO "$2" "$1"
    else
        return 127
    fi
}

try_prebuilt() {
    [ "$prebuilt" = true ] || return 1
    [ "$offline" = false ] || return 1
    [ "$ref_set" = false ] || return 1
    [ "$(uname -s 2>/dev/null || true)" = Linux ] || return 1
    arch=$(uname -m 2>/dev/null || true)
    case "$arch" in
        x86_64|amd64)
            asset=bitbar-linux-x86_64
            ;;
        *)
            warn "no prebuilt binary for architecture ${arch:-unknown}; falling back to source build"
            return 1
            ;;
    esac
    if ! have curl && ! have wget; then
        warn "curl or wget is required to download the prebuilt binary; falling back to source build"
        return 1
    fi
    mkdir -p -- "${TMPDIR:-/tmp}"
    if [ -n "$tmp" ] && [ -d "$tmp" ]; then
        rm -rf -- "$tmp"
    fi
    tmp=$(mktemp -d "${TMPDIR:-/tmp}/bitbar-install.XXXXXX") || die "could not create a temporary directory"
    base=${BITBAR_RELEASE_URL:-https://github.com/$repo/releases/latest/download}
    base=${base%/}
    binary_url=$base/$asset
    checksum_url=$base/SHA256SUMS
    say "Downloading prebuilt BitBar ($asset)…"
    if ! download_file "$binary_url" "$tmp/bitbar"; then
        warn "could not download the prebuilt binary; falling back to source build"
        rm -rf -- "$tmp"
        tmp=
        return 1
    fi
    chmod 0755 -- "$tmp/bitbar" || {
        rm -rf -- "$tmp"
        tmp=
        return 1
    }
    if download_file "$checksum_url" "$tmp/SHA256SUMS" 2>/dev/null; then
        expected=$(awk -v a="$asset" '$2 == a || $2 == ("*" a) { print $1; exit }' "$tmp/SHA256SUMS" 2>/dev/null || true)
        if [ -n "$expected" ]; then
            actual=
            if have sha256sum; then
                actual=$(sha256sum "$tmp/bitbar" | awk '{ print $1 }')
            elif have shasum; then
                actual=$(shasum -a 256 "$tmp/bitbar" | awk '{ print $1 }')
            elif have openssl; then
                actual=$(openssl dgst -sha256 "$tmp/bitbar" | awk '{ print $NF }')
            fi
            if [ -n "$actual" ] && [ "$actual" != "$expected" ]; then
                warn "prebuilt checksum mismatch; falling back to source build"
                rm -rf -- "$tmp"
                tmp=
                return 1
            fi
            if [ -z "$actual" ]; then
                warn "no SHA-256 tool found; skipping checksum verification"
            fi
        fi
    else
        warn "could not download SHA256SUMS; skipping checksum verification"
    fi
    if ! "$tmp/bitbar" --version >/dev/null 2>&1; then
        warn "prebuilt binary cannot run on this system; falling back to source build"
        rm -rf -- "$tmp"
        tmp=
        return 1
    fi
    local_binary=$tmp/bitbar
    return 0
}

download_source() {
    need_home
    have tar || die "tar is required to unpack the source archive"
    have curl || have wget || die "curl or wget is required to download the source"
    mkdir -p -- "${TMPDIR:-/tmp}"
    tmp=$(mktemp -d "${TMPDIR:-/tmp}/bitbar-install.XXXXXX") || die "could not create a temporary directory"
    archive=$tmp/bitbar.tar.gz
    token=${BITBAR_GITHUB_TOKEN:-${GITHUB_TOKEN:-}}
    say "Downloading BitBar source ($repo @ $ref)…"
    if [ -n "${BITBAR_TARBALL_URL:-}" ]; then
        url=$BITBAR_TARBALL_URL
    elif [ -n "$token" ]; then
        url="https://api.github.com/repos/$repo/tarball/$ref"
    else
        url="https://codeload.github.com/$repo/tar.gz/$ref"
    fi
    if [ -n "$token" ] && have curl; then
        auth_config=$tmp/curl-auth
        ( umask 077; printf 'header = "Authorization: Bearer %s"\nheader = "Accept: application/vnd.github+json"\n' "$token" > "$auth_config" ) \
            || die "could not prepare the authenticated download"
        curl -fsSL --config "$auth_config" -o "$archive" "$url" \
            || die "could not download $url (check the token and ref)"
    elif have curl; then
        curl -fsSL -o "$archive" "$url" || die "could not download $url; a private repository needs BITBAR_GITHUB_TOKEN"
    elif [ -n "$token" ]; then
        wget -qO "$archive" --header="Authorization: Bearer $token" --header="Accept: application/vnd.github+json" "$url" \
            || die "could not download $url (check the token and ref)"
    else
        wget -qO "$archive" "$url" || die "could not download $url; a private repository needs BITBAR_GITHUB_TOKEN"
    fi
    mkdir -p -- "$tmp/src"
    tar -xzf "$archive" -C "$tmp/src" || die "could not unpack the source archive"
    set -- "$tmp"/src/*
    [ -d "$1" ] || die "unexpected source archive layout"
    source_dir=$1
}

resolve_source() {
    if [ -n "$local_binary" ]; then
        return 0
    fi
    if [ -n "$source_dir" ]; then
        [ -f "$source_dir/Cargo.toml" ] || die "$source_dir is not a BitBar checkout (Cargo.toml missing)"
        return 0
    fi
    script_dir=
    if [ -n "${0:-}" ] && [ -f "$0" ]; then
        script_dir=$(CDPATH= cd -- "$(dirname -- "$0")" 2>/dev/null && pwd) || script_dir=
    fi
    if [ -n "$script_dir" ] && [ -f "$script_dir/Cargo.toml" ] && [ -f "$script_dir/src/main.rs" ] \
        && grep -q '^name = "bitbar"' "$script_dir/Cargo.toml" 2>/dev/null; then
        source_dir=$script_dir
        return 0
    fi
    download_source
}

check_build_dependencies() {
    have cargo || die "cargo is required to build BitBar; install a Rust toolchain first"
    have pkg-config || die "pkg-config is required to find ALSA and libxkbcommon"
    if ! pkg-config --exists alsa 2>/dev/null; then
        die "ALSA development headers are missing (Debian/Ubuntu: libasound2-dev; Arch: alsa-lib)"
    fi
    if ! pkg-config --exists xkbcommon 2>/dev/null; then
        die "libxkbcommon development headers are missing (Debian/Ubuntu: libxkbcommon-dev; Arch: libxkbcommon)"
    fi
    if ! have mpv; then
        warn "mpv was not found; BitBar's MPV fallback will not work until it is installed"
    fi
    if ! have yt-dlp; then
        warn "yt-dlp was not found; YouTube stream resolution may fail until it is installed"
    fi
    if ! have fc-match; then
        warn "fc-match was not found; native text needs fontconfig"
    fi
}

build_source() {
    check_build_dependencies
    say "Building BitBar (this can take a few minutes)…"
    if [ "$offline" = true ]; then
        ( cd "$source_dir" && CARGO_TARGET_DIR="$source_dir/target" cargo build --release --locked --offline )
    else
        ( cd "$source_dir" && CARGO_TARGET_DIR="$source_dir/target" cargo build --release --locked )
    fi
    local_binary=$source_dir/target/release/bitbar
    [ -f "$local_binary" ] && [ -x "$local_binary" ] || die "cargo finished but $local_binary is missing"
}

install_binary() {
    need_home
    [ -f "$local_binary" ] || die "binary not found: $local_binary"
    [ -x "$local_binary" ] || die "binary is not executable: $local_binary"
    mkdir -p -- "$bin_dir" || die "could not create $bin_dir"
    dest=$bin_dir/bitbar
    if [ -e "$dest" ] || [ -L "$dest" ]; then
        if [ -d "$dest" ] && [ ! -L "$dest" ]; then
            die "refusing to replace directory $dest"
        fi
        if [ -L "$dest" ]; then
            die "refusing to replace symlink $dest; move it aside and rerun"
        fi
        if cmp -s -- "$local_binary" "$dest"; then
            say "BitBar is already up to date at $dest"
            installed=true
        else
            cp -p -- "$dest" "$dest.bak" || die "could not back up $dest"
            say "Backed up the previous binary to $dest.bak"
            installed=false
        fi
    else
        installed=false
    fi
    if [ "$installed" = false ]; then
        staged=$bin_dir/.bitbar.$$.tmp
        install -m 0755 -- "$local_binary" "$staged" || die "could not stage $staged"
        mv -f -- "$staged" "$dest" || die "could not replace $dest"
        staged=
        say "Installed $(installed_version "$dest") at $dest"
    fi

    if [ "$legacy_alias" = true ]; then
        legacy=$bin_dir/bitchord-spotlight
        if [ -L "$legacy" ]; then
            target=$(readlink -- "$legacy" 2>/dev/null || true)
            case "$target" in
                bitbar|*/bitbar)
                    say "Legacy path $legacy already points at bitbar"
                    ;;
                *)
                    rm -f -- "$legacy"
                    ln -s -- bitbar "$legacy"
                    say "Updated legacy path $legacy -> bitbar"
                    ;;
            esac
        elif [ -f "$legacy" ]; then
            cp -p -- "$legacy" "$legacy.bak" || die "could not back up $legacy"
            rm -f -- "$legacy"
            ln -s -- bitbar "$legacy"
            say "Kept existing keybinds working: $legacy -> bitbar (backup: $legacy.bak)"
        elif [ -e "$legacy" ]; then
            warn "$legacy exists but is not a regular file; left it alone"
        fi
    fi

    case ":${PATH:-}:" in
        *":$bin_dir:"*) ;;
        *) say "Add $bin_dir to PATH, for example: export PATH=\"$bin_dir:\$PATH\"" ;;
    esac

    if [ "$run_doctor" = true ]; then
        say ""
        "$dest" doctor 2>&1 || true
    fi

    if [ "$show_hints" = true ]; then
        say ""
        say "Try it:"
        say "  bitbar popup"
        say "  bitbar bar"
        say "  bitbar mini"
        say ""
        say "BitBar did not add a keybind. Add one yourself:"
        say "  Hyprland (hyprland.conf):"
        say "    bind = SUPER, M, exec, \$HOME/.local/bin/bitbar popup"
        say "  Hyprland/Ryoku Lua (~/.config/hypr/user.lua):"
        say "    hl.bind(\"SUPER + M\", hl.dsp.exec_cmd(\"\$HOME/.local/bin/bitbar popup\"))"
        say ""
        say "The installer did not edit your compositor or bar configuration."
    fi
}

main() {
    parse_args "$@"
    if [ "$status_only" = true ] && [ "$uninstall" = true ]; then
        die "--status and --uninstall cannot be combined"
    fi
    if [ "$status_only" = true ]; then
        show_status
        return 0
    fi
    if [ "$uninstall" = true ]; then
        uninstall_bitbar
        return 0
    fi
    if [ -n "$local_binary" ] && [ -n "$source_dir" ]; then
        die "--local-binary and --from-source cannot be combined"
    fi
    if [ "${BITBAR_OFFLINE:-}" = "1" ]; then
        offline=true
    fi
    if [ "${BITBAR_PREBUILT:-1}" = "0" ]; then
        prebuilt=false
    fi
    if [ -n "$source_dir" ]; then
        resolve_source
        build_source
    elif [ -z "$local_binary" ]; then
        if try_prebuilt; then
            say "Using prebuilt $(installed_version "$local_binary")"
        else
            resolve_source
            build_source
        fi
    fi
    install_binary
}

main "$@"
