//! Dense, quiet native Wayland search popup and mini-player surfaces.
//! Fuzzel remains the external fallback when wlr-layer-shell is unavailable.

use crate::daemon;
use crate::search;
use crate::updater::{self, ReleaseInfo, UpdateProgress};
use crate::{
    account_library, addon, daemon_lifecycle,
    palette::{self, Action, Field, Frame, Input, Page as PaletteView, Remove, Row},
    playlist, scrobble,
    settings::{self, Settings},
    track::Track,
    ui::{
        self, Icon, Theme, bgra_a, draw_cover_clipped, draw_disc_cover, draw_icon,
        draw_icon_clipped, draw_panel_frame, draw_text, draw_text_clipped, draw_text_ellipsis,
        draw_text_ellipsis_clipped, fill_rect, fill_rect_clipped, fill_rounded,
        fill_rounded_clipped, format_clock, initials, scaled_dimension, stroke_rounded,
        stroke_rounded_clipped, text_width,
    },
};
use fontdue::{Font, FontSettings};
use reqwest::blocking::Client;
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    delegate_compositor, delegate_keyboard, delegate_layer, delegate_output, delegate_pointer,
    delegate_registry, delegate_seat, delegate_shm,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        Capability, SeatHandler, SeatState,
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers},
        pointer::{AxisScroll, PointerEvent, PointerEventKind, PointerHandler},
    },
    shell::{
        WaylandSurface,
        wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure},
    },
    shm::{Shm, ShmHandler, slot::SlotPool},
};
use std::collections::HashSet;
use std::fs;
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};
use wayland_client::{
    Connection, Dispatch, QueueHandle, delegate_noop, globals::registry_queue_init,
    protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface},
};
use wayland_protocols::wp::{
    fractional_scale::v1::client::{wp_fractional_scale_manager_v1, wp_fractional_scale_v1},
    viewporter::client::{wp_viewport, wp_viewporter},
};

// Search popup geometry per DESIGN.md Section 5.1-5.4 & 5.8
const WIDTH: u32 = 560;
const POPUP_RADIUS: i32 = 16;
const INPUT_HEIGHT: u32 = 46;
const STRIP_HEIGHT: u32 = 32;
const SONG_ROW_HEIGHT: u32 = 44;
const COMMAND_ROW_HEIGHT: u32 = 44;
const VISIBLE_ROWS: usize = 6;
const LIST_HEIGHT: u32 = VISIBLE_ROWS as u32 * SONG_ROW_HEIGHT;
const FOOTER_HEIGHT: u32 = 26;
const MAX_ROWS: usize = 15;
const MAX_HEIGHT: u32 = 1 + INPUT_HEIGHT + STRIP_HEIGHT + 1 + LIST_HEIGHT + 1 + FOOTER_HEIGHT + 1;

// Mini player geometry per DESIGN.md Section 5.5-5.7 (360 base, scaled 5/4 -> 450 logical)
const MINI_WIDTH: u32 = 360;
const MINI_RADIUS: i32 = 8;
const MINI_COLLAPSED_HEIGHT: u32 = 307;
const MINI_TABS_Y: i32 = 274;
const MINI_TAB_H: i32 = 22;
const MINI_DRAWER_Y: u32 = 304;
const MINI_DRAWER_HEAD_Y: i32 = 314;
const MINI_QUEUE_START: u32 = 334;
const MINI_QUEUE_ROW_HEIGHT: u32 = 26;
const MINI_MAX_QUEUE_ROWS: usize = 3;
const MINI_MAX_PLAYLIST_ROWS: usize = 4; // +1 "New playlist" row -> 475px
const MINI_PIPELINE_HEADER_H: i32 = 30;
const MINI_PIPELINE_COLLAPSED_H: i32 = 22;
const MINI_PIPELINE_EXPANDED_H: i32 = 86;
const MINI_PIPELINE_TOTAL_H: u32 = (MINI_PIPELINE_HEADER_H + 4 * MINI_PIPELINE_COLLAPSED_H + MINI_PIPELINE_EXPANDED_H + 10) as u32;
const MINI_BAR_GAP: i32 = 66;

const MINI_DISC_CX: i32 = 180;
const MINI_DISC_CY: i32 = 71;
const MINI_DISC_D: i32 = 120;
const MINI_GROOVE_D: i32 = 44;
const MINI_HOLE_D: i32 = 14;
const MINI_SCRUB_Y: i32 = 192;
const MINI_TRANSPORT_Y: i32 = 212;
const MINI_TRANSPORT_SIZE: i32 = 34;
const MINI_PROGRESS_GUTTER: i32 = 14;
const MINI_VOLUME_Y: i32 = 254;
const MINI_VOLUME_LEFT: i32 = 39;
const MINI_VOLUME_RIGHT: i32 = 52;
const MINI_PLAYLIST_ADD_X: f64 = 322.0;

const MINI_SCALE_NUM: u32 = 5;
const MINI_SCALE_DEN: u32 = 4;

fn mini_logical_dim(base: u32) -> u32 {
    (base * MINI_SCALE_NUM + MINI_SCALE_DEN / 2) / MINI_SCALE_DEN
}

fn mini_base_coord(logical: f64) -> f64 {
    logical * f64::from(MINI_SCALE_DEN) / f64::from(MINI_SCALE_NUM)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PopupMode { Search, Mini }

#[derive(Clone, Copy)]
struct CommandEntry { name: &'static str, description: &'static str, badge: &'static str }

const COMMANDS: [CommandEntry; 11] = [
    CommandEntry { name: "/login", description: "Optional YouTube Music sign-in", badge: "optional" },
    CommandEntry { name: "/quality", description: "Choose audio quality", badge: "auto" },
    CommandEntry { name: "/eq", description: "Five-band equalizer", badge: "Flat" },
    CommandEntry { name: "/playlist", description: "Local & YouTube Music playlists", badge: "open" },
    CommandEntry { name: "/addons", description: "Manage configured add-ons", badge: "manage" },
    CommandEntry { name: "/scrobble", description: "Resonance scrobbling & now playing", badge: "off" },
    CommandEntry { name: "/theme", description: "Dark, light, or liquid glass", badge: "dark" },
    CommandEntry { name: "/settings", description: "Playback and interface settings", badge: "open" },
    CommandEntry { name: "/queue", description: "View current & autoplay queue", badge: "open" },
    CommandEntry { name: "/mini", description: "Open floating mini-player", badge: "open" },
    CommandEntry { name: "/update", description: "Check & install BitBar updates", badge: "check" },
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum BarEdge { Top, Bottom }

#[derive(Clone, Copy, PartialEq, Eq)]
enum MiniDrag { Scrub, Volume }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MiniPanel { Collapsed, Queue, Playlists, Pipeline }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MiniTab { Queue, Playlists, Pipeline, Autoplay }

impl MiniTab {
    const ALL: [Self; 4] = [Self::Queue, Self::Playlists, Self::Pipeline, Self::Autoplay];

    fn rect(self) -> (i32, i32, i32, i32) {
        let y = MINI_TABS_Y;
        match self {
            Self::Queue => (10, y, 88, MINI_TAB_H),
            Self::Playlists => (104, y, 88, MINI_TAB_H),
            Self::Pipeline => (198, y, 88, MINI_TAB_H),
            Self::Autoplay => (292, y, 58, MINI_TAB_H),
        }
    }
}

fn mini_tab_at(x: f64, y: f64) -> Option<MiniTab> {
    MiniTab::ALL.into_iter().find(|tab| {
        let (rx, ry, rw, rh) = tab.rect();
        (f64::from(rx)..=f64::from(rx + rw)).contains(&x)
            && (f64::from(ry)..=f64::from(ry + rh)).contains(&y)
    })
}

fn mini_pipeline_stage_rects(expanded: usize) -> [(usize, i32, i32); 5] {
    let mut out = [(0, 0, 0); 5];
    let mut y = MINI_QUEUE_START as i32;
    for stage in 0..5 {
        let h = if stage == expanded { MINI_PIPELINE_EXPANDED_H } else { MINI_PIPELINE_COLLAPSED_H };
        out[stage] = (stage, y, h);
        y += h;
    }
    out
}

fn mini_pipeline_stage_at(x: f64, y: f64, expanded: usize) -> Option<usize> {
    if !(10.0..=f64::from(MINI_WIDTH - 10)).contains(&x) { return None; }
    mini_pipeline_stage_rects(expanded).into_iter().find_map(|(stage, sy, sh)| {
        (f64::from(sy)..f64::from(sy + sh)).contains(&y).then_some(stage)
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MiniButton { Shuffle, Prev, Toggle, Next, Repeat }

impl MiniButton {
    const ALL: [Self; 5] = [Self::Shuffle, Self::Prev, Self::Toggle, Self::Next, Self::Repeat];

    /// Transport X centres from DESIGN.md 5.5 (`[68, 137, 180, 223, 293]` at width 360).
    fn center(self, width: i32) -> i32 {
        let offset = width / 2 - 180;
        match self {
            Self::Shuffle => 68 + offset,
            Self::Prev => 137 + offset,
            Self::Toggle => width / 2,
            Self::Next => 223 + offset,
            Self::Repeat => 293 + offset,
        }
    }

    fn hit_half_width(self) -> f64 {
        match self {
            Self::Prev | Self::Toggle | Self::Next => f64::from(MINI_TRANSPORT_SIZE / 2),
            Self::Shuffle | Self::Repeat => 14.0,
        }
    }

    fn command(self) -> &'static str {
        match self { Self::Prev => "prev", Self::Toggle => "toggle", Self::Next => "next", Self::Shuffle => "shuffle", Self::Repeat => "repeat" }
    }
}

fn mini_button_at(width: i32, x: f64, y: f64) -> Option<MiniButton> {
    if !(f64::from(MINI_TRANSPORT_Y)..f64::from(MINI_TRANSPORT_Y + MINI_TRANSPORT_SIZE)).contains(&y) { return None; }
    MiniButton::ALL.into_iter().find(|button| {
        let half = button.hit_half_width();
        let dx = x - f64::from(button.center(width));
        if *button == MiniButton::Toggle {
            let dy = y - f64::from(MINI_TRANSPORT_Y + MINI_TRANSPORT_SIZE / 2);
            dx * dx + dy * dy <= half * half
        } else {
            dx.abs() <= half
        }
    })
}

#[derive(Clone, Copy, Debug, Default)]
struct ScrollState {
    current: f64,
    target: f64,
}

impl ScrollState {
    fn reset(&mut self) {
        self.current = 0.0;
        self.target = 0.0;
    }

    fn max_px(total: usize, visible: usize, row_h: u32) -> f64 {
        total.saturating_sub(visible) as f64 * f64::from(row_h)
    }

    fn scroll_by(&mut self, delta_px: f64, max_px: f64, immediate_fraction: f64) {
        self.target = (self.target + delta_px).clamp(0.0, max_px);
        if immediate_fraction > 0.0 {
            self.current = (self.current + delta_px * immediate_fraction).clamp(0.0, max_px);
        }
    }

    fn ensure_visible(&mut self, index: usize, visible: usize, row_h: u32, max_px: f64) {
        let rh = f64::from(row_h);
        let top = index as f64 * rh;
        let view_h = visible as f64 * rh;
        if top < self.target {
            self.target = top.clamp(0.0, max_px);
        } else if top + rh > self.target + view_h {
            self.target = (top + rh - view_h).clamp(0.0, max_px);
        }
    }

    fn step(&mut self, dt_secs: f64) -> bool {
        let diff = self.target - self.current;
        if diff.abs() < 0.35 {
            let moved = diff != 0.0;
            self.current = self.target;
            return moved;
        }
        let alpha = 1.0 - (-28.0 * dt_secs.clamp(0.001, 0.05)).exp();
        self.current += diff * alpha;
        true
    }

    fn animating(&self) -> bool {
        (self.target - self.current).abs() >= 0.35
    }
}

struct MiniBackdrop {
    layer: LayerSurface,
    viewport: wp_viewport::WpViewport,
    pool: SlotPool,
    configured: bool,
}

fn search_result_at(width: u32, x: f64, y: f64, list_top: u32, visible: usize, scroll_px: f64, total: usize) -> Option<usize> {
    if total == 0 || !(1.0..f64::from(width.saturating_sub(1))).contains(&x) { return None; }
    let list_bottom = f64::from(list_top) + f64::from(visible.min(total) as u32 * SONG_ROW_HEIGHT);
    if y < f64::from(list_top) || y >= list_bottom { return None; }
    let index = ((y - f64::from(list_top) + scroll_px.max(0.0)) / f64::from(SONG_ROW_HEIGHT)) as usize;
    (index < total).then_some(index)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StripHit { Action, Dismiss }

fn update_strip_hit(width: u32, x: f64, y: f64, strip_top: u32) -> Option<StripHit> {
    if !(f64::from(strip_top)..f64::from(strip_top + STRIP_HEIGHT)).contains(&y) { return None; }
    let w = f64::from(width);
    if (w - 30.0..=w - 10.0).contains(&x) {
        return Some(StripHit::Dismiss);
    }
    if (w - 150.0..=w - 34.0).contains(&x) {
        return Some(StripHit::Action);
    }
    None
}

enum PaletteCompletion {
    Addon(String),
    Login,
    AccountLibrary(account_library::Listing<account_library::Playlist>),
    Accounts(Vec<account_library::Account>),
    AccountTracks(account_library::Listing<Track>),
    PlayingAccountPlaylist,
    MiniAccountPlaylists(Vec<account_library::Playlist>),
    MiniPlayTracks(Vec<Track>),
    AddedAccountPlaylist(String),
    ResonanceConnected(scrobble::ScrobbleStatus),
}

impl PopupMode {
    fn width(self) -> u32 { if self == Self::Mini { MINI_WIDTH } else { WIDTH } }
}

fn mini_bar_edge() -> BarEdge {
    let bottom = ["BITBAR_BAR_POSITION", "BITCHORD_BAR_POSITION"].into_iter().any(|name| {
        std::env::var(name).is_ok_and(|value| value.eq_ignore_ascii_case("bottom"))
    });
    if bottom { BarEdge::Bottom } else { BarEdge::Top }
}

fn mini_window_height(panel: MiniPanel, status: Option<&daemon::Status>, playlist_rows: usize) -> u32 {
    match panel {
        MiniPanel::Collapsed => MINI_COLLAPSED_HEIGHT,
        MiniPanel::Queue => {
            let rows = status.map(|s| s.up_next.len().min(MINI_MAX_QUEUE_ROWS)).unwrap_or(0).max(1) as u32;
            MINI_QUEUE_START + rows * MINI_QUEUE_ROW_HEIGHT + 11
        }
        MiniPanel::Playlists => {
            // Up to 4 playlists + 1 "New playlist" row = 5 rows = 475 base height per DESIGN.md.
            let visible_lists = playlist_rows.min(MINI_MAX_PLAYLIST_ROWS).max(1);
            MINI_QUEUE_START + (visible_lists as u32 + 1) * MINI_QUEUE_ROW_HEIGHT + 11
        }
        MiniPanel::Pipeline => MINI_DRAWER_Y + MINI_PIPELINE_TOTAL_H,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MiniLaunchOptions {
    pub anchor_x: Option<i32>,
    pub anchor_y: Option<i32>,
    pub screen_width: Option<i32>,
}

fn mini_margins(edge: BarEdge, window_width: i32, options: MiniLaunchOptions) -> (Anchor, (i32, i32, i32, i32)) {
    if let Some(anchor_x) = options.anchor_x {
        let screen_w = options.screen_width.unwrap_or(1536).max(window_width + 16);
        let left = (anchor_x - window_width / 2).clamp(8, (screen_w - window_width - 8).max(8));
        let gap = options.anchor_y.unwrap_or(MINI_BAR_GAP).max(0);
        match edge {
            BarEdge::Top => (Anchor::TOP | Anchor::LEFT, (gap, 0, 0, left)),
            BarEdge::Bottom => (Anchor::BOTTOM | Anchor::LEFT, (0, 0, gap, left)),
        }
    } else {
        match edge {
            BarEdge::Top => (Anchor::TOP, (MINI_BAR_GAP, 0, 0, 0)),
            BarEdge::Bottom => (Anchor::BOTTOM, (0, 0, MINI_BAR_GAP, 0)),
        }
    }
}

pub fn run() -> Result<Option<String>, String> {
    run_mode(PopupMode::Search, MiniLaunchOptions::default())
}

pub fn run_mini_at(options: MiniLaunchOptions) -> Result<(), String> {
    if toggle_existing_mini()? { return Ok(()); }
    run_mode(PopupMode::Mini, options).map(|_| ())
}

fn spawn_mini() -> Result<(), String> {
    let executable = std::env::current_exe().map_err(|_| "could not locate the bitbar executable".to_owned())?;
    Command::new(executable)
        .arg("mini")
        .process_group(0)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|_| "could not open the mini-player".to_owned())?;
    Ok(())
}

fn mini_control_path() -> Result<PathBuf, String> { Ok(daemon::runtime_dir()?.join("mini.sock")) }

fn toggle_existing_mini() -> Result<bool, String> {
    let path = mini_control_path()?;
    match UnixStream::connect(path) {
        Ok(_stream) => Ok(true),
        Err(error) if matches!(error.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused) => Ok(false),
        Err(_) => Err("could not contact the running mini-player".into()),
    }
}

struct MiniControl { listener: UnixListener, path: PathBuf }

impl MiniControl {
    fn bind() -> Result<Self, String> {
        let directory = daemon::runtime_dir()?;
        fs::create_dir_all(&directory).map_err(|_| "could not create the mini-player runtime directory".to_owned())?;
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o700)).map_err(|_| "could not secure the mini-player runtime directory".to_owned())?;
        let path = directory.join("mini.sock");
        if path.exists() {
            let metadata = fs::symlink_metadata(&path).map_err(|_| "could not inspect the mini-player control socket".to_owned())?;
            if !metadata.file_type().is_socket() { return Err("mini-player control path exists and is not a socket".into()); }
            match UnixStream::connect(&path) {
                Ok(_) => return Err("mini-player is already open".into()),
                Err(error) if matches!(error.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused) => {
                    fs::remove_file(&path).map_err(|_| "could not remove a stale mini-player socket".to_owned())?;
                }
                Err(_) => return Err("could not inspect the existing mini-player socket".into()),
            }
        }
        let listener = UnixListener::bind(&path).map_err(|_| "could not create the mini-player toggle socket".to_owned())?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).map_err(|_| "could not secure the mini-player toggle socket".to_owned())?;
        listener.set_nonblocking(true).map_err(|_| "could not configure the mini-player toggle socket".to_owned())?;
        Ok(Self { listener, path })
    }
}

impl Drop for MiniControl {
    fn drop(&mut self) { let _ = fs::remove_file(&self.path); }
}

#[derive(Clone, Default)]
struct UpdateUiState {
    stage: String,
    downloaded: u64,
    total: Option<u64>,
    ready_exe: Option<PathBuf>,
    ready_tag: String,
    up_to_date: bool,
    error: Option<String>,
}

impl UpdateUiState {
    fn restart_exe_if_ready(&self) -> Option<PathBuf> {
        self.ready_exe.clone()
    }
}

fn format_mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
}

fn history_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))?;
    Some(base.join("bitchord").join("search_history.txt"))
}

fn load_search_history() -> Vec<String> {
    let Some(path) = history_path() else { return Vec::new(); };
    let Ok(text) = fs::read_to_string(path) else { return Vec::new(); };
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('/'))
        .take(64)
        .map(str::to_owned)
        .collect()
}

fn save_search_history(history: &[String]) {
    let Some(path) = history_path() else { return; };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let content = history.iter().take(64).cloned().collect::<Vec<_>>().join("\n");
    let _ = fs::write(path, content);
}

fn ghost_completion(query: &str, candidates: &[String]) -> Option<String> {
    if query.is_empty() || query.starts_with('/') { return None; }
    let q_chars = query.chars().count();
    let q_lower = query.to_ascii_lowercase();
    for cand in candidates {
        let c_lower = cand.to_ascii_lowercase();
        if c_lower.starts_with(&q_lower) && cand.chars().count() > q_chars {
            let suffix: String = cand.chars().skip(q_chars).collect();
            if !suffix.is_empty() {
                return Some(suffix);
            }
        }
    }
    None
}

fn run_mode(mode: PopupMode, mini_options: MiniLaunchOptions) -> Result<Option<String>, String> {
    let (outcome, restart_exe) = run_mode_inner(mode, mini_options)?;
    if let Some(exe_path) = restart_exe {
        let error = Command::new(&exe_path).arg("popup").exec();
        return Err(format!("Updated BitBar, but could not restart popup: {error}"));
    }
    Ok(outcome)
}

fn run_mode_inner(mode: PopupMode, mini_options: MiniLaunchOptions) -> Result<(Option<String>, Option<PathBuf>), String> {
    let initial_status = fetch_status();
    let available_update = if mode == PopupMode::Search { updater::cached_update() } else { None };
    let update_check_rx = if mode == PopupMode::Search {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || { let _ = tx.send(updater::check_for_update().ok().flatten()); });
        Some(rx)
    } else {
        None
    };
    let mini_control = if mode == PopupMode::Mini { Some(MiniControl::bind()?) } else { None };
    let connection = Connection::connect_to_env().map_err(|_| "Wayland display connection is unavailable".to_owned())?;
    let (globals, mut event_queue) = registry_queue_init(&connection).map_err(|_| "could not read Wayland globals".to_owned())?;
    let qh = event_queue.handle();
    let compositor = CompositorState::bind(&globals, &qh).map_err(|_| "Wayland compositor is unavailable".to_owned())?;
    let layer_shell = LayerShell::bind(&globals, &qh).map_err(|_| "wlr-layer-shell is unavailable".to_owned())?;
    let viewporter: wp_viewporter::WpViewporter = globals.bind(&qh, 1..=1, ())
        .map_err(|_| "Wayland viewporter is unavailable".to_owned())?;
    let fractional_scale_manager: wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1 = globals.bind(&qh, 1..=1, ())
        .map_err(|_| "Wayland fractional scaling is unavailable".to_owned())?;
    let shm = Shm::bind(&globals, &qh).map_err(|_| "Wayland shared-memory buffers are unavailable".to_owned())?;
    let font = load_font("Inter").or_else(|| load_font("JetBrains Mono"))
        .ok_or_else(|| "could not find Inter or JetBrains Mono through fontconfig".to_owned())?;
    let mono_font = load_font("JetBrains Mono").unwrap_or_else(|| font.clone());

    let (width, height) = if mode == PopupMode::Mini {
        (mini_logical_dim(MINI_WIDTH), mini_logical_dim(mini_window_height(MiniPanel::Queue, initial_status.as_ref(), 1)))
    } else {
        let home_count = home_tracks(initial_status.as_ref()).len().min(VISIBLE_ROWS) as u32;
        let strip = if available_update.is_some() { STRIP_HEIGHT } else { 0 };
        let h = if home_count == 0 {
            1 + INPUT_HEIGHT + strip + 1
        } else {
            let total = home_tracks(initial_status.as_ref()).len();
            let foot = if total > VISIBLE_ROWS { 1 + FOOTER_HEIGHT } else { 0 };
            1 + INPUT_HEIGHT + strip + 1 + home_count * SONG_ROW_HEIGHT + foot + 1
        };
        (mode.width(), h)
    };
    let backdrop = if mode == PopupMode::Mini {
        // Transparent click-catcher layer below `bitbar-mini` so clicking anywhere outside closes it.
        let b_surface = compositor.create_surface(&qh);
        let b_viewport = viewporter.get_viewport(&b_surface, &qh, ());
        b_surface.set_buffer_scale(1);
        let b_layer = layer_shell.create_layer_surface(&qh, b_surface, Layer::Overlay, Some("bitbar-mini-backdrop"), None);
        b_layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
        b_layer.set_exclusive_zone(-1);
        b_layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        b_layer.set_size(0, 0);
        b_layer.commit();
        let b_pool = SlotPool::new(16, &shm).map_err(|_| "could not allocate mini-player backdrop buffer".to_owned())?;
        Some(MiniBackdrop { layer: b_layer, viewport: b_viewport, pool: b_pool, configured: false })
    } else {
        None
    };

    let surface = compositor.create_surface(&qh);
    let viewport = viewporter.get_viewport(&surface, &qh, ());
    let fractional_scale = fractional_scale_manager.get_fractional_scale(&surface, &qh, ());
    surface.set_buffer_scale(1);
    viewport.set_destination(width as i32, height as i32);
    let namespace = if mode == PopupMode::Mini { "bitbar-mini" } else { "bitbar-popup" };
    let bar_edge = if mode == PopupMode::Mini { Some(mini_bar_edge()) } else { None };
    let layer = layer_shell.create_layer_surface(&qh, surface, Layer::Overlay, Some(namespace), None);
    if mini_options.anchor_x.is_some() || mini_options.anchor_y.is_some() {
        layer.set_exclusive_zone(-1);
    }
    let (anchor, margins) = match bar_edge {
        Some(edge) => mini_margins(edge, width as i32, mini_options),
        None => (Anchor::TOP, (96, 0, 0, 0)),
    };
    layer.set_anchor(anchor);
    layer.set_margin(margins.0, margins.1, margins.2, margins.3);
    layer.set_keyboard_interactivity(if mode == PopupMode::Mini { KeyboardInteractivity::OnDemand } else { KeyboardInteractivity::Exclusive });
    layer.set_size(width, height);
    layer.commit();

    let pool_width = if mode == PopupMode::Mini { mini_logical_dim(MINI_WIDTH) } else { WIDTH };
    let pool = SlotPool::new((pool_width * MAX_HEIGHT.max(600) * 4 * 2) as usize, &shm)
        .map_err(|_| "could not allocate the popup drawing buffer".to_owned())?;
    let (cover_tx, cover_rx) = mpsc::channel();
    let mut app = Spotlight {
        registry_state: RegistryState::new(&globals),
        seat_state: SeatState::new(&globals, &qh),
        output_state: OutputState::new(&globals, &qh),
        shm,
        layer,
        backdrop,
        pool,
        mini_control,
        _viewporter: viewporter,
        viewport,
        _fractional_scale_manager: fractional_scale_manager,
        _fractional_scale: fractional_scale,
        scale_120: 120,
        mode,
        width,
        height,
        configured: false,
        exit: false,
        dirty: false,
        frame_pending: false,
        last_anim_tick: Instant::now(),
        keyboard: None,
        pointer: None,
        drag_target: None,
        drag_value: 0.0,
        mini_hover: None,
        mini_hover_row: None,
        mini_hover_plus: false,
        mini_panel: MiniPanel::Queue,
        mini_pipeline_stage: 0,
        mini_playlists: Vec::new(),
        mini_account_playlists: Vec::new(),
        mini_playlists_loaded: false,
        mini_playlist_scroll: ScrollState::default(),
        mini_queue_scroll: ScrollState::default(),
        mini_added_flash: None,
        mini_new_playlist: None,
        disc_angle: 0.0,
        disc_last_tick: Instant::now(),
        modifiers: Modifiers::default(),
        font,
        mono_font,
        query: String::new(),
        searched_query: String::new(),
        search_scroll: ScrollState::default(),
        search_hover_row: None,
        search_strip_hover: None,
        search_history: load_search_history(),
        saved_playlist_names: playlist::list().into_iter().map(|p| p.name).collect(),
        command_palette: false,
        command_query: String::new(),
        command_selected: 0,
        command_scroll: ScrollState::default(),
        palette_view: PaletteView::Commands,
        palette_items: Vec::new(),
        palette_history: Vec::new(),
        page_filter: None,
        palette_input: None,
        palette_job: None,
        eq_band: None,
        settings: Settings::load(),
        results: Vec::new(),
        covers: Vec::new(),
        cover_tx,
        cover_rx,
        covers_pending: HashSet::new(),
        status: initial_status,
        last_status_poll: Instant::now(),
        selected: 0,
        message: String::new(),
        outcome: None,
        available_update,
        dismissed_update_tag: None,
        update_check_rx,
        update_progress_rx: None,
        update_state: None,
        restart_on_exit: None,
    };
    app.sync_visible_covers();
    while !app.exit {
        let is_actively_playing = mode == PopupMode::Mini
            && app.status.as_ref().is_some_and(|s| s.playing && !s.paused);
        let animating = app.has_active_scroll() || app.dirty;
        let fast_poll = app.update_check_rx.is_some()
            || app.update_progress_rx.is_some()
            || !app.covers_pending.is_empty()
            || is_actively_playing
            || animating;
        let needs_poll = mode == PopupMode::Mini || app.showing_home_queue() || app.palette_job.is_some() || fast_poll;
        if !needs_poll {
            event_queue.blocking_dispatch(&mut app).map_err(|_| "Wayland event loop failed".to_owned())?;
            continue;
        }
        event_queue.dispatch_pending(&mut app).map_err(|_| "Wayland event loop failed".to_owned())?;
        let mut updated = app.step_animations();
        if (mode == PopupMode::Mini || app.showing_home_queue()) && app.last_status_poll.elapsed() >= Duration::from_millis(500) {
            app.refresh_status(&qh);
        }
        if is_actively_playing {
            let dt = app.disc_last_tick.elapsed().as_secs_f32();
            if dt >= 0.08 {
                app.disc_angle = (app.disc_angle + dt * (std::f32::consts::TAU / 20.0)) % std::f32::consts::TAU;
                app.disc_last_tick = Instant::now();
                updated = true;
            }
        } else {
            app.disc_last_tick = Instant::now();
        }
        if app.finish_palette_job() { updated = true; }
        if app.poll_covers() { updated = true; }
        if app.poll_update_check() { updated = true; }
        if app.poll_update_progress() { updated = true; }
        if updated { app.request_redraw(&qh); }
        let fast_poll = app.update_check_rx.is_some()
            || app.update_progress_rx.is_some()
            || !app.covers_pending.is_empty()
            || is_actively_playing
            || app.has_active_scroll()
            || app.dirty;
        if !(mode == PopupMode::Mini || app.showing_home_queue() || app.palette_job.is_some() || fast_poll) { continue; }
        let _ = connection.flush();
        let Some(read_guard) = event_queue.prepare_read() else { continue; };
        let mut poll_fds = [
            libc::pollfd { fd: connection.as_fd().as_raw_fd(), events: libc::POLLIN, revents: 0 },
            libc::pollfd {
                fd: app.mini_control.as_ref().map(|control| control.listener.as_raw_fd()).unwrap_or(-1),
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        let fd_count = if app.mini_control.is_some() { 2 } else { 1 };
        let timeout_ms = if app.has_active_scroll() || app.dirty { 6 } else if is_actively_playing { 80 } else if fast_poll { 50 } else { 250 };
        let ready = unsafe { libc::poll(poll_fds.as_mut_ptr(), fd_count, timeout_ms) };
        if ready < 0 {
            let error = std::io::Error::last_os_error();
            drop(read_guard);
            if error.kind() == std::io::ErrorKind::Interrupted { continue; }
            return Err("Wayland event polling failed".into());
        }
        if fd_count == 2 && poll_fds[1].revents & libc::POLLIN != 0 {
            if let Some(control) = app.mini_control.as_ref() { let _ = control.listener.accept(); }
            app.exit = true;
        }
        if ready > 0 && poll_fds[0].revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0 {
            match read_guard.read() {
                Ok(_) => { event_queue.dispatch_pending(&mut app).map_err(|_| "Wayland event loop failed".to_owned())?; }
                Err(wayland_client::backend::WaylandError::Io(error)) if error.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(error) => return Err(format!("Wayland event read failed: {error}")),
            }
        } else {
            drop(read_guard);
        }
    }
    Ok((app.outcome, app.restart_on_exit))
}

fn fetch_status() -> Option<daemon::Status> {
    daemon::send(&daemon::Request { cmd: "status".into(), query: String::new(), value: None, tracks: Vec::new(), index: 0 })
        .ok()?.status
}

fn load_font(family: &str) -> Option<Font> {
    let output = Command::new("fc-match").args(["-f", "%{file}", family]).output().ok()?;
    let path = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
    let bytes = std::fs::read(path).ok()?;
    Font::from_bytes(bytes, FontSettings::default()).ok()
}

fn cover_client() -> Option<&'static Client> {
    static CLIENT: std::sync::OnceLock<Option<Client>> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| {
        crate::tls::ensure_ring_provider();
        Client::builder().connect_timeout(Duration::from_secs(1)).timeout(Duration::from_secs(3))
            .user_agent("bitbar/0.1")
            .build().ok()
    }).as_ref()
}

fn cover_cache() -> &'static std::sync::Mutex<std::collections::HashMap<String, Vec<u8>>> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, Vec<u8>>>> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn cached_cover(url: &str) -> Option<Vec<u8>> {
    if url.is_empty() { return None; }
    cover_cache().lock().ok()?.get(url).cloned()
}

fn fetch_cover(client: &Client, url: &str) -> Option<Vec<u8>> {
    if !url.starts_with("https://") { return None; }
    let response = client.get(url).send().ok()?;
    if !response.status().is_success() || response.content_length().is_some_and(|size| size > 2_000_000) { return None; }
    let bytes = response.bytes().ok()?;
    if bytes.len() > 2_000_000 { return None; }
    image::load_from_memory(&bytes).ok().map(|image| {
        image.resize_exact(ui::COVER_CACHE_SIZE, ui::COVER_CACHE_SIZE, image::imageops::FilterType::Triangle).to_rgba8().into_raw()
    })
}

struct Spotlight {
    registry_state: RegistryState,
    seat_state: SeatState,
    output_state: OutputState,
    shm: Shm,
    layer: LayerSurface,
    backdrop: Option<MiniBackdrop>,
    pool: SlotPool,
    mini_control: Option<MiniControl>,
    _viewporter: wp_viewporter::WpViewporter,
    viewport: wp_viewport::WpViewport,
    _fractional_scale_manager: wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
    _fractional_scale: wp_fractional_scale_v1::WpFractionalScaleV1,
    scale_120: u32,
    mode: PopupMode,
    width: u32,
    height: u32,
    configured: bool,
    exit: bool,
    dirty: bool,
    frame_pending: bool,
    last_anim_tick: Instant,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    drag_target: Option<MiniDrag>,
    drag_value: f64,
    mini_hover: Option<MiniButton>,
    mini_hover_row: Option<usize>,
    mini_hover_plus: bool,
    mini_panel: MiniPanel,
    mini_pipeline_stage: usize,
    mini_playlists: Vec<playlist::Playlist>,
    mini_account_playlists: Vec<account_library::Playlist>,
    mini_playlists_loaded: bool,
    mini_playlist_scroll: ScrollState,
    mini_queue_scroll: ScrollState,
    mini_added_flash: Option<(String, Instant)>,
    mini_new_playlist: Option<String>,
    disc_angle: f32,
    disc_last_tick: Instant,
    modifiers: Modifiers,
    font: Font,
    mono_font: Font,
    query: String,
    searched_query: String,
    search_scroll: ScrollState,
    search_hover_row: Option<usize>,
    search_strip_hover: Option<StripHit>,
    search_history: Vec<String>,
    saved_playlist_names: Vec<String>,
    command_palette: bool,
    command_query: String,
    command_selected: usize,
    command_scroll: ScrollState,
    palette_view: PaletteView,
    palette_items: Vec<Row>,
    palette_history: Vec<Frame>,
    page_filter: Option<String>,
    palette_input: Option<Input>,
    palette_job: Option<Receiver<Result<PaletteCompletion, String>>>,
    eq_band: Option<usize>,
    settings: Settings,
    results: Vec<Track>,
    covers: Vec<Option<Vec<u8>>>,
    cover_tx: Sender<(String, Option<Vec<u8>>)>,
    cover_rx: Receiver<(String, Option<Vec<u8>>)>,
    covers_pending: HashSet<String>,
    status: Option<daemon::Status>,
    last_status_poll: Instant,
    selected: usize,
    message: String,
    outcome: Option<String>,
    available_update: Option<ReleaseInfo>,
    dismissed_update_tag: Option<String>,
    update_check_rx: Option<Receiver<Option<ReleaseInfo>>>,
    update_progress_rx: Option<Receiver<UpdateProgress>>,
    update_state: Option<UpdateUiState>,
    restart_on_exit: Option<PathBuf>,
}

fn home_tracks(status: Option<&daemon::Status>) -> Vec<Track> {
    let Some(status) = status else { return Vec::new(); };
    let Some(current) = status.track.as_ref() else { return Vec::new(); };
    let mut list = Vec::with_capacity(1 + status.up_next.len().min(MAX_ROWS - 1));
    list.push(current.clone());
    list.extend(status.up_next.iter().take(MAX_ROWS - 1).cloned());
    list
}

impl Spotlight {
    fn showing_home_queue(&self) -> bool {
        self.mode == PopupMode::Search
            && !self.command_palette
            && self.query.trim().is_empty()
            && self.results.is_empty()
            && self.status.as_ref().is_some_and(|status| status.track.is_some())
    }

    fn visible_search_tracks(&self) -> Vec<Track> {
        if !self.results.is_empty() {
            self.results.clone()
        } else if self.showing_home_queue() {
            home_tracks(self.status.as_ref())
        } else {
            Vec::new()
        }
    }

    fn visible_search_count(&self) -> usize {
        if !self.results.is_empty() {
            self.results.len().min(MAX_ROWS)
        } else if self.showing_home_queue() {
            home_tracks(self.status.as_ref()).len().min(MAX_ROWS)
        } else {
            0
        }
    }

    fn has_update_strip(&self) -> bool {
        if self.command_palette { return false; }
        if self.update_state.is_some() { return true; }
        self.available_update
            .as_ref()
            .is_some_and(|info| self.dismissed_update_tag.as_deref() != Some(info.tag.as_str()))
    }

    fn search_list_top(&self) -> u32 {
        1 + INPUT_HEIGHT + if self.has_update_strip() { STRIP_HEIGHT } else { 0 } + 1
    }

    fn ghost_suffix(&self) -> Option<String> {
        if self.command_palette || self.query.is_empty() || self.query.starts_with('/') {
            return None;
        }
        let mut candidates = Vec::new();
        for t in &self.results {
            candidates.push(t.title.clone());
            if !t.artist.is_empty() { candidates.push(t.artist.clone()); }
        }
        candidates.extend(self.search_history.iter().cloned());
        if let Some(status) = self.status.as_ref() {
            if let Some(track) = status.track.as_ref() {
                candidates.push(track.title.clone());
                if !track.artist.is_empty() { candidates.push(track.artist.clone()); }
            }
            for t in &status.up_next {
                candidates.push(t.title.clone());
            }
        }
        candidates.extend(self.saved_playlist_names.iter().cloned());
        ghost_completion(&self.query, &candidates)
    }

    fn desired_height(&self) -> u32 {
        if self.mode == PopupMode::Mini {
            return mini_window_height(self.mini_panel, self.status.as_ref(), self.mini_playlist_rows_len());
        }
        if self.command_palette {
            let content = if self.palette_input.is_some() { 58 } else { match self.palette_view {
                PaletteView::Commands => self.matching_commands().len().clamp(1, VISIBLE_ROWS) as u32 * COMMAND_ROW_HEIGHT,
                PaletteView::Eq => COMMAND_ROW_HEIGHT + 128,
                PaletteView::Update => 104,
                _ => self.matching_rows().len().clamp(1, VISIBLE_ROWS) as u32 * COMMAND_ROW_HEIGHT,
            }};
            let err_foot = if !self.message.is_empty() && self.palette_view != PaletteView::Update { FOOTER_HEIGHT + 1 } else { 0 };
            return (1 + INPUT_HEIGHT + 1 + content + err_foot + 1).min(MAX_HEIGHT);
        }
        let strip = if self.has_update_strip() { STRIP_HEIGHT } else { 0 };
        let visible = self.visible_search_count();
        if visible == 0 {
            let msg_strip = if !self.message.is_empty() && self.message != "Type a song, artist, or album" { STRIP_HEIGHT } else { 0 };
            return (1 + INPUT_HEIGHT + strip + msg_strip + 1).min(MAX_HEIGHT);
        }
        let shown = visible.min(VISIBLE_ROWS) as u32;
        let footer = if visible > VISIBLE_ROWS { 1 + FOOTER_HEIGHT } else { 0 };
        (1 + INPUT_HEIGHT + strip + 1 + shown * SONG_ROW_HEIGHT + footer + 1).min(MAX_HEIGHT)
    }

    fn has_active_scroll(&self) -> bool {
        self.search_scroll.animating()
            || self.command_scroll.animating()
            || self.mini_playlist_scroll.animating()
            || self.mini_queue_scroll.animating()
    }

    fn step_animations(&mut self) -> bool {
        let dt = self.last_anim_tick.elapsed().as_secs_f64();
        self.last_anim_tick = Instant::now();
        let a = self.search_scroll.step(dt);
        let b = self.command_scroll.step(dt);
        let c = self.mini_playlist_scroll.step(dt);
        let d = self.mini_queue_scroll.step(dt);
        a || b || c || d
    }

    fn request_redraw(&mut self, qh: &QueueHandle<Self>) {
        if !self.configured { return; }
        if !self.frame_pending {
            self.redraw(qh);
        } else {
            self.dirty = true;
        }
    }

    fn redraw(&mut self, qh: &QueueHandle<Self>) {
        if !self.configured { return; }
        self.dirty = false;
        let (base_w, base_h) = if self.mode == PopupMode::Mini {
            (MINI_WIDTH, self.desired_height())
        } else {
            (WIDTH, self.desired_height())
        };
        let (logical_w, logical_h) = if self.mode == PopupMode::Mini {
            (mini_logical_dim(base_w), mini_logical_dim(base_h))
        } else {
            (base_w, base_h)
        };
        self.height = logical_h;
        self.layer.set_size(logical_w, logical_h);
        self.viewport.set_destination(logical_w as i32, logical_h as i32);
        let scale = if self.mode == PopupMode::Mini {
            (self.scale_120.max(120) * MINI_SCALE_NUM) / MINI_SCALE_DEN
        } else {
            self.scale_120.max(120)
        };
        let buffer_width = scaled_dimension(base_w, scale);
        let buffer_height = scaled_dimension(base_h, scale);
        let stride = (buffer_width * 4) as i32;
        let cover = if self.mode == PopupMode::Mini {
            self.status.as_ref().and_then(|s| s.track.as_ref()).and_then(|t| cached_cover(&t.thumbnail))
                .or_else(|| self.covers.first().and_then(Option::as_ref).cloned())
        } else {
            self.covers.get(self.selected).and_then(Option::as_ref).cloned()
                .or_else(|| self.status.as_ref().and_then(|s| s.track.as_ref()).and_then(|t| cached_cover(&t.thumbnail)))
        };
        let accent = ui::accent_from_cover(cover.as_deref());
        let theme = Theme::from_name(&self.settings.theme, accent);
        let tracks = if self.mode == PopupMode::Search && !self.command_palette { self.visible_search_tracks() } else { Vec::new() };
        let ghost = if self.mode == PopupMode::Search && !self.command_palette { self.ghost_suffix() } else { None };
        let show_strip = self.mode == PopupMode::Search && self.has_update_strip();
        let Ok((buffer, canvas)) = self.pool.create_buffer(buffer_width as i32, buffer_height as i32, stride, wl_shm::Format::Argb8888) else { return; };

        if self.mode == PopupMode::Mini {
            let flash_msg = self.mini_added_flash.as_ref().and_then(|(m, t)| (t.elapsed() < Duration::from_secs(3)).then_some(m.as_str()));
            render_mini(canvas, buffer_width, buffer_height, base_w, base_h, scale, &self.font, &self.mono_font, &theme, MiniRender {
                status: self.status.as_ref(),
                cover: cover.as_ref(),
                disc_angle: self.disc_angle,
                drag_target: self.drag_target,
                drag_value: self.drag_value,
                hover: self.mini_hover,
                hover_row: self.mini_hover_row,
                hover_plus: self.mini_hover_plus,
                message: flash_msg.unwrap_or(&self.message),
                panel: self.mini_panel,
                pipeline_stage: self.mini_pipeline_stage,
                playlists: &self.mini_playlists,
                account_playlists: &self.mini_account_playlists,
                playlist_scroll_px: self.mini_playlist_scroll.current,
                queue_scroll_px: self.mini_queue_scroll.current,
                new_playlist_input: self.mini_new_playlist.as_deref(),
            });
        } else if self.command_palette {
            render_commands(canvas, buffer_width, buffer_height, base_w, base_h, scale, &theme, PaletteRender {
                ui_font: &self.font, mono_font: &self.mono_font, query: &self.command_query,
                selected: self.command_selected, scroll_px: self.command_scroll.current, message: &self.message,
                settings: &self.settings, view: self.palette_view, items: &self.palette_items,
                eq_band: self.eq_band, filter: self.page_filter.as_deref(), input: self.palette_input.as_ref(),
                available_update: self.available_update.as_ref(), update_state: self.update_state.as_ref(),
                cover: cover.as_deref(),
            });
        } else {
            render(canvas, buffer_width, buffer_height, base_w, base_h, scale, &self.font, &self.mono_font, &theme, SearchRender {
                query: &self.query,
                ghost: ghost.as_deref(),
                tracks: &tracks,
                selected: self.selected,
                scroll_px: self.search_scroll.current,
                hover_row: self.search_hover_row,
                strip_hover: self.search_strip_hover,
                message: &self.message,
                available_update: show_strip.then_some(self.available_update.as_ref()).flatten(),
                update_state: show_strip.then_some(self.update_state.as_ref()).flatten(),
                cover_bg: cover.as_deref(),
            });
        }
        let surface = self.layer.wl_surface();
        surface.damage_buffer(0, 0, buffer_width as i32, buffer_height as i32);
        let _ = buffer.attach_to(surface);
        if !self.frame_pending {
            surface.frame(qh, surface.clone());
            self.frame_pending = true;
        }
        self.layer.commit();
    }

    fn queue_cover_url(&mut self, url: &str) {
        if !url.starts_with("https://") || cached_cover(url).is_some() || self.covers_pending.contains(url) {
            return;
        }
        self.covers_pending.insert(url.to_owned());
        let url_owned = url.to_owned();
        let tx = self.cover_tx.clone();
        std::thread::spawn(move || {
            let loaded = cover_client().and_then(|c| fetch_cover(c, &url_owned));
            if let Some(bytes) = &loaded {
                if let Ok(mut cache) = cover_cache().lock() {
                    if cache.len() >= 48 { cache.clear(); }
                    cache.insert(url_owned.clone(), bytes.clone());
                }
            }
            let _ = tx.send((url_owned, loaded));
        });
    }

    fn sync_visible_covers(&mut self) {
        let mut urls = Vec::new();
        if let Some(status) = self.status.as_ref() {
            if let Some(track) = status.track.as_ref() {
                urls.push(track.thumbnail.clone());
            }
            for up in status.up_next.iter().take(6) {
                urls.push(up.thumbnail.clone());
            }
        }
        for track in self.results.iter().take(MAX_ROWS) {
            urls.push(track.thumbnail.clone());
        }
        for url in urls {
            self.queue_cover_url(&url);
        }
        self.covers = self.results.iter().map(|t| cached_cover(&t.thumbnail)).collect();
    }

    fn poll_covers(&mut self) -> bool {
        let mut changed = false;
        while let Ok((url, _bytes)) = self.cover_rx.try_recv() {
            self.covers_pending.remove(&url);
            changed = true;
        }
        if changed {
            if !self.results.is_empty() {
                self.covers = self.results.iter().map(|t| cached_cover(&t.thumbnail)).collect();
            } else if let Some(track) = self.status.as_ref().and_then(|s| s.track.as_ref()) {
                self.covers = vec![cached_cover(&track.thumbnail)];
            }
        }
        changed
    }

    fn refresh_status(&mut self, qh: &QueueHandle<Self>) {
        self.last_status_poll = Instant::now();
        let status = fetch_status();
        let old_video = self.status.as_ref().and_then(|s| s.track.as_ref()).map(|t| t.video_id.clone());
        let new_video = status.as_ref().and_then(|s| s.track.as_ref()).map(|t| t.video_id.clone());
        self.status = status;
        if old_video != new_video {
            self.sync_visible_covers();
        }
        self.redraw(qh);
    }

    fn mini_playlist_rows_len(&self) -> usize {
        self.mini_playlists.len() + self.mini_account_playlists.len()
    }

    fn load_mini_playlists(&mut self) {
        self.mini_playlists = playlist::list();
        self.mini_playlists_loaded = true;
        if crate::auth::status().logged_in && self.mini_account_playlists.is_empty() && self.palette_job.is_none() {
            self.start_palette_job(|| account_library::playlists().map(|listing| PaletteCompletion::MiniAccountPlaylists(listing.items)));
        }
    }

    fn toggle_mini_panel(&mut self, target: MiniPanel, qh: &QueueHandle<Self>) {
        if self.mini_new_playlist.is_some() && target != MiniPanel::Playlists {
            self.cancel_mini_new_playlist();
        }
        self.mini_panel = if self.mini_panel == target { MiniPanel::Collapsed } else { target };
        if self.mini_panel == MiniPanel::Playlists && !self.mini_playlists_loaded {
            self.load_mini_playlists();
        }
        self.redraw(qh);
    }

    fn start_mini_new_playlist(&mut self) {
        self.mini_new_playlist = Some(String::new());
        self.layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
    }

    fn cancel_mini_new_playlist(&mut self) {
        self.mini_new_playlist = None;
        self.layer.set_keyboard_interactivity(KeyboardInteractivity::OnDemand);
    }

    fn submit_mini_new_playlist(&mut self, qh: &QueueHandle<Self>) {
        let Some(name) = self.mini_new_playlist.take() else { return; };
        self.layer.set_keyboard_interactivity(KeyboardInteractivity::OnDemand);
        let name = name.trim().to_owned();
        if name.is_empty() {
            self.redraw(qh);
            return;
        }
        let Some(track) = self.status.as_ref().and_then(|s| s.track.clone()) else {
            self.mini_added_flash = Some(("Play a song first to create a playlist".into(), Instant::now()));
            self.redraw(qh);
            return;
        };
        match playlist::add_track(&name, &track) {
            Ok((pl, _)) => {
                self.mini_playlists = playlist::list();
                self.mini_playlists_loaded = true;
                self.mini_added_flash = Some((format!("Saved to {}", pl.name), Instant::now()));
                self.message.clear();
            }
            Err(err) => {
                self.mini_added_flash = Some((err, Instant::now()));
            }
        }
        self.redraw(qh);
    }

    fn mini_request(&mut self, cmd: &str, query: &str, value: Option<f64>, tracks: Vec<Track>, index: usize, qh: &QueueHandle<Self>) {
        if let Err(error) = daemon::start_if_needed() {
            self.message = error;
            self.drag_target = None;
            self.redraw(qh);
            return;
        }
        self.message = match daemon::send(&daemon::Request {
            cmd: cmd.into(), query: query.into(), value, tracks, index,
        }) {
            Ok(response) if response.ok => String::new(),
            Ok(response) => response.error.unwrap_or_else(|| "Playback command failed".into()),
            Err(error) => error,
        };
        self.drag_target = None;
        self.refresh_status(qh);
    }

    fn mini_command(&mut self, command: &str, value: Option<f64>, qh: &QueueHandle<Self>) {
        self.mini_request(command, "", value, Vec::new(), 0, qh);
    }

    fn mini_command_at(&mut self, command: &str, value: Option<f64>, index: usize, qh: &QueueHandle<Self>) {
        self.mini_request(command, "", value, Vec::new(), index, qh);
    }

    fn add_current_track_to_playlist_row(&mut self, total_idx: usize, qh: &QueueHandle<Self>) {
        let Some(track) = self.status.as_ref().and_then(|s| s.track.clone()) else {
            self.mini_added_flash = Some(("Play a song first".into(), Instant::now()));
            self.redraw(qh);
            return;
        };
        let local_len = self.mini_playlists.len();
        if total_idx < local_len {
            let name = self.mini_playlists[total_idx].name.clone();
            match playlist::add_track(&name, &track) {
                Ok((_, added)) => {
                    self.mini_playlists = playlist::list();
                    let note = if added { format!("Added to {name}") } else { format!("Already in {name}") };
                    self.mini_added_flash = Some((note, Instant::now()));
                }
                Err(err) => self.mini_added_flash = Some((err, Instant::now())),
            }
            self.redraw(qh);
        } else if let Some(acct) = self.mini_account_playlists.get(total_idx - local_len) {
            let id = acct.id.clone();
            let title = acct.title.clone();
            let vid = track.video_id.clone();
            self.mini_added_flash = Some((format!("Adding to {title}…"), Instant::now()));
            self.start_palette_job(move || {
                account_library::add_to_playlist(&id, &vid)?;
                Ok(PaletteCompletion::AddedAccountPlaylist(title))
            });
            self.redraw(qh);
        }
    }

    fn click_mini(&mut self, x: f64, y: f64, qh: &QueueHandle<Self>) {
        let base_w = MINI_WIDTH as i32;
        if let Some(button) = mini_button_at(base_w, x, y) {
            self.mini_command(button.command(), None, qh);
        } else if (f64::from(MINI_SCRUB_Y - 4)..=f64::from(MINI_SCRUB_Y + 16)).contains(&y)
            && x >= f64::from(MINI_PROGRESS_GUTTER) && x <= f64::from(MINI_WIDTH) - f64::from(MINI_PROGRESS_GUTTER)
        {
            self.drag_target = Some(MiniDrag::Scrub);
            self.update_mini_drag(x, false, qh);
        } else if (f64::from(MINI_VOLUME_Y - 4)..=f64::from(MINI_VOLUME_Y + 16)).contains(&y)
            && x >= f64::from(MINI_VOLUME_LEFT) && x <= f64::from(MINI_WIDTH) - f64::from(MINI_VOLUME_RIGHT)
        {
            self.drag_target = Some(MiniDrag::Volume);
            self.update_mini_drag(x, false, qh);
        } else if let Some(tab) = mini_tab_at(x, y) {
            match tab {
                MiniTab::Queue => self.toggle_mini_panel(MiniPanel::Queue, qh),
                MiniTab::Playlists => self.toggle_mini_panel(MiniPanel::Playlists, qh),
                MiniTab::Pipeline => self.toggle_mini_panel(MiniPanel::Pipeline, qh),
                MiniTab::Autoplay => self.mini_request("autoplay-set", "toggle", None, Vec::new(), 0, qh),
            }
        } else if self.mini_panel == MiniPanel::Queue && y >= MINI_QUEUE_START as f64 {
            let q_len = self.status.as_ref().map(|s| s.up_next.len()).unwrap_or(0);
            let visible_q = q_len.min(MINI_MAX_QUEUE_ROWS).max(1);
            let q_bottom = f64::from(MINI_QUEUE_START + visible_q as u32 * MINI_QUEUE_ROW_HEIGHT);
            if y >= q_bottom { return; }
            let row = ((y - f64::from(MINI_QUEUE_START) + self.mini_queue_scroll.current.max(0.0)) / f64::from(MINI_QUEUE_ROW_HEIGHT)) as usize;
            if let Some(status) = self.status.as_ref() {
                if row < status.up_next.len() {
                    if let Some(index) = daemon::upcoming_index(status.queue_index, status.queue_length, status.repeat, row) {
                        self.mini_command_at("queue-select", None, index, qh);
                    }
                }
            }
        } else if self.mini_panel == MiniPanel::Playlists && y >= MINI_QUEUE_START as f64 {
            let total_lists = self.mini_playlist_rows_len();
            let visible_lists = total_lists.min(MINI_MAX_PLAYLIST_ROWS).max(1);
            let list_bottom = f64::from(MINI_QUEUE_START + visible_lists as u32 * MINI_QUEUE_ROW_HEIGHT);
            if y >= list_bottom && y < list_bottom + f64::from(MINI_QUEUE_ROW_HEIGHT) {
                self.start_mini_new_playlist();
                self.redraw(qh);
                return;
            }
            if total_lists == 0 || y >= list_bottom {
                return;
            }
            let row = ((y - f64::from(MINI_QUEUE_START) + self.mini_playlist_scroll.current.max(0.0)) / f64::from(MINI_QUEUE_ROW_HEIGHT)) as usize;
            if row >= total_lists { return; }
            if x >= MINI_PLAYLIST_ADD_X {
                self.add_current_track_to_playlist_row(row, qh);
                return;
            }
            let local_len = self.mini_playlists.len();
            if row < local_len {
                let name = self.mini_playlists[row].name.clone();
                self.mini_panel = MiniPanel::Queue;
                self.mini_request("playlist-open", &name, None, Vec::new(), 0, qh);
            } else if let Some(acct) = self.mini_account_playlists.get(row - local_len) {
                let id = acct.id.clone();
                self.message = format!("Loading {}…", acct.title);
                self.start_palette_job(move || {
                    let listing = account_library::tracks(&id)?;
                    Ok(PaletteCompletion::MiniPlayTracks(listing.items))
                });
                self.redraw(qh);
            }
        } else if self.mini_panel == MiniPanel::Pipeline {
            if let Some(stage) = mini_pipeline_stage_at(x, y, self.mini_pipeline_stage) {
                self.mini_pipeline_stage = stage;
                self.redraw(qh);
            }
        }
    }

    fn update_mini_drag(&mut self, x: f64, commit: bool, qh: &QueueHandle<Self>) {
        let Some(target) = self.drag_target else { return; };
        let (command, value) = match target {
            MiniDrag::Scrub => {
                let duration = self.status.as_ref().map(|status| status.duration).unwrap_or(0.0);
                if duration <= 0.0 { return; }
                let gutter = f64::from(MINI_PROGRESS_GUTTER);
                let ratio = ((x - gutter) / (f64::from(MINI_WIDTH) - 2.0 * gutter)).clamp(0.0, 1.0);
                ("mpris-set-position", ratio * duration)
            }
            MiniDrag::Volume => {
                let ratio = ((x - f64::from(MINI_VOLUME_LEFT)) / (f64::from(MINI_WIDTH) - f64::from(MINI_VOLUME_LEFT + MINI_VOLUME_RIGHT))).clamp(0.0, 1.0);
                ("mpris-volume", ratio * 130.0)
            }
        };
        self.drag_value = value;
        if commit {
            self.mini_command(command, Some(value), qh);
        } else {
            self.redraw(qh);
        }
    }

    fn record_history(&mut self, query: &str) {
        let clean = query.trim();
        if clean.is_empty() || clean.starts_with('/') { return; }
        self.search_history.retain(|h| !h.eq_ignore_ascii_case(clean));
        self.search_history.insert(0, clean.to_owned());
        self.search_history.truncate(64);
        save_search_history(&self.search_history);
    }

    fn search(&mut self, conn: &Connection, qh: &QueueHandle<Self>) {
        let query = self.query.trim().to_owned();
        if query.is_empty() {
            self.message.clear();
            self.results.clear();
            self.covers.clear();
            self.search_scroll.reset();
            self.redraw(qh);
            return;
        }
        self.record_history(&query);
        self.message = "Searching…".into();
        self.redraw(qh);
        let _ = conn.flush();
        match search::search_songs(&query, MAX_ROWS) {
            Ok(results) => {
                self.results = results;
                self.selected = 0;
                self.search_scroll.reset();
                self.searched_query = query.clone();
                self.message = if self.results.is_empty() { format!("No results for: {query}") } else { String::new() };
                self.sync_visible_covers();
            }
            Err(error) => {
                self.results.clear();
                self.covers.clear();
                self.searched_query = query;
                self.message = error.to_string();
            }
        }
        self.redraw(qh);
    }

    fn submit(&mut self, conn: &Connection, qh: &QueueHandle<Self>) {
        if self.showing_home_queue() {
            let Some(status) = self.status.clone() else { return; };
            let result = if self.selected == 0 {
                self.send_palette("toggle", "", None, 0)
            } else if let Some(target) = daemon::upcoming_index(status.queue_index, status.queue_length, status.repeat, self.selected - 1) {
                self.send_palette("queue-select", "", None, target)
            } else {
                Ok(())
            };
            match result {
                Ok(()) => {
                    self.selected = 0;
                    self.search_scroll.reset();
                    self.refresh_status(qh);
                }
                Err(error) => {
                    self.message = error;
                    self.redraw(qh);
                }
            }
            return;
        }
        if self.results.is_empty() || self.searched_query != self.query.trim() {
            self.search(conn, qh);
            return;
        }
        if self.selected >= self.results.len() { return; }
        let command = if self.modifiers.shift { "enqueue-selection" } else { "play-selection" };
        let track = self.results[self.selected].clone();
        if let Err(error) = daemon::start_if_needed() {
            self.message = error;
            self.redraw(qh);
            return;
        }
        let (tracks, selected) = if command == "play-selection" && self.settings.autoplay {
            (vec![track.clone()], 0)
        } else {
            (self.results.clone(), self.selected)
        };
        let response = daemon::send(&daemon::Request {
            cmd: command.into(), query: self.query.clone(), value: None,
            tracks, index: selected,
        });
        match response {
            Ok(response) if response.ok => {
                self.outcome = Some(if command == "enqueue-selection" {
                    format!("Queued {}", track.label())
                } else {
                    format!("Playing {}", track.label())
                });
                self.exit = true;
            }
            Ok(response) => {
                self.message = response.error.unwrap_or_else(|| "Could not queue the selected song".into());
                self.redraw(qh);
            }
            Err(error) => {
                self.message = error;
                self.redraw(qh);
            }
        }
    }

    fn adjust_search_scroll(&mut self) {
        let total = self.visible_search_count();
        let max_px = ScrollState::max_px(total, VISIBLE_ROWS, SONG_ROW_HEIGHT);
        self.search_scroll.ensure_visible(self.selected, VISIBLE_ROWS, SONG_ROW_HEIGHT, max_px);
    }

    fn adjust_command_scroll(&mut self, total: usize) {
        let max_px = ScrollState::max_px(total, VISIBLE_ROWS, COMMAND_ROW_HEIGHT);
        self.command_scroll.ensure_visible(self.command_selected, VISIBLE_ROWS, COMMAND_ROW_HEIGHT, max_px);
    }

    fn matching_commands(&self) -> Vec<usize> { filtered_commands(&self.command_query) }

    fn activate_command(&mut self, qh: &QueueHandle<Self>) {
        let matches = self.matching_commands();
        let Some(&index) = matches.get(self.command_selected) else { self.message = "No matching command".into(); self.redraw(qh); return; };
        let (_, args) = command_parts(&self.command_query);
        let args = args.to_owned();
        self.message = self.run_palette_action(COMMANDS[index].name, &args).unwrap_or_else(|error| error);
        self.redraw(qh);
    }

    fn send_palette(&mut self, cmd: &str, query: &str, value: Option<f64>, index: usize) -> Result<(), String> {
        daemon::start_if_needed()?;
        let response = daemon::send(&daemon::Request {
            cmd: cmd.into(), query: query.into(), value, tracks: Vec::new(), index,
        })?;
        self.settings = Settings::load();
        if response.ok { return Ok(()); }
        let error = response.error.unwrap_or_else(|| "Command failed".into());
        if error.starts_with("unknown command:") { return Err("Older daemon running; restart it when idle".into()); }
        Err(error)
    }

    fn set_theme_local_and_notify(&mut self, value: &str) -> Result<String, String> {
        let mut settings = Settings::load();
        let saved = settings.set_theme(value)?;
        settings.save()?;
        self.settings = settings;
        // Best-effort sync to a running daemon; an older daemon must not block switching theme locally.
        if daemon::socket_path().is_ok_and(|path| path.exists()) {
            let _ = daemon::send(&daemon::Request {
                cmd: "theme-set".into(),
                query: saved.into(),
                value: None,
                tracks: Vec::new(),
                index: 0,
            });
        }
        Ok(format!("Saved {saved} theme"))
    }

    fn run_palette_action(&mut self, command: &str, args: &str) -> Result<String, String> {
        let (action, name) = command_parts(args);
        match command {
            "/theme" if args.is_empty() => Ok(self.open_page(PaletteView::Theme)),
            "/theme" => self.set_theme_local_and_notify(args),
            "/quality" if args.is_empty() => Ok(self.open_page(PaletteView::Quality)),
            "/quality" => {
                self.send_palette("quality-set", args, None, 0)?;
                Ok(format!("Quality: {} (next track)", self.settings.quality))
            }
            "/eq" => {
                if !args.is_empty() { self.send_palette("eq-set", args, None, 0)?; }
                Ok(self.open_page(PaletteView::Eq))
            }
            "/playlist" => match action {
                "" | "list" => Ok(self.open_page(PaletteView::Playlists)),
                "account" if name.is_empty() => {
                    self.open_page(PaletteView::Playlists);
                    self.activate_menu(Action::AccountLibrary)
                }
                "save" if name.is_empty() => { self.open_page(PaletteView::Playlists); Ok(self.prompt(Field::PlaylistName)) }
                "save" => { self.send_palette("playlist-save", name, None, 0)?; Ok("Queue saved as playlist".into()) }
                "play" => { self.send_palette("playlist-open", name, None, 0)?; Ok("Playing saved playlist".into()) }
                "remove" if !name.is_empty() => {
                    self.open_page(PaletteView::Playlists);
                    Ok(self.confirm_remove(Remove::Playlist(name.into())))
                }
                _ => Err("Open /playlist to choose an action".into()),
            },
            "/addons" => match action {
                "" | "list" => Ok(self.open_page(PaletteView::Addons)),
                "use" => { addon::use_first(name)?; Ok("Add-on moved to first priority".into()) }
                "remove" if !name.is_empty() => {
                    self.open_page(PaletteView::Addons);
                    Ok(self.confirm_remove(Remove::Addon(name.into())))
                }
                "add" => {
                    self.open_page(PaletteView::Addons);
                    let help = self.prompt(Field::AddonUrl);
                    if let Some(input) = self.palette_input.as_mut() { input.append(name)?; }
                    self.command_query = "addons".into();
                    Ok(help)
                }
                _ => Err("Open /addon to choose an action".into()),
            },
            "/login" if args == "logout" => { crate::auth::sign_out()?; Ok("Signed out".into()) }
            "/login" if args == "accounts" => {
                self.open_page(PaletteView::Login);
                self.activate_menu(Action::ChooseAccount)
            }
            "/login" if args.is_empty() => Ok(self.open_page(PaletteView::Login)),
            "/login" => Err("Use /login to open setup or /login logout to sign out".into()),
            "/scrobble" => match action {
                "" | "status" => Ok(self.open_page(PaletteView::Scrobble)),
                "on" | "off" | "toggle" => {
                    let st = scrobble::set_enabled(action)?;
                    Ok(format!("Resonance: {}", st.short_label()))
                }
                "disconnect" => {
                    scrobble::disconnect()?;
                    Ok("Resonance disconnected".into())
                }
                "connect" if !name.is_empty() => {
                    let (user, token) = scrobble::parse_connect_input(name)?;
                    self.open_page(PaletteView::Scrobble);
                    self.start_palette_job(move || {
                        scrobble::connect_api_key(&user, &token, None).map(PaletteCompletion::ResonanceConnected)
                    });
                    Ok("Verifying Resonance API key…".into())
                }
                "url" if !name.is_empty() => {
                    let st = scrobble::set_base_url(name)?;
                    Ok(format!("Resonance server: {}", st.base_url))
                }
                _ => Err("Open /scrobble to configure Resonance".into()),
            },
            "/settings" => Ok(self.open_page(PaletteView::Settings)),
            "/queue" => Ok(self.open_page(PaletteView::Queue)),
            "/mini" => {
                spawn_mini()?;
                self.exit = true;
                Ok("Opening mini-player".into())
            }
            "/update" => {
                self.start_update_view();
                Ok(String::new())
            }
            _ => Err("Unknown palette action".into()),
        }
    }

    fn matching_rows(&self) -> Vec<usize> {
        palette::matching_rows(&self.palette_items, self.page_filter.as_deref())
    }

    fn page_rows(&self, page: PaletteView) -> Vec<Row> {
        let chosen = |current: &str, value: &str| if current == value { "Selected" } else { "" };
        match page {
            PaletteView::Settings => vec![
                Row::new("/theme", &self.settings.theme, Action::Page(PaletteView::Theme)),
                Row::new("/quality", &self.settings.quality, Action::Page(PaletteView::Quality)),
                Row::new("/eq", self.settings.preset_label(), Action::Page(PaletteView::Eq)),
                Row::new("/volume", format!("{}%", self.settings.volume), Action::Prompt(Field::Volume)),
                Row::new("/autoplay", if self.settings.autoplay { "on" } else { "off" }, Action::ToggleAutoplay),
                Row::new("/playlist", "Local and account playlists", Action::Page(PaletteView::Playlists)),
                Row::new("/addon", "Sources & priorities", Action::Page(PaletteView::Addons)),
                Row::new("/scrobble · Resonance", scrobble::status().short_label(), Action::Page(PaletteView::Scrobble)),
                Row::new("/login", "Optional YouTube login", Action::Page(PaletteView::Login)),
            ],
            PaletteView::Theme => [("dark", "Dark"), ("light", "Light"), ("glass", "Liquid Glass")]
                .into_iter()
                .map(|(value, _label)| {
                    let detail = if self.settings.theme == value {
                        "Selected".to_owned()
                    } else if value == "glass" {
                        "Liquid Glass".to_owned()
                    } else {
                        String::new()
                    };
                    Row::new(format!("/{value}"), detail, Action::Theme(value))
                })
                .collect(),
            PaletteView::Quality => settings::QUALITY_MODES.into_iter().map(|value| Row::new(format!("/{value}"), chosen(&self.settings.quality, value), Action::Quality(value))).collect(),
            PaletteView::Playlists => [
                Row::new("/account · YouTube Music", "Your account playlists", Action::AccountLibrary),
                Row::new("/save", "Save the current queue", Action::Prompt(Field::PlaylistName)),
            ].into_iter().chain(playlist::list().into_iter().map(|item| Row::new(&item.name, format!("Local · {} tracks", item.tracks.len()), Action::Playlist(item.name.clone())))).collect(),
            PaletteView::Queue => {
                let status = fetch_status();
                match status {
                    Some(status) if !status.queue.is_empty() => status.queue.iter().enumerate().map(|(index, track)| {
                        let prefix = if status.queue_index == Some(index) { "▶ " } else { "" };
                        let detail = if status.queue_index == Some(index) {
                            if track.quality.is_empty() { "Now playing".into() } else { format!("Playing · {}", track.quality) }
                        } else {
                            track.display_duration()
                        };
                        Row::new(format!("{prefix}{}. {}", index + 1, track.label()), detail, Action::QueueSelect(index))
                    }).collect(),
                    _ => Vec::new(),
                }
            }
            PaletteView::Addons => std::iter::once(Row::new("/add", "Add from a URL", Action::Prompt(Field::AddonUrl)))
                .chain(addon::summaries().into_iter().map(|item| Row::new(&item.name, item.host, Action::Addon(item.name.clone())))).collect(),
            PaletteView::Scrobble => {
                let st = scrobble::status();
                if st.configured {
                    vec![
                        Row::new("/toggle · Scrobbling", if st.enabled { "on" } else { "paused" }, Action::ToggleScrobble),
                        Row::new("/connect · Update API key", format!("@{} on {}", st.username, st.base_url), Action::Prompt(Field::ResonanceConnect)),
                        Row::new("/server · Instance URL", st.base_url, Action::Prompt(Field::ResonanceUrl)),
                        Row::new("/disconnect · Remove Resonance", "Clear saved key", Action::ScrobbleDisconnect),
                    ]
                } else {
                    vec![
                        Row::new("/connect · API key", "Format: username:api_key", Action::Prompt(Field::ResonanceConnect)),
                    ]
                }
            }
            PaletteView::Login => {
                let status = crate::auth::status();
                if status.logged_in {
                    vec![
                        Row::new("/logout · Sign out", if status.storage == "keyring" { "Saved in keyring" } else { "Saved in private file" }, Action::SignOut),
                        Row::new("/accounts · Choose account", format!("Account {} selected", crate::auth::account_identity().index + 1), Action::ChooseAccount),
                    ]
                } else {
                    let browsers = crate::auth::browsers();
                    browsers.iter().filter(|browser| browser.id != "default")
                        .map(|browser| Row::new(format!("Import from {}", browser.label), "Use existing session", Action::ImportBrowser(browser.id)))
                        .chain(browsers.iter().filter(|browser| browser.id == "default")
                            .map(|browser| Row::new("/open · Open YouTube Music", "Manual setup", Action::OpenBrowser(browser.id))))
                        .chain(std::iter::once(Row::new("/import · Clipboard cookie", if crate::auth::clipboard_available() { "Manual import" } else { "Needs wl-paste" }, Action::ImportCookie))).collect()
                }
            }
            _ => Vec::new(),
        }
    }

    fn open_page(&mut self, page: PaletteView) -> String {
        self.settings = Settings::load();
        self.enter_page(page, self.page_rows(page));
        String::new()
    }

    fn enter_page(&mut self, page: PaletteView, rows: Vec<Row>) {
        self.palette_history.push(Frame { page: self.palette_view, rows: std::mem::take(&mut self.palette_items), selected: self.command_selected, filter: self.page_filter.take() });
        self.palette_view = page;
        self.palette_items = rows;
        self.command_selected = 0;
        self.command_scroll.reset();
    }

    fn start_inline_update(&mut self) {
        if self.update_progress_rx.is_some() {
            return;
        }
        self.update_state = Some(UpdateUiState {
            stage: "Downloading update…".into(),
            ..UpdateUiState::default()
        });
        let (tx, rx) = mpsc::channel();
        self.update_progress_rx = Some(rx);
        std::thread::spawn(move || updater::run_self_update(&tx));
    }

    fn dismiss_update_strip(&mut self) {
        if let Some(info) = &self.available_update {
            self.dismissed_update_tag = Some(info.tag.clone());
        }
        self.update_state = None;
        self.update_progress_rx = None;
    }

    fn start_update_view(&mut self) {
        if self.palette_view != PaletteView::Update {
            self.enter_page(PaletteView::Update, Vec::new());
        }
        if self.update_progress_rx.is_some() {
            return;
        }
        self.command_palette = true;
        self.page_filter = None;
        self.palette_input = None;
        self.update_state = Some(UpdateUiState {
            stage: "Checking GitHub for updates…".into(),
            ..UpdateUiState::default()
        });
        let (tx, rx) = mpsc::channel();
        self.update_progress_rx = Some(rx);
        std::thread::spawn(move || updater::run_self_update(&tx));
    }

    fn poll_update_check(&mut self) -> bool {
        let Some(rx) = self.update_check_rx.as_ref() else { return false; };
        let result = match rx.try_recv() {
            Ok(found) => found,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.update_check_rx = None;
                return false;
            }
        };
        self.update_check_rx = None;
        if self.available_update != result {
            self.available_update = result;
            return true;
        }
        false
    }

    fn poll_update_progress(&mut self) -> bool {
        let Some(rx) = self.update_progress_rx.as_ref() else { return false; };
        let mut changed = false;
        let mut finished = false;
        loop {
            match rx.try_recv() {
                Ok(event) => {
                    changed = true;
                    let state = self.update_state.get_or_insert_with(UpdateUiState::default);
                    match event {
                        UpdateProgress::Stage(stage) => state.stage = stage,
                        UpdateProgress::Download { downloaded, total } => {
                            state.downloaded = downloaded;
                            state.total = total;
                        }
                        UpdateProgress::ReadyToRestart { info, exe_path } => {
                            state.stage = format!("Installed BitBar {}", info.tag);
                            state.ready_exe = Some(exe_path);
                            state.ready_tag = info.tag;
                            state.up_to_date = false;
                            state.error = None;
                            self.available_update = None;
                            self.message = "Press Enter to restart BitBar & daemon".into();
                            finished = true;
                            break;
                        }
                        UpdateProgress::UpToDate(version) => {
                            state.stage = format!("Already up to date (v{version})");
                            state.up_to_date = true;
                            state.ready_exe = None;
                            state.error = None;
                            self.available_update = None;
                            finished = true;
                            break;
                        }
                        UpdateProgress::Failed(error) => {
                            state.stage = "Update failed".into();
                            state.error = Some(error.clone());
                            state.ready_exe = None;
                            self.message = error;
                            finished = true;
                            break;
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    finished = true;
                    break;
                }
            }
        }
        if finished {
            self.update_progress_rx = None;
        }
        changed
    }

    fn restart_after_update(&mut self) -> Result<(), String> {
        let Some(exe) = self.update_state.as_ref().and_then(|s| s.restart_exe_if_ready()) else {
            return Ok(());
        };
        if daemon_lifecycle::stop_for_update()? {
            daemon_lifecycle::start_ready_exe(&exe)?;
        }
        self.restart_on_exit = Some(exe);
        self.exit = true;
        Ok(())
    }

    fn back_page(&mut self) -> bool {
        self.update_progress_rx = None;
        if self.palette_view == PaletteView::Update {
            self.update_state = None;
        }
        let Some(frame) = self.palette_history.pop() else { return false; };
        self.palette_view = frame.page;
        self.page_filter = frame.filter;
        self.palette_items = match frame.page {
            PaletteView::Settings | PaletteView::Theme | PaletteView::Quality | PaletteView::Playlists | PaletteView::Queue | PaletteView::Addons | PaletteView::Login => self.page_rows(frame.page),
            _ => frame.rows,
        };
        let count = if frame.page == PaletteView::Commands { self.matching_commands().len() } else { self.matching_rows().len() };
        self.command_selected = frame.selected.min(count.saturating_sub(1));
        self.adjust_command_scroll(count);
        self.message.clear();
        true
    }

    fn prompt(&mut self, field: Field) -> String {
        self.palette_input = Some(Input { field, value: String::new() });
        String::new()
    }

    fn confirm_remove(&mut self, removal: Remove) -> String {
        let (name, kind) = match &removal { Remove::Addon(name) => (name.clone(), "add-on"), Remove::Playlist(name) => (name.clone(), "playlist") };
        self.enter_page(PaletteView::Confirm, vec![Row::new(format!("Remove {name}"), kind, Action::Remove(removal))]);
        "Press Enter to confirm · Esc to cancel".into()
    }

    fn activate_menu(&mut self, action: Action) -> Result<String, String> {
        match action {
            Action::Page(page) => Ok(self.open_page(page)),
            Action::Theme(value) => {
                let message = self.set_theme_local_and_notify(value)?;
                self.palette_items = self.page_rows(PaletteView::Theme);
                Ok(message)
            }
            Action::Quality(value) => {
                self.send_palette("quality-set", value, None, 0)?;
                self.palette_items = self.page_rows(PaletteView::Quality);
                Ok(String::new())
            }
            Action::ToggleAutoplay => {
                self.send_palette("autoplay-set", "toggle", None, 0)?;
                self.palette_items = self.page_rows(PaletteView::Settings);
                Ok(String::new())
            }
            Action::ToggleScrobble => {
                let st = scrobble::set_enabled("toggle")?;
                self.palette_items = self.page_rows(PaletteView::Scrobble);
                Ok(format!("Resonance: {}", st.short_label()))
            }
            Action::ScrobbleDisconnect => {
                scrobble::disconnect()?;
                self.refresh_menu();
                Ok("Resonance disconnected".into())
            }
            Action::Prompt(field) => Ok(self.prompt(field)),
            Action::Addon(name) => {
                let current = addon::summaries().into_iter().find(|item| item.name == name).ok_or("This add-on was removed")?;
                self.enter_page(PaletteView::AddonDetail, vec![
                    Row::new("/use", "Try this add-on first", Action::PreferAddon(name.clone())),
                    Row::new("/quality", current.quality, Action::Prompt(Field::AddonQuality(name.clone()))),
                    Row::new("/remove", current.host, Action::ConfirmRemove(Remove::Addon(name))),
                ]);
                Ok(String::new())
            }
            Action::PreferAddon(name) => { addon::use_first(&name)?; Ok("Add-on moved to first priority".into()) }
            Action::Playlist(name) => {
                self.enter_page(PaletteView::PlaylistDetail, vec![
                    Row::new("/play", &name, Action::Play(name.clone())),
                    Row::new("/remove", &name, Action::ConfirmRemove(Remove::Playlist(name.clone()))),
                ]);
                Ok(String::new())
            }
            Action::Play(name) => { self.send_palette("playlist-open", &name, None, 0)?; Ok("Playing saved playlist".into()) }
            Action::QueueSelect(index) => {
                self.send_palette("queue-select", "", None, index)?;
                self.status = fetch_status();
                self.palette_items = self.page_rows(PaletteView::Queue);
                Ok(String::new())
            }
            Action::AccountLibrary => {
                self.start_palette_job(|| account_library::playlists().map(PaletteCompletion::AccountLibrary));
                Ok("Loading your YouTube Music playlists…".into())
            }
            Action::ChooseAccount => {
                self.start_palette_job(|| account_library::accounts().map(PaletteCompletion::Accounts));
                Ok("Finding YouTube Music accounts in this session…".into())
            }
            Action::SelectAccount(identity) => {
                crate::auth::select_account(&identity)?;
                self.back_page();
                Ok("Account selected".into())
            }
            Action::AccountPlaylist(id) => {
                self.start_palette_job(move || account_library::tracks(&id).map(PaletteCompletion::AccountTracks));
                Ok("Loading playlist tracks…".into())
            }
            Action::AccountPlay(tracks, index) => {
                self.start_palette_job(move || {
                    daemon::start_if_needed()?;
                    let response = daemon::send(&daemon::Request {
                        cmd: "play-selection".into(), query: String::new(), value: None, tracks: tracks.to_vec(), index,
                    })?;
                    if !response.ok { return Err(response.error.unwrap_or_else(|| "Could not play the selected track".into())); }
                    Ok(PaletteCompletion::PlayingAccountPlaylist)
                });
                Ok("Starting playlist playback…".into())
            }
            Action::ConfirmRemove(removal) => Ok(self.confirm_remove(removal)),
            Action::Remove(removal) => {
                let (page, message) = match removal {
                    Remove::Addon(name) => { addon::remove(&name)?; (PaletteView::Addons, "Add-on removed") }
                    Remove::Playlist(name) => { playlist::remove(&name)?; (PaletteView::Playlists, "Playlist removed") }
                };
                while self.palette_view != page && self.back_page() {}
                self.page_filter = None;
                self.command_selected = 0;
                self.command_scroll.reset();
                Ok(message.into())
            }
            Action::OpenBrowser(id) => {
                crate::auth::open_music(id)?;
                self.outcome = Some("Opening YouTube Music. Copy the Cookie header from DevTools → Network, then reopen /login to import it.".into());
                self.exit = true;
                Ok("Opening YouTube Music".into())
            }
            Action::ImportBrowser(id) => {
                self.start_palette_job(move || crate::auth::import_browser(id).map(|_| PaletteCompletion::Login));
                Ok("Checking browser for a YouTube Music session…".into())
            }
            Action::ImportCookie => {
                crate::auth::import_clipboard()?;
                self.refresh_menu();
                Ok("Login saved locally".into())
            }
            Action::SignOut => {
                crate::auth::sign_out()?;
                self.refresh_menu();
                Ok("Signed out".into())
            }
        }
    }

    fn refresh_menu(&mut self) {
        self.palette_items = self.page_rows(self.palette_view);
        self.command_selected = 0;
        self.command_scroll.reset();
        self.page_filter = None;
    }

    fn submit_input(&mut self) -> Result<String, String> {
        let Some(input) = self.palette_input.as_ref() else { return Ok(String::new()); };
        let value = input.value.trim().to_owned();
        let field = input.field.clone();
        if value.is_empty() { return Err("Enter a value first".into()); }
        let message = match field {
            Field::AddonUrl => {
                self.start_palette_job(move || addon::add_from_url(&value).map(|item| PaletteCompletion::Addon(item.host)));
                return Ok("Checking add-on manifest…".into());
            }
            Field::PlaylistName => {
                self.send_palette("playlist-save", &value, None, 0)?;
                self.refresh_menu();
                "Queue saved as playlist".into()
            }
            Field::Volume => {
                self.send_palette("mpris-volume", "", Some(palette::volume(&value)?), 0)?;
                self.refresh_menu();
                format!("Volume saved: {}%", self.settings.volume)
            }
            Field::AddonQuality(name) => {
                let updated = addon::set_quality(&name, &value)?;
                if let Some(row) = self.palette_items.iter_mut().find(|row| row.label == "/quality") { row.detail = updated.quality; }
                "Add-on quality saved".into()
            }
            Field::ResonanceConnect => {
                let (user, token) = scrobble::parse_connect_input(&value)?;
                self.start_palette_job(move || {
                    scrobble::connect_api_key(&user, &token, None).map(PaletteCompletion::ResonanceConnected)
                });
                return Ok("Verifying Resonance API key…".into());
            }
            Field::ResonanceUrl => {
                let st = scrobble::set_base_url(&value)?;
                self.refresh_menu();
                format!("Resonance server: {}", st.base_url)
            }
        };
        self.palette_input = None;
        Ok(message)
    }

    fn start_palette_job(&mut self, work: impl FnOnce() -> Result<PaletteCompletion, String> + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        self.palette_job = Some(rx);
        std::thread::spawn(move || { let _ = tx.send(work()); });
    }

    fn finish_palette_job(&mut self) -> bool {
        let Some(rx) = self.palette_job.as_ref() else { return false; };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => Err("The action stopped before it finished".into()),
        };
        self.palette_job = None;
        self.message = match result {
            Ok(PaletteCompletion::Addon(host)) => {
                self.palette_input = None;
                self.refresh_menu();
                format!("Add-on saved ({host})")
            }
            Ok(PaletteCompletion::Login) => {
                self.refresh_menu();
                "Login imported. Use /accounts to choose a Google account".into()
            }
            Ok(PaletteCompletion::Accounts(accounts)) => {
                let selected = crate::auth::account_identity();
                let rows = accounts.into_iter().map(|account| {
                    let suffix = if account.identity == selected { " · Selected" } else { "" };
                    let label = format!("/{} · {}", account.identity.index + 1, account.name);
                    let detail = if account.handle.is_empty() { format!("Account {}{suffix}", account.identity.index + 1) }
                        else { format!("{}{suffix}", account.handle) };
                    Row::new(label, detail, Action::SelectAccount(account.identity))
                }).collect();
                self.enter_page(PaletteView::Accounts, rows);
                String::new()
            }
            Ok(PaletteCompletion::AccountLibrary(listing)) => {
                let count = listing.items.len();
                let rows = listing.items.into_iter().map(|item| {
                    Row::new(item.title, "YouTube Music", Action::AccountPlaylist(item.id))
                }).collect();
                self.enter_page(PaletteView::AccountPlaylists, rows);
                if count == 0 && !listing.truncated { "No playlists found".into() }
                else if listing.truncated { "Partial results · YTM limit reached".into() }
                else { String::new() }
            }
            Ok(PaletteCompletion::AccountTracks(listing)) => {
                let tracks: std::sync::Arc<[Track]> = listing.items.into();
                let mut rows = Vec::new();
                if !tracks.is_empty() {
                    rows.push(Row::new("/play · Play from start", format!("{} tracks", tracks.len()), Action::AccountPlay(tracks.clone(), 0)));
                    rows.extend(tracks.iter().enumerate().map(|(index, track)| {
                        Row::new(&track.title, &track.artist, Action::AccountPlay(tracks.clone(), index))
                    }));
                }
                self.enter_page(PaletteView::AccountTracks, rows);
                if tracks.is_empty() { "No playable tracks found".into() } else { String::new() }
            }
            Ok(PaletteCompletion::PlayingAccountPlaylist) => "Playing YouTube Music playlist".into(),
            Ok(PaletteCompletion::MiniAccountPlaylists(list)) => {
                self.mini_account_playlists = list;
                self.message.clear();
                return true;
            }
            Ok(PaletteCompletion::AddedAccountPlaylist(title)) => {
                self.mini_added_flash = Some((format!("Added to {title}"), Instant::now()));
                return true;
            }
            Ok(PaletteCompletion::ResonanceConnected(st)) => {
                self.palette_input = None;
                self.refresh_menu();
                format!("Connected Resonance: {}", st.short_label())
            }
            Ok(PaletteCompletion::MiniPlayTracks(tracks)) => {
                if tracks.is_empty() {
                    return true;
                }
                self.mini_panel = MiniPanel::Queue;
                if let Err(err) = daemon::start_if_needed() {
                    self.message = err;
                } else {
                    let _ = daemon::send(&daemon::Request {
                        cmd: "play-selection".into(), query: String::new(), value: None, tracks, index: 0,
                    });
                    self.status = fetch_status();
                    self.sync_visible_covers();
                }
                self.message.clear();
                return true;
            }
            Err(error) => {
                if self.mode == PopupMode::Mini {
                    self.mini_added_flash = Some((error, Instant::now()));
                    return true;
                }
                error
            }
        };
        true
    }

    fn activate_selected_menu(&mut self) {
        if let Some(&index) = self.matching_rows().get(self.command_selected) {
            let action = self.palette_items[index].action.clone();
            self.page_filter = None;
            self.command_selected = index;
            self.message = self.activate_menu(action).unwrap_or_else(|error| error);
            let total = self.matching_rows().len();
            self.command_selected = self.command_selected.min(total.saturating_sub(1));
            self.adjust_command_scroll(total);
        } else { self.message = "No matching action".into(); }
    }

    fn click_palette(&mut self, y: f64, qh: &QueueHandle<Self>) {
        let list_top = 1 + INPUT_HEIGHT + 1;
        let list_bottom = list_top + VISIBLE_ROWS as u32 * COMMAND_ROW_HEIGHT;
        if self.palette_job.is_some() || self.palette_input.is_some() || self.palette_view == PaletteView::Eq
            || y < f64::from(list_top) || y >= f64::from(list_bottom) { return; }
        let index = ((y - f64::from(list_top) + self.command_scroll.current.max(0.0)) / f64::from(COMMAND_ROW_HEIGHT)) as usize;
        if self.palette_view == PaletteView::Commands {
            if index < self.matching_commands().len() {
                self.command_selected = index;
                self.activate_command(qh);
            }
        } else if index < self.matching_rows().len() {
            self.command_selected = index;
            self.activate_selected_menu();
            self.redraw(qh);
        }
    }

    fn handle_command_key(&mut self, qh: &QueueHandle<Self>, event: KeyEvent) {
        if self.palette_job.is_some() { return; }
        if let Some(input) = self.palette_input.as_mut() {
            match event.keysym {
                Keysym::Escape => { self.palette_input = None; self.message.clear(); }
                Keysym::Return | Keysym::KP_Enter => self.message = self.submit_input().unwrap_or_else(|error| error),
                Keysym::BackSpace => { input.value.pop(); self.message.clear(); }
                Keysym::a if self.modifiers.ctrl => { input.value.clear(); self.message.clear(); }
                Keysym::v if self.modifiers.ctrl => {
                    self.message = crate::clipboard::read_text(16_384).and_then(|text| input.append(&text)).err().unwrap_or_default();
                }
                _ if !self.modifiers.ctrl && !self.modifiers.alt => {
                    if let Some(text) = event.utf8 { self.message = input.append(&text).err().unwrap_or_default(); }
                }
                _ => {}
            }
            self.redraw(qh);
            return;
        }
        if self.palette_view != PaletteView::Commands {
            if self.palette_view == PaletteView::Update {
                match event.keysym {
                    Keysym::Escape => { self.back_page(); }
                    Keysym::Return | Keysym::KP_Enter => {
                        let ready = self.update_state.as_ref().is_some_and(|s| s.ready_exe.is_some());
                        let failed = self.update_state.as_ref().is_some_and(|s| s.error.is_some());
                        let up_to_date = self.update_state.as_ref().is_some_and(|s| s.up_to_date);
                        if ready {
                            if let Err(err) = self.restart_after_update() {
                                self.message = err;
                                if let Some(st) = self.update_state.as_mut() { st.error = Some(self.message.clone()); }
                            }
                        } else if failed {
                            self.start_update_view();
                        } else if up_to_date {
                            self.back_page();
                        }
                    }
                    _ => {}
                }
                self.redraw(qh);
                return;
            }
            let mut result = Ok(());
            let total = self.matching_rows().len();
            match (self.palette_view, event.keysym) {
                (_, Keysym::Escape) => {
                    if self.page_filter.take().is_some() { self.command_selected = 0; self.command_scroll.reset(); self.message.clear(); }
                    else { self.back_page(); }
                }
                (PaletteView::Eq, Keysym::Tab) => self.eq_band = Some(self.eq_band.map_or(0, |band| (band + 1) % 5)),
                (PaletteView::Eq, Keysym::Left | Keysym::Right) => {
                    let step = if event.keysym == Keysym::Left { 3 } else { 1 };
                    let preset = settings::EQ_PRESETS[(self.settings.preset_index() + step) % settings::EQ_PRESETS.len()];
                    result = self.send_palette("eq-set", preset, None, 0);
                    self.eq_band = None;
                }
                (PaletteView::Eq, Keysym::Up | Keysym::Down) => {
                    let band = *self.eq_band.get_or_insert(0);
                    let step = if event.keysym == Keysym::Up { 1 } else { -1 };
                    result = self.send_palette("eq-band", "", Some(f64::from(self.settings.eq_gains[band] + step)), band);
                }
                (_, Keysym::Up) => {
                    self.command_selected = self.command_selected.saturating_sub(1);
                    self.adjust_command_scroll(total);
                }
                (_, Keysym::Down) => {
                    self.command_selected = (self.command_selected + 1).min(total.saturating_sub(1));
                    self.adjust_command_scroll(total);
                }
                (_, Keysym::Home) => { self.command_selected = 0; self.command_scroll.reset(); }
                (_, Keysym::End) => {
                    self.command_selected = total.saturating_sub(1);
                    self.adjust_command_scroll(total);
                }
                (PaletteView::Eq, _) => {}
                (_, Keysym::Return | Keysym::KP_Enter) => self.activate_selected_menu(),
                (_, Keysym::BackSpace) => {
                    if let Some(filter) = self.page_filter.as_mut() {
                        if filter.pop().is_none() { self.page_filter = None; }
                        self.command_selected = 0;
                        self.command_scroll.reset();
                    }
                }
                _ if !self.modifiers.ctrl && !self.modifiers.alt => {
                    if let Some(text) = event.utf8.filter(|text| !text.chars().any(char::is_control)) {
                        let filter = self.page_filter.get_or_insert_with(String::new);
                        if filter.len() + text.len() <= 128 { filter.push_str(&text); }
                        self.command_selected = 0;
                        self.command_scroll.reset();
                        self.message.clear();
                    }
                }
                _ => {}
            }
            if let Err(error) = result { self.message = error; }
            self.redraw(qh);
            return;
        }
        match event.keysym {
            Keysym::Escape => {
                self.command_palette = false;
                self.command_query.clear();
                self.command_scroll.reset();
                self.message.clear();
                self.redraw(qh);
            }
            Keysym::Return | Keysym::KP_Enter => self.activate_command(qh),
            Keysym::Up => {
                let count = self.matching_commands().len();
                self.command_selected = self.command_selected.saturating_sub(1);
                self.adjust_command_scroll(count);
                self.redraw(qh);
            }
            Keysym::Down => {
                let count = self.matching_commands().len();
                if count > 0 {
                    self.command_selected = (self.command_selected + 1).min(count - 1);
                    self.adjust_command_scroll(count);
                }
                self.redraw(qh);
            }
            Keysym::BackSpace => {
                self.command_query.pop();
                self.command_selected = 0;
                self.command_scroll.reset();
                if self.command_query.is_empty() { self.command_palette = false; }
                self.redraw(qh);
            }
            _ => {
                if !self.modifiers.ctrl && !self.modifiers.alt {
                    if let Some(text) = event.utf8.filter(|text| !text.chars().any(char::is_control)) {
                        self.command_query.push_str(&text);
                        self.command_selected = 0;
                        self.command_scroll.reset();
                        self.message.clear();
                    }
                }
                self.redraw(qh);
            }
        }
    }

    fn reset_home_view(&mut self) {
        self.results.clear();
        self.covers.clear();
        self.searched_query.clear();
        self.selected = 0;
        self.search_scroll.reset();
        if self.query.is_empty() {
            self.status = fetch_status();
            self.sync_visible_covers();
        }
        self.message.clear();
    }

    fn handle_key(&mut self, conn: &Connection, qh: &QueueHandle<Self>, event: KeyEvent) {
        if self.mode == PopupMode::Mini {
            if let Some(input) = self.mini_new_playlist.as_mut() {
                match event.keysym {
                    Keysym::Escape => { self.cancel_mini_new_playlist(); self.redraw(qh); }
                    Keysym::Return | Keysym::KP_Enter => self.submit_mini_new_playlist(qh),
                    Keysym::BackSpace => { input.pop(); self.redraw(qh); }
                    _ if !self.modifiers.ctrl && !self.modifiers.alt => {
                        if let Some(text) = event.utf8.filter(|t| !t.chars().any(char::is_control)) {
                            if input.len() + text.len() <= 64 {
                                input.push_str(&text);
                                self.redraw(qh);
                            }
                        }
                    }
                    _ => {}
                }
                return;
            }
            match event.keysym {
                Keysym::Escape => self.exit = true,
                Keysym::space => self.mini_command("toggle", None, qh),
                Keysym::Left => self.mini_command("prev", None, qh),
                Keysym::Right => self.mini_command("next", None, qh),
                Keysym::q | Keysym::Q => self.toggle_mini_panel(MiniPanel::Queue, qh),
                Keysym::l | Keysym::L => self.toggle_mini_panel(MiniPanel::Playlists, qh),
                Keysym::p | Keysym::P => self.toggle_mini_panel(MiniPanel::Pipeline, qh),
                Keysym::a | Keysym::A => self.mini_request("autoplay-set", "toggle", None, Vec::new(), 0, qh),
                Keysym::Tab if self.mini_panel == MiniPanel::Pipeline => {
                    self.mini_pipeline_stage = (self.mini_pipeline_stage + 1) % 5;
                    self.redraw(qh);
                }
                Keysym::Up => {
                    if self.mini_panel == MiniPanel::Pipeline {
                        self.mini_pipeline_stage = self.mini_pipeline_stage.saturating_sub(1);
                        self.redraw(qh);
                    } else {
                        let volume = self.status.as_ref().map(|status| status.volume).unwrap_or(100.0);
                        self.mini_command("mpris-volume", Some((volume + 5.0).min(130.0)), qh);
                    }
                }
                Keysym::Down => {
                    if self.mini_panel == MiniPanel::Pipeline {
                        self.mini_pipeline_stage = (self.mini_pipeline_stage + 1).min(4);
                        self.redraw(qh);
                    } else {
                        let volume = self.status.as_ref().map(|status| status.volume).unwrap_or(100.0);
                        self.mini_command("mpris-volume", Some((volume - 5.0).max(0.0)), qh);
                    }
                }
                Keysym::_1 => { self.mini_panel = MiniPanel::Pipeline; self.mini_pipeline_stage = 0; self.redraw(qh); }
                Keysym::_2 => { self.mini_panel = MiniPanel::Pipeline; self.mini_pipeline_stage = 1; self.redraw(qh); }
                Keysym::_3 => { self.mini_panel = MiniPanel::Pipeline; self.mini_pipeline_stage = 2; self.redraw(qh); }
                Keysym::_4 => { self.mini_panel = MiniPanel::Pipeline; self.mini_pipeline_stage = 3; self.redraw(qh); }
                Keysym::_5 => { self.mini_panel = MiniPanel::Pipeline; self.mini_pipeline_stage = 4; self.redraw(qh); }
                _ => {}
            }
            return;
        }
        if self.command_palette {
            self.handle_command_key(qh, event);
            return;
        }
        match event.keysym {
            Keysym::Escape => {
                // DESIGN.md 5.8: Esc dismisses update strip first; second Esc closes popup.
                if self.has_update_strip() {
                    self.dismiss_update_strip();
                    self.redraw(qh);
                } else {
                    self.exit = true;
                }
            }
            Keysym::Return | Keysym::KP_Enter if self.modifiers.ctrl && self.has_update_strip() => {
                if self.update_state.as_ref().is_some_and(|s| s.ready_exe.is_some()) {
                    if let Err(err) = self.restart_after_update() {
                        self.message = err;
                        if let Some(st) = self.update_state.as_mut() { st.error = Some(self.message.clone()); }
                    }
                } else {
                    self.start_inline_update();
                }
                self.redraw(qh);
            }
            Keysym::Tab => {
                if let Some(suffix) = self.ghost_suffix() {
                    self.query.push_str(&suffix);
                    self.results.clear();
                    self.covers.clear();
                    self.searched_query.clear();
                    self.selected = 0;
                    self.search_scroll.reset();
                    self.redraw(qh);
                }
            }
            Keysym::Return | Keysym::KP_Enter => self.submit(conn, qh),
            Keysym::BackSpace => {
                self.query.pop();
                self.reset_home_view();
                self.redraw(qh);
            }
            Keysym::Up => {
                let count = self.visible_search_count();
                if count > 0 {
                    self.selected = self.selected.saturating_sub(1);
                    self.adjust_search_scroll();
                    self.redraw(qh);
                }
            }
            Keysym::Down => {
                let count = self.visible_search_count();
                if count > 0 {
                    self.selected = (self.selected + 1).min(count - 1);
                    self.adjust_search_scroll();
                    self.redraw(qh);
                }
            }
            _ => {
                if self.modifiers.ctrl && event.keysym == Keysym::a {
                    self.query.clear();
                    self.reset_home_view();
                } else if self.modifiers.ctrl && event.keysym == Keysym::m {
                    if let Err(error) = spawn_mini() { self.message = error; }
                    else { self.exit = true; }
                } else if !self.modifiers.ctrl && !self.modifiers.alt {
                    if let Some(text) = event.utf8.filter(|text| !text.chars().any(char::is_control)) {
                        if text == "/" && self.query.is_empty() {
                            self.command_palette = true;
                            self.command_query.clear();
                            self.command_selected = 0;
                            self.command_scroll.reset();
                            self.palette_view = PaletteView::Commands;
                            self.palette_history.clear();
                            self.page_filter = None;
                            self.palette_input = None;
                            self.message.clear();
                        } else {
                            self.query.push_str(&text);
                            self.results.clear();
                            self.covers.clear();
                            self.searched_query.clear();
                            self.selected = 0;
                            self.search_scroll.reset();
                            self.message.clear();
                        }
                    }
                }
                self.redraw(qh);
            }
        }
    }
}

impl CompositorHandler for Spotlight {
    fn scale_factor_changed(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _surface: &wl_surface::WlSurface, _new_factor: i32) {}
    fn transform_changed(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _surface: &wl_surface::WlSurface, _new_transform: wl_output::Transform) {}
    fn frame(&mut self, _conn: &Connection, qh: &QueueHandle<Self>, surface: &wl_surface::WlSurface, _time: u32) {
        if surface != self.layer.wl_surface() { return; }
        self.frame_pending = false;
        let moved = self.step_animations();
        if moved || self.dirty {
            self.redraw(qh);
        }
    }
    fn surface_enter(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _surface: &wl_surface::WlSurface, _output: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _surface: &wl_surface::WlSurface, _output: &wl_output::WlOutput) {}
}

impl OutputHandler for Spotlight {
    fn output_state(&mut self) -> &mut OutputState { &mut self.output_state }
    fn new_output(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _output: wl_output::WlOutput) {}
    fn update_output(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _output: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _output: wl_output::WlOutput) {}
}

impl LayerShellHandler for Spotlight {
    fn closed(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, layer: &LayerSurface) {
        if layer.wl_surface() == self.layer.wl_surface() {
            self.exit = true;
        }
    }

    fn configure(&mut self, _conn: &Connection, qh: &QueueHandle<Self>, layer: &LayerSurface, configure: LayerSurfaceConfigure, _serial: u32) {
        if let Some(backdrop) = self.backdrop.as_mut() {
            if backdrop.layer.wl_surface() == layer.wl_surface() {
                let w = configure.new_size.0.max(1);
                let h = configure.new_size.1.max(1);
                if let Ok((buffer, canvas)) = backdrop.pool.create_buffer(1, 1, 4, wl_shm::Format::Argb8888) {
                    canvas.fill(0);
                    backdrop.viewport.set_destination(w as i32, h as i32);
                    let b_surface = backdrop.layer.wl_surface();
                    b_surface.damage_buffer(0, 0, 1, 1);
                    let _ = buffer.attach_to(b_surface);
                    backdrop.layer.commit();
                    backdrop.configured = true;
                }
                return;
            }
        }
        if configure.new_size.0 > 0 { self.width = configure.new_size.0; }
        if configure.new_size.1 > 0 { self.height = configure.new_size.1; }
        self.configured = true;
        self.redraw(qh);
    }
}

impl SeatHandler for Spotlight {
    fn seat_state(&mut self) -> &mut SeatState { &mut self.seat_state }
    fn new_seat(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _seat: wl_seat::WlSeat) {}
    fn new_capability(&mut self, _conn: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, capability: Capability) {
        if capability == Capability::Keyboard && self.keyboard.is_none() {
            self.keyboard = self.seat_state.get_keyboard(qh, &seat, None).ok();
        }
        if capability == Capability::Pointer && self.pointer.is_none() {
            self.pointer = self.seat_state.get_pointer(qh, &seat).ok();
        }
    }
    fn remove_capability(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _seat: wl_seat::WlSeat, capability: Capability) {
        if capability == Capability::Keyboard { if let Some(keyboard) = self.keyboard.take() { keyboard.release(); } }
        if capability == Capability::Pointer { if let Some(pointer) = self.pointer.take() { pointer.release(); } }
    }
    fn remove_seat(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _seat: wl_seat::WlSeat) {}
}

impl KeyboardHandler for Spotlight {
    fn enter(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _keyboard: &wl_keyboard::WlKeyboard, _surface: &wl_surface::WlSurface, _serial: u32, _raw: &[u32], _keysyms: &[Keysym]) {}
    fn leave(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _keyboard: &wl_keyboard::WlKeyboard, _surface: &wl_surface::WlSurface, _serial: u32) {}
    fn press_key(&mut self, conn: &Connection, qh: &QueueHandle<Self>, _keyboard: &wl_keyboard::WlKeyboard, _serial: u32, event: KeyEvent) { self.handle_key(conn, qh, event); }
    fn release_key(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _keyboard: &wl_keyboard::WlKeyboard, _serial: u32, _event: KeyEvent) {}
    fn update_modifiers(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _keyboard: &wl_keyboard::WlKeyboard, _serial: u32, modifiers: Modifiers, _layout: u32) { self.modifiers = modifiers; }
}

fn scroll_delta(axis: AxisScroll, row_h: u32) -> Option<(f64, f64)> {
    if axis.discrete == 0 {
        if axis.absolute.abs() > 0.01 {
            Some((axis.absolute * 1.45, 0.85))
        } else {
            None
        }
    } else {
        Some((f64::from(axis.discrete) * (f64::from(row_h) * 1.35), 0.25))
    }
}

impl PointerHandler for Spotlight {
    fn pointer_frame(&mut self, conn: &Connection, qh: &QueueHandle<Self>, _pointer: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for event in events {
            let is_backdrop = self.backdrop.as_ref().is_some_and(|b| &event.surface == b.layer.wl_surface());
            if is_backdrop {
                if matches!(event.kind, PointerEventKind::Press { .. }) && self.drag_target.is_none() {
                    self.exit = true;
                    return;
                }
                if self.drag_target.is_none() {
                    continue;
                }
            }
            if &event.surface != self.layer.wl_surface() && self.drag_target.is_none() {
                continue;
            }
            match event.kind {
                PointerEventKind::Motion { .. } if self.drag_target.is_some() => {
                    self.update_mini_drag(mini_base_coord(event.position.0), false, qh);
                }
                PointerEventKind::Release { button, .. } if button == 0x110 && self.drag_target.is_some() => {
                    self.update_mini_drag(mini_base_coord(event.position.0), true, qh);
                }
                PointerEventKind::Press { button, .. } if button == 0x110 && self.mode == PopupMode::Mini => {
                    self.click_mini(mini_base_coord(event.position.0), mini_base_coord(event.position.1), qh);
                }
                PointerEventKind::Press { button, .. } if button == 0x110 && self.command_palette => {
                    self.click_palette(event.position.1, qh);
                }
                PointerEventKind::Press { button, .. } if button == 0x110 && self.mode == PopupMode::Search => {
                    if self.has_update_strip() {
                        if let Some(hit) = update_strip_hit(WIDTH, event.position.0, event.position.1, 1 + INPUT_HEIGHT) {
                            match hit {
                                StripHit::Dismiss => self.dismiss_update_strip(),
                                StripHit::Action => {
                                    if self.update_state.as_ref().is_some_and(|s| s.ready_exe.is_some()) {
                                        if let Err(err) = self.restart_after_update() {
                                            self.message = err;
                                            if let Some(st) = self.update_state.as_mut() { st.error = Some(self.message.clone()); }
                                        }
                                    } else {
                                        self.start_inline_update();
                                    }
                                }
                            }
                            self.redraw(qh);
                            continue;
                        }
                    }
                    let total = self.visible_search_count();
                    let list_top = self.search_list_top();
                    if let Some(index) = search_result_at(WIDTH, event.position.0, event.position.1, list_top, VISIBLE_ROWS, self.search_scroll.current, total) {
                        self.selected = index;
                        self.submit(conn, qh);
                    }
                }
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } if self.mode == PopupMode::Mini => {
                    let bx = mini_base_coord(event.position.0);
                    let by = mini_base_coord(event.position.1);
                    let hover = mini_button_at(MINI_WIDTH as i32, bx, by);
                    let (hover_row, hover_plus) = if self.mini_panel == MiniPanel::Playlists && by >= f64::from(MINI_QUEUE_START) {
                        let total_lists = self.mini_playlist_rows_len();
                        let visible_lists = total_lists.min(MINI_MAX_PLAYLIST_ROWS).max(1);
                        let list_bottom = f64::from(MINI_QUEUE_START + visible_lists as u32 * MINI_QUEUE_ROW_HEIGHT);
                        if by >= list_bottom && by < list_bottom + f64::from(MINI_QUEUE_ROW_HEIGHT) {
                            (Some(total_lists), false)
                        } else if total_lists > 0 && by < list_bottom {
                            let row = ((by - f64::from(MINI_QUEUE_START) + self.mini_playlist_scroll.current.max(0.0)) / f64::from(MINI_QUEUE_ROW_HEIGHT)) as usize;
                            if row < total_lists {
                                (Some(row), bx >= MINI_PLAYLIST_ADD_X)
                            } else {
                                (None, false)
                            }
                        } else {
                            (None, false)
                        }
                    } else {
                        (None, false)
                    };
                    if hover != self.mini_hover || hover_row != self.mini_hover_row || hover_plus != self.mini_hover_plus {
                        self.mini_hover = hover;
                        self.mini_hover_row = hover_row;
                        self.mini_hover_plus = hover_plus;
                        self.request_redraw(qh);
                    }
                }
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } if self.mode == PopupMode::Search && !self.command_palette => {
                    let strip_hit = if self.has_update_strip() {
                        update_strip_hit(WIDTH, event.position.0, event.position.1, 1 + INPUT_HEIGHT)
                    } else { None };
                    let list_top = self.search_list_top();
                    let hover_row = search_result_at(WIDTH, event.position.0, event.position.1, list_top, VISIBLE_ROWS, self.search_scroll.current, self.visible_search_count());
                    if strip_hit != self.search_strip_hover || hover_row != self.search_hover_row {
                        self.search_strip_hover = strip_hit;
                        self.search_hover_row = hover_row;
                        self.request_redraw(qh);
                    }
                }
                PointerEventKind::Leave { .. } => {
                    let changed = self.mini_hover.take().is_some()
                        || self.mini_hover_row.take().is_some()
                        || std::mem::take(&mut self.mini_hover_plus)
                        || self.search_hover_row.take().is_some()
                        || self.search_strip_hover.take().is_some();
                    if changed { self.request_redraw(qh); }
                }
                PointerEventKind::Axis { vertical, .. } => {
                    let row_h = if self.mode == PopupMode::Mini {
                        MINI_QUEUE_ROW_HEIGHT
                    } else if self.command_palette {
                        COMMAND_ROW_HEIGHT
                    } else {
                        SONG_ROW_HEIGHT
                    };
                    if let Some((delta_px, immediate)) = scroll_delta(vertical, row_h) {
                        if self.mode == PopupMode::Mini {
                            if self.mini_panel == MiniPanel::Playlists {
                                let max_px = ScrollState::max_px(self.mini_playlist_rows_len(), MINI_MAX_PLAYLIST_ROWS, MINI_QUEUE_ROW_HEIGHT);
                                self.mini_playlist_scroll.scroll_by(delta_px, max_px, immediate);
                                self.request_redraw(qh);
                            } else if self.mini_panel == MiniPanel::Queue {
                                let q_len = self.status.as_ref().map(|s| s.up_next.len()).unwrap_or(0);
                                let max_px = ScrollState::max_px(q_len, MINI_MAX_QUEUE_ROWS, MINI_QUEUE_ROW_HEIGHT);
                                self.mini_queue_scroll.scroll_by(delta_px, max_px, immediate);
                                self.request_redraw(qh);
                            }
                        } else if !self.command_palette {
                            let max_px = ScrollState::max_px(self.visible_search_count(), VISIBLE_ROWS, SONG_ROW_HEIGHT);
                            self.search_scroll.scroll_by(delta_px, max_px, immediate);
                            self.request_redraw(qh);
                        } else {
                            let total = if self.palette_view == PaletteView::Commands { self.matching_commands().len() } else { self.matching_rows().len() };
                            let max_px = ScrollState::max_px(total, VISIBLE_ROWS, COMMAND_ROW_HEIGHT);
                            self.command_scroll.scroll_by(delta_px, max_px, immediate);
                            self.request_redraw(qh);
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

impl ShmHandler for Spotlight {
    fn shm_state(&mut self) -> &mut Shm { &mut self.shm }
}

delegate_compositor!(Spotlight);
delegate_output!(Spotlight);
delegate_shm!(Spotlight);
delegate_seat!(Spotlight);
delegate_keyboard!(Spotlight);
delegate_pointer!(Spotlight);
delegate_layer!(Spotlight);
delegate_registry!(Spotlight);
delegate_noop!(Spotlight: wp_viewporter::WpViewporter);
delegate_noop!(Spotlight: wp_viewport::WpViewport);
delegate_noop!(Spotlight: wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1);

impl Dispatch<wp_fractional_scale_v1::WpFractionalScaleV1, ()> for Spotlight {
    fn event(
        state: &mut Self,
        _proxy: &wp_fractional_scale_v1::WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        _data: &(),
        _conn: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            if scale > 0 && state.scale_120 != scale {
                state.scale_120 = scale;
                state.redraw(qh);
            }
        }
    }
}

impl ProvidesRegistryState for Spotlight {
    fn registry(&mut self) -> &mut RegistryState { &mut self.registry_state }
    registry_handlers![OutputState, SeatState];
}

/// Draw inline mono key hints inside the 46px Spotlight top field per DESIGN.md Section 5.1.
/// Returns the x coordinate (in pixels) of the 1px vertical separator rule on the left of hints.
fn draw_field_hints(canvas: &mut [u8], width: usize, height: usize, mono_font: &Font, theme: &Theme, right_edge_px: i32, field_top_px: i32, scale: f32, hints: &[(&str, &str)]) -> i32 {
    let px = |value: i32| (value as f32 * scale).round() as i32;
    let size = 10.0 * scale;
    let baseline = field_top_px + px(27);
    let key_gap = px(4);
    let item_gap = px(14);
    let mut widths = Vec::with_capacity(hints.len());
    let mut total_w = 0;
    for (idx, &(key, label)) in hints.iter().enumerate() {
        let kw = text_width(mono_font, key, size).ceil() as i32;
        let lw = text_width(mono_font, label, size).ceil() as i32;
        widths.push((kw, lw));
        total_w += kw + key_gap + lw;
        if idx + 1 < hints.len() { total_w += item_gap; }
    }
    let start_x = right_edge_px - total_w;
    let rule_x = start_x - px(14);
    fill_rect(canvas, width, height, rule_x, field_top_px + px(15), px(1).max(1), px(16), theme.border_strong);

    let mut x = start_x;
    for (idx, &(key, label)) in hints.iter().enumerate() {
        let (kw, lw) = widths[idx];
        draw_text(canvas, width, height, mono_font, key, x, baseline, size, theme.text_dim, kw + 4);
        draw_text(canvas, width, height, mono_font, label, x + kw + key_gap, baseline, size, theme.text_muted, lw + 4);
        x += kw + key_gap + lw + item_gap;
    }
    rule_x
}

fn draw_scrollbar(canvas: &mut [u8], width: usize, height: usize, right_edge_px: i32, top_px: i32, track_h_px: i32, total: usize, visible: usize, row_h: u32, scroll_px: f64, theme: &Theme, scale: f32, thumb_color: ui::Color) {
    if total <= visible || track_h_px <= 16 { return; }
    let px = |value: i32| (value as f32 * scale).round() as i32;
    let bar_w = px(2).max(2);
    let bar_x = right_edge_px - px(6);
    let inset_top = top_px + px(6);
    let inset_h = track_h_px - px(12);
    fill_rounded(canvas, width, height, bar_x, inset_top, bar_w, inset_h, 1, theme.border);
    let thumb_h = ((inset_h as f64 * visible as f64 / total as f64).round() as i32).max(px(16)).min(inset_h);
    let max_px = ScrollState::max_px(total, visible, row_h);
    let ratio = if max_px <= 0.0 { 0.0 } else { (scroll_px / max_px).clamp(0.0, 1.0) };
    let thumb_y = inset_top + ((inset_h - thumb_h) as f64 * ratio).round() as i32;
    fill_rounded(canvas, width, height, bar_x, thumb_y, bar_w, thumb_h, 1, thumb_color);
}

struct SearchRender<'a> {
    query: &'a str,
    ghost: Option<&'a str>,
    tracks: &'a [Track],
    selected: usize,
    scroll_px: f64,
    hover_row: Option<usize>,
    strip_hover: Option<StripHit>,
    message: &'a str,
    available_update: Option<&'a ReleaseInfo>,
    update_state: Option<&'a UpdateUiState>,
    cover_bg: Option<&'a [u8]>,
}

fn render(canvas: &mut [u8], buffer_width: u32, buffer_height: u32, logical_width: u32, logical_height: u32, scale_120: u32, ui_font: &Font, mono_font: &Font, theme: &Theme, app: SearchRender<'_>) {
    let SearchRender { query, ghost, tracks, selected, scroll_px, hover_row, strip_hover, message, available_update, update_state, cover_bg } = app;
    let width = buffer_width as usize;
    let height = buffer_height as usize;
    let scale = scale_120.max(1) as f32 / 120.0;
    let px = |value: i32| (value as f32 * scale).round() as i32;
    let bw = px(1).max(1);

    draw_panel_frame(canvas, width, height, px(POPUP_RADIUS), bw, theme, cover_bg);

    // Spotlight field (y = 1..47)
    let hints: &[(&str, &str)] = &[("tab", "accept"), ("enter", "play"), ("/", "commands"), ("esc", "close")];
    let rule_x = draw_field_hints(canvas, width, height, mono_font, theme, px(logical_width as i32 - 12), px(1), scale, hints);
    let field_max_w = (rule_x - px(24)).max(px(40));
    let query_size = 14.0 * scale;
    let baseline = px(29);
    let caret_w = (1.5 * scale).ceil().max(1.0) as i32;
    if query.is_empty() {
        fill_rect(canvas, width, height, px(12), px(16), caret_w, px(16), theme.accent);
        draw_text(canvas, width, height, ui_font, "Search songs", px(12) + caret_w + px(1), baseline, query_size, theme.text_muted, field_max_w - caret_w - px(2));
    } else {
        let q_w = text_width(ui_font, query, query_size).ceil() as i32;
        draw_text(canvas, width, height, ui_font, query, px(12), baseline, query_size, theme.text, field_max_w);
        if q_w < field_max_w - px(6) {
            let caret_x = px(12) + q_w + px(2);
            fill_rect(canvas, width, height, caret_x, px(16), caret_w, px(16), theme.accent);
            if let Some(suffix) = ghost {
                let ghost_x = caret_x + caret_w + px(1);
                let ghost_budget = field_max_w - (ghost_x - px(12));
                if ghost_budget > px(8) {
                    draw_text(canvas, width, height, ui_font, suffix, ghost_x, baseline, query_size, theme.ghost_text(), ghost_budget);
                }
            }
        }
    }

    let mut cur_y = 1 + INPUT_HEIGHT as i32;
    // Update strip (DESIGN.md 5.8)
    let show_strip = update_state.is_some() || available_update.is_some();
    if show_strip {
        fill_rect(canvas, width, height, bw, px(cur_y), px(logical_width as i32) - bw * 2, bw, theme.border);
        let strip_base = px(cur_y + 20);
        let ready = update_state.and_then(|s| s.ready_exe.as_ref()).is_some();
        let err_msg = update_state.and_then(|s| s.error.as_deref());
        let downloading = update_state.is_some_and(|s| !ready && err_msg.is_none() && !s.up_to_date);
        if let Some(err) = err_msg {
            draw_text_ellipsis(canvas, width, height, ui_font, err, px(12), strip_base, 11.5 * scale, theme.error, px(logical_width as i32 - 60));
        } else if ready {
            let tag = update_state.map(|s| s.ready_tag.as_str()).unwrap_or("");
            let prefix = "Updated to";
            draw_text(canvas, width, height, ui_font, prefix, px(12), strip_base, 12.0 * scale, theme.text_dim, px(80));
            let pw = text_width(ui_font, prefix, 12.0 * scale).ceil() as i32;
            draw_text(canvas, width, height, mono_font, tag, px(12) + pw + px(8), strip_base, 11.0 * scale, theme.text, px(80));
            let tw = text_width(mono_font, tag, 11.0 * scale).ceil() as i32;
            let dot_x = px(12) + pw + px(8) + tw + px(8);
            draw_text(canvas, width, height, ui_font, "·", dot_x, strip_base, 12.0 * scale, theme.text_muted, px(12));
            draw_text(canvas, width, height, ui_font, "restart to apply", dot_x + px(14), strip_base, 12.0 * scale, theme.text_dim, px(140));
        } else if downloading {
            let st = update_state.unwrap();
            let pct = st.total.filter(|t| *t > 0).map(|t| format!(" · {:.0}%", (st.downloaded as f64 / t as f64) * 100.0)).unwrap_or_default();
            let line = format!("{}{pct}", st.stage);
            draw_text_ellipsis(canvas, width, height, ui_font, &line, px(12), strip_base, 12.0 * scale, theme.text_dim, px(logical_width as i32 - 60));
        } else if let Some(info) = available_update {
            let prefix = "Update available";
            draw_text(canvas, width, height, ui_font, prefix, px(12), strip_base, 12.0 * scale, theme.text_dim, px(120));
            let pw = text_width(ui_font, prefix, 12.0 * scale).ceil() as i32;
            let dot_x = px(12) + pw + px(8);
            draw_text(canvas, width, height, ui_font, "·", dot_x, strip_base, 12.0 * scale, theme.text_muted, px(12));
            draw_text(canvas, width, height, mono_font, &info.tag, dot_x + px(14), strip_base, 11.0 * scale, theme.text, px(80));
        }

        // Right-aligned action cluster + dismiss 'x'
        let x_box_x = px(logical_width as i32 - 28);
        draw_icon(canvas, width, height, x_box_x + px(3), px(cur_y + 11), px(10), Icon::Close, theme.text_dim);
        if !downloading && err_msg.is_none() {
            let act_label = if ready { "restart" } else { "install" };
            let key_label = "ctrl+↵";
            let kw = text_width(mono_font, key_label, 10.0 * scale).ceil() as i32;
            let aw = text_width(mono_font, act_label, 10.0 * scale).ceil() as i32;
            let cluster_w = kw + px(5) + aw + px(12);
            let cluster_x = x_box_x - px(10) - cluster_w;
            let hovered = strip_hover == Some(StripHit::Action);
            if hovered {
                fill_rounded(canvas, width, height, cluster_x, px(cur_y + 6), cluster_w, px(20), px(4), theme.hover);
            }
            let k_col = if hovered { theme.text } else { theme.text_dim };
            let l_col = if hovered { theme.text } else { theme.text_muted };
            draw_text(canvas, width, height, mono_font, key_label, cluster_x + px(6), px(cur_y + 19), 10.0 * scale, k_col, kw + 4);
            draw_text(canvas, width, height, mono_font, act_label, cluster_x + px(6) + kw + px(5), px(cur_y + 19), 10.0 * scale, l_col, aw + 4);
        }
        cur_y += STRIP_HEIGHT as i32;
    }

    if tracks.is_empty() {
        if !message.is_empty() && message != "Type a song, artist, or album" {
            fill_rect(canvas, width, height, bw, px(cur_y), px(logical_width as i32) - bw * 2, bw, theme.border);
            let lower = message.to_ascii_lowercase();
            let color = if lower.contains("error") || lower.contains("failed") || lower.contains("offline") || lower.contains("no results") { theme.error } else { theme.text_dim };
            draw_text_ellipsis(canvas, width, height, ui_font, message, px(12), px(cur_y + 20), 12.0 * scale, color, px(logical_width as i32 - 24));
        }
        return;
    }

    // Divider before results list
    fill_rect(canvas, width, height, bw, px(cur_y), px(logical_width as i32) - bw * 2, bw, theme.border);
    cur_y += 1;

    let visible_count = tracks.len().min(VISIBLE_ROWS);
    let clip_top = px(cur_y);
    let row_h_px = px(SONG_ROW_HEIGHT as i32);
    let clip_bottom = clip_top + visible_count as i32 * row_h_px;
    let scroll_scaled = (scroll_px.max(0.0) * f64::from(scale)).round() as i32;

    for (track_idx, track) in tracks.iter().enumerate() {
        let row_y_px = clip_top + track_idx as i32 * row_h_px - scroll_scaled;
        if row_y_px + row_h_px <= clip_top { continue; }
        if row_y_px >= clip_bottom { break; }
        let is_sel = track_idx == selected;
        let is_hov = hover_row == Some(track_idx);
        if is_sel {
            fill_rect_clipped(canvas, width, height, clip_top, clip_bottom, bw, row_y_px, px(logical_width as i32) - bw * 2, row_h_px, theme.selected);
        } else if is_hov {
            fill_rect_clipped(canvas, width, height, clip_top, clip_bottom, bw, row_y_px, px(logical_width as i32) - bw * 2, row_h_px, theme.hover);
        }

        // 32x32 cover thumbnail (radius 4, opacity 0.9 unselected / 1.0 selected)
        let art_x = px(12);
        let art_y = row_y_px + px(6);
        let art_sz = px(32);
        fill_rounded_clipped(canvas, width, height, clip_top, clip_bottom, art_x, art_y, art_sz, art_sz, px(4), theme.elevated);
        if let Some(bytes) = cached_cover(&track.thumbnail) {
            draw_cover_clipped(canvas, width, height, clip_top, clip_bottom, art_x, art_y, art_sz, px(4), if is_sel { 255 } else { 230 }, &bytes);
        } else {
            draw_text_clipped(canvas, width, height, clip_top, clip_bottom, mono_font, &initials(&track.title), art_x + px(4), art_y + px(21), 10.0 * scale, theme.text_muted, px(24));
        }
        stroke_rounded_clipped(canvas, width, height, clip_top, clip_bottom, art_x, art_y, art_sz, art_sz, px(4), bw, theme.border);

        // Right-aligned duration (11px mono)
        let dur_str = track.display_duration();
        let dur_w = text_width(mono_font, &dur_str, 11.0 * scale).ceil() as i32;
        let dur_x = px(logical_width as i32 - 16) - dur_w;
        draw_text_clipped(canvas, width, height, clip_top, clip_bottom, mono_font, &dur_str, dur_x, row_y_px + px(26), 11.0 * scale, if is_sel { theme.text_dim } else { theme.text_muted }, dur_w + 4);

        // Baseline-aligned metadata: Title · Artist · Album
        let meta_x = px(12 + 32 + 10);
        let meta_max_x = dur_x - px(14);
        let baseline = row_y_px + px(27);
        let t_col = if is_sel { theme.text } else { theme.text_dim };
        let a_col = if is_sel { theme.text_dim } else { theme.text_muted };
        let mut cursor_x = meta_x;
        let title_budget = px(230).min((meta_max_x - cursor_x).max(0));
        let title_w = text_width(ui_font, &track.title, 14.0 * scale).ceil() as i32;
        draw_text_ellipsis_clipped(canvas, width, height, clip_top, clip_bottom, ui_font, &track.title, cursor_x, baseline, 14.0 * scale, t_col, title_budget);
        cursor_x += title_w.min(title_budget);

        if !track.artist.is_empty() && cursor_x + px(24) < meta_max_x {
            draw_text_clipped(canvas, width, height, clip_top, clip_bottom, ui_font, "·", cursor_x + px(6), baseline, 12.0 * scale, theme.border_strong, px(12));
            cursor_x += px(14);
            let artist_budget = (meta_max_x - cursor_x).max(0);
            let artist_w = text_width(ui_font, &track.artist, 12.0 * scale).ceil() as i32;
            draw_text_ellipsis_clipped(canvas, width, height, clip_top, clip_bottom, ui_font, &track.artist, cursor_x, baseline, 12.0 * scale, a_col, artist_budget);
            cursor_x += artist_w.min(artist_budget);
        }

        if !track.album.is_empty() && cursor_x + px(30) < meta_max_x {
            draw_text_clipped(canvas, width, height, clip_top, clip_bottom, ui_font, "·", cursor_x + px(6), baseline, 12.0 * scale, theme.border_strong, px(12));
            cursor_x += px(14);
            let album_budget = (meta_max_x - cursor_x).max(0);
            draw_text_ellipsis_clipped(canvas, width, height, clip_top, clip_bottom, ui_font, &track.album, cursor_x, baseline, 12.0 * scale, theme.text_muted, album_budget);
        }
    }

    draw_scrollbar(canvas, width, height, px(logical_width as i32), clip_top, clip_bottom - clip_top, tracks.len(), VISIBLE_ROWS, SONG_ROW_HEIGHT, scroll_px, theme, scale, theme.text_muted);

    if tracks.len() > VISIBLE_ROWS {
        let foot_y = cur_y + VISIBLE_ROWS as i32 * SONG_ROW_HEIGHT as i32;
        fill_rect(canvas, width, height, bw, px(foot_y), px(logical_width as i32) - bw * 2, bw, theme.border);
        let first_visible = (scroll_px.max(0.0) / f64::from(SONG_ROW_HEIGHT)).round() as usize;
        let remaining = tracks.len().saturating_sub(first_visible + VISIBLE_ROWS);
        let label = if remaining > 0 { format!("{remaining} more") } else { format!("{} total", tracks.len()) };
        let lw = text_width(mono_font, &label, 10.0 * scale).ceil() as i32;
        draw_text(canvas, width, height, mono_font, &label, (width as i32 - lw) / 2, px(foot_y + 17), 10.0 * scale, theme.text_muted, lw + 4);
    }
    let _ = logical_height;
}

struct PaletteRender<'a> {
    ui_font: &'a Font,
    mono_font: &'a Font,
    query: &'a str,
    selected: usize,
    scroll_px: f64,
    message: &'a str,
    settings: &'a Settings,
    view: PaletteView,
    items: &'a [Row],
    eq_band: Option<usize>,
    filter: Option<&'a str>,
    input: Option<&'a Input>,
    available_update: Option<&'a ReleaseInfo>,
    update_state: Option<&'a UpdateUiState>,
    cover: Option<&'a [u8]>,
}

fn render_commands(canvas: &mut [u8], buffer_width: u32, buffer_height: u32, logical_width: u32, logical_height: u32, scale_120: u32, theme: &Theme, app: PaletteRender<'_>) {
    let PaletteRender { ui_font, mono_font, query, selected, scroll_px, message, settings, .. } = app;
    let eq_preset = settings.preset_index();
    let width = buffer_width as usize;
    let height = buffer_height as usize;
    let scale = scale_120.max(1) as f32 / 120.0;
    let px = |value: i32| (value as f32 * scale).round() as i32;
    let bw = px(1).max(1);

    draw_panel_frame(canvas, width, height, px(POPUP_RADIUS), bw, theme, app.cover);

    let hints: &[(&str, &str)] = if app.input.is_some() {
        &[("enter", "save"), ("ctrl+v", "paste"), ("esc", "cancel")]
    } else if app.view == PaletteView::Eq {
        &[("←→", "preset"), ("tab", "band"), ("↑↓", "gain"), ("esc", "back")]
    } else if app.view == PaletteView::Update {
        if app.update_state.as_ref().is_some_and(|s| s.ready_exe.is_some()) {
            &[("enter", "restart"), ("esc", "later")]
        } else {
            &[("esc", "back")]
        }
    } else if app.view == PaletteView::Commands {
        &[("enter", "open"), ("esc", "close")]
    } else {
        &[("enter", "open"), ("/", "filter"), ("esc", "back")]
    };
    let rule_x = draw_field_hints(canvas, width, height, mono_font, theme, px(logical_width as i32 - 12), px(1), scale, hints);
    let field_max_w = (rule_x - px(24)).max(px(40));

    let title = if let Some(input) = app.input { input.field.title().into() }
        else if let Some(filter) = app.filter {
            let scope = app.view.title().unwrap_or_default().split(' ').next().unwrap_or_default();
            format!("{scope} › /{}", filter.trim_start_matches('/'))
        } else if app.view == PaletteView::Eq { "/eq · Equalizer".into() }
        else if let Some(title) = app.view.title() { title.into() }
        else { palette_input_label(query) };
    draw_text_ellipsis(canvas, width, height, mono_font, &title, px(12), px(29), 14.0 * scale, theme.text, field_max_w);
    let tw = text_width(mono_font, &title, 14.0 * scale).ceil() as i32;
    if tw + px(4) < field_max_w {
        fill_rect(canvas, width, height, px(12) + tw + px(2), px(16), (1.5 * scale).ceil().max(1.0) as i32, px(16), theme.accent);
    }

    let body_top = 1 + INPUT_HEIGHT as i32;
    fill_rect(canvas, width, height, bw, px(body_top), px(logical_width as i32) - bw * 2, bw, theme.border);
    let rows_top = body_top + 1;

    if let Some(input) = app.input {
        let field_y = rows_top + 12;
        fill_rounded(canvas, width, height, px(12), px(field_y), px(logical_width as i32 - 24), px(34), px(6), theme.selected);
        stroke_rounded(canvas, width, height, px(12), px(field_y), px(logical_width as i32 - 24), px(34), px(6), bw, theme.border_strong);
        let color = if input.value.is_empty() { theme.text_muted } else { theme.text };
        draw_text_ellipsis(canvas, width, height, mono_font, &input.display(), px(22), px(field_y + 21), 12.0 * scale, color, px(logical_width as i32 - 44));
    } else if app.view == PaletteView::Update {
        if let Some(state) = app.update_state {
            let stage_color = if state.error.is_some() { theme.error } else { theme.text };
            draw_text_ellipsis(canvas, width, height, ui_font, &state.stage, px(14), px(rows_top + 28), 13.0 * scale, stage_color, px(logical_width as i32 - 28));
            let bar_x = px(14);
            let bar_y = px(rows_top + 44);
            let bar_w = px(logical_width as i32 - 28);
            let bar_h = px(6).max(3);
            fill_rounded(canvas, width, height, bar_x, bar_y, bar_w, bar_h, px(3), theme.border_strong);
            let fill_ratio = if state.ready_exe.is_some() || state.up_to_date { 1.0 }
                else if let Some(total) = state.total.filter(|t| *t > 0) { (state.downloaded as f64 / total as f64).clamp(0.0, 1.0) }
                else if state.downloaded > 0 { 0.35 }
                else if state.error.is_some() { 0.0 } else { 0.15 };
            let fill_w = (bar_w as f64 * fill_ratio).round() as i32;
            if fill_w > 0 {
                fill_rounded(canvas, width, height, bar_x, bar_y, fill_w.min(bar_w), bar_h, px(3), if state.error.is_some() { theme.error } else { theme.accent });
            }
            let detail = if state.ready_exe.is_some() {
                format!("BitBar {} ready · Press Enter to restart BitBar & daemon", state.ready_tag)
            } else if let Some(err) = state.error.as_deref() {
                err.to_owned()
            } else if state.up_to_date {
                "You are already on the latest release".into()
            } else if let Some(total) = state.total.filter(|t| *t > 0) {
                let pct = ((state.downloaded as f64 / total as f64) * 100.0).round().clamp(0.0, 100.0);
                format!("{} / {} · {pct:.0}%", format_mb(state.downloaded), format_mb(total))
            } else if state.downloaded > 0 {
                format!("Downloaded {}", format_mb(state.downloaded))
            } else {
                format!("Current version: v{}", updater::current_version())
            };
            draw_text_ellipsis(canvas, width, height, mono_font, &detail, px(14), px(rows_top + 78), 10.5 * scale, if state.ready_exe.is_some() { theme.accent } else if state.error.is_some() { theme.error } else { theme.text_dim }, px(logical_width as i32 - 28));
        }
    } else if app.view.title().is_some() {
        let matches = palette::matching_rows(app.items, app.filter);
        let visible_count = matches.len().min(VISIBLE_ROWS);
        let clip_top = px(rows_top);
        let row_h_px = px(COMMAND_ROW_HEIGHT as i32);
        let clip_bottom = clip_top + visible_count as i32 * row_h_px;
        let scroll_scaled = (scroll_px.max(0.0) * f64::from(scale)).round() as i32;
        for (item_pos, &index) in matches.iter().enumerate() {
            let row_y_px = clip_top + item_pos as i32 * row_h_px - scroll_scaled;
            if row_y_px + row_h_px <= clip_top { continue; }
            if row_y_px >= clip_bottom { break; }
            let item = &app.items[index];
            let active = item_pos == selected;
            if active {
                fill_rect_clipped(canvas, width, height, clip_top, clip_bottom, bw, row_y_px, px(logical_width as i32) - bw * 2, row_h_px, theme.selected);
            }
            draw_text_ellipsis_clipped(canvas, width, height, clip_top, clip_bottom, mono_font, &item.label, px(54), row_y_px + px(27), 13.0 * scale, if active { theme.text } else { theme.text_dim }, px(290));
            let val_w = text_width(mono_font, &item.detail, 11.5 * scale).ceil() as i32;
            draw_text_clipped(canvas, width, height, clip_top, clip_bottom, mono_font, &item.detail, px(logical_width as i32 - 16) - val_w, row_y_px + px(27), 11.5 * scale, if active { theme.text_dim } else { theme.text_muted }, val_w + 4);
        }
        draw_scrollbar(canvas, width, height, px(logical_width as i32), clip_top, clip_bottom - clip_top, matches.len(), VISIBLE_ROWS, COMMAND_ROW_HEIGHT, scroll_px, theme, scale, theme.text_muted);
        if matches.is_empty() {
            draw_text(canvas, width, height, ui_font, "No actions match", px(54), px(rows_top + 27), 13.0 * scale, theme.text_dim, px(logical_width as i32 - 68));
        }
    } else {
        let matches = match app.view {
            PaletteView::Commands => filtered_commands(query),
            PaletteView::Eq => filtered_commands("eq"),
            _ => Vec::new(),
        };
        if matches.is_empty() && app.view == PaletteView::Commands {
            draw_text(canvas, width, height, ui_font, "No commands match", px(54), px(rows_top + 27), 13.0 * scale, theme.text_dim, px(logical_width as i32 - 68));
        }
        let visible_count = matches.len().min(VISIBLE_ROWS);
        let clip_top = px(rows_top);
        let row_h_px = px(COMMAND_ROW_HEIGHT as i32);
        let clip_bottom = clip_top + visible_count as i32 * row_h_px;
        let scroll_scaled = (scroll_px.max(0.0) * f64::from(scale)).round() as i32;
        for (item_pos, &command_index) in matches.iter().enumerate() {
            let row_y_px = clip_top + item_pos as i32 * row_h_px - scroll_scaled;
            if row_y_px + row_h_px <= clip_top { continue; }
            if row_y_px >= clip_bottom { break; }
            let command = COMMANDS[command_index];
            let active = item_pos == selected || app.view == PaletteView::Eq;
            if active {
                fill_rect_clipped(canvas, width, height, clip_top, clip_bottom, bw, row_y_px, px(logical_width as i32) - bw * 2, row_h_px, theme.selected);
            }
            // DESIGN.md 5.4: 32px gutter + 10px gap -> command at x=54
            draw_text_clipped(canvas, width, height, clip_top, clip_bottom, mono_font, command.name, px(54), row_y_px + px(27), 14.0 * scale, if active { theme.text } else { theme.text_dim }, px(110));
            let cmd_w = text_width(mono_font, command.name, 14.0 * scale).ceil() as i32;
            let dynamic_badge;
            let (badge, badge_accent) = match command.name {
                "/theme" => (settings.theme.as_str(), false),
                "/quality" => (settings.quality.as_str(), false),
                "/eq" => (settings.preset_label(), false),
                "/scrobble" => {
                    let st = scrobble::status();
                    if st.enabled && st.configured { ("on", true) }
                    else if st.configured { ("paused", false) }
                    else { ("off", false) }
                }
                "/update" => {
                    if let Some(info) = app.available_update { (info.tag.as_str(), true) }
                    else { dynamic_badge = format!("v{}", updater::current_version()); (dynamic_badge.as_str(), false) }
                }
                _ => (command.badge, false),
            };
            let val_w = text_width(mono_font, badge, 12.0 * scale).ceil() as i32;
            let val_x = px(logical_width as i32 - 16) - val_w;
            let desc_x = px(54) + cmd_w + px(12);
            draw_text_ellipsis_clipped(canvas, width, height, clip_top, clip_bottom, ui_font, command.description, desc_x, row_y_px + px(27), 12.0 * scale, if active { theme.text_dim } else { theme.text_muted }, (val_x - px(16) - desc_x).max(0));
            let val_col = if badge_accent { theme.accent } else if active { theme.text_dim } else { theme.text_muted };
            draw_text_clipped(canvas, width, height, clip_top, clip_bottom, mono_font, badge, val_x, row_y_px + px(27), 12.0 * scale, val_col, val_w + 4);
        }
        draw_scrollbar(canvas, width, height, px(logical_width as i32), clip_top, clip_bottom - clip_top, matches.len(), VISIBLE_ROWS, COMMAND_ROW_HEIGHT, scroll_px, theme, scale, theme.text_muted);
    }

    if app.view == PaletteView::Eq {
        let x = 14;
        let y = rows_top + COMMAND_ROW_HEIGHT as i32 + 6;
        let w = logical_width as i32 - 28;
        let h = 114;
        fill_rounded(canvas, width, height, px(x), px(y), px(w), px(h), px(6), theme.elevated);
        stroke_rounded(canvas, width, height, px(x), px(y), px(w), px(h), px(6), bw, theme.border_strong);
        for (index, preset) in settings::EQ_PRESET_LABELS.iter().enumerate() {
            let tab_width = (w - 14) / 4;
            let tab_x = x + 7 + index as i32 * tab_width;
            if index == eq_preset { fill_rounded(canvas, width, height, px(tab_x), px(y + 6), px(tab_width - 3), px(18), px(4), theme.selected); }
            let text_x = px(tab_x + tab_width / 2) - text_width(mono_font, preset, 8.5 * scale) as i32 / 2;
            draw_text(canvas, width, height, mono_font, preset, text_x, px(y + 18), 8.5 * scale, if index == eq_preset { theme.text } else { theme.text_dim }, px(tab_width - 8));
        }
        for (band, label) in settings::EQ_LABELS.iter().enumerate() {
            let bx = x + 8 + (band as i32 * 2 + 1) * (w - 16) / 10;
            let track_top = y + 34;
            let track_bottom = y + 88;
            fill_rect(canvas, width, height, px(bx), px(track_top), px(2), px(track_bottom - track_top), theme.border_strong);
            let gain = i32::from(settings.eq_gains[band]);
            let knob_y = track_top + 3 + (12 - gain) * (track_bottom - track_top - 6) / 24;
            let color = if app.eq_band == Some(band) { theme.accent } else { theme.text };
            fill_rounded(canvas, width, height, px(bx - 3), px(knob_y - 3), px(8), px(8), px(4), color);
            draw_text(canvas, width, height, mono_font, label, px(bx - 12), px(y + 104), 7.5 * scale, color, px(28));
        }
    }

    if !message.is_empty() && app.view != PaletteView::Update {
        let foot_y = logical_height as i32 - FOOTER_HEIGHT as i32 - 1;
        fill_rect(canvas, width, height, bw, px(foot_y), px(logical_width as i32) - bw * 2, bw, theme.border);
        let col = if message.to_ascii_lowercase().contains("unavailable") || message.to_ascii_lowercase().contains("error") { theme.error } else { theme.text_dim };
        draw_text_ellipsis(canvas, width, height, mono_font, message, px(12), px(foot_y + 17), 9.0 * scale, col, px(logical_width as i32 - 24));
    }
}

fn command_parts(query: &str) -> (&str, &str) {
    let query = query.trim();
    query.split_once(char::is_whitespace).map_or((query, ""), |(name, args)| (name, args.trim()))
}

fn palette_input_label(query: &str) -> String {
    let (command, args) = command_parts(query);
    let (action, parameters) = command_parts(args);
    if !args.is_empty() && !command.is_empty() && "login".starts_with(&command.to_ascii_lowercase()) && !"logout".starts_with(args) {
        "/login [input hidden]".into()
    } else if !parameters.is_empty() && !command.is_empty() && "addons".starts_with(&command.to_ascii_lowercase()) && action.eq_ignore_ascii_case("add") {
        "/addons add [input hidden]".into()
    } else if !parameters.is_empty() && !command.is_empty() && "scrobble".starts_with(&command.to_ascii_lowercase()) && (action.eq_ignore_ascii_case("connect") || action.eq_ignore_ascii_case("login")) {
        format!("/scrobble {} [input hidden]", action.to_ascii_lowercase())
    } else {
        format!("/{query}")
    }
}

fn filtered_commands(query: &str) -> Vec<usize> {
    let (name, args) = command_parts(query);
    let name = if name.eq_ignore_ascii_case("addon") { "addons" } else { name };
    if let Some(exact) = COMMANDS.iter().position(|command| command.name[1..].eq_ignore_ascii_case(name)) {
        return vec![exact];
    }
    let query = if args.is_empty() { query.trim() } else { name }.to_ascii_lowercase();
    COMMANDS.iter().enumerate().filter_map(|(index, command)| {
        let name = command.name.trim_start_matches('/').to_ascii_lowercase();
        (query.is_empty() || name.contains(&query) || command.description.to_ascii_lowercase().contains(&query)).then_some(index)
    }).collect()
}

struct MiniRender<'a> {
    status: Option<&'a daemon::Status>,
    cover: Option<&'a Vec<u8>>,
    disc_angle: f32,
    drag_target: Option<MiniDrag>,
    drag_value: f64,
    hover: Option<MiniButton>,
    hover_row: Option<usize>,
    hover_plus: bool,
    message: &'a str,
    panel: MiniPanel,
    pipeline_stage: usize,
    playlists: &'a [playlist::Playlist],
    account_playlists: &'a [account_library::Playlist],
    playlist_scroll_px: f64,
    queue_scroll_px: f64,
    new_playlist_input: Option<&'a str>,
}

fn channel_label(count: u8) -> &'static str {
    match count { 1 => "Mono", 2 => "Stereo", _ => "Multi-ch" }
}

fn khz_label(hz: u32) -> String {
    if hz == 0 { "—".into() } else { format!("{:.1} kHz", f64::from(hz) / 1000.0) }
}

fn bit_exact_label(status: &daemon::Status, info: &daemon::AudioPipelineInfo) -> String {
    if info.resampler_quality != "Passthrough" { "No — resampled".into() }
    else if status.eq_gains != [0; 5] { "No — equalizer".into() }
    else if (status.volume - 100.0).abs() > 0.5 { "No — volume".into() }
    else if info.transport == "MPV" { "No — mixed path".into() }
    else { "Yes — passthrough".into() }
}

fn pipeline_stage_summary(status: Option<&daemon::Status>, stage: usize) -> (&'static str, String) {
    let Some(status) = status else {
        return match stage {
            0 => ("TRACK INFO", "Idle".into()),
            1 => ("DECODER", "—".into()),
            2 => ("RESAMPLER", "—".into()),
            3 => ("DSP", "EQ Flat".into()),
            _ => ("OUTPUT", "Default".into()),
        };
    };
    let Some(info) = status.audio_pipeline.as_ref() else {
        let eq = if status.eq_preset.is_empty() { "Flat" } else { status.eq_preset.as_str() };
        return match stage {
            0 => ("TRACK INFO", if status.pipeline.is_empty() { "Waiting for stream".into() } else { status.pipeline.clone() }),
            1 => ("DECODER", status.audio_backend.clone()),
            2 => ("RESAMPLER", "Pending".into()),
            3 => ("DSP", format!("Float32 · EQ {eq}")),
            _ => ("OUTPUT", "System output".into()),
        };
    };
    match stage {
        0 => ("TRACK INFO", format!("{} {} · {}", info.format, info.bit_depth, khz_label(info.sample_rate_in))),
        1 => ("DECODER", format!("{} · {}", info.decoder_name, info.decoder_format)),
        2 => ("RESAMPLER", format!("{} -> {} · {}", khz_label(info.sample_rate_in), khz_label(info.sample_rate_out), info.resampler_quality)),
        3 => {
            let eq = if status.eq_preset.is_empty() { "Flat" } else { status.eq_preset.as_str() };
            let exact = if bit_exact_label(status, info).starts_with("Yes") { "Bit-exact" } else { "Mixed" };
            ("DSP", format!("{} · EQ {eq} · {exact}", info.dsp_format))
        }
        _ => ("OUTPUT", format!("{} · {}", info.transport, info.device_name)),
    }
}

fn pipeline_stage_pairs(status: Option<&daemon::Status>, stage: usize) -> Vec<(&'static str, String)> {
    let Some(status) = status else {
        return vec![("State", "Start a track to inspect signal path".into())];
    };
    let Some(info) = status.audio_pipeline.as_ref() else {
        return vec![
            ("Backend", status.audio_backend.clone()),
            ("Pipeline", if status.pipeline.is_empty() { "Idle".into() } else { status.pipeline.clone() }),
        ];
    };
    let eq = if status.eq_preset.is_empty() { "Flat" } else { status.eq_preset.as_str() };
    let bitrate = info.bitrate_kbps.map(|k| format!("{k} kbps")).unwrap_or_else(|| "—".into());
    let pcm_rate = info.pcm_kbps.map(|k| format!("{k} kbps")).unwrap_or_else(|| "—".into());
    match stage {
        0 => vec![
            ("Source", if info.source.is_empty() { "YouTube Music".into() } else { info.source.clone() }),
            ("Format", info.format.clone()),
            ("Bit Depth", info.bit_depth.clone()),
            ("Rate", khz_label(info.sample_rate_in)),
            ("Bitrate", bitrate),
            ("PCM Rate", pcm_rate),
            ("Channels", channel_label(info.channels_in).into()),
            ("Status", if status.paused { "Paused".into() } else { "Playing".into() }),
        ],
        1 => vec![
            ("Decoder", info.decoder_name.clone()),
            ("Backend", status.audio_backend.clone()),
            ("Format", info.decoder_format.clone()),
            ("Bit Depth", info.bit_depth.clone()),
            ("Channels", channel_label(info.channels_in).into()),
            ("Rate", khz_label(info.sample_rate_in)),
        ],
        2 => vec![
            ("I/O Rate", format!("{} -> {}", khz_label(info.sample_rate_in), khz_label(info.sample_rate_out))),
            ("Type", info.resampler_type.clone()),
            ("Quality", info.resampler_quality.clone()),
            ("Channels", format!("{}ch -> {}ch", info.channels_in, info.channels_out)),
        ],
        3 => vec![
            ("PCM", info.dsp_format.clone()),
            ("Rate", khz_label(info.sample_rate_out)),
            ("Gain", if (status.volume - 100.0).abs() <= 0.5 { "Off (100%)".into() } else { format!("{:.0}%", status.volume) }),
            ("EQ", eq.into()),
            ("Buffers", info.buffer_info.clone()),
            ("API", info.output_api.clone()),
            ("Bit-exact", bit_exact_label(status, info)),
            ("Channels", channel_label(info.channels_out).into()),
        ],
        _ => vec![
            ("Device", info.device_name.clone()),
            ("Transport", info.transport.clone()),
            ("Output", info.output_format.clone()),
            ("API", info.output_api.clone()),
            ("Volume", format!("{:.0}%", status.volume)),
            ("Direct", if bit_exact_label(status, info).starts_with("Yes") { "Passthrough".into() } else { "Mixed Path".into() }),
        ],
    }
}

fn draw_centered_text(canvas: &mut [u8], width: usize, height: usize, font: &Font, text: &str, cx_px: i32, baseline_px: i32, size: f32, color: ui::Color, max_w_px: i32) {
    let w = text_width(font, text, size).ceil() as i32;
    if w <= max_w_px {
        draw_text(canvas, width, height, font, text, cx_px - w / 2, baseline_px, size, color, max_w_px);
    } else {
        draw_text_ellipsis(canvas, width, height, font, text, cx_px - max_w_px / 2, baseline_px, size, color, max_w_px);
    }
}

fn render_mini(canvas: &mut [u8], buffer_width: u32, buffer_height: u32, logical_width: u32, logical_height: u32, scale_120: u32, ui_font: &Font, mono_font: &Font, theme: &Theme, app: MiniRender<'_>) {
    let MiniRender {
        status, cover, disc_angle, drag_target, drag_value, hover, hover_row, hover_plus,
        message, panel, pipeline_stage, playlists, account_playlists, playlist_scroll_px, queue_scroll_px, new_playlist_input,
    } = app;
    let width = buffer_width as usize;
    let height = buffer_height as usize;
    let scale = scale_120.max(1) as f32 / 120.0;
    let px = |value: i32| (value as f32 * scale).round() as i32;
    let bw = px(1).max(1);

    draw_panel_frame(canvas, width, height, px(MINI_RADIUS), bw, theme, cover.map(|c| c.as_slice()));

    let track = status.and_then(|s| s.track.as_ref());
    let init_lbl = initials(track.map(|t| t.title.as_str()).unwrap_or("BitBar"));
    draw_disc_cover(
        canvas, width, height,
        px(MINI_DISC_CX), px(MINI_DISC_CY), px(MINI_DISC_D), px(MINI_GROOVE_D), px(MINI_HOLE_D),
        disc_angle, cover.map(|c| c.as_slice()), &init_lbl, mono_font, scale, theme,
    );

    // Centered metadata below disc
    let title = track.map(|t| t.title.as_str()).unwrap_or("Nothing playing");
    let artist = track.map(|t| t.artist.as_str()).unwrap_or("Open /popup to search");
    let album = track.map(|t| if t.album.is_empty() { "Single" } else { t.album.as_str() }).unwrap_or("");
    let error = if !message.is_empty() && panel != MiniPanel::Playlists { Some(message) }
        else { status.filter(|s| !s.playing && !s.audio_backend_reason.is_empty()).map(|s| s.audio_backend_reason.as_str()) };
    let pipeline_line = status.map(|s| s.pipeline.as_str()).filter(|p| !p.is_empty());
    let detail_line = error.or(pipeline_line).unwrap_or(album);
    let detail_color = if error.is_some() { theme.error }
        else if pipeline_line.is_some_and(|p| p.contains('…') || p.contains("flac") || p.contains("HiRes")) { theme.accent }
        else { theme.text_muted };

    let cx = px(MINI_DISC_CX);
    draw_centered_text(canvas, width, height, ui_font, title, cx, px(152), 15.0 * scale, theme.text, px(320));
    draw_centered_text(canvas, width, height, ui_font, artist, cx, px(168), 11.0 * scale, theme.text_dim, px(320));
    draw_centered_text(canvas, width, height, ui_font, detail_line, cx, px(182), 10.0 * scale, detail_color, px(320));

    // Scrub row (y = 192..204)
    let duration = status.map(|s| s.duration.max(0.0)).unwrap_or(0.0);
    let actual_pos = status.map(|s| s.position.max(0.0)).unwrap_or(0.0);
    let pos = if drag_target == Some(MiniDrag::Scrub) { drag_value } else { actual_pos };
    let time_size = 10.0 * scale;
    let pos_text = format_clock(pos);
    let dur_text = format_clock(duration);
    let pos_w = text_width(mono_font, &pos_text, time_size).ceil() as i32;
    let dur_w = text_width(mono_font, &dur_text, time_size).ceil() as i32;
    draw_text(canvas, width, height, mono_font, &pos_text, px(MINI_PROGRESS_GUTTER), px(MINI_SCRUB_Y + 9), time_size, theme.text_dim, pos_w + 4);
    draw_text(canvas, width, height, mono_font, &dur_text, px(logical_width as i32 - MINI_PROGRESS_GUTTER) - dur_w, px(MINI_SCRUB_Y + 9), time_size, theme.text_dim, dur_w + 4);
    let scrub_x = px(MINI_PROGRESS_GUTTER) + pos_w + px(10);
    let scrub_end = px(logical_width as i32 - MINI_PROGRESS_GUTTER) - dur_w - px(10);
    let scrub_w = (scrub_end - scrub_x).max(px(20));
    let scrub_y = px(MINI_SCRUB_Y + 5);
    fill_rect(canvas, width, height, scrub_x, scrub_y, scrub_w, px(2).max(1), theme.border_strong);
    let scrub_ratio = if duration > 0.0 { (pos / duration).clamp(0.0, 1.0) } else { 0.0 };
    let scrub_fill = (scrub_w as f64 * scrub_ratio).round() as i32;
    if scrub_fill > 0 { fill_rect(canvas, width, height, scrub_x, scrub_y, scrub_fill, px(2).max(1), theme.accent); }
    if duration > 0.0 {
        fill_rounded(canvas, width, height, scrub_x + scrub_fill - px(4), scrub_y - px(3), px(8), px(8), px(4), theme.accent);
    }

    // Five-item transport row at [68, 137, 180, 223, 293]
    let play_icon = if mini_play_label(status) == "PLAY" { Icon::Play } else { Icon::Pause };
    let center_y = MINI_TRANSPORT_Y + MINI_TRANSPORT_SIZE / 2;
    for button in MiniButton::ALL {
        let (icon, icon_sz, base_col) = match button {
            MiniButton::Prev => (Icon::Previous, 18, theme.text_dim),
            MiniButton::Toggle => (play_icon, 15, theme.text),
            MiniButton::Next => (Icon::Next, 18, theme.text_dim),
            MiniButton::Shuffle => (Icon::Shuffle, 15, if status.is_some_and(|s| s.shuffle) { theme.accent } else { theme.text_muted }),
            MiniButton::Repeat => (Icon::Repeat, 15, if status.is_some_and(|s| s.repeat) { theme.accent } else { theme.text_muted }),
        };
        let cx_btn = button.center(logical_width as i32);
        let hovered = hover == Some(button);
        if button == MiniButton::Toggle {
            let r = MINI_TRANSPORT_SIZE / 2;
            if theme.is_glass {
                fill_rounded(canvas, width, height, px(cx_btn - r), px(MINI_TRANSPORT_Y), px(MINI_TRANSPORT_SIZE), px(MINI_TRANSPORT_SIZE), px(r), theme.elevated);
            }
            stroke_rounded(canvas, width, height, px(cx_btn - r), px(MINI_TRANSPORT_Y), px(MINI_TRANSPORT_SIZE), px(MINI_TRANSPORT_SIZE), px(r), bw, if hovered { theme.accent } else { theme.border_strong });
        }
        let col = if hovered { theme.accent } else { base_col };
        let draw_sz = px(icon_sz);
        draw_icon(canvas, width, height, px(cx_btn) - draw_sz / 2, px(center_y) - draw_sz / 2, draw_sz, icon, col);
    }

    // Volume row (y = 254..266)
    let volume = if drag_target == Some(MiniDrag::Volume) { drag_value } else { status.map(|s| s.volume).unwrap_or(100.0) };
    draw_icon(canvas, width, height, px(14), px(MINI_VOLUME_Y - 1), px(15), Icon::Volume, theme.text_dim);
    let vol_x = px(MINI_VOLUME_LEFT);
    let vol_w = px(logical_width as i32 - MINI_VOLUME_LEFT - MINI_VOLUME_RIGHT);
    let vol_y = px(MINI_VOLUME_Y + 5);
    fill_rect(canvas, width, height, vol_x, vol_y, vol_w, px(2).max(1), theme.border_strong);
    let vol_ratio = (volume.clamp(0.0, 130.0) / 130.0) as f64;
    let vol_fill = (vol_w as f64 * vol_ratio).round() as i32;
    if vol_fill > 0 { fill_rect(canvas, width, height, vol_x, vol_y, vol_fill, px(2).max(1), theme.accent); }
    fill_rect(canvas, width, height, (vol_x + vol_fill - px(1)).clamp(vol_x, vol_x + vol_w - px(2)), px(MINI_VOLUME_Y + 1), px(2).max(1), px(10), theme.text);
    let vol_txt = format!("{volume:.0}%");
    let vol_tw = text_width(mono_font, &vol_txt, 10.0 * scale).ceil() as i32;
    draw_text(canvas, width, height, mono_font, &vol_txt, px(logical_width as i32 - 14) - vol_tw, px(MINI_VOLUME_Y + 9), 10.0 * scale, theme.text_dim, vol_tw + 4);

    // Tabs row (`88 / 88 / 88 / 58` at 6px gap)
    let q_count = status.map(|s| s.up_next.len()).unwrap_or(0);
    let autoplay_on = status.is_some_and(|s| s.autoplay);
    for tab in MiniTab::ALL {
        let (tx, ty, tw, th) = tab.rect();
        if tab == MiniTab::Autoplay {
            stroke_rounded(canvas, width, height, px(tx), px(ty), px(tw), px(th), px(4), bw, theme.border);
            draw_text(canvas, width, height, mono_font, "Auto", px(tx + 6), px(ty + 14), 7.5 * scale, theme.text_dim, px(24));
            // Pill switch 22x12 per DESIGN.md 5.5
            let sw_x = px(tx + tw - 26);
            let sw_y = px(ty + 5);
            let sw_w = px(22);
            let sw_h = px(12);
            fill_rounded(canvas, width, height, sw_x, sw_y, sw_w, sw_h, px(6), if autoplay_on { theme.accent } else { theme.selected });
            stroke_rounded(canvas, width, height, sw_x, sw_y, sw_w, sw_h, px(6), bw, if autoplay_on { theme.accent } else { theme.border_strong });
            let knob_x = if autoplay_on { sw_x + sw_w - px(11) } else { sw_x + px(1) };
            fill_rounded(canvas, width, height, knob_x, sw_y + px(1), px(10), px(10), px(5), if autoplay_on { theme.accent_on } else { theme.text_dim });
        } else {
            let (label, active) = match tab {
                MiniTab::Queue => (format!("Queue ({q_count})"), panel == MiniPanel::Queue),
                MiniTab::Playlists => ("Playlists".into(), panel == MiniPanel::Playlists),
                MiniTab::Pipeline => ("Pipeline".into(), panel == MiniPanel::Pipeline),
                MiniTab::Autoplay => unreachable!(),
            };
            if active { fill_rounded(canvas, width, height, px(tx), px(ty), px(tw), px(th), px(4), theme.selected); }
            stroke_rounded(canvas, width, height, px(tx), px(ty), px(tw), px(th), px(4), bw, if active { theme.accent } else { theme.border });
            let col = if active { theme.accent } else { theme.text_dim };
            let lw = text_width(mono_font, &label, 7.5 * scale).ceil() as i32;
            draw_text(canvas, width, height, mono_font, &label, px(tx) + ((px(tw) - lw).max(0) / 2), px(ty + 14), 7.5 * scale, col, px(tw - 6));
        }
    }

    // Drawer section below rule (`y = 304`)
    match panel {
        MiniPanel::Collapsed => {}
        MiniPanel::Queue => {
            fill_rect(canvas, width, height, bw, px(MINI_DRAWER_Y as i32), px(logical_width as i32) - bw * 2, bw, theme.border);
            let heading = if status.is_some_and(|s| s.autoplay && !s.repeat) { "Up next · autoplay" } else { "Up next" };
            draw_text(canvas, width, height, ui_font, heading, px(12), px(MINI_DRAWER_HEAD_Y + 9), 9.5 * scale, theme.text_dim, px(190));
            if let Some(status) = status {
                let q_lbl = format!("{} queued", status.up_next.len());
                let qw = text_width(mono_font, &q_lbl, 9.0 * scale).ceil() as i32;
                draw_text(canvas, width, height, mono_font, &q_lbl, px(logical_width as i32 - 12) - qw, px(MINI_DRAWER_HEAD_Y + 9), 9.0 * scale, theme.text_muted, qw + 4);
                if status.up_next.is_empty() {
                    draw_text(canvas, width, height, ui_font, "Queue is empty", px(12), px(MINI_QUEUE_START as i32 + 16), 10.0 * scale, theme.text_muted, px(logical_width as i32 - 24));
                } else {
                    let visible_q = status.up_next.len().min(MINI_MAX_QUEUE_ROWS);
                    let clip_top = px(MINI_QUEUE_START as i32);
                    let row_h_px = px(MINI_QUEUE_ROW_HEIGHT as i32);
                    let clip_bottom = clip_top + visible_q as i32 * row_h_px;
                    let scroll_scaled = (queue_scroll_px.max(0.0) * f64::from(scale)).round() as i32;
                    for (row_idx, next) in status.up_next.iter().enumerate() {
                        let y_px = clip_top + row_idx as i32 * row_h_px - scroll_scaled;
                        if y_px + row_h_px <= clip_top { continue; }
                        if y_px >= clip_bottom { break; }
                        let thumb_x = px(12);
                        let thumb_y = y_px + px(3);
                        let thumb_s = px(20);
                        fill_rounded_clipped(canvas, width, height, clip_top, clip_bottom, thumb_x, thumb_y, thumb_s, thumb_s, px(4), theme.elevated);
                        if let Some(bytes) = cached_cover(&next.thumbnail) {
                            draw_cover_clipped(canvas, width, height, clip_top, clip_bottom, thumb_x, thumb_y, thumb_s, px(4), 255, &bytes);
                        }
                        stroke_rounded_clipped(canvas, width, height, clip_top, clip_bottom, thumb_x, thumb_y, thumb_s, thumb_s, px(4), bw, theme.border);

                        let dur = next.display_duration();
                        let dw = text_width(mono_font, &dur, 9.0 * scale).ceil() as i32;
                        let dx = px(logical_width as i32 - 12) - dw;
                        draw_text_clipped(canvas, width, height, clip_top, clip_bottom, mono_font, &dur, dx, y_px + px(16), 9.0 * scale, theme.text_muted, dw + 4);

                        let tx = px(40);
                        let max_tx = dx - px(10);
                        let tw = text_width(ui_font, &next.title, 10.0 * scale).ceil() as i32;
                        let title_budget = px(172).min((max_tx - tx).max(0));
                        draw_text_ellipsis_clipped(canvas, width, height, clip_top, clip_bottom, ui_font, &next.title, tx, y_px + px(16), 10.0 * scale, theme.text, title_budget);
                        let mut cx_meta = tx + tw.min(title_budget);
                        if !next.artist.is_empty() && cx_meta + px(20) < max_tx {
                            draw_text_clipped(canvas, width, height, clip_top, clip_bottom, ui_font, "·", cx_meta + px(5), y_px + px(16), 10.0 * scale, theme.text_muted, px(10));
                            cx_meta += px(12);
                            draw_text_ellipsis_clipped(canvas, width, height, clip_top, clip_bottom, ui_font, &next.artist, cx_meta, y_px + px(16), 10.0 * scale, theme.text_dim, (max_tx - cx_meta).max(0));
                        }
                    }
                    draw_scrollbar(canvas, width, height, px(logical_width as i32), clip_top, clip_bottom - clip_top, status.up_next.len(), MINI_MAX_QUEUE_ROWS, MINI_QUEUE_ROW_HEIGHT, queue_scroll_px, theme, scale, theme.text_dim);
                }
            } else {
                draw_text(canvas, width, height, ui_font, "Queue is empty", px(12), px(MINI_QUEUE_START as i32 + 16), 10.0 * scale, theme.text_muted, px(logical_width as i32 - 24));
            }
        }
        MiniPanel::Playlists => {
            fill_rect(canvas, width, height, bw, px(MINI_DRAWER_Y as i32), px(logical_width as i32) - bw * 2, bw, theme.border);
            let total_rows = playlists.len() + account_playlists.len();
            // Header: `Add <track> to a playlist` or feedback message
            if !message.is_empty() {
                let col = if message.to_ascii_lowercase().contains("error") || message.contains("first") || message.contains("cannot") { theme.error } else { theme.accent };
                draw_text_ellipsis(canvas, width, height, ui_font, message, px(12), px(MINI_DRAWER_HEAD_Y + 9), 9.5 * scale, col, px(262));
            } else if let Some(t) = track {
                let prefix = "Add ";
                let pw = text_width(ui_font, prefix, 9.5 * scale).ceil() as i32;
                draw_text(canvas, width, height, ui_font, prefix, px(12), px(MINI_DRAWER_HEAD_Y + 9), 9.5 * scale, theme.text_dim, pw + 2);
                let suffix = " to a playlist";
                let sw = text_width(ui_font, suffix, 9.5 * scale).ceil() as i32;
                let max_tw = (px(262) - pw - sw).max(px(40));
                let tw = text_width(ui_font, &t.title, 9.5 * scale).ceil() as i32;
                draw_text_ellipsis(canvas, width, height, ui_font, &t.title, px(12) + pw, px(MINI_DRAWER_HEAD_Y + 9), 9.5 * scale, theme.text, max_tw);
                draw_text(canvas, width, height, ui_font, suffix, px(12) + pw + tw.min(max_tw), px(MINI_DRAWER_HEAD_Y + 9), 9.5 * scale, theme.text_dim, sw + 4);
            } else {
                draw_text(canvas, width, height, ui_font, "Playlists · Click to play", px(12), px(MINI_DRAWER_HEAD_Y + 9), 9.5 * scale, theme.text_dim, px(220));
            }
            let total_lbl = format!("{total_rows} total");
            let tw_total = text_width(mono_font, &total_lbl, 9.0 * scale).ceil() as i32;
            draw_text(canvas, width, height, mono_font, &total_lbl, px(logical_width as i32 - 12) - tw_total, px(MINI_DRAWER_HEAD_Y + 9), 9.0 * scale, theme.text_muted, tw_total + 4);

            let visible_lists = total_rows.min(MINI_MAX_PLAYLIST_ROWS).max(1);
            if total_rows == 0 {
                draw_text(canvas, width, height, ui_font, "No saved playlists yet", px(12), px(MINI_QUEUE_START as i32 + 16), 10.0 * scale, theme.text_muted, px(logical_width as i32 - 24));
            } else {
                let mut combined: Vec<(bool, String, String)> = Vec::with_capacity(total_rows);
                for p in playlists {
                    combined.push((true, p.name.clone(), format!("{} tracks", p.tracks.len())));
                }
                for a in account_playlists {
                    combined.push((false, a.title.clone(), "YTM".into()));
                }
                let clip_top = px(MINI_QUEUE_START as i32);
                let row_h_px = px(MINI_QUEUE_ROW_HEIGHT as i32);
                let clip_bottom = clip_top + visible_lists as i32 * row_h_px;
                let scroll_scaled = (playlist_scroll_px.max(0.0) * f64::from(scale)).round() as i32;
                for (row_idx, (is_local, name, badge)) in combined.iter().enumerate() {
                    let y_px = clip_top + row_idx as i32 * row_h_px - scroll_scaled;
                    if y_px + row_h_px <= clip_top { continue; }
                    if y_px >= clip_bottom { break; }
                    let hovered = hover_row == Some(row_idx);
                    if hovered {
                        fill_rect_clipped(canvas, width, height, clip_top, clip_bottom, bw, y_px, px(logical_width as i32) - bw * 2, row_h_px, theme.hover);
                    }
                    let play_col = if *is_local { theme.accent } else { theme.text_muted };
                    draw_icon_clipped(canvas, width, height, clip_top, clip_bottom, px(12), y_px + px(7), px(12), Icon::Play, play_col);
                    draw_text_ellipsis_clipped(canvas, width, height, clip_top, clip_bottom, ui_font, name, px(32), y_px + px(16), 10.0 * scale, theme.text, px(196));
                    let bw_txt = text_width(mono_font, badge, 9.0 * scale).ceil() as i32;
                    // Badge positioned 12px left of `+` (`x = 336`, minus 12 = 324)
                    draw_text_clipped(canvas, width, height, clip_top, clip_bottom, mono_font, badge, px(324) - bw_txt, y_px + px(16), 9.0 * scale, theme.text_muted, bw_txt + 4);
                    let plus_col = if hovered && hover_plus { theme.accent } else if hovered { theme.text } else { theme.text_muted };
                    draw_icon_clipped(canvas, width, height, clip_top, clip_bottom, px(336), y_px + px(7), px(12), Icon::Plus, plus_col);
                }
                draw_scrollbar(canvas, width, height, px(logical_width as i32), clip_top, clip_bottom - clip_top, total_rows, MINI_MAX_PLAYLIST_ROWS, MINI_QUEUE_ROW_HEIGHT, playlist_scroll_px, theme, scale, theme.text_dim);
            }

            // `+ New playlist` row (slot below visible playlist rows)
            let new_y = MINI_QUEUE_START as i32 + visible_lists as i32 * MINI_QUEUE_ROW_HEIGHT as i32;
            if let Some(typed) = new_playlist_input {
                fill_rect(canvas, width, height, bw, px(new_y), px(logical_width as i32) - bw * 2, px(MINI_QUEUE_ROW_HEIGHT as i32), theme.selected);
                draw_icon(canvas, width, height, px(12), px(new_y + 7), px(12), Icon::Plus, theme.accent);
                let display = if typed.is_empty() { "Name playlist · Enter to save" } else { typed };
                let col = if typed.is_empty() { theme.text_muted } else { theme.text };
                draw_text_ellipsis(canvas, width, height, ui_font, display, px(32), px(new_y + 16), 10.0 * scale, col, px(logical_width as i32 - 48));
                if !typed.is_empty() {
                    let tw = text_width(ui_font, typed, 10.0 * scale).ceil() as i32;
                    fill_rect(canvas, width, height, px(32) + tw.min(px(290)) + px(1), px(new_y + 7), px(1).max(1), px(12), theme.accent);
                }
            } else {
                if hover_row == Some(total_rows) {
                    fill_rect(canvas, width, height, bw, px(new_y), px(logical_width as i32) - bw * 2, px(MINI_QUEUE_ROW_HEIGHT as i32), theme.hover);
                }
                draw_icon(canvas, width, height, px(12), px(new_y + 7), px(12), Icon::Plus, theme.text_muted);
                draw_text(canvas, width, height, ui_font, "New playlist", px(32), px(new_y + 16), 10.0 * scale, theme.text_dim, px(180));
            }
        }
        MiniPanel::Pipeline => {
            fill_rect(canvas, width, height, bw, px(MINI_DRAWER_Y as i32), px(logical_width as i32) - bw * 2, bw, theme.border);
            draw_text(canvas, width, height, ui_font, "Audio Pipeline", px(12), px(MINI_DRAWER_HEAD_Y + 9), 9.5 * scale, theme.text, px(140));
            let hint = "1-5 / Click stage";
            let hw = text_width(mono_font, hint, 9.0 * scale).ceil() as i32;
            draw_text(canvas, width, height, mono_font, hint, px(logical_width as i32 - 12) - hw, px(MINI_DRAWER_HEAD_Y + 9), 9.0 * scale, theme.text_muted, hw + 4);

            let rects = mini_pipeline_stage_rects(pipeline_stage);
            let rail_x = px(20);
            let first_cy = px(rects[0].1 + 11);
            let last_cy = px(rects[4].1 + 11);
            fill_rect(canvas, width, height, rail_x, first_cy, px(1).max(1), last_cy - first_cy, theme.border_strong);
            let active_cy = px(rects[pipeline_stage.min(4)].1 + 11);
            if active_cy > first_cy {
                fill_rect(canvas, width, height, rail_x, first_cy, px(1).max(1), active_cy - first_cy, theme.accent);
            }

            for (stage, sy, sh) in rects {
                let expanded = stage == pipeline_stage;
                let (title_lbl, summary) = pipeline_stage_summary(status, stage);
                let node_cy = sy + 11;
                fill_rounded(canvas, width, height, px(16), px(node_cy - 5), px(10), px(10), px(5), if expanded { theme.accent } else { theme.elevated });
                stroke_rounded(canvas, width, height, px(16), px(node_cy - 5), px(10), px(10), px(5), bw, if expanded { theme.accent } else { theme.border_strong });

                if expanded {
                    fill_rounded(canvas, width, height, px(34), px(sy + 1), px(logical_width as i32 - 44), px(sh - 2), px(5), theme.elevated);
                    stroke_rounded(canvas, width, height, px(34), px(sy + 1), px(logical_width as i32 - 44), px(sh - 2), px(5), bw, theme.border_strong);
                    draw_text(canvas, width, height, mono_font, title_lbl, px(42), px(sy + 14), 7.5 * scale, theme.accent, px(76));
                    draw_text_ellipsis(canvas, width, height, mono_font, &summary, px(120), px(sy + 14), 7.5 * scale, theme.text_dim, px(logical_width as i32 - 134));
                    let pairs = pipeline_stage_pairs(status, stage);
                    for (idx, (k, v)) in pairs.iter().take(8).enumerate() {
                        let row = idx / 2;
                        let col = idx % 2;
                        let col_x = if col == 0 { 42 } else { 198 };
                        let col_w = if col == 0 { 150 } else { 148 };
                        let ry = sy + 30 + row as i32 * 15;
                        let line = format!("{k}: {v}");
                        draw_text_ellipsis(canvas, width, height, ui_font, &line, px(col_x), ry_px(ry, scale), 8.2 * scale, theme.text, px(col_w));
                    }
                } else {
                    draw_text(canvas, width, height, mono_font, title_lbl, px(36), px(sy + 14), 7.5 * scale, theme.text_dim, px(80));
                    draw_text_ellipsis(canvas, width, height, mono_font, &summary, px(120), px(sy + 14), 7.5 * scale, theme.text_muted, px(logical_width as i32 - 132));
                }
            }
        }
    }

    // Bottom 2px visualizer hairline across bottom edge (8px inset)
    let viz_y = px(logical_height as i32 - 3);
    let viz_h = px(2).max(1);
    let playing_now = status.is_some_and(|s| s.playing && !s.paused);
    let step_x = px(4).max(2);
    let mut vx = px(8);
    let end_vx = px(logical_width as i32 - 8);
    let mut idx = 0usize;
    while vx + step_x <= end_vx {
        let wave = if playing_now {
            let phase = disc_angle * 10.0 + idx as f32 * 0.42;
            0.22 + 0.35 * (phase.sin() * 0.5 + 0.5)
        } else {
            0.18
        };
        let alpha = (wave * 255.0).round() as u8;
        let seg_col = bgra_a(theme.accent[2], theme.accent[1], theme.accent[0], alpha);
        fill_rect(canvas, width, height, vx, viz_y, (step_x - 1).max(1), viz_h, seg_col);
        vx += step_x;
        idx += 1;
    }
}

fn ry_px(value: i32, scale: f32) -> i32 {
    (value as f32 * scale).round() as i32
}

fn mini_play_label(status: Option<&daemon::Status>) -> &'static str {
    if status.is_some_and(|status| status.playing && !status.paused) { "PAUSE" } else { "PLAY" }
}

#[cfg(test)]
mod mini_player_tests {
    use super::{
        COMMANDS, INPUT_HEIGHT, MAX_ROWS, MINI_COLLAPSED_HEIGHT, MINI_TRANSPORT_SIZE,
        MINI_TRANSPORT_Y, MINI_WIDTH, MiniButton, MiniPanel, MiniTab, SONG_ROW_HEIGHT, STRIP_HEIGHT,
        StripHit, VISIBLE_ROWS, WIDTH, command_parts, filtered_commands, format_clock,
        ghost_completion, mini_button_at, mini_pipeline_stage_at, mini_pipeline_stage_rects,
        mini_play_label, mini_tab_at, mini_window_height, palette_input_label, scaled_dimension,
        search_result_at, update_strip_hit,
    };

    #[test]
    fn mini_tabs_pipeline_and_heights_match_design_tokens() {
        for tab in MiniTab::ALL {
            let (rx, ry, rw, rh) = tab.rect();
            assert_eq!(mini_tab_at(f64::from(rx + rw / 2), f64::from(ry + rh / 2)), Some(tab));
        }
        assert_eq!(mini_window_height(MiniPanel::Collapsed, None, 0), MINI_COLLAPSED_HEIGHT);
        assert_eq!(mini_window_height(MiniPanel::Playlists, None, 4), 475);
        assert_eq!(mini_window_height(MiniPanel::Pipeline, None, 0), 518);
        assert_eq!(super::mini_logical_dim(360), 450);
        assert!((super::mini_base_coord(450.0) - 360.0).abs() < 1e-6);
        let (anchor, (top, _, _, left)) = super::mini_margins(
            super::BarEdge::Top,
            450,
            super::MiniLaunchOptions { anchor_x: Some(768), anchor_y: Some(46), screen_width: Some(1536) },
        );
        assert_eq!((top, left), (46, 543));
        assert!(anchor.contains(smithay_client_toolkit::shell::wlr_layer::Anchor::LEFT));
        for expanded in 0..5 {
            let rects = mini_pipeline_stage_rects(expanded);
            for (stage, sy, sh) in rects {
                assert_eq!(mini_pipeline_stage_at(40.0, f64::from(sy + sh / 2), expanded), Some(stage));
            }
        }
    }

    #[test]
    fn mini_transport_clicks_follow_design_centres() {
        let y = f64::from(MINI_TRANSPORT_Y + MINI_TRANSPORT_SIZE / 2);
        assert_eq!(MiniButton::Shuffle.center(MINI_WIDTH as i32), 68);
        assert_eq!(MiniButton::Prev.center(MINI_WIDTH as i32), 137);
        assert_eq!(MiniButton::Toggle.center(MINI_WIDTH as i32), 180);
        assert_eq!(MiniButton::Next.center(MINI_WIDTH as i32), 223);
        assert_eq!(MiniButton::Repeat.center(MINI_WIDTH as i32), 293);
        for button in MiniButton::ALL {
            let x = f64::from(button.center(MINI_WIDTH as i32));
            assert_eq!(mini_button_at(MINI_WIDTH as i32, x, y), Some(button));
            assert_eq!(mini_button_at(MINI_WIDTH as i32, x, 95.0), None);
        }
    }

    #[test]
    fn search_results_and_update_strip_hit_areas_are_exact() {
        let list_top = 1 + INPUT_HEIGHT + 1;
        assert_eq!(search_result_at(WIDTH, 80.0, f64::from(list_top + 2), list_top, VISIBLE_ROWS, 0.0, 15), Some(0));
        assert_eq!(search_result_at(WIDTH, 80.0, f64::from(list_top + 5 * SONG_ROW_HEIGHT + 10), list_top, VISIBLE_ROWS, 0.0, 15), Some(5));
        assert_eq!(search_result_at(WIDTH, 80.0, f64::from(list_top + 5 * SONG_ROW_HEIGHT + 10), list_top, VISIBLE_ROWS, f64::from(3 * SONG_ROW_HEIGHT), 15), Some(8));
        assert_eq!(search_result_at(WIDTH, 0.0, f64::from(list_top + 2), list_top, VISIBLE_ROWS, 0.0, 15), None);
        assert_eq!(search_result_at(WIDTH, 80.0, f64::from(list_top + 6 * SONG_ROW_HEIGHT), list_top, VISIBLE_ROWS, 0.0, 15), None);
        let strip_top = 1 + INPUT_HEIGHT;
        assert_eq!(update_strip_hit(WIDTH, f64::from(WIDTH - 16), f64::from(strip_top + STRIP_HEIGHT / 2), strip_top), Some(StripHit::Dismiss));
        assert_eq!(update_strip_hit(WIDTH, f64::from(WIDTH - 70), f64::from(strip_top + STRIP_HEIGHT / 2), strip_top), Some(StripHit::Action));
        assert_eq!(update_strip_hit(WIDTH, 40.0, f64::from(strip_top + STRIP_HEIGHT / 2), strip_top), None);
        assert_eq!(MAX_ROWS, 15);
    }

    #[test]
    fn ghost_autocomplete_completes_matching_prefix() {
        let candidates = vec!["Kabira".into(), "Night Drive".into()];
        assert_eq!(ghost_completion("kab", &candidates).as_deref(), Some("ira"));
        assert_eq!(ghost_completion("kabira", &candidates), None);
        assert_eq!(ghost_completion("/th", &candidates), None);
    }

    #[test]
    fn fractional_output_scale_uses_higher_resolution_buffers() {
        assert_eq!(scaled_dimension(560, 120), 560);
        assert_eq!(scaled_dimension(560, 150), 700);
        assert_eq!(scaled_dimension(116, 150), 145);
    }

    #[test]
    fn progress_clock_is_safe_and_tabular() {
        assert_eq!(format_clock(0.0), "0:00");
        assert_eq!(format_clock(91.9), "1:31");
        assert_eq!(format_clock(f64::NAN), "0:00");
    }

    #[test]
    fn idle_mini_player_offers_play_not_pause() {
        assert_eq!(mini_play_label(None), "PLAY");
    }

    #[test]
    fn slash_palette_contains_and_filters_the_specified_commands() {
        let all: Vec<_> = filtered_commands("").into_iter().map(|index| COMMANDS[index].name).collect();
        assert_eq!(all, ["/login", "/quality", "/eq", "/playlist", "/addons", "/scrobble", "/theme", "/settings", "/queue", "/mini", "/update"]);
        let eq: Vec<_> = filtered_commands("eq").into_iter().map(|index| COMMANDS[index].name).collect();
        assert_eq!(eq, ["/eq"]);
        let scr: Vec<_> = filtered_commands("scrobble").into_iter().map(|index| COMMANDS[index].name).collect();
        assert_eq!(scr, ["/scrobble"]);
        let upd: Vec<_> = filtered_commands("update").into_iter().map(|index| COMMANDS[index].name).collect();
        assert_eq!(upd, ["/update"]);
        let playlist = "playlist play Road trip";
        assert_eq!(command_parts(playlist), ("playlist", "play Road trip"));
        assert_eq!(filtered_commands(playlist), vec![3]);
        assert_eq!(filtered_commands("addon"), filtered_commands("addons"));
    }

    #[test]
    fn palette_does_not_render_cookie_or_addon_url_arguments() {
        assert_eq!(palette_input_label("login logout"), "/login logout");
        assert_eq!(palette_input_label("login SID=private-cookie"), "/login [input hidden]");
        assert_eq!(palette_input_label("addons add https://example.test/private-token"), "/addons add [input hidden]");
        assert_eq!(palette_input_label("addon ADD https://example.test/private-token"), "/addons add [input hidden]");
        assert_eq!(palette_input_label("scrobble connect anuj:secret-token"), "/scrobble connect [input hidden]");
        assert_eq!(palette_input_label("scrobble login anuj secret-pass"), "/scrobble login [input hidden]");
    }
}
