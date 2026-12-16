#!/bin/sh
# BitBar installer for Linux/Wayland.
#
# Installs the prebuilt GitHub release binary for Linux x86_64 when available,
# falling back to a source build. On Hyprland, KDE Plasma, and Sway it adds a
# global keybind when the chosen chord is free (or prompts for another one).
# On other shells it prints instructions for the chosen chord. It never runs
# sudo, edits bar configuration, or starts a service.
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
keybind_enabled=true
keybind_choice=${BITBAR_KEYBIND:-}
keybind_set=false
keybind_status=
keybind_shell=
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
  --keybind CHORD      compositor chord to add (default: SUPER + M)
  --no-keybind         do not add a compositor keybind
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
  BITBAR_KEYBIND       default compositor chord, e.g. "SUPER + M"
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
            --keybind)
                [ "$#" -ge 2 ] || die "--keybind needs a chord"
                keybind_choice=$2
                keybind_set=true
                keybind_enabled=true
                shift 2
                ;;
            --no-keybind)
                keybind_enabled=false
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
    data_home=${XDG_DATA_HOME:-${HOME}/.local/share}
    desktop_file=$data_home/applications/bitbar-popup.desktop
    if [ -f "$desktop_file" ] && grep -F -q 'bitbar popup' "$desktop_file" 2>/dev/null; then
        rm -f -- "$desktop_file"
        say "Removed $desktop_file"
        removed=true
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

prompt_tty() {
    answer=
    if ! ( exec < /dev/tty > /dev/tty ) 2>/dev/null; then
        return 1
    fi
    printf '%s' "$1" > /dev/tty 2>/dev/null || return 1
    IFS= read -r answer < /dev/tty || true
    return 0
}

trim_ws() {
    printf '%s' "$1" | sed 's/^[[:space:]]*//;s/[[:space:]]*$//'
}

is_skip_word() {
    case "$(printf '%s' "$1" | tr '[:upper:]' '[:lower:]')" in
        skip|none|no) return 0 ;;
    esac
    return 1
}

normalize_keybind() {
    kb_compact=$(printf '%s' "$1" | tr -d '[:space:]' | tr '[:lower:]' '[:upper:]')
    case "$kb_compact" in
        ''|+*|*+|*++*) return 1 ;;
    esac
    kb_key=
    kb_has_super=false
    kb_has_shift=false
    kb_has_ctrl=false
    kb_has_alt=false
    kb_old_ifs=$IFS
    IFS=+
    for kb_token in $kb_compact; do
        case "$kb_token" in
            SUPER)
                if [ "$kb_has_super" = true ]; then IFS=$kb_old_ifs; return 1; fi
                kb_has_super=true
                ;;
            SHIFT)
                if [ "$kb_has_shift" = true ]; then IFS=$kb_old_ifs; return 1; fi
                kb_has_shift=true
                ;;
            CTRL|CONTROL)
                if [ "$kb_has_ctrl" = true ]; then IFS=$kb_old_ifs; return 1; fi
                kb_has_ctrl=true
                ;;
            ALT)
                if [ "$kb_has_alt" = true ]; then IFS=$kb_old_ifs; return 1; fi
                kb_has_alt=true
                ;;
            *)
                if [ -n "$kb_key" ]; then IFS=$kb_old_ifs; return 1; fi
                case "$kb_token" in
                    [A-Z0-9]|F[1-9]|F1[0-2]) kb_key=$kb_token ;;
                    *) IFS=$kb_old_ifs; return 1 ;;
                esac
                ;;
        esac
    done
    IFS=$kb_old_ifs
    [ -n "$kb_key" ] || return 1
    kb_display_mods=
    kb_classic_mods=
    kb_sway_mods=
    kb_kde_mods=
    kb_gnome_mods=
    kb_niri_mods=
    kb_river_mods=
    kb_mask=0
    if [ "$kb_has_super" = true ]; then
        kb_display_mods=SUPER
        kb_classic_mods=SUPER
        kb_sway_mods=Mod4
        kb_kde_mods=Meta
        kb_gnome_mods='<Super>'
        kb_niri_mods=Mod
        kb_river_mods=Super
        kb_mask=$((kb_mask + 64))
    fi
    if [ "$kb_has_shift" = true ]; then
        if [ -n "$kb_display_mods" ]; then
            kb_display_mods="$kb_display_mods + SHIFT"
            kb_classic_mods="$kb_classic_mods SHIFT"
            kb_sway_mods="$kb_sway_mods+Shift"
            kb_kde_mods="$kb_kde_mods+Shift"
            kb_gnome_mods="${kb_gnome_mods}<Shift>"
            kb_niri_mods="$kb_niri_mods+Shift"
            kb_river_mods="$kb_river_mods+Shift"
        else
            kb_display_mods=SHIFT
            kb_classic_mods=SHIFT
            kb_sway_mods=Shift
            kb_kde_mods=Shift
            kb_gnome_mods='<Shift>'
            kb_niri_mods=Shift
            kb_river_mods=Shift
        fi
        kb_mask=$((kb_mask + 1))
    fi
    if [ "$kb_has_ctrl" = true ]; then
        if [ -n "$kb_display_mods" ]; then
            kb_display_mods="$kb_display_mods + CTRL"
            kb_classic_mods="$kb_classic_mods CTRL"
            kb_sway_mods="$kb_sway_mods+Ctrl"
            kb_kde_mods="$kb_kde_mods+Ctrl"
            kb_gnome_mods="${kb_gnome_mods}<Primary>"
            kb_niri_mods="$kb_niri_mods+Ctrl"
            kb_river_mods="$kb_river_mods+Control"
        else
            kb_display_mods=CTRL
            kb_classic_mods=CTRL
            kb_sway_mods=Ctrl
            kb_kde_mods=Ctrl
            kb_gnome_mods='<Primary>'
            kb_niri_mods=Ctrl
            kb_river_mods=Control
        fi
        kb_mask=$((kb_mask + 4))
    fi
    if [ "$kb_has_alt" = true ]; then
        if [ -n "$kb_display_mods" ]; then
            kb_display_mods="$kb_display_mods + ALT"
            kb_classic_mods="$kb_classic_mods ALT"
            kb_sway_mods="$kb_sway_mods+Alt"
            kb_kde_mods="$kb_kde_mods+Alt"
            kb_gnome_mods="${kb_gnome_mods}<Alt>"
            kb_niri_mods="$kb_niri_mods+Alt"
            kb_river_mods="$kb_river_mods+Alt"
        else
            kb_display_mods=ALT
            kb_classic_mods=ALT
            kb_sway_mods=Alt
            kb_kde_mods=Alt
            kb_gnome_mods='<Alt>'
            kb_niri_mods=Alt
            kb_river_mods=Alt
        fi
        kb_mask=$((kb_mask + 8))
    fi
    [ -n "$kb_display_mods" ] || return 1
    kb_display="$kb_display_mods + $kb_key"
    kb_lower_key=$(printf '%s' "$kb_key" | tr '[:upper:]' '[:lower:]')
    kb_sway_chord="$kb_sway_mods+$kb_lower_key"
    kb_kde_chord="$kb_kde_mods+$kb_key"
    case "$kb_key" in
        F[1-9]|F1[0-2]) kb_gnome_key=$kb_key ;;
        *) kb_gnome_key=$kb_lower_key ;;
    esac
    kb_gnome_chord="${kb_gnome_mods}${kb_gnome_key}"
    kb_niri_chord="$kb_niri_mods+$kb_key"
    kb_river_chord="$kb_river_mods $kb_key"
    return 0
}

hypr_chord_in_use() {
    hyprctl binds 2>/dev/null | awk -v mask="$1" -v key="$2" '
        /^[[:space:]]*modmask:[[:space:]]*/ { m = $2 + 0 }
        /^[[:space:]]*key:[[:space:]]*/ {
            k = tolower($2)
            if (m == (mask + 0) && k == tolower(key)) found = 1
        }
        END { exit(found ? 0 : 1) }
    '
}

sway_chord_in_use() {
    sway_chord_alt=$(printf '%s' "$1" | sed 's/Mod4/$mod/')
    awk -v c1="$1" -v c2="$sway_chord_alt" '
        tolower($1) == "bindsym" {
            for (i = 2; i <= NF; i++) {
                if ($i ~ /^--/) continue
                t = tolower($i)
                if (t == tolower(c1) || t == tolower(c2)) found = 1
                break
            }
        }
        END { exit(found ? 0 : 1) }
    ' "$2"
}

check_chord_in_use() {
    case "$1" in
        hypr) hypr_chord_in_use "$kb_mask" "$kb_key" ;;
        sway) sway_chord_in_use "$kb_sway_chord" "$2" ;;
        kde) kde_chord_in_use "$kb_kde_chord" "$2" ;;
        *) return 1 ;;
    esac
}

# Choose or update a desktop keybind.
# Returns: 0 = apply normalized chord, 1 = skip/abort, 2 = keep existing.
choose_desktop_keybind() {
    kb_backend=$1
    kb_backend_arg=$2
    kb_label=$3
    kb_existing=${4:-}
    kb_existing_norm=
    if [ -n "$kb_existing" ] && normalize_keybind "$kb_existing"; then
        kb_existing_norm=$kb_display
    fi
    kb_existing_shown=${kb_existing_norm:-$kb_existing}

    if [ "$keybind_set" = true ]; then
        kb_input=$keybind_choice
        if ! normalize_keybind "$kb_input"; then
            warn "invalid keybind '$kb_input'; use modifiers and one key, like SUPER + B"
            warn "choose another chord with --keybind CHORD or add the keybind manually"
            return 1
        fi
        if [ -n "$kb_existing_norm" ] && [ "$kb_display" = "$kb_existing_norm" ]; then
            return 2
        fi
        if check_chord_in_use "$kb_backend" "$kb_backend_arg"; then
            warn "$kb_display is already bound in $kb_label."
            warn "choose another chord with --keybind CHORD or add the keybind manually"
            return 1
        fi
        return 0
    fi

    if [ -n "$kb_existing" ]; then
        if ! prompt_tty "BitBar keybind is currently ${kb_existing_shown}. Enter a new chord to change it, or press Enter to keep it: "; then
            [ -n "$kb_existing_norm" ] && normalize_keybind "$kb_existing_norm" >/dev/null 2>&1 || true
            return 2
        fi
        kb_trimmed=$(trim_ws "$answer")
        if [ -z "$kb_trimmed" ] || is_skip_word "$kb_trimmed" || [ "$(printf '%s' "$kb_trimmed" | tr '[:upper:]' '[:lower:]')" = "keep" ]; then
            [ -n "$kb_existing_norm" ] && normalize_keybind "$kb_existing_norm" >/dev/null 2>&1 || true
            return 2
        fi
        kb_input=$kb_trimmed
    else
        if prompt_tty "Preferred keybind for BitBar popup [SUPER + M] (or type 'skip'): "; then
            kb_trimmed=$(trim_ws "$answer")
            if [ -z "$kb_trimmed" ]; then
                kb_input="SUPER + M"
            elif is_skip_word "$kb_trimmed"; then
                say "Skipped keybind setup."
                return 1
            else
                kb_input=$kb_trimmed
            fi
        else
            kb_input="SUPER + M"
        fi
    fi

    while :; do
        if normalize_keybind "$kb_input"; then
            if [ -n "$kb_existing_norm" ] && [ "$kb_display" = "$kb_existing_norm" ]; then
                return 2
            fi
            if ! check_chord_in_use "$kb_backend" "$kb_backend_arg"; then
                return 0
            fi
            warn "$kb_display is already bound in $kb_label."
        else
            warn "invalid keybind '$kb_input'; use modifiers and one key, like SUPER + B"
        fi
        if ! prompt_tty "Choose another keybind (e.g. SUPER + B), or press Enter to keep/skip: "; then
            if [ -n "$kb_existing" ]; then
                warn "no terminal available to choose another keybind; keeping existing keybind"
                [ -n "$kb_existing_norm" ] && normalize_keybind "$kb_existing_norm" >/dev/null 2>&1 || true
                return 2
            fi
            warn "no terminal available to choose another keybind; skipping"
            return 1
        fi
        kb_trimmed=$(trim_ws "$answer")
        if [ -z "$kb_trimmed" ] || is_skip_word "$kb_trimmed"; then
            if [ -n "$kb_existing" ]; then
                say "Kept existing keybind ($kb_existing_shown)."
                [ -n "$kb_existing_norm" ] && normalize_keybind "$kb_existing_norm" >/dev/null 2>&1 || true
                return 2
            fi
            say "Skipped keybind setup."
            return 1
        fi
        kb_input=$kb_trimmed
    done
}

remove_keybind_from_file() {
    kb_file=$1
    [ -f "$kb_file" ] || return 0
    kb_clean=$(mktemp "${TMPDIR:-/tmp}/bitbar-kb.XXXXXX") || return 1
    if awk '
        BEGIN { skip_next = 0; blank_pending = 0 }
        /^[[:space:]]*$/ {
            if (!skip_next) {
                blank_pending++
            }
            next
        }
        /^[[:space:]]*(#|--)[[:space:]]*BitBar keybind \(added by install\.sh\)[[:space:]]*$/ {
            skip_next = 1
            if (blank_pending > 0) blank_pending--
            next
        }
        skip_next == 1 && /bitbar popup/ {
            skip_next = 0
            next
        }
        {
            skip_next = 0
            if (/bitbar popup/ && (/(^|[[:space:]])(hl\.bind|bind[a-z]*|bindsym)[[:space:]]*[( =]/ || /^[[:space:]]*hl\.bind\(/)) {
                next
            }
            while (blank_pending > 0) {
                print ""
                blank_pending--
            }
            print
        }
        END {
            while (blank_pending > 0) {
                print ""
                blank_pending--
            }
        }
    ' "$kb_file" > "$kb_clean"; then
        cat "$kb_clean" > "$kb_file"
    fi
    rm -f -- "$kb_clean"
}

reload_hyprland() {
    if hyprctl reload >/dev/null 2>&1; then
        say "Reloaded Hyprland."
    else
        warn "keybind added, but Hyprland did not reload; run 'hyprctl reload' or log in again"
    fi
}

kde_chord_in_use() {
    [ -f "$2" ] || return 1
    awk -v chord="$1" '
        /^[[:space:]]*#/ || /^[[:space:]]*$/ { next }
        /^\[/ {
            in_bitbar = ($0 ~ /bitbar-popup\.desktop/)
            next
        }
        in_bitbar { next }
        {
            eq = index($0, "=")
            if (eq == 0) next
            k = substr($0, 1, eq - 1)
            if (k == "_k_friendly_name") next
            v = substr($0, eq + 1)
            comma = index(v, ",")
            active = (comma > 0) ? substr(v, 1, comma - 1) : v
            gsub(/\\t/, "\t", active)
            n = split(active, parts, "\t")
            for (i = 1; i <= n; i++) {
                p = parts[i]
                gsub(/^[[:space:]]+|[[:space:]]+$/, "", p)
                if (p != "" && tolower(p) != "none" && tolower(p) == tolower(chord)) {
                    found = 1
                }
            }
        }
        END { exit(found ? 0 : 1) }
    ' "$2"
}



reload_kde_shortcuts() {
    if have kbuildsycoca6; then
        kbuildsycoca6 --noincremental >/dev/null 2>&1 || true
    elif have kbuildsycoca5; then
        kbuildsycoca5 --noincremental >/dev/null 2>&1 || true
    fi
    if have systemctl && systemctl --user is-active --quiet plasma-kglobalaccel.service 2>/dev/null; then
        if systemctl --user restart plasma-kglobalaccel.service >/dev/null 2>&1; then
            say "Reloaded KDE global shortcuts."
            return 0
        fi
    fi
    warn "shortcut added; log out and back in if KDE does not activate it immediately"
}

extract_kde_keybind() {
    [ -f "$1" ] || return 0
    awk '
        /^\[/ { in_bitbar = ($0 ~ /bitbar-popup\.desktop/); next }
        in_bitbar && /^_launch=/ {
            v = substr($0, 9)
            comma = index(v, ",")
            chord = (comma > 0) ? substr(v, 1, comma - 1) : v
            gsub(/Meta/, "SUPER", chord)
            gsub(/Ctrl/, "CTRL", chord)
            gsub(/Alt/, "ALT", chord)
            gsub(/Shift/, "SHIFT", chord)
            print chord
            exit
        }
    ' "$1" 2>/dev/null || true
}

configure_kde_keybind() {
    config_home=$1
    data_home=${XDG_DATA_HOME:-${HOME}/.local/share}
    app_dir=$data_home/applications
    desktop_file=$app_dir/bitbar-popup.desktop
    kglobal_rc=$config_home/kglobalshortcutsrc
    keybind_shell=kde
    if ! have kwriteconfig6 && ! have kwriteconfig5; then
        if [ -f "$desktop_file" ] && grep -F -q 'bitbar popup' "$desktop_file" 2>/dev/null \
            && [ -f "$kglobal_rc" ] && grep -F -q 'bitbar-popup.desktop' "$kglobal_rc" 2>/dev/null; then
            say "BitBar keybind already configured in $kglobal_rc"
            keybind_status=existing
            return 0
        fi
        warn "kwriteconfig6/kwriteconfig5 not found; skipping automatic KDE keybind setup"
        keybind_status=skipped
        return 0
    fi
    existing_chord=
    if [ -f "$desktop_file" ] && grep -F -q 'bitbar popup' "$desktop_file" 2>/dev/null \
        && [ -f "$kglobal_rc" ] && grep -F -q 'bitbar-popup.desktop' "$kglobal_rc" 2>/dev/null; then
        existing_chord=$(extract_kde_keybind "$kglobal_rc")
        [ -n "$existing_chord" ] || existing_chord="configured"
    fi
    kb_rc=0
    choose_desktop_keybind kde "$kglobal_rc" KDE "$existing_chord" || kb_rc=$?
    if [ "$kb_rc" -eq 2 ]; then
        say "BitBar keybind already configured in $kglobal_rc (${kb_display:-$existing_chord})"
        keybind_status=existing
        return 0
    fi
    if [ "$kb_rc" -ne 0 ]; then
        keybind_status=skipped
        return 0
    fi
    if ! mkdir -p -- "$app_dir" "$config_home"; then
        warn "could not create KDE config directories; skipping keybind setup"
        keybind_status=skipped
        return 0
    fi
    if ! printf '[Desktop Entry]\nType=Application\nName=BitBar Popup\nExec=%s popup\nNoDisplay=true\n' \
        "$dest" > "$desktop_file"; then
        warn "could not write $desktop_file; skipping keybind setup"
        keybind_status=skipped
        return 0
    fi
    if [ "${KDE_SESSION_VERSION:-}" = "5" ] && have kwriteconfig5; then
        if ! kwriteconfig5 --file "$kglobal_rc" --group "bitbar-popup.desktop" \
            --key "_k_friendly_name" "BitBar Popup" 2>/dev/null \
            || ! kwriteconfig5 --file "$kglobal_rc" --group "bitbar-popup.desktop" \
            --key "_launch" "${kb_kde_chord},none,Launch BitBar Popup" 2>/dev/null; then
            warn "could not write $kglobal_rc with kwriteconfig5; skipping keybind setup"
            keybind_status=skipped
            return 0
        fi
    elif have kwriteconfig6; then
        if ! kwriteconfig6 --file "$kglobal_rc" --group "services" --group "bitbar-popup.desktop" \
            --key "_k_friendly_name" "BitBar Popup" 2>/dev/null \
            || ! kwriteconfig6 --file "$kglobal_rc" --group "services" --group "bitbar-popup.desktop" \
            --key "_launch" "${kb_kde_chord},none,Launch BitBar Popup" 2>/dev/null; then
            warn "could not write $kglobal_rc with kwriteconfig6; skipping keybind setup"
            keybind_status=skipped
            return 0
        fi
    else
        if ! kwriteconfig5 --file "$kglobal_rc" --group "bitbar-popup.desktop" \
            --key "_k_friendly_name" "BitBar Popup" 2>/dev/null \
            || ! kwriteconfig5 --file "$kglobal_rc" --group "bitbar-popup.desktop" \
            --key "_launch" "${kb_kde_chord},none,Launch BitBar Popup" 2>/dev/null; then
            warn "could not write $kglobal_rc with kwriteconfig5; skipping keybind setup"
            keybind_status=skipped
            return 0
        fi
    fi
    say "Added BitBar keybind ($kb_display / $kb_kde_chord) in KDE ($kglobal_rc)"
    keybind_status=added
    reload_kde_shortcuts
}

detect_other_shell() {
    desktop_upper=$(printf '%s %s' "${XDG_CURRENT_DESKTOP:-}" "${XDG_SESSION_DESKTOP:-}" | tr '[:lower:]' '[:upper:]')
    case "$desktop_upper" in
        *GNOME*) echo gnome; return 0 ;;
        *XFCE*) echo xfce; return 0 ;;
        *COSMIC*) echo cosmic; return 0 ;;
    esac
    if [ -n "${NIRI_SOCKET:-}" ] || [ -f "$config_home/niri/config.kdl" ]; then
        echo niri
        return 0
    fi
    if [ -f "$config_home/river/init" ]; then
        echo river
        return 0
    fi
    if [ -n "${I3SOCK:-}" ] || [ -f "$config_home/i3/config" ]; then
        echo i3
        return 0
    fi
    echo unknown
}

choose_fallback_keybind() {
    kb_input=${keybind_choice:-SUPER + M}
    if [ "$keybind_set" = true ]; then
        if ! normalize_keybind "$kb_input"; then
            warn "invalid keybind '$kb_input'; using SUPER + M in instructions"
            normalize_keybind "SUPER + M"
        fi
        return 0
    fi
    while :; do
        if prompt_tty "Automatic keybind setup is not supported for this shell. Keybind for instructions [SUPER + M]: "; then
            if [ -n "$answer" ]; then
                if normalize_keybind "$answer"; then
                    return 0
                fi
                warn "invalid keybind '$answer'; use modifiers and one key, like SUPER + B"
                continue
            fi
        fi
        normalize_keybind "SUPER + M"
        return 0
    done
}

extract_hypr_keybind() {
    hypr_file=$1
    hypr_mode=$2
    [ -f "$hypr_file" ] || return 0
    if [ "$hypr_mode" = lua ]; then
        sed -n 's/.*hl\.bind("\([^"]*\)".*bitbar popup.*/\1/p' "$hypr_file" 2>/dev/null | head -n 1 || true
    else
        awk '
            /bitbar popup/ && /^[[:space:]]*bind[a-z]*[[:space:]]*=/ {
                sub(/^[^=]*=[[:space:]]*/, "", $0)
                n = split($0, parts, ",")
                if (n >= 3) {
                    mods = parts[1]
                    gsub(/^[[:space:]]+|[[:space:]]+$/, "", mods)
                    gsub(/[[:space:]]+/, " + ", mods)
                    key = parts[2]
                    gsub(/^[[:space:]]+|[[:space:]]+$/, "", key)
                    if (mods != "") print mods " + " key
                    else print key
                    exit
                }
            }
        ' "$hypr_file" 2>/dev/null || true
    fi
}

extract_sway_keybind() {
    [ -f "$1" ] || return 0
    awk '
        /bitbar popup/ && tolower($1) == "bindsym" {
            for (i = 2; i <= NF; i++) {
                if ($i ~ /^--/) continue
                chord = $i
                gsub(/\$mod/, "SUPER", chord)
                gsub(/Mod4/, "SUPER", chord)
                print chord
                exit
            }
        }
    ' "$1" 2>/dev/null || true
}

configure_hyprland_keybind() {
    hypr_dir=$1
    hypr_mode=$2
    if [ "$hypr_mode" = lua ]; then
        keybind_shell=hypr-lua
        hypr_target=$hypr_dir/user.lua
        if ! grep -F -q 'optional("user")' "$hypr_dir/hyprland.lua" 2>/dev/null \
            && ! grep -F -q 'require("user")' "$hypr_dir/hyprland.lua" 2>/dev/null \
            && ! grep -F -q "optional('user')" "$hypr_dir/hyprland.lua" 2>/dev/null \
            && ! grep -F -q "require('user')" "$hypr_dir/hyprland.lua" 2>/dev/null \
            && ! grep -F -q 'require, "user"' "$hypr_dir/hyprland.lua" 2>/dev/null; then
            warn "hyprland.lua does not load user.lua; skipping automatic keybind setup"
            normalize_keybind "${keybind_choice:-SUPER + M}" || normalize_keybind "SUPER + M"
            keybind_status=skipped
            return 0
        fi
    else
        keybind_shell=hypr-conf
        hypr_target=$hypr_dir/hyprland.conf
    fi
    existing_file=
    if grep -R -F -q 'bitbar popup' "$hypr_dir" 2>/dev/null; then
        existing_file=$(grep -R -F -l 'bitbar popup' "$hypr_dir" 2>/dev/null | head -n 1 || true)
    fi
    if [ -n "$existing_file" ] && [ "$existing_file" != "$hypr_target" ]; then
        say "BitBar keybind already configured in $existing_file"
        if [ "$keybind_set" = true ]; then
            warn "existing BitBar keybind is in $existing_file rather than $hypr_target; update it manually to avoid duplicate binds"
        fi
        keybind_status=existing
        return 0
    fi
    existing_chord=
    if [ -f "$hypr_target" ] && grep -F -q 'bitbar popup' "$hypr_target" 2>/dev/null; then
        existing_chord=$(extract_hypr_keybind "$hypr_target" "$hypr_mode")
        [ -n "$existing_chord" ] || existing_chord="configured"
    fi
    if ! have hyprctl || ! hyprctl binds >/dev/null 2>&1; then
        if [ -n "$existing_chord" ]; then
            say "BitBar keybind already configured in $hypr_target ($existing_chord)"
            keybind_status=existing
            return 0
        fi
        warn "could not query live Hyprland keybinds; skipping automatic keybind setup"
        normalize_keybind "${keybind_choice:-SUPER + M}" || normalize_keybind "SUPER + M"
        keybind_status=skipped
        return 0
    fi
    kb_rc=0
    choose_desktop_keybind hypr "" Hyprland "$existing_chord" || kb_rc=$?
    if [ "$kb_rc" -eq 2 ]; then
        say "BitBar keybind already configured in $hypr_target (${kb_display:-$existing_chord})"
        if [ -n "${kb_mask:-}" ] && [ -n "${kb_key:-}" ] && ! hypr_chord_in_use "$kb_mask" "$kb_key"; then
            reload_hyprland
        fi
        keybind_status=existing
        return 0
    fi
    if [ "$kb_rc" -ne 0 ]; then
        normalize_keybind "${keybind_choice:-SUPER + M}" || normalize_keybind "SUPER + M"
        keybind_status=skipped
        return 0
    fi
    if [ -e "$hypr_target" ] && [ ! -f "$hypr_target" ]; then
        warn "$hypr_target is not a regular file; skipping keybind setup"
        keybind_status=skipped
        return 0
    fi
    if [ -n "$existing_chord" ]; then
        remove_keybind_from_file "$hypr_target" || warn "could not clean previous BitBar keybind from $hypr_target"
    fi
    if [ "$hypr_mode" = lua ]; then
        if ! printf '\n-- BitBar keybind (added by install.sh)\nhl.bind("%s", hl.dsp.exec_cmd("%s popup"))\n' \
            "$kb_display" "$dest" >> "$hypr_target"; then
            warn "could not write $hypr_target; skipping keybind setup"
            keybind_status=skipped
            return 0
        fi
    else
        if ! printf '\n# BitBar keybind (added by install.sh)\nbind = %s, %s, exec, %s popup\n' \
            "$kb_classic_mods" "$kb_key" "$dest" >> "$hypr_target"; then
            warn "could not write $hypr_target; skipping keybind setup"
            keybind_status=skipped
            return 0
        fi
    fi
    if [ -n "$existing_chord" ]; then
        say "Updated BitBar keybind to $kb_display in $hypr_target"
    else
        say "Added BitBar keybind ($kb_display) to $hypr_target"
    fi
    keybind_status=added
    reload_hyprland
}

configure_sway_keybind() {
    sway_config=$1
    keybind_shell=sway
    existing_chord=
    if [ -f "$sway_config" ] && grep -F -q 'bitbar popup' "$sway_config" 2>/dev/null; then
        existing_chord=$(extract_sway_keybind "$sway_config")
        [ -n "$existing_chord" ] || existing_chord="configured"
    fi
    if ! have swaymsg || ! swaymsg -t get_version >/dev/null 2>&1; then
        if [ -n "$existing_chord" ]; then
            say "BitBar keybind already configured in $sway_config ($existing_chord)"
            keybind_status=existing
            return 0
        fi
        warn "could not query live Sway session; skipping automatic keybind setup"
        normalize_keybind "${keybind_choice:-SUPER + M}" || normalize_keybind "SUPER + M"
        keybind_status=skipped
        return 0
    fi
    kb_rc=0
    choose_desktop_keybind sway "$sway_config" Sway "$existing_chord" || kb_rc=$?
    if [ "$kb_rc" -eq 2 ]; then
        say "BitBar keybind already configured in $sway_config (${kb_display:-$existing_chord})"
        keybind_status=existing
        return 0
    fi
    if [ "$kb_rc" -ne 0 ]; then
        normalize_keybind "${keybind_choice:-SUPER + M}" || normalize_keybind "SUPER + M"
        keybind_status=skipped
        return 0
    fi
    if [ ! -f "$sway_config" ]; then
        warn "$sway_config is not a regular file; skipping keybind setup"
        keybind_status=skipped
        return 0
    fi
    if [ -n "$existing_chord" ]; then
        remove_keybind_from_file "$sway_config" || warn "could not clean previous BitBar keybind from $sway_config"
    fi
    if ! printf '\n# BitBar keybind (added by install.sh)\nbindsym %s exec %s popup\n' \
        "$kb_sway_chord" "$dest" >> "$sway_config"; then
        warn "could not write $sway_config; skipping keybind setup"
        keybind_status=skipped
        return 0
    fi
    if [ -n "$existing_chord" ]; then
        say "Updated BitBar keybind to $kb_display in $sway_config"
    else
        say "Added BitBar keybind ($kb_display) to $sway_config"
    fi
    keybind_status=added
    if swaymsg reload >/dev/null 2>&1; then
        say "Reloaded Sway."
    else
        warn "keybind added, but Sway did not reload; run 'swaymsg reload' or log in again"
    fi
}

print_keybind_instructions() {
    say ""
    case "$keybind_shell" in
        hypr-conf)
            say "No keybind was added. Add this to ~/.config/hypr/hyprland.conf:"
            say "  bind = $kb_classic_mods, $kb_key, exec, $dest popup"
            ;;
        hypr-lua)
            say "No keybind was added. Add this to ~/.config/hypr/user.lua:"
            say "  hl.bind(\"$kb_display\", hl.dsp.exec_cmd(\"$dest popup\"))"
            ;;
        sway)
            say "No keybind was added. Add this to ~/.config/sway/config:"
            say "  bindsym $kb_sway_chord exec $dest popup"
            ;;
        kde)
            say "No keybind was added. In KDE System Settings -> Keyboard -> Shortcuts, bind $kb_display ($kb_kde_chord) to:"
            say "  $dest popup"
            ;;
        gnome)
            say "Run this command to bind $kb_display in GNOME:"
            say "  d=\"/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/bitbar/\"; b=\"org.gnome.settings-daemon.plugins.media-keys\"; k=\"\$b.custom-keybinding:\$d\"; gsettings set \"\$k\" name \"BitBar\" && gsettings set \"\$k\" command \"$dest popup\" && gsettings set \"\$k\" binding \"$kb_gnome_chord\" && cur=\$(gsettings get \"\$b\" custom-keybindings); case \"\$cur\" in *\"\$d\"*) ;; \"@as []\"|\"[]\") gsettings set \"\$b\" custom-keybindings \"['\$d']\" ;; *) gsettings set \"\$b\" custom-keybindings \"\${cur%]}, '\$d']\" ;; esac"
            ;;
        xfce)
            say "Run this command to bind $kb_display in XFCE:"
            say "  xfconf-query -c xfce4-keyboard-shortcuts -p \"/commands/custom/$kb_gnome_chord\" -n -t string -s \"$dest popup\""
            ;;
        river)
            say "Run this command to bind $kb_display in River (and add it to ~/.config/river/init):"
            say "  riverctl map normal $kb_river_mods $kb_key spawn \"$dest popup\""
            ;;
        niri)
            say "Add this to ~/.config/niri/config.kdl inside binds { ... } for $kb_display:"
            say "  $kb_niri_chord { spawn \"$dest\" \"popup\"; }"
            ;;
        i3)
            say "Add this to ~/.config/i3/config for $kb_display and run 'i3-msg reload':"
            say "  bindsym $kb_sway_chord exec --no-startup-id $dest popup"
            ;;
        *)
            say "Bind $kb_display in your desktop or compositor shortcut settings to run:"
            say "  $dest popup"
            ;;
    esac
}

configure_keybind() {
    if [ "$keybind_enabled" = false ]; then
        say "Skipped keybind setup (--no-keybind)."
        keybind_status=disabled
        return 0
    fi
    config_home=${XDG_CONFIG_HOME:-${HOME}/.config}
    desktop_upper=$(printf '%s %s' "${XDG_CURRENT_DESKTOP:-}" "${XDG_SESSION_DESKTOP:-}" | tr '[:lower:]' '[:upper:]')
    if [ -n "${HYPRLAND_INSTANCE_SIGNATURE:-}" ]; then
        if [ -f "$config_home/hypr/hyprland.lua" ]; then
            configure_hyprland_keybind "$config_home/hypr" lua
            return 0
        fi
        if [ -f "$config_home/hypr/hyprland.conf" ]; then
            configure_hyprland_keybind "$config_home/hypr" conf
            return 0
        fi
    fi
    if [ -n "${SWAYSOCK:-}" ] && [ -f "$config_home/sway/config" ]; then
        configure_sway_keybind "$config_home/sway/config"
        return 0
    fi
    case "${KDE_FULL_SESSION:-}:$desktop_upper" in
        true:*|*:*KDE*|*:*PLASMA*)
            configure_kde_keybind "$config_home"
            return 0
            ;;
    esac
    case "$desktop_upper" in
        *GNOME*|*XFCE*|*COSMIC*)
            keybind_shell=$(detect_other_shell)
            choose_fallback_keybind
            say "Automatic keybind setup is not supported for this shell; printing keybind command for $kb_display."
            keybind_status=unsupported
            return 0
            ;;
    esac
    if [ -n "${NIRI_SOCKET:-}" ] || [ -n "${I3SOCK:-}" ]; then
        keybind_shell=$(detect_other_shell)
        choose_fallback_keybind
        say "Automatic keybind setup is not supported for this shell; printing keybind command for $kb_display."
        keybind_status=unsupported
        return 0
    fi
    if [ -f "$config_home/hypr/hyprland.lua" ]; then
        configure_hyprland_keybind "$config_home/hypr" lua
        return 0
    fi
    if [ -f "$config_home/hypr/hyprland.conf" ]; then
        configure_hyprland_keybind "$config_home/hypr" conf
        return 0
    fi
    if [ -f "$config_home/sway/config" ]; then
        configure_sway_keybind "$config_home/sway/config"
        return 0
    fi
    if [ -f "$config_home/kglobalshortcutsrc" ]; then
        configure_kde_keybind "$config_home"
        return 0
    fi
    keybind_shell=$(detect_other_shell)
    choose_fallback_keybind
    say "Automatic keybind setup is not supported for this shell; printing keybind command for $kb_display."
    keybind_status=unsupported
    return 0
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

    daemon_stat=$("$dest" daemon status 2>/dev/null || true)
    case "$daemon_stat" in
        *"running a different build"*|*"running another build"*)
            if "$dest" daemon restart >/dev/null 2>&1; then
                say "Restarted BitBar daemon on $(installed_version "$dest")"
            else
                warn "BitBar daemon is running a different build (queue active); run 'bitbar daemon restart' when idle"
            fi
            ;;
    esac

    if [ "$run_doctor" = true ]; then
        say ""
        "$dest" doctor 2>&1 || true
    fi

    configure_keybind

    if [ "$show_hints" = true ]; then
        say ""
        say "Try it:"
        say "  bitbar popup"
        say "  bitbar bar"
        say "  bitbar mini"
        if [ "$keybind_status" = added ] || [ "$keybind_status" = existing ]; then
            if [ -n "${kb_display:-}" ]; then
                say ""
                say "Popup keybind: $kb_display ($dest popup)"
            fi
        elif [ "$keybind_status" = disabled ]; then
            say ""
            say "Keybind setup was skipped (--no-keybind)."
        else
            print_keybind_instructions
        fi
        say ""
        say "The installer did not edit your bar configuration."
    fi
}

main() {
    parse_args "$@"
    if [ -n "${BITBAR_KEYBIND:-}" ]; then
        keybind_choice=$BITBAR_KEYBIND
        keybind_set=true
    fi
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
