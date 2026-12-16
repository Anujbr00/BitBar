//! Dense, quiet native Wayland search popup and mini-player surfaces.
//! Fuzzel remains the external fallback when wlr-layer-shell is unavailable.

use crate::daemon;
use crate::search;
use crate::updater::{self, ReleaseInfo, UpdateProgress};
use crate::{account_library, addon, daemon_lifecycle, palette::{self, Action, Field, Frame, Input, Page as PaletteView, Remove, Row}, playlist, settings::{self, Settings}};
use crate::track::Track;
use crate::ui::{self, Icon, Theme, draw_cover, draw_icon, draw_text, fill_rect, fill_rounded, format_clock, initials, scaled_dimension, stroke_rounded, text_width};
use fontdue::{Font, FontSettings};
use reqwest::blocking::Client;
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    delegate_compositor, delegate_keyboard, delegate_layer, delegate_output, delegate_pointer, delegate_registry,
    delegate_seat, delegate_shm,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        Capability, SeatHandler, SeatState,
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers},
        pointer::{PointerEvent, PointerEventKind, PointerHandler},
    },
    shell::{WaylandSurface, wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure}},
    shm::{Shm, ShmHandler, slot::SlotPool},
};
use std::fs;
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};
use wayland_client::{delegate_noop, Connection, Dispatch, QueueHandle, globals::registry_queue_init, protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface}};
use wayland_protocols::wp::{
    fractional_scale::v1::client::{wp_fractional_scale_manager_v1, wp_fractional_scale_v1},
    viewporter::client::{wp_viewport, wp_viewporter},
};

const WIDTH: u32 = 410;
const MAX_HEIGHT: u32 = 420;
const INPUT_HEIGHT: u32 = 42;
const FOOTER_HEIGHT: u32 = 30;
const MAX_ROWS: usize = 8;
const MINI_WIDTH: u32 = 360;
const MINI_BASE_HEIGHT: u32 = 190;
const MINI_TABS_Y: i32 = 160;
const MINI_TAB_H: i32 = 22;
const MINI_DRAWER_Y: u32 = 190;
const MINI_QUEUE_ROW_HEIGHT: u32 = 26;
const MINI_QUEUE_START: u32 = 212;
const MINI_MAX_QUEUE_ROWS: usize = 4;
const MINI_MAX_PLAYLIST_ROWS: usize = 5;
const MINI_PIPELINE_HEADER_H: i32 = 20;
const MINI_PIPELINE_COLLAPSED_H: i32 = 22;
const MINI_PIPELINE_EXPANDED_H: i32 = 86;
const MINI_PIPELINE_TOTAL_H: u32 = (MINI_PIPELINE_HEADER_H + 4 * MINI_PIPELINE_COLLAPSED_H + MINI_PIPELINE_EXPANDED_H + 6) as u32;
const MINI_BAR_GAP: i32 = 66;
const SONG_ROW_HEIGHT: u32 = 32;
const TOP_CARD_HEIGHT: u32 = 64;
const SECTION_HEIGHT: u32 = 20;
const COMMAND_ROW_HEIGHT: u32 = 32;
const TOP_RESULT_Y: u32 = INPUT_HEIGHT + SECTION_HEIGHT;
const SONGS_START: u32 = TOP_RESULT_Y + TOP_CARD_HEIGHT + SECTION_HEIGHT;

fn search_result_at(width: u32, x: f64, y: f64, count: usize) -> Option<usize> {
    if count == 0 { return None; }
    if (f64::from(TOP_RESULT_Y)..f64::from(TOP_RESULT_Y + TOP_CARD_HEIGHT)).contains(&y) {
        return (12.0..f64::from(width.saturating_sub(12))).contains(&x).then_some(0);
    }
    if y < f64::from(SONGS_START) || !(1.0..f64::from(width.saturating_sub(1))).contains(&x) { return None; }
    let row = 1 + (y as u32 - SONGS_START) as usize / SONG_ROW_HEIGHT as usize;
    (row < count.min(MAX_ROWS)).then_some(row)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PopupMode { Search, Mini }

#[derive(Clone, Copy)]
struct CommandEntry { name: &'static str, description: &'static str, badge: &'static str }

const COMMANDS: [CommandEntry; 10] = [
    CommandEntry { name: "/login", description: "Optional YouTube Music sign-in", badge: "optional" },
    CommandEntry { name: "/quality", description: "Choose audio quality", badge: "auto" },
    CommandEntry { name: "/eq", description: "Five-band equalizer", badge: "Flat" },
    CommandEntry { name: "/playlist", description: "Local & YouTube Music playlists", badge: "open" },
    CommandEntry { name: "/addons", description: "Manage configured add-ons", badge: "manage" },
    CommandEntry { name: "/theme", description: "Light or dark appearance", badge: "dark" },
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
        let y = MINI_TABS_Y + 4;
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
    let mut y = MINI_DRAWER_Y as i32 + MINI_PIPELINE_HEADER_H;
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

const MINI_TRANSPORT_Y: i32 = 102;
const MINI_TRANSPORT_SIZE: i32 = 34;
const MINI_PROGRESS_GUTTER: i32 = 14;
const MINI_VOLUME_LEFT: i32 = 38;
const MINI_VOLUME_RIGHT: i32 = 52;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MiniButton { Prev, Toggle, Next, Shuffle, Repeat }

impl MiniButton {
    const ALL: [Self; 5] = [Self::Prev, Self::Toggle, Self::Next, Self::Shuffle, Self::Repeat];

    fn center(self, width: i32) -> i32 {
        match self {
            Self::Prev => width / 2 - 43,
            Self::Toggle => width / 2,
            Self::Next => width / 2 + 43,
            Self::Shuffle => width - 66,
            Self::Repeat => width - 30,
        }
    }

    fn command(self) -> &'static str {
        match self { Self::Prev => "prev", Self::Toggle => "toggle", Self::Next => "next", Self::Shuffle => "shuffle", Self::Repeat => "repeat" }
    }
}

fn mini_button_at(width: i32, x: f64, y: f64) -> Option<MiniButton> {
    if !(f64::from(MINI_TRANSPORT_Y)..f64::from(MINI_TRANSPORT_Y + MINI_TRANSPORT_SIZE)).contains(&y) { return None; }
    MiniButton::ALL.into_iter().find(|button| {
        let radius = f64::from(MINI_TRANSPORT_SIZE / 2);
        let dx = x - f64::from(button.center(width));
        if *button == MiniButton::Toggle {
            let dy = y - f64::from(MINI_TRANSPORT_Y + MINI_TRANSPORT_SIZE / 2);
            dx * dx + dy * dy <= radius * radius
        } else { dx.abs() < radius }
    })
}

// Background palette jobs only return presentation data, never a cookie or add-on URL.
enum PaletteCompletion {
    Addon(String),
    Login,
    AccountLibrary(account_library::Listing<account_library::Playlist>),
    Accounts(Vec<account_library::Account>),
    AccountTracks(account_library::Listing<Track>),
    PlayingAccountPlaylist,
    Cover(String, Option<Vec<u8>>),
    MiniAccountPlaylists(Vec<account_library::Playlist>),
    MiniPlayTracks(Vec<Track>),
}

impl PopupMode {
    fn width(self) -> u32 { if self == Self::Mini { MINI_WIDTH } else { WIDTH } }
    fn height(self) -> u32 { if self == Self::Mini { MINI_QUEUE_START + MINI_QUEUE_ROW_HEIGHT + 6 } else { INPUT_HEIGHT + FOOTER_HEIGHT + 28 } }
}

fn mini_bar_edge() -> BarEdge {
    let bottom = ["BITBAR_BAR_POSITION", "BITCHORD_BAR_POSITION"].into_iter().any(|name| {
        std::env::var(name).is_ok_and(|value| value.eq_ignore_ascii_case("bottom"))
    });
    if bottom { BarEdge::Bottom } else { BarEdge::Top }
}

fn mini_window_height(panel: MiniPanel, status: Option<&daemon::Status>, playlist_rows: usize) -> u32 {
    match panel {
        MiniPanel::Collapsed => MINI_BASE_HEIGHT + 4,
        MiniPanel::Queue => {
            let rows = status.map(|status| status.up_next.len().min(MINI_MAX_QUEUE_ROWS)).unwrap_or(0).max(1) as u32;
            MINI_QUEUE_START + rows * MINI_QUEUE_ROW_HEIGHT + 6
        }
        MiniPanel::Playlists => {
            let rows = playlist_rows.min(MINI_MAX_PLAYLIST_ROWS).max(1) as u32;
            MINI_QUEUE_START + rows * MINI_QUEUE_ROW_HEIGHT + 6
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

const MINI_SCALE_NUM: u32 = 5;
const MINI_SCALE_DEN: u32 = 4;

fn mini_logical_dim(base: u32) -> u32 {
    (base * MINI_SCALE_NUM + MINI_SCALE_DEN / 2) / MINI_SCALE_DEN
}

fn mini_base_coord(logical: f64) -> f64 {
    logical * f64::from(MINI_SCALE_DEN) / f64::from(MINI_SCALE_NUM)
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
    std::process::Command::new(executable)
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

fn update_pill_label(info: &ReleaseInfo) -> String {
    format!("{} · /update", info.tag)
}

fn update_pill_width(mono_font: &Font, label: &str, scale: f32) -> i32 {
    text_width(mono_font, label, 8.5 * scale) as i32 + (14.0 * scale).round() as i32
}

fn format_mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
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
        let (tx, rx) = std::sync::mpsc::channel();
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
        let home_count = home_tracks(initial_status.as_ref()).len().min(MAX_ROWS) as u32;
        let h = if home_count == 0 {
            mode.height()
        } else if home_count > 1 {
            (SONGS_START + (home_count - 1) * SONG_ROW_HEIGHT + FOOTER_HEIGHT + 2).min(MAX_HEIGHT)
        } else {
            (TOP_RESULT_Y + TOP_CARD_HEIGHT + 8 + FOOTER_HEIGHT + 2).min(MAX_HEIGHT)
        };
        (mode.width(), h)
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
        None => (Anchor::TOP | Anchor::LEFT | Anchor::RIGHT, (96, 0, 0, 0)),
    };
    layer.set_anchor(anchor);
    layer.set_margin(margins.0, margins.1, margins.2, margins.3);
    layer.set_keyboard_interactivity(if mode == PopupMode::Mini { KeyboardInteractivity::OnDemand } else { KeyboardInteractivity::Exclusive });
    layer.set_size(width, height);
    layer.commit();

    let pool_width = if mode == PopupMode::Mini { mini_logical_dim(MINI_WIDTH) } else { width };
    let pool = SlotPool::new((pool_width * height * 4 * 2).max(pool_width * 256 * 4) as usize, &shm)
        .map_err(|_| "could not allocate the popup drawing buffer".to_owned())?;
    let initial_message = if mode == PopupMode::Mini || initial_status.as_ref().is_some_and(|s| s.track.is_some()) {
        String::new()
    } else {
        "Type a song, artist, or album".into()
    };
    let mut app = Spotlight {
        registry_state: RegistryState::new(&globals),
        seat_state: SeatState::new(&globals, &qh),
        output_state: OutputState::new(&globals, &qh),
        shm,
        layer,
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
        keyboard: None,
        pointer: None,
        drag_target: None,
        drag_value: 0.0,
        mini_hover: None,
        mini_panel: MiniPanel::Queue,
        mini_pipeline_stage: 0,
        mini_playlists: Vec::new(),
        mini_account_playlists: Vec::new(),
        mini_playlists_loaded: false,
        modifiers: Modifiers::default(),
        font,
        mono_font,
        query: String::new(),
        searched_query: String::new(),
        command_palette: false,
        command_query: String::new(),
        command_selected: 0,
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
        status: initial_status,
        last_status_poll: Instant::now(),
        selected: 0,
        message: initial_message,
        outcome: None,
        available_update,
        update_check_rx,
        update_progress_rx: None,
        update_state: None,
        restart_on_exit: None,
    };
    if let Some(track) = app.status.as_ref().and_then(|s| s.track.as_ref()).cloned() {
        let cached = cached_cover(&track.thumbnail);
        if let Some(cover) = cached {
            app.covers = vec![Some(cover)];
        } else if !track.thumbnail.is_empty() {
            app.start_cover_job(&track);
        }
    }
    while !app.exit {
        let fast_poll = app.update_check_rx.is_some() || app.update_progress_rx.is_some();
        let needs_poll = mode == PopupMode::Mini || app.showing_home_queue() || app.palette_job.is_some() || fast_poll;
        if !needs_poll {
            event_queue.blocking_dispatch(&mut app).map_err(|_| "Wayland event loop failed".to_owned())?;
            continue;
        }
        event_queue.dispatch_pending(&mut app).map_err(|_| "Wayland event loop failed".to_owned())?;
        if (mode == PopupMode::Mini || app.showing_home_queue()) && app.last_status_poll.elapsed() >= Duration::from_millis(500) {
            app.refresh_status(&qh);
        }
        let mut updated = app.finish_palette_job();
        if app.poll_update_check() { updated = true; }
        if app.poll_update_progress() { updated = true; }
        if updated { app.redraw(&qh); }
        let fast_poll = app.update_check_rx.is_some() || app.update_progress_rx.is_some();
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
        let timeout_ms = if fast_poll { 80 } else { 250 };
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

fn load_covers(tracks: &[Track]) -> Vec<Option<Vec<u8>>> {
    // Only the top card renders cover art; fetch at most one cover and cache it.
    let Some(first) = tracks.first() else { return Vec::new(); };
    if let Some(hit) = cached_cover(&first.thumbnail) {
        return vec![Some(hit)];
    }
    let Some(client) = cover_client() else { return vec![None]; };
    let loaded = fetch_cover(client, &first.thumbnail);
    if let Some(bytes) = &loaded {
        if let Ok(mut cache) = cover_cache().lock() {
            if cache.len() >= 32 { cache.clear(); }
            cache.insert(first.thumbnail.clone(), bytes.clone());
        }
    }
    vec![loaded]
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
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    drag_target: Option<MiniDrag>,
    drag_value: f64,
    mini_hover: Option<MiniButton>,
    mini_panel: MiniPanel,
    mini_pipeline_stage: usize,
    mini_playlists: Vec<playlist::Playlist>,
    mini_account_playlists: Vec<account_library::Playlist>,
    mini_playlists_loaded: bool,
    modifiers: Modifiers,
    font: Font,
    mono_font: Font,
    query: String,
    searched_query: String,
    command_palette: bool,
    command_query: String,
    command_selected: usize,
    palette_view: PaletteView,
    palette_items: Vec<Row>,
    palette_history: Vec<Frame>,
    page_filter: Option<String>,
    palette_input: Option<Input>,
    palette_job: Option<std::sync::mpsc::Receiver<Result<PaletteCompletion, String>>>,
    eq_band: Option<usize>,
    settings: Settings,
    results: Vec<Track>,
    covers: Vec<Option<Vec<u8>>>,
    status: Option<daemon::Status>,
    last_status_poll: Instant,
    selected: usize,
    message: String,
    outcome: Option<String>,
    available_update: Option<ReleaseInfo>,
    update_check_rx: Option<std::sync::mpsc::Receiver<Option<ReleaseInfo>>>,
    update_progress_rx: Option<std::sync::mpsc::Receiver<UpdateProgress>>,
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

    fn visible_search_count(&self) -> usize {
        if !self.results.is_empty() {
            self.results.len().min(MAX_ROWS)
        } else if self.showing_home_queue() {
            home_tracks(self.status.as_ref()).len().min(MAX_ROWS)
        } else {
            0
        }
    }

    fn desired_height(&self) -> u32 {
        if self.mode == PopupMode::Mini {
            return mini_window_height(self.mini_panel, self.status.as_ref(), self.mini_playlist_rows_len());
        }
        if self.command_palette {
            let content = if self.palette_input.is_some() { 52 } else { match self.palette_view {
                PaletteView::Commands => self.matching_commands().len().max(1) as u32 * COMMAND_ROW_HEIGHT,
                PaletteView::Eq => COMMAND_ROW_HEIGHT + 134,
                PaletteView::Update => COMMAND_ROW_HEIGHT + 72,
                _ => self.matching_rows().len().clamp(1, COMMANDS.len()) as u32 * COMMAND_ROW_HEIGHT,
            }};
            return (INPUT_HEIGHT + content + FOOTER_HEIGHT + 2).min(MAX_HEIGHT);
        }
        let visible = self.visible_search_count();
        if visible == 0 {
            return (INPUT_HEIGHT + SECTION_HEIGHT + 40 + FOOTER_HEIGHT + 2).min(MAX_HEIGHT);
        }
        let rows = visible as u32;
        let content = if rows > 1 { SONGS_START + (rows - 1) * SONG_ROW_HEIGHT } else { TOP_RESULT_Y + TOP_CARD_HEIGHT + 8 };
        (content + FOOTER_HEIGHT + 2).min(MAX_HEIGHT)
    }

    fn redraw(&mut self, qh: &QueueHandle<Self>) {
        if !self.configured { return; }
        let (base_w, base_h) = if self.mode == PopupMode::Mini {
            (MINI_WIDTH, self.desired_height())
        } else {
            (self.width, self.desired_height())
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
        let Ok((buffer, canvas)) = self.pool.create_buffer(buffer_width as i32, buffer_height as i32, stride, wl_shm::Format::Argb8888) else { return; };
        let cover = if self.mode == PopupMode::Mini {
            self.covers.first().and_then(Option::as_ref)
        } else {
            self.covers.get(self.selected).and_then(Option::as_ref)
        };
        let accent = ui::accent_from_cover(cover.map(Vec::as_slice));
        let theme = if self.settings.theme == "light" { Theme::light(accent) } else { Theme::dark(accent) };
        if self.mode == PopupMode::Mini {
            render_mini(canvas, buffer_width, buffer_height, base_w, base_h, scale, &self.font, &self.mono_font, &theme, MiniRender {
                status: self.status.as_ref(),
                cover,
                drag_target: self.drag_target,
                drag_value: self.drag_value,
                hover: self.mini_hover,
                message: &self.message,
                panel: self.mini_panel,
                pipeline_stage: self.mini_pipeline_stage,
                playlists: &self.mini_playlists,
                account_playlists: &self.mini_account_playlists,
            });
        } else if self.command_palette {
            render_commands(canvas, buffer_width, buffer_height, self.width, self.height, scale, &theme, PaletteRender {
                ui_font: &self.font, mono_font: &self.mono_font, query: &self.command_query,
                selected: self.command_selected, message: &self.message, settings: &self.settings,
                view: self.palette_view, items: &self.palette_items, eq_band: self.eq_band,
                filter: self.page_filter.as_deref(), input: self.palette_input.as_ref(),
                available_update: self.available_update.as_ref(), update_state: self.update_state.as_ref(),
            });
        } else {
            render(canvas, buffer_width, buffer_height, self.width, self.height, scale, &self.font, &self.mono_font, &theme, &self.query, &self.results, self.status.as_ref(), &self.covers, self.selected, &self.message, self.available_update.as_ref());
        }
        let surface = self.layer.wl_surface();
        surface.damage_buffer(0, 0, buffer_width as i32, buffer_height as i32);
        let _ = buffer.attach_to(surface);
        self.layer.commit();
        let _ = qh;
    }

    fn refresh_status(&mut self, qh: &QueueHandle<Self>) {
        self.last_status_poll = Instant::now();
        let status = fetch_status();
        let old_video = self.status.as_ref().and_then(|status| status.track.as_ref()).map(|track| track.video_id.clone());
        let new_video = status.as_ref().and_then(|status| status.track.as_ref()).map(|track| track.video_id.clone());
        if old_video != new_video && self.results.is_empty() {
            if let Some(track) = status.as_ref().and_then(|s| s.track.as_ref()) {
                if let Some(hit) = cached_cover(&track.thumbnail) {
                    self.covers = vec![Some(hit)];
                } else {
                    self.covers.clear();
                    self.start_cover_job(track);
                }
            } else {
                self.covers.clear();
            }
        }
        self.status = status;
        self.redraw(qh);
    }

    fn start_cover_job(&mut self, track: &Track) {
        if self.palette_job.is_some() || !track.thumbnail.starts_with("https://") { return; }
        let url = track.thumbnail.clone();
        self.start_palette_job(move || {
            let loaded = cover_client().and_then(|client| fetch_cover(client, &url));
            if let Some(bytes) = &loaded {
                if let Ok(mut cache) = cover_cache().lock() {
                    if cache.len() >= 32 { cache.clear(); }
                    cache.insert(url.clone(), bytes.clone());
                }
            }
            Ok(PaletteCompletion::Cover(url, loaded))
        });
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
        self.mini_panel = if self.mini_panel == target { MiniPanel::Collapsed } else { target };
        if self.mini_panel == MiniPanel::Playlists && !self.mini_playlists_loaded {
            self.load_mini_playlists();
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

    fn click_mini(&mut self, x: f64, y: f64, qh: &QueueHandle<Self>) {
        let base_w = MINI_WIDTH as i32;
        if y < 24.0 && x >= f64::from(MINI_WIDTH) - 30.0 {
            self.exit = true;
        } else if let Some(button) = mini_button_at(base_w, x, y) {
            self.mini_command(button.command(), None, qh);
        } else if (84.0..102.0).contains(&y) && x >= f64::from(MINI_PROGRESS_GUTTER) && x <= f64::from(MINI_WIDTH) - f64::from(MINI_PROGRESS_GUTTER) {
            self.drag_target = Some(MiniDrag::Scrub);
            self.update_mini_drag(x, false, qh);
        } else if (136.0..=160.0).contains(&y) && x >= f64::from(MINI_VOLUME_LEFT) && x <= f64::from(MINI_WIDTH) - f64::from(MINI_VOLUME_RIGHT) {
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
            let row = ((y - MINI_QUEUE_START as f64) / MINI_QUEUE_ROW_HEIGHT as f64) as usize;
            if let Some(status) = self.status.as_ref() {
                if row < status.up_next.len().min(MINI_MAX_QUEUE_ROWS) {
                    if let Some(index) = daemon::upcoming_index(status.queue_index, status.queue_length, status.repeat, row) {
                        self.mini_command_at("queue-select", None, index, qh);
                    }
                }
            }
        } else if self.mini_panel == MiniPanel::Playlists && y >= MINI_QUEUE_START as f64 {
            let row = ((y - MINI_QUEUE_START as f64) / MINI_QUEUE_ROW_HEIGHT as f64) as usize;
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

    fn search(&mut self, conn: &Connection, qh: &QueueHandle<Self>) {
        let query = self.query.trim().to_owned();
        if query.is_empty() {
            self.message = "Type a song, artist, or album".into();
            self.results.clear();
            self.covers.clear();
            self.redraw(qh);
            return;
        }
        self.message = "Searching YouTube Music…".into();
        self.redraw(qh);
        let _ = conn.flush();
        match search::search_songs(&query, MAX_ROWS) {
            Ok(results) => {
                self.results = results;
                self.covers = vec![None; self.results.len()];
                self.selected = 0;
                self.searched_query = query.clone();
                self.message = if self.results.is_empty() { format!("No results for: {query}") } else { String::new() };
                if !self.results.is_empty() {
                    self.redraw(qh);
                    let _ = conn.flush();
                    self.covers = load_covers(&self.results);
                }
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

    fn run_palette_action(&mut self, command: &str, args: &str) -> Result<String, String> {
        let (action, name) = command_parts(args);
        match command {
            "/theme" if args.is_empty() => Ok(self.open_page(PaletteView::Theme)),
            "/theme" => {
                self.send_palette("theme-set", args, None, 0)?;
                Ok(format!("Saved {} theme", self.settings.theme))
            }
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
                    // Avoid keeping the token in the command query after switching to the form.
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
                Row::new("/login", "Optional YouTube login", Action::Page(PaletteView::Login)),
            ],
            PaletteView::Theme => ["dark", "light"].into_iter().map(|value| Row::new(format!("/{value}"), chosen(&self.settings.theme, value), Action::Theme(value))).collect(),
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
        match page {
            PaletteView::Eq => { self.eq_band = None; "←→ PRESET   TAB BAND   ↑↓ GAIN   ESC BACK".into() }
            PaletteView::Addons => "ENTER OPEN   /ADD NEW SOURCE   ESC BACK".into(),
            PaletteView::Playlists => "ENTER OPEN   /ACCOUNT   /SAVE   ESC BACK".into(),
            PaletteView::Login => "ENTER SELECT   /IMPORT MANUALLY   ESC BACK".into(),
            _ => "↑↓ SELECT   ENTER OPEN   / FILTER   ESC BACK".into(),
        }
    }

    fn enter_page(&mut self, page: PaletteView, rows: Vec<Row>) {
        self.palette_history.push(Frame { page: self.palette_view, rows: std::mem::take(&mut self.palette_items), selected: self.command_selected, filter: self.page_filter.take() });
        self.palette_view = page;
        self.palette_items = rows;
        self.command_selected = 0;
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
        let (tx, rx) = std::sync::mpsc::channel();
        self.update_progress_rx = Some(rx);
        std::thread::spawn(move || updater::run_self_update(&tx));
    }

    fn poll_update_check(&mut self) -> bool {
        let Some(rx) = self.update_check_rx.as_ref() else { return false; };
        let result = match rx.try_recv() {
            Ok(found) => found,
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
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
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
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
        if self.palette_view != PaletteView::Update {
            // Keep update_state only while Update view is open.
        } else {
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
        self.message.clear();
        true
    }

    fn prompt(&mut self, field: Field) -> String {
        self.palette_input = Some(Input { field, value: String::new() });
        "ENTER SAVE   CTRL+V PASTE   ESC CANCEL".into()
    }

    fn confirm_remove(&mut self, removal: Remove) -> String {
        let (name, kind) = match &removal { Remove::Addon(name) => (name.clone(), "add-on"), Remove::Playlist(name) => (name.clone(), "playlist") };
        self.enter_page(PaletteView::Confirm, vec![Row::new(format!("Remove {name}"), kind, Action::Remove(removal))]);
        "ENTER CONFIRM REMOVAL   ESC CANCEL".into()
    }

    fn activate_menu(&mut self, action: Action) -> Result<String, String> {
        match action {
            Action::Page(page) => Ok(self.open_page(page)),
            Action::Theme(value) => {
                self.send_palette("theme-set", value, None, 0)?;
                self.palette_items = self.page_rows(PaletteView::Theme);
                Ok(format!("Saved {value} theme"))
            }
            Action::Quality(value) => {
                self.send_palette("quality-set", value, None, 0)?;
                self.palette_items = self.page_rows(PaletteView::Quality);
                Ok(format!("Quality: {value} (next track)"))
            }
            Action::ToggleAutoplay => {
                self.send_palette("autoplay-set", "toggle", None, 0)?;
                self.palette_items = self.page_rows(PaletteView::Settings);
                Ok(format!("Autoplay: {}", if self.settings.autoplay { "on" } else { "off" }))
            }
            Action::Prompt(field) => Ok(self.prompt(field)),
            Action::Addon(name) => {
                let current = addon::summaries().into_iter().find(|item| item.name == name).ok_or("This add-on was removed")?;
                self.enter_page(PaletteView::AddonDetail, vec![
                    Row::new("/use", "Try this add-on first", Action::PreferAddon(name.clone())),
                    Row::new("/quality", current.quality, Action::Prompt(Field::AddonQuality(name.clone()))),
                    Row::new("/remove", current.host, Action::ConfirmRemove(Remove::Addon(name))),
                ]);
                Ok("ENTER OPEN   / FILTER   ESC BACK".into())
            }
            Action::PreferAddon(name) => { addon::use_first(&name)?; Ok("Add-on moved to first priority".into()) }
            Action::Playlist(name) => {
                self.enter_page(PaletteView::PlaylistDetail, vec![
                    Row::new("/play", &name, Action::Play(name.clone())),
                    Row::new("/remove", &name, Action::ConfirmRemove(Remove::Playlist(name.clone()))),
                ]);
                Ok("ENTER OPEN   / FILTER   ESC BACK".into())
            }
            Action::Play(name) => { self.send_palette("playlist-open", &name, None, 0)?; Ok("Playing saved playlist".into()) }
            Action::QueueSelect(index) => {
                self.send_palette("queue-select", "", None, index)?;
                self.status = fetch_status();
                self.palette_items = self.page_rows(PaletteView::Queue);
                Ok("Playing selected queue track".into())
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
                Ok("Account selected. Open /playlist → /account".into())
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
        };
        self.palette_input = None;
        Ok(message)
    }

    fn start_palette_job(&mut self, work: impl FnOnce() -> Result<PaletteCompletion, String> + Send + 'static) {
        let (tx, rx) = std::sync::mpsc::channel();
        self.palette_job = Some(rx);
        std::thread::spawn(move || { let _ = tx.send(work()); });
    }

    fn finish_palette_job(&mut self) -> bool {
        let Some(rx) = self.palette_job.as_ref() else { return false; };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("The action stopped before it finished".into()),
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
                "ENTER SELECT ACCOUNT   ↑↓ NAVIGATE   ESC BACK".into()
            }
            Ok(PaletteCompletion::AccountLibrary(listing)) => {
                let count = listing.items.len();
                let rows = listing.items.into_iter().map(|item| {
                    Row::new(item.title, "YouTube Music", Action::AccountPlaylist(item.id))
                }).collect();
                self.enter_page(PaletteView::AccountPlaylists, rows);
                if count == 0 && !listing.truncated { "No playlists you created were found".into() }
                else if listing.truncated { "Partial results · YouTube Music page limit reached".into() }
                else { format!("{count} owned playlists   ENTER OPEN   ESC BACK") }
            }
            Ok(PaletteCompletion::AccountTracks(listing)) => {
                let tracks: std::sync::Arc<[Track]> = listing.items.into();
                let mut rows = Vec::new();
                if !tracks.is_empty() {
                    rows.push(Row::new("/play · Play from start", format!("{} tracks loaded", tracks.len()), Action::AccountPlay(tracks.clone(), 0)));
                    rows.extend(tracks.iter().enumerate().map(|(index, track)| {
                        Row::new(&track.title, &track.artist, Action::AccountPlay(tracks.clone(), index))
                    }));
                }
                self.enter_page(PaletteView::AccountTracks, rows);
                if tracks.is_empty() { "No playable tracks found".into() }
                else if listing.truncated { "Partial tracks · YouTube Music page limit reached".into() }
                else { "ENTER PLAY   ↑↓ SELECT   ESC BACK".into() }
            }
            Ok(PaletteCompletion::PlayingAccountPlaylist) => "Playing YouTube Music playlist".into(),
            Ok(PaletteCompletion::Cover(url, loaded)) => {
                let current_matches = self.status.as_ref()
                    .and_then(|s| s.track.as_ref())
                    .is_some_and(|t| t.thumbnail == url);
                if current_matches && self.results.is_empty() {
                    self.covers = loaded.into_iter().map(Some).collect();
                }
                return true;
            }
            Ok(PaletteCompletion::MiniAccountPlaylists(list)) => {
                self.mini_account_playlists = list;
                self.message.clear();
                return true;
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
                }
                self.message.clear();
                return true;
            }
            Err(error) => error,
        };
        true
    }

    fn activate_selected_menu(&mut self) {
        if let Some(&index) = self.matching_rows().get(self.command_selected) {
            let action = self.palette_items[index].action.clone();
            self.page_filter = None;
            self.command_selected = index;
            self.message = self.activate_menu(action).unwrap_or_else(|error| error);
            self.command_selected = self.command_selected.min(self.matching_rows().len().saturating_sub(1));
        } else { self.message = "No matching action".into(); }
    }

    fn click_palette(&mut self, y: f64, qh: &QueueHandle<Self>) {
        if self.palette_job.is_some() || self.palette_input.is_some() || self.palette_view == PaletteView::Eq
            || !(f64::from(INPUT_HEIGHT)..f64::from(self.height.saturating_sub(FOOTER_HEIGHT))).contains(&y) { return; }
        let row = (y as u32 - INPUT_HEIGHT) as usize / COMMAND_ROW_HEIGHT as usize;
        if self.palette_view == PaletteView::Commands {
            if row < self.matching_commands().len() {
                self.command_selected = row;
                self.activate_command(qh);
            }
        } else {
            let index = row + (self.command_selected + 1).saturating_sub(COMMANDS.len());
            if index < self.matching_rows().len() {
                self.command_selected = index;
                self.activate_selected_menu();
                self.redraw(qh);
            }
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
            match (self.palette_view, event.keysym) {
                (_, Keysym::Escape) => {
                    if self.page_filter.take().is_some() { self.command_selected = 0; self.message.clear(); }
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
                (_, Keysym::Up) => self.command_selected = self.command_selected.saturating_sub(1),
                (_, Keysym::Down) => self.command_selected = (self.command_selected + 1).min(self.matching_rows().len().saturating_sub(1)),
                (_, Keysym::Home) => self.command_selected = 0,
                (_, Keysym::End) => self.command_selected = self.matching_rows().len().saturating_sub(1),
                (PaletteView::Eq, _) => {}
                (_, Keysym::Return | Keysym::KP_Enter) => self.activate_selected_menu(),
                (_, Keysym::BackSpace) => {
                    if let Some(filter) = self.page_filter.as_mut() {
                        if filter.pop().is_none() { self.page_filter = None; }
                        self.command_selected = 0;
                    }
                }
                _ if !self.modifiers.ctrl && !self.modifiers.alt => {
                    if let Some(text) = event.utf8.filter(|text| !text.chars().any(char::is_control)) {
                        let filter = self.page_filter.get_or_insert_with(String::new);
                        if filter.len() + text.len() <= 128 { filter.push_str(&text); }
                        self.command_selected = 0;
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
            Keysym::Escape => { self.command_palette = false; self.command_query.clear(); self.message.clear(); self.redraw(qh); }
            Keysym::Return | Keysym::KP_Enter => self.activate_command(qh),
            Keysym::Up => {
                self.command_selected = self.command_selected.saturating_sub(1);
                self.redraw(qh);
            }
            Keysym::Down => {
                let count = self.matching_commands().len();
                if count > 0 { self.command_selected = (self.command_selected + 1).min(count - 1); }
                self.redraw(qh);
            }
            Keysym::BackSpace => {
                self.command_query.pop();
                self.command_selected = 0;
                if self.command_query.is_empty() { self.command_palette = false; }
                self.redraw(qh);
            }
            _ => {
                if !self.modifiers.ctrl && !self.modifiers.alt {
                    if let Some(text) = event.utf8.filter(|text| !text.chars().any(char::is_control)) {
                        self.command_query.push_str(&text);
                        self.command_selected = 0;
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
        if self.query.is_empty() {
            self.status = fetch_status();
            if let Some(track) = self.status.as_ref().and_then(|s| s.track.as_ref()).cloned() {
                if let Some(hit) = cached_cover(&track.thumbnail) {
                    self.covers = vec![Some(hit)];
                } else {
                    self.start_cover_job(&track);
                }
            }
            self.message = if self.status.as_ref().is_some_and(|s| s.track.is_some()) {
                String::new()
            } else {
                "Type a song, artist, or album".into()
            };
        } else {
            self.message.clear();
        }
    }

    fn handle_key(&mut self, conn: &Connection, qh: &QueueHandle<Self>, event: KeyEvent) {
        if self.mode == PopupMode::Mini {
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
            Keysym::Escape => self.exit = true,
            Keysym::Return => self.submit(conn, qh),
            Keysym::BackSpace => {
                self.query.pop();
                self.reset_home_view();
                self.redraw(qh);
            }
            Keysym::Up => {
                let count = self.visible_search_count();
                if count > 0 { self.selected = self.selected.saturating_sub(1); self.redraw(qh); }
            }
            Keysym::Down => {
                let count = self.visible_search_count();
                if count > 0 { self.selected = (self.selected + 1).min(count - 1); self.redraw(qh); }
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
    fn frame(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _surface: &wl_surface::WlSurface, _time: u32) {}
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
    fn closed(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _layer: &LayerSurface) { self.exit = true; }

    fn configure(&mut self, _conn: &Connection, qh: &QueueHandle<Self>, _layer: &LayerSurface, configure: LayerSurfaceConfigure, _serial: u32) {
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

impl PointerHandler for Spotlight {
    fn pointer_frame(&mut self, conn: &Connection, qh: &QueueHandle<Self>, _pointer: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for event in events {
            if &event.surface != self.layer.wl_surface() { continue; }
            match event.kind {
                PointerEventKind::Press { button, .. } if button == 0x110 && self.mode == PopupMode::Mini => {
                    self.click_mini(mini_base_coord(event.position.0), mini_base_coord(event.position.1), qh);
                }
                PointerEventKind::Press { button, .. } if button == 0x110 && self.command_palette => {
                    self.click_palette(event.position.1, qh);
                }
                PointerEventKind::Press { button, .. } if button == 0x110 && self.mode == PopupMode::Search => {
                    if self.available_update.is_some()
                        && self.query.is_empty()
                        && self.results.is_empty()
                        && event.position.1 < f64::from(INPUT_HEIGHT)
                        && event.position.0 >= f64::from(self.width.saturating_sub(150))
                    {
                        self.start_update_view();
                        self.redraw(qh);
                        continue;
                    }
                    let count = self.visible_search_count();
                    if let Some(index) = search_result_at(self.width, event.position.0, event.position.1, count) {
                        self.selected = index;
                        self.submit(conn, qh);
                    }
                }
                PointerEventKind::Motion { .. } if self.drag_target.is_some() => {
                    self.update_mini_drag(mini_base_coord(event.position.0), false, qh);
                }
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } if self.mode == PopupMode::Mini => {
                    let hover = mini_button_at(MINI_WIDTH as i32, mini_base_coord(event.position.0), mini_base_coord(event.position.1));
                    if hover != self.mini_hover { self.mini_hover = hover; self.redraw(qh); }
                }
                PointerEventKind::Leave { .. } if self.mini_hover.take().is_some() => self.redraw(qh),
                PointerEventKind::Release { button, .. } if button == 0x110 && self.drag_target.is_some() => {
                    self.update_mini_drag(mini_base_coord(event.position.0), true, qh);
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

fn draw_key_hints(canvas: &mut [u8], width: usize, height: usize, ui_font: &Font, mono_font: &Font, theme: &Theme, footer_y: i32, scale: f32, actions: &[(&str, &str)]) {
    let px = |value: i32| (value as f32 * scale).round() as i32;
    let mut x = px(14);
    let size = 9.0 * scale;
    for &(label, key) in actions {
        let label_width = text_width(ui_font, label, size).ceil() as i32;
        let key_width = (text_width(mono_font, key, size).ceil() as i32 + px(8)).max(px(17));
        let key_x = x + label_width + px(4);
        if key_x + key_width > width as i32 - px(12) { break; }
        draw_text(canvas, width, height, ui_font, label, x, footer_y + px(19), size, theme.text_dim, label_width + px(1));
        fill_rounded(canvas, width, height, key_x, footer_y + px(7), key_width, px(16), px(4), theme.surface);
        stroke_rounded(canvas, width, height, key_x, footer_y + px(7), key_width, px(16), px(4), px(1).max(1), theme.border);
        let key_text_x = key_x + (key_width - text_width(mono_font, key, size).ceil() as i32) / 2;
        draw_text(canvas, width, height, mono_font, key, key_text_x, footer_y + px(19), size, theme.text, key_width - px(4));
        x = key_x + key_width + px(10);
    }
}

fn render(canvas: &mut [u8], buffer_width: u32, buffer_height: u32, logical_width: u32, logical_height: u32, scale_120: u32, ui_font: &Font, mono_font: &Font, theme: &Theme, query: &str, results: &[Track], status: Option<&daemon::Status>, covers: &[Option<Vec<u8>>], selected: usize, message: &str, available_update: Option<&ReleaseInfo>) {
    let width = buffer_width as usize;
    let height = buffer_height as usize;
    let scale = scale_120.max(1) as f32 / 120.0;
    let px = |value: i32| (value as f32 * scale).round() as i32;
    for pixel in canvas.chunks_exact_mut(4) { pixel.copy_from_slice(&theme.background); }
    fill_rounded(canvas, width, height, 0, 0, buffer_width as i32, buffer_height as i32, px(8), theme.surface);
    stroke_rounded(canvas, width, height, 0, 0, buffer_width as i32, buffer_height as i32, px(8), px(1).max(1), theme.border);
    fill_rect(canvas, width, height, px(1), px(1), px(logical_width as i32 - 2), px(INPUT_HEIGHT as i32), theme.surface);
    fill_rect(canvas, width, height, px(1), px(INPUT_HEIGHT as i32), px(logical_width as i32 - 2), px(1).max(1), theme.border);
    draw_icon(canvas, width, height, px(14), px(12), px(16), Icon::Search, theme.text_dim);
    let update_pill = if query.is_empty() && results.is_empty() { available_update.map(update_pill_label) } else { None };
    let reserved_pill = update_pill.as_ref().map(|lbl| update_pill_width(mono_font, lbl, scale) + px(14)).unwrap_or(0);
    let input = if query.is_empty() { "Search songs…" } else { query };
    let input_color = if query.is_empty() { theme.text_dim } else { theme.text };
    draw_text(canvas, width, height, ui_font, input, px(40), px(26), 17.0 * scale, input_color, px(logical_width as i32 - 70) - reserved_pill);
    if let Some(pill) = update_pill.as_deref() {
        let pill_w = update_pill_width(mono_font, pill, scale);
        let pill_x = px(logical_width as i32) - pill_w - px(10);
        let pill_y = px(10);
        let pill_h = px(22);
        fill_rounded(canvas, width, height, pill_x, pill_y, pill_w, pill_h, px(5), theme.selected);
        stroke_rounded(canvas, width, height, pill_x, pill_y, pill_w, pill_h, px(5), px(1).max(1), theme.accent);
        draw_text(canvas, width, height, mono_font, pill, pill_x + px(7), pill_y + px(14), 8.5 * scale, theme.accent, pill_w - px(10));
    }
    if !query.is_empty() {
        let caret_x = px(40) + text_width(ui_font, input, 17.0 * scale).min(px(logical_width as i32 - 70) as f32) as i32 + px(2);
        fill_rect(canvas, width, height, caret_x, px(14), px(1).max(1), px(18), theme.accent);
    }
    let home = if results.is_empty() && query.trim().is_empty() { home_tracks(status) } else { Vec::new() };
    let showing_home = !home.is_empty();
    let display_tracks: &[Track] = if !results.is_empty() { results } else { &home };

    let footer_y = px(logical_height as i32 - FOOTER_HEIGHT as i32);
    fill_rect(canvas, width, height, px(1), footer_y, px(logical_width as i32 - 2), px(1).max(1), theme.border);
    fill_rect(canvas, width, height, px(1), footer_y + px(1), px(logical_width as i32 - 2), px(FOOTER_HEIGHT as i32 - 2), theme.background);
    let actions: &[(&str, &str)] = if display_tracks.is_empty() {
        &[("Search", "Enter"), ("Mini", "Ctrl+M"), ("Commands", "/"), ("Close", "Esc")]
    } else if showing_home {
        let primary = if selected == 0 { ("Toggle", "Enter") } else { ("Play", "Enter") };
        &[primary, ("Mini", "Ctrl+M"), ("Navigate", "↑↓"), ("Commands", "/")]
    } else {
        &[("Play", "Enter"), ("Queue", "Shift+Enter"), ("Navigate", "↑↓"), ("Commands", "/"), ("Close", "Esc")]
    };
    draw_key_hints(canvas, width, height, ui_font, mono_font, theme, footer_y, scale, actions);

    if display_tracks.is_empty() {
        let text = if message.is_empty() { "Type a song, artist, or album" } else { message };
        let lower = message.to_ascii_lowercase();
        let color = if lower.contains("error") || lower.contains("failed") || lower.contains("offline") { theme.error } else { theme.text_dim };
        if let Some(info) = available_update.filter(|_| query.is_empty() && (message.is_empty() || message == "Type a song, artist, or album")) {
            draw_text(canvas, width, height, ui_font, text, px(14), px(INPUT_HEIGHT as i32 + 24), 12.0 * scale, color, px(logical_width as i32 - 28));
            let notice = format!("Update available: {} (current v{}) · Run /update", info.tag, updater::current_version());
            draw_text(canvas, width, height, ui_font, &notice, px(14), px(INPUT_HEIGHT as i32 + 46), 11.0 * scale, theme.accent, px(logical_width as i32 - 28));
        } else {
            draw_text(canvas, width, height, ui_font, text, px(14), px(INPUT_HEIGHT as i32 + 34), 12.0 * scale, color, px(logical_width as i32 - 28));
        }
        return;
    }

    let top_label_y = INPUT_HEIGHT as i32 + 15;
    let top_label = if showing_home {
        if status.is_some_and(|s| !s.playing && !s.pipeline.is_empty()) {
            "Now playing · loading"
        } else if status.is_some_and(|s| s.paused) {
            "Now playing · paused"
        } else {
            "Now playing"
        }
    } else {
        "Top result"
    };
    draw_text(canvas, width, height, ui_font, top_label, px(14), px(top_label_y), 10.0 * scale, theme.text_dim, px(logical_width as i32 - 28));
    let card_x = px(12);
    let card_y = px(TOP_RESULT_Y as i32);
    let card_w = px(logical_width as i32 - 24);
    let card_h = px(TOP_CARD_HEIGHT as i32);
    let card_fill = if selected == 0 { theme.hover } else { theme.elevated };
    fill_rounded(canvas, width, height, card_x, card_y, card_w, card_h, px(6), card_fill);
    stroke_rounded(canvas, width, height, card_x, card_y, card_w, card_h, px(6), px(1).max(1), if selected == 0 { theme.accent } else { theme.border_strong });
    let top = &display_tracks[0];
    let art_x = card_x + px(10);
    let art_y = card_y + px(10);
    let art_size = px(44);
    fill_rounded(canvas, width, height, art_x, art_y, art_size, art_size, px(4), theme.background);
    if let Some(Some(cover)) = covers.first() {
        draw_cover(canvas, width, height, art_x, art_y, art_size, cover);
    } else {
        draw_text(canvas, width, height, mono_font, &initials(&top.title), art_x + px(4), art_y + px(28), 12.0 * scale, theme.accent, px(36));
    }
    stroke_rounded(canvas, width, height, art_x, art_y, art_size, art_size, px(4), px(1).max(1), theme.border);
    let top_text_x = card_x + px(66);
    draw_text(canvas, width, height, ui_font, &top.title, top_text_x, card_y + px(27), 13.5 * scale, theme.text, card_w - px(130));
    let pipeline = status.map(|s| s.pipeline.as_str()).unwrap_or("");
    let top_subtitle = if showing_home && !pipeline.is_empty() {
        if top.artist.is_empty() { pipeline.to_owned() } else { format!("{} · {}", top.artist, pipeline) }
    } else if showing_home && !top.quality.is_empty() {
        if top.artist.is_empty() { top.quality.clone() } else { format!("{} · {}", top.artist, top.quality) }
    } else if top.album.is_empty() {
        top.artist.clone()
    } else {
        format!("{} · {}", top.artist, top.album)
    };
    draw_text(canvas, width, height, ui_font, &top_subtitle, top_text_x, card_y + px(45), 10.5 * scale, theme.text_dim, card_w - px(130));
    draw_text(canvas, width, height, mono_font, &top.display_duration(), card_x + card_w - px(48), card_y + px(36), 9.0 * scale, theme.text_dim, px(38));

    if display_tracks.len() == 1 { return; }
    let songs_label_y = SONGS_START as i32 - 4;
    let songs_label = if showing_home {
        if status.is_some_and(|s| s.autoplay && !s.repeat) { "Up next · Autoplay" } else { "Up next" }
    } else {
        "Songs"
    };
    draw_text(canvas, width, height, ui_font, songs_label, px(14), px(songs_label_y), 10.0 * scale, theme.text_dim, px(logical_width as i32 - 28));
    let songs_y = SONGS_START as i32;
    for (track_index, track) in display_tracks.iter().enumerate().skip(1).take(MAX_ROWS - 1) {
        let row = track_index - 1;
        let y = songs_y + row as i32 * SONG_ROW_HEIGHT as i32;
        if track_index == selected {
            fill_rect(canvas, width, height, px(1), px(y), px(logical_width as i32 - 2), px(SONG_ROW_HEIGHT as i32), theme.selected);
            fill_rect(canvas, width, height, px(1), px(y), px(2), px(SONG_ROW_HEIGHT as i32), theme.accent);
        }
        let icon = if track_index == selected { Icon::Play } else { Icon::Note };
        draw_icon(canvas, width, height, px(14), px(y + 8), px(14), icon, if track_index == selected { theme.accent } else { theme.text_dim });
        let label = if track.artist.is_empty() { track.title.clone() } else { format!("{} — {}", track.title, track.artist) };
        draw_text(canvas, width, height, ui_font, &label, px(38), px(y + 20), 11.5 * scale, theme.text, px(logical_width as i32 - 96));
        draw_text(canvas, width, height, mono_font, &track.display_duration(), px(logical_width as i32 - 50), px(y + 20), 9.0 * scale, theme.text_dim, px(38));
        if track_index + 1 < display_tracks.len().min(MAX_ROWS) { fill_rect(canvas, width, height, px(38), px(y + SONG_ROW_HEIGHT as i32 - 1), px(logical_width as i32 - 52), px(1).max(1), theme.border); }
    }
}

struct PaletteRender<'a> {
    ui_font: &'a Font,
    mono_font: &'a Font,
    query: &'a str,
    selected: usize,
    message: &'a str,
    settings: &'a Settings,
    view: PaletteView,
    items: &'a [Row],
    eq_band: Option<usize>,
    filter: Option<&'a str>,
    input: Option<&'a Input>,
    available_update: Option<&'a ReleaseInfo>,
    update_state: Option<&'a UpdateUiState>,
}

fn render_commands(canvas: &mut [u8], buffer_width: u32, buffer_height: u32, logical_width: u32, logical_height: u32, scale_120: u32, theme: &Theme, app: PaletteRender<'_>) {
    let PaletteRender { ui_font, mono_font, query, selected, message, .. } = app;
    let eq_preset = app.settings.preset_index();
    let width = buffer_width as usize;
    let height = buffer_height as usize;
    let scale = scale_120.max(1) as f32 / 120.0;
    let px = |value: i32| (value as f32 * scale).round() as i32;
    for pixel in canvas.chunks_exact_mut(4) { pixel.copy_from_slice(&theme.background); }
    fill_rounded(canvas, width, height, 0, 0, buffer_width as i32, buffer_height as i32, px(8), theme.surface);
    stroke_rounded(canvas, width, height, 0, 0, buffer_width as i32, buffer_height as i32, px(8), px(1).max(1), theme.border);
    fill_rect(canvas, width, height, px(1), px(1), px(logical_width as i32 - 2), px(INPUT_HEIGHT as i32), theme.surface);
    fill_rect(canvas, width, height, px(1), px(INPUT_HEIGHT as i32), px(logical_width as i32 - 2), px(1).max(1), theme.border);
    draw_icon(canvas, width, height, px(14), px(12), px(16), Icon::Terminal, theme.text_dim);
    let title = if let Some(input) = app.input { input.field.title().into() }
        else if let Some(filter) = app.filter {
            let scope = app.view.title().unwrap_or_default().split(' ').next().unwrap_or_default();
            format!("{scope} › /{}", filter.trim_start_matches('/'))
        } else if app.view == PaletteView::Eq { "/eq · Equalizer".into() }
        else if let Some(title) = app.view.title() { title.into() }
        else { palette_input_label(query) };
    draw_text(canvas, width, height, mono_font, &title, px(40), px(26), 16.0 * scale, theme.text, px(logical_width as i32 - 58));

    if let Some(input) = app.input {
        let field_y = INPUT_HEIGHT as i32 + 9;
        fill_rounded(canvas, width, height, px(12), px(field_y), px(logical_width as i32 - 24), px(33), px(6), theme.selected);
        stroke_rounded(canvas, width, height, px(12), px(field_y), px(logical_width as i32 - 24), px(33), px(6), px(1).max(1), theme.border);
        let color = if input.value.is_empty() { theme.text_dim } else { theme.text };
        draw_text(canvas, width, height, mono_font, &input.display(), px(22), px(field_y + 22), 11.0 * scale, color, px(logical_width as i32 - 44));
    } else if app.view == PaletteView::Update {
        if let Some(state) = app.update_state {
            let body_y = INPUT_HEIGHT as i32;
            let stage_color = if state.error.is_some() { theme.error } else { theme.text };
            draw_text(canvas, width, height, ui_font, &state.stage, px(14), px(body_y + 26), 12.0 * scale, stage_color, px(logical_width as i32 - 28));
            let bar_x = px(14);
            let bar_y = px(body_y + 39);
            let bar_w = px(logical_width as i32 - 28);
            let bar_h = px(8).max(4);
            fill_rounded(canvas, width, height, bar_x, bar_y, bar_w, bar_h, px(4), theme.border_strong);
            let fill_ratio = if state.ready_exe.is_some() || state.up_to_date {
                1.0
            } else if let Some(total) = state.total.filter(|t| *t > 0) {
                (state.downloaded as f64 / total as f64).clamp(0.0, 1.0)
            } else if state.downloaded > 0 {
                0.35
            } else if state.error.is_some() {
                0.0
            } else {
                0.15
            };
            let fill_w = (bar_w as f64 * fill_ratio).round() as i32;
            if fill_w > 0 {
                let fill_color = if state.error.is_some() { theme.error } else { theme.accent };
                fill_rounded(canvas, width, height, bar_x, bar_y, fill_w.min(bar_w), bar_h, px(4), fill_color);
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
            let detail_color = if state.ready_exe.is_some() { theme.accent } else if state.error.is_some() { theme.error } else { theme.text_dim };
            draw_text(canvas, width, height, mono_font, &detail, px(14), px(body_y + 72), 9.5 * scale, detail_color, px(logical_width as i32 - 28));
        }
    } else if app.view.title().is_some() {
        let matches = palette::matching_rows(app.items, app.filter);
        let rows = COMMANDS.len();
        let first = (selected + 1).saturating_sub(rows);
        for (row, &index) in matches.iter().skip(first).take(rows).enumerate() {
            let item = &app.items[index];
            let y = INPUT_HEIGHT as i32 + row as i32 * COMMAND_ROW_HEIGHT as i32;
            if first + row == selected {
                fill_rect(canvas, width, height, px(1), px(y), px(logical_width as i32 - 2), px(COMMAND_ROW_HEIGHT as i32), theme.selected);
                fill_rect(canvas, width, height, px(1), px(y), px(2), px(COMMAND_ROW_HEIGHT as i32), theme.accent);
            }
            draw_text(canvas, width, height, ui_font, &item.label, px(14), px(y + 20), 11.0 * scale, theme.text, px(205));
            draw_text(canvas, width, height, mono_font, &item.detail, px(231), px(y + 20), 9.0 * scale, theme.text_dim, px(165));
        }
        if matches.is_empty() {
            draw_text(canvas, width, height, ui_font, "No actions match", px(14), px(INPUT_HEIGHT as i32 + 21), 12.0 * scale, theme.text_dim, px(logical_width as i32 - 28));
        }
    }
    let matches = match app.view {
        PaletteView::Commands => filtered_commands(query),
        PaletteView::Eq => filtered_commands("eq"),
        _ => Vec::new(),
    };
    if matches.is_empty() && app.view == PaletteView::Commands {
        draw_text(canvas, width, height, ui_font, "No commands match", px(14), px(INPUT_HEIGHT as i32 + 28), 12.0 * scale, theme.text_dim, px(logical_width as i32 - 28));
    }
    for (row, command_index) in matches.iter().enumerate() {
        let command = COMMANDS[*command_index];
        let y = INPUT_HEIGHT as i32 + row as i32 * COMMAND_ROW_HEIGHT as i32;
        let active = row == selected || app.view == PaletteView::Eq;
        if active {
            fill_rect(canvas, width, height, px(1), px(y), px(logical_width as i32 - 2), px(COMMAND_ROW_HEIGHT as i32), theme.selected);
            fill_rect(canvas, width, height, px(1), px(y), px(2), px(COMMAND_ROW_HEIGHT as i32), theme.accent);
        }
        let icon = if command.name == "/eq" { Icon::Equalizer } else { Icon::Note };
        draw_icon(canvas, width, height, px(14), px(y + 8), px(15), icon, if active { theme.accent } else { theme.text_dim });
        draw_text(canvas, width, height, mono_font, command.name, px(40), px(y + 20), 10.0 * scale, theme.text, px(80));
        draw_text(canvas, width, height, ui_font, command.description, px(126), px(y + 20), 10.0 * scale, theme.text_dim, px(logical_width as i32 - 200));
        let dynamic_badge;
        let (badge, badge_accent) = match command.name {
            "/theme" => (app.settings.theme.as_str(), false),
            "/quality" => (app.settings.quality.as_str(), false),
            "/eq" => (app.settings.preset_label(), false),
            "/update" => {
                if let Some(info) = app.available_update {
                    (info.tag.as_str(), true)
                } else {
                    dynamic_badge = format!("v{}", updater::current_version());
                    (dynamic_badge.as_str(), false)
                }
            }
            _ => (command.badge, false),
        };
        let badge_width = text_width(mono_font, badge, 8.0 * scale) as i32 + px(12);
        let badge_x = px(logical_width as i32) - badge_width - px(12);
        stroke_rounded(canvas, width, height, badge_x, px(y + 7), badge_width, px(18), px(4), px(1).max(1), if badge_accent { theme.accent } else { theme.border });
        draw_text(canvas, width, height, mono_font, badge, badge_x + px(6), px(y + 19), 8.0 * scale, if badge_accent { theme.accent } else { theme.text_dim }, badge_width - px(8));
        if row + 1 < matches.len() { fill_rect(canvas, width, height, px(40), px(y + COMMAND_ROW_HEIGHT as i32 - 1), px(logical_width as i32 - 52), px(1).max(1), theme.border); }
    }

    let footer_y = px(logical_height as i32 - FOOTER_HEIGHT as i32);
    fill_rect(canvas, width, height, px(1), footer_y, px(logical_width as i32 - 2), px(1).max(1), theme.border);
    fill_rect(canvas, width, height, px(1), footer_y + px(1), px(logical_width as i32 - 2), px(FOOTER_HEIGHT as i32 - 2), theme.background);
    if message.is_empty() || app.view == PaletteView::Update {
        let actions: &[(&str, &str)] = if app.input.is_some() { &[("Save", "Enter"), ("Paste", "Ctrl+V"), ("Cancel", "Esc")] }
            else if app.view == PaletteView::Update {
                if app.update_state.as_ref().is_some_and(|s| s.ready_exe.is_some()) {
                    &[("Restart", "Enter"), ("Later", "Esc")]
                } else if app.update_state.as_ref().is_some_and(|s| s.error.is_some()) {
                    &[("Retry", "Enter"), ("Back", "Esc")]
                } else if app.update_state.as_ref().is_some_and(|s| s.up_to_date) {
                    &[("Done", "Enter"), ("Back", "Esc")]
                } else {
                    &[("Cancel", "Esc")]
                }
            }
            else if app.view == PaletteView::Eq { &[("Preset", "←→"), ("Band", "Tab"), ("Gain", "↑↓"), ("Back", "Esc")] }
            else if app.view == PaletteView::Commands { &[("Open", "Enter"), ("Navigate", "↑↓"), ("Search", "Esc")] }
            else { &[("Open", "Enter"), ("Navigate", "↑↓"), ("Filter", "/"), ("Back", "Esc")] };
        draw_key_hints(canvas, width, height, ui_font, mono_font, theme, footer_y, scale, actions);
    } else {
        let footer_color = if message.to_ascii_lowercase().contains("unavailable") { theme.error } else { theme.text_dim };
        draw_text(canvas, width, height, mono_font, message, px(12), footer_y + px(19), 8.0 * scale, footer_color, px(logical_width as i32 - 24));
    }

    if app.view == PaletteView::Eq {
        let x = 12;
        let y = INPUT_HEIGHT as i32 + COMMAND_ROW_HEIGHT as i32 + 8;
        let w = logical_width as i32 - 24;
        let h = 118;
        fill_rounded(canvas, width, height, px(x), px(y), px(w), px(h), px(6), theme.surface);
        stroke_rounded(canvas, width, height, px(x), px(y), px(w), px(h), px(6), px(1).max(1), theme.border_strong);
        for (index, preset) in settings::EQ_PRESET_LABELS.iter().enumerate() {
            let tab_width = (w - 14) / 4;
            let tab_x = x + 7 + index as i32 * tab_width;
            if index == eq_preset { fill_rounded(canvas, width, height, px(tab_x), px(y + 7), px(tab_width - 3), px(18), px(4), theme.hover); }
            let text_x = px(tab_x + tab_width / 2) - text_width(mono_font, preset, 7.5 * scale) as i32 / 2;
            draw_text(canvas, width, height, mono_font, preset, text_x, px(y + 19), 7.5 * scale, if index == eq_preset { theme.text } else { theme.text_dim }, px(tab_width - 8));
        }
        for (band, label) in settings::EQ_LABELS.iter().enumerate() {
            let bx = x + 8 + (band as i32 * 2 + 1) * (w - 16) / 10;
            let track_top = y + 36;
            let track_bottom = y + 91;
            fill_rect(canvas, width, height, px(bx), px(track_top), px(2), px(track_bottom - track_top), theme.border_strong);
            let gain = i32::from(app.settings.eq_gains[band]);
            let knob_y = track_top + 3 + (12 - gain) * (track_bottom - track_top - 6) / 24;
            let color = if app.eq_band == Some(band) { theme.accent } else { theme.text };
            fill_rounded(canvas, width, height, px(bx - 3), px(knob_y - 3), px(8), px(8), px(4), color);
            draw_text(canvas, width, height, mono_font, label, px(bx - 12), px(y + 106), 6.5 * scale, color, px(28));
        }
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
    drag_target: Option<MiniDrag>,
    drag_value: f64,
    hover: Option<MiniButton>,
    message: &'a str,
    panel: MiniPanel,
    pipeline_stage: usize,
    playlists: &'a [playlist::Playlist],
    account_playlists: &'a [account_library::Playlist],
}

fn channel_label(count: u8) -> &'static str {
    match count {
        1 => "Mono",
        2 => "Stereo",
        _ => "Multi-ch",
    }
}

fn khz_label(hz: u32) -> String {
    if hz == 0 { "—".into() } else { format!("{:.1} kHz", f64::from(hz) / 1000.0) }
}

fn bit_exact_label(status: &daemon::Status, info: &daemon::AudioPipelineInfo) -> String {
    if info.resampler_quality != "Passthrough" {
        "No — resampled".into()
    } else if status.eq_gains != [0; 5] {
        "No — equalizer".into()
    } else if (status.volume - 100.0).abs() > 0.5 {
        "No — volume".into()
    } else if info.transport == "MPV" {
        "No — mixed path".into()
    } else {
        "Yes — passthrough".into()
    }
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

fn render_mini(canvas: &mut [u8], buffer_width: u32, buffer_height: u32, logical_width: u32, logical_height: u32, scale_120: u32, ui_font: &Font, mono_font: &Font, theme: &Theme, app: MiniRender<'_>) {
    let MiniRender { status, cover, drag_target, drag_value, hover, message, panel, pipeline_stage, playlists, account_playlists } = app;
    let width = buffer_width as usize;
    let height = buffer_height as usize;
    let scale = scale_120.max(1) as f32 / 120.0;
    let px = |value: i32| (value as f32 * scale).round() as i32;
    for pixel in canvas.chunks_exact_mut(4) { pixel.copy_from_slice(&theme.background); }
    fill_rounded(canvas, width, height, 0, 0, buffer_width as i32, buffer_height as i32, px(8), theme.surface);
    stroke_rounded(canvas, width, height, 0, 0, buffer_width as i32, buffer_height as i32, px(8), px(1).max(1), theme.border);

    let track = status.and_then(|status| status.track.as_ref());
    let art_x = px(12);
    let art_y = px(12);
    let art_size = px(58);
    fill_rounded(canvas, width, height, art_x, art_y, art_size, art_size, px(8), theme.background);
    if let Some(cover) = cover {
        draw_cover(canvas, width, height, art_x, art_y, art_size, cover);
    } else {
        fill_rect(canvas, width, height, art_x + px(1), art_y + px(1), px(56), px(2), theme.accent);
        draw_text(canvas, width, height, mono_font, &ui::initials(track.map(|track| track.title.as_str()).unwrap_or("BB")), art_x + px(8), art_y + px(37), 16.0 * scale, theme.accent, px(42));
    }
    stroke_rounded(canvas, width, height, art_x, art_y, art_size, art_size, px(8), px(1).max(1), theme.border);
    let title = track.map(|track| track.title.as_str()).unwrap_or("Nothing playing");
    let artist = track.map(|track| track.artist.as_str()).unwrap_or("Start playback or pick a playlist");
    let album = track.map(|track| if track.album.is_empty() { "Single" } else { track.album.as_str() }).unwrap_or("");
    draw_text(canvas, width, height, ui_font, title, px(82), px(29), 15.0 * scale, theme.text, px(logical_width as i32 - 112));
    draw_text(canvas, width, height, ui_font, artist, px(82), px(46), 11.0 * scale, theme.text_dim, px(logical_width as i32 - 112));
    let error = if !message.is_empty() { Some(message) }
        else { status.filter(|status| !status.playing && !status.audio_backend_reason.is_empty())
            .map(|status| status.audio_backend_reason.as_str()) };
    let pipeline_line = status.map(|s| s.pipeline.as_str()).filter(|p| !p.is_empty());
    let detail_line = error.or(pipeline_line).unwrap_or(album);
    let detail_color = if error.is_some() {
        theme.error
    } else if pipeline_line.is_some_and(|p| p.contains('…') || p.contains("flac") || p.contains("HiRes")) {
        theme.accent
    } else {
        theme.text_muted
    };
    draw_text(canvas, width, height, ui_font, detail_line, px(82), px(62), 10.0 * scale,
        detail_color, px(logical_width as i32 - 112));
    draw_icon(canvas, width, height, px(logical_width as i32 - 24), px(8), px(14), Icon::Close, theme.text_dim);

    let duration = status.map(|status| status.duration.max(0.0)).unwrap_or(0.0);
    let actual_position = status.map(|status| status.position.max(0.0)).unwrap_or(0.0);
    let position = if drag_target == Some(MiniDrag::Scrub) { drag_value } else { actual_position };
    let time_size = 8.0 * scale;
    let duration_text = format_clock(duration);
    let duration_width = text_width(mono_font, &duration_text, time_size).ceil() as i32;
    draw_text(canvas, width, height, mono_font, &format_clock(position), px(MINI_PROGRESS_GUTTER), px(84), time_size, theme.text_dim, px(60));
    draw_text(canvas, width, height, mono_font, &duration_text, px(logical_width as i32 - MINI_PROGRESS_GUTTER) - duration_width, px(84), time_size, theme.text_dim, duration_width + px(1));
    let scrub_x = px(MINI_PROGRESS_GUTTER);
    let scrub_y = px(93);
    let scrub_width = px(logical_width as i32 - 2 * MINI_PROGRESS_GUTTER);
    fill_rect(canvas, width, height, scrub_x, scrub_y, scrub_width, px(2).max(1), theme.border_strong);
    let scrub_ratio = if duration > 0.0 { (position / duration).clamp(0.0, 1.0) } else { 0.0 };
    let scrub_filled = (scrub_width as f64 * scrub_ratio).round() as i32;
    if scrub_filled > 0 { fill_rect(canvas, width, height, scrub_x, scrub_y, scrub_filled, px(2).max(1), theme.accent); }
    if duration > 0.0 {
        fill_rounded(canvas, width, height, scrub_x + scrub_filled - px(4), scrub_y - px(3), px(8), px(8), px(4), theme.accent);
    }

    let play_icon = if mini_play_label(status) == "PLAY" { Icon::Play } else { Icon::Pause };
    let center_y = MINI_TRANSPORT_Y + MINI_TRANSPORT_SIZE / 2;
    for button in MiniButton::ALL {
        let (icon, color) = match button {
            MiniButton::Prev => (Icon::Previous, theme.text_dim),
            MiniButton::Toggle => (play_icon, theme.text),
            MiniButton::Next => (Icon::Next, theme.text_dim),
            MiniButton::Shuffle => (Icon::Shuffle, if status.is_some_and(|status| status.shuffle) { theme.accent } else { theme.text_dim }),
            MiniButton::Repeat => (Icon::Repeat, if status.is_some_and(|status| status.repeat) { theme.accent } else { theme.text_dim }),
        };
        let center_x = button.center(logical_width as i32);
        let hovered = hover == Some(button);
        if button == MiniButton::Toggle {
            let radius = MINI_TRANSPORT_SIZE / 2;
            stroke_rounded(canvas, width, height, px(center_x - radius), px(MINI_TRANSPORT_Y), px(MINI_TRANSPORT_SIZE), px(MINI_TRANSPORT_SIZE), px(radius), px(1).max(1),
                if hovered { theme.accent } else { theme.border_strong });
        }
        let color = if hovered { theme.accent } else { color };
        draw_icon(canvas, width, height, px(center_x) - px(16) / 2, px(center_y) - px(16) / 2, px(16), icon, color);
    }

    let volume = if drag_target == Some(MiniDrag::Volume) { drag_value } else { status.map(|status| status.volume).unwrap_or(100.0) };
    draw_icon(canvas, width, height, px(13), px(140), px(15), Icon::Volume, theme.text_dim);
    let volume_x = px(MINI_VOLUME_LEFT);
    let volume_y = px(147);
    let volume_width = px(logical_width as i32 - MINI_VOLUME_LEFT - MINI_VOLUME_RIGHT);
    fill_rect(canvas, width, height, volume_x, volume_y, volume_width, px(2).max(1), theme.border_strong);
    let volume_ratio = (volume.clamp(0.0, 130.0) / 130.0) as f64;
    let volume_filled = (volume_width as f64 * volume_ratio).round() as i32;
    if volume_filled > 0 { fill_rect(canvas, width, height, volume_x, volume_y, volume_filled, px(2).max(1), theme.accent); }
    fill_rect(canvas, width, height, (volume_x + volume_filled - px(1)).clamp(volume_x, volume_x + volume_width - px(2)), px(143), px(2), px(10), theme.text);
    draw_text(canvas, width, height, mono_font, &format!("{volume:.0}%"), px(logical_width as i32 - 42), px(151), 8.0 * scale, theme.text_dim, px(36));

    // Action tabs: Queue toggle | Playlists | Audio Pipeline | Autoplay toggle
    fill_rect(canvas, width, height, px(1), px(MINI_TABS_Y), px(logical_width as i32 - 2), px(1).max(1), theme.border);
    let q_count = status.map(|s| s.up_next.len()).unwrap_or(0);
    let autoplay_on = status.is_some_and(|s| s.autoplay);
    for tab in MiniTab::ALL {
        let (tx, ty, tw, th) = tab.rect();
        let (label, active) = match tab {
            MiniTab::Queue => (format!("Queue ({q_count})"), panel == MiniPanel::Queue),
            MiniTab::Playlists => ("Playlists".into(), panel == MiniPanel::Playlists),
            MiniTab::Pipeline => ("Pipeline".into(), panel == MiniPanel::Pipeline),
            MiniTab::Autoplay => (if autoplay_on { "Auto ●" } else { "Auto ○" }.into(), autoplay_on),
        };
        if active {
            fill_rounded(canvas, width, height, px(tx), px(ty), px(tw), px(th), px(4), theme.selected);
        }
        stroke_rounded(canvas, width, height, px(tx), px(ty), px(tw), px(th), px(4), px(1).max(1), if active { theme.accent } else { theme.border });
        let text_col = if active { theme.accent } else { theme.text_dim };
        let lw = text_width(mono_font, &label, 7.5 * scale) as i32;
        let lx = px(tx) + ((px(tw) - lw).max(0) / 2);
        draw_text(canvas, width, height, mono_font, &label, lx, px(ty + 15), 7.5 * scale, text_col, px(tw - 6));
    }

    match panel {
        MiniPanel::Collapsed => {}
        MiniPanel::Queue => {
            fill_rect(canvas, width, height, px(1), px(MINI_DRAWER_Y as i32), px(logical_width as i32 - 2), px(1).max(1), theme.border);
            let heading = if status.is_some_and(|s| s.autoplay && !s.repeat) { "Up next · autoplay" } else { "Up next" };
            draw_text(canvas, width, height, ui_font, heading, px(12), px(MINI_DRAWER_Y as i32 + 15), 9.5 * scale, theme.text_dim, px(180));
            if let Some(status) = status {
                draw_text(canvas, width, height, mono_font, &format!("{} queued", status.up_next.len()), px(logical_width as i32 - 74), px(MINI_DRAWER_Y as i32 + 15), 8.0 * scale, theme.text_muted, px(62));
                if status.up_next.is_empty() {
                    draw_text(canvas, width, height, ui_font, "Queue is empty", px(12), px(MINI_QUEUE_START as i32 + 17), 10.0 * scale, theme.text_muted, px(logical_width as i32 - 24));
                } else {
                    for (row, next) in status.up_next.iter().take(MINI_MAX_QUEUE_ROWS).enumerate() {
                        let y = MINI_QUEUE_START as i32 + row as i32 * MINI_QUEUE_ROW_HEIGHT as i32;
                        draw_text(canvas, width, height, mono_font, &format!("{}", row + 1), px(12), px(y + 17), 9.0 * scale, theme.text_muted, px(18));
                        let label = if next.artist.is_empty() { next.title.clone() } else { format!("{} — {}", next.title, next.artist) };
                        draw_text(canvas, width, height, ui_font, &label, px(36), px(y + 17), 10.0 * scale, theme.text, px(logical_width as i32 - 92));
                        draw_text(canvas, width, height, mono_font, &next.display_duration(), px(logical_width as i32 - 50), px(y + 17), 8.0 * scale, theme.text_muted, px(38));
                        if row + 1 < status.up_next.len().min(MINI_MAX_QUEUE_ROWS) { fill_rect(canvas, width, height, px(36), px(y + MINI_QUEUE_ROW_HEIGHT as i32 - 1), px(logical_width as i32 - 52), px(1).max(1), theme.border); }
                    }
                }
            } else {
                draw_text(canvas, width, height, ui_font, "Queue is empty", px(12), px(MINI_QUEUE_START as i32 + 17), 10.0 * scale, theme.text_muted, px(logical_width as i32 - 24));
            }
        }
        MiniPanel::Playlists => {
            fill_rect(canvas, width, height, px(1), px(MINI_DRAWER_Y as i32), px(logical_width as i32 - 2), px(1).max(1), theme.border);
            let total_rows = playlists.len() + account_playlists.len();
            draw_text(canvas, width, height, ui_font, "Playlists · Click to play", px(12), px(MINI_DRAWER_Y as i32 + 15), 9.5 * scale, theme.text_dim, px(210));
            draw_text(canvas, width, height, mono_font, &format!("{total_rows} total"), px(logical_width as i32 - 68), px(MINI_DRAWER_Y as i32 + 15), 8.0 * scale, theme.text_muted, px(56));
            if total_rows == 0 {
                draw_text(canvas, width, height, ui_font, "No saved playlists yet · save via /playlist", px(12), px(MINI_QUEUE_START as i32 + 17), 9.5 * scale, theme.text_muted, px(logical_width as i32 - 24));
            } else {
                let mut shown = 0usize;
                for item in playlists.iter().take(MINI_MAX_PLAYLIST_ROWS) {
                    let y = MINI_QUEUE_START as i32 + shown as i32 * MINI_QUEUE_ROW_HEIGHT as i32;
                    draw_icon(canvas, width, height, px(12), px(y + 6), px(12), Icon::Play, theme.accent);
                    draw_text(canvas, width, height, ui_font, &item.name, px(32), px(y + 17), 10.0 * scale, theme.text, px(logical_width as i32 - 104));
                    draw_text(canvas, width, height, mono_font, &format!("{} tracks", item.tracks.len()), px(logical_width as i32 - 68), px(y + 17), 8.0 * scale, theme.text_muted, px(56));
                    if shown + 1 < total_rows.min(MINI_MAX_PLAYLIST_ROWS) { fill_rect(canvas, width, height, px(32), px(y + MINI_QUEUE_ROW_HEIGHT as i32 - 1), px(logical_width as i32 - 44), px(1).max(1), theme.border); }
                    shown += 1;
                }
                for item in account_playlists.iter().take(MINI_MAX_PLAYLIST_ROWS.saturating_sub(shown)) {
                    let y = MINI_QUEUE_START as i32 + shown as i32 * MINI_QUEUE_ROW_HEIGHT as i32;
                    draw_icon(canvas, width, height, px(12), px(y + 6), px(12), Icon::Play, theme.text_dim);
                    draw_text(canvas, width, height, ui_font, &item.title, px(32), px(y + 17), 10.0 * scale, theme.text, px(logical_width as i32 - 110));
                    draw_text(canvas, width, height, mono_font, "YTM", px(logical_width as i32 - 42), px(y + 17), 8.0 * scale, theme.text_muted, px(30));
                    if shown + 1 < total_rows.min(MINI_MAX_PLAYLIST_ROWS) { fill_rect(canvas, width, height, px(32), px(y + MINI_QUEUE_ROW_HEIGHT as i32 - 1), px(logical_width as i32 - 44), px(1).max(1), theme.border); }
                    shown += 1;
                }
            }
        }
        MiniPanel::Pipeline => {
            fill_rect(canvas, width, height, px(1), px(MINI_DRAWER_Y as i32), px(logical_width as i32 - 2), px(1).max(1), theme.border);
            draw_text(canvas, width, height, ui_font, "Audio Pipeline", px(12), px(MINI_DRAWER_Y as i32 + 14), 9.5 * scale, theme.text, px(140));
            draw_text(canvas, width, height, mono_font, "1-5 / Click stage", px(logical_width as i32 - 116), px(MINI_DRAWER_Y as i32 + 14), 7.5 * scale, theme.text_muted, px(104));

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
                stroke_rounded(canvas, width, height, px(16), px(node_cy - 5), px(10), px(10), px(5), px(1).max(1), if expanded { theme.accent } else { theme.border_strong });

                if expanded {
                    fill_rounded(canvas, width, height, px(34), px(sy + 1), px(logical_width as i32 - 44), px(sh - 2), px(5), theme.elevated);
                    stroke_rounded(canvas, width, height, px(34), px(sy + 1), px(logical_width as i32 - 44), px(sh - 2), px(5), px(1).max(1), theme.border_strong);
                    draw_text(canvas, width, height, mono_font, title_lbl, px(42), px(sy + 14), 7.5 * scale, theme.accent, px(110));
                    draw_text(canvas, width, height, mono_font, &summary, px(120), px(sy + 14), 7.5 * scale, theme.text_dim, px(logical_width as i32 - 134));
                    let pairs = pipeline_stage_pairs(status, stage);
                    for (idx, (k, v)) in pairs.iter().take(8).enumerate() {
                        let row = idx / 2;
                        let col = idx % 2;
                        let col_x = if col == 0 { 42 } else { 198 };
                        let col_w = if col == 0 { 150 } else { 148 };
                        let ry = sy + 30 + row as i32 * 15;
                        let line = format!("{k}: {v}");
                        draw_text(canvas, width, height, ui_font, &line, px(col_x), ry_px(ry, scale), 8.2 * scale, theme.text, px(col_w));
                    }
                } else {
                    draw_text(canvas, width, height, mono_font, title_lbl, px(36), px(sy + 14), 7.5 * scale, theme.text_dim, px(84));
                    draw_text(canvas, width, height, ui_font, &summary, px(120), px(sy + 14), 8.8 * scale, theme.text, px(logical_width as i32 - 132));
                }
            }
        }
    }
    let _ = logical_height;
}

fn ry_px(value: i32, scale: f32) -> i32 {
    (value as f32 * scale).round() as i32
}

fn mini_play_label(status: Option<&daemon::Status>) -> &'static str {
    if status.is_some_and(|status| status.playing && !status.paused) { "PAUSE" } else { "PLAY" }
}

#[cfg(test)]
mod mini_player_tests {
    use super::{COMMANDS, MAX_ROWS, MINI_WIDTH, MINI_TRANSPORT_Y, MINI_TRANSPORT_SIZE, MiniButton, SONGS_START, SONG_ROW_HEIGHT, TOP_RESULT_Y, WIDTH, command_parts, filtered_commands, format_clock, mini_button_at, mini_play_label, palette_input_label, scaled_dimension, search_result_at};

    #[test]
    fn mini_tabs_and_pipeline_stages_stay_compact_and_clickable() {
        use super::{MiniPanel, MiniTab, mini_pipeline_stage_at, mini_pipeline_stage_rects, mini_tab_at, mini_window_height};
        for tab in MiniTab::ALL {
            let (rx, ry, rw, rh) = tab.rect();
            assert_eq!(mini_tab_at(f64::from(rx + rw / 2), f64::from(ry + rh / 2)), Some(tab));
        }
        let h = mini_window_height(MiniPanel::Pipeline, None, 0);
        assert!(h <= 400, "compact pipeline mini-player exceeded 400px: {h}");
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
    fn mini_transport_clicks_follow_the_centered_drawn_buttons() {
        let y = f64::from(MINI_TRANSPORT_Y + MINI_TRANSPORT_SIZE / 2);
        for button in MiniButton::ALL {
            let x = f64::from(button.center(MINI_WIDTH as i32));
            assert_eq!(mini_button_at(MINI_WIDTH as i32, x, y), Some(button));
            assert_eq!(mini_button_at(MINI_WIDTH as i32, x, 95.0), None);
        }
        assert_eq!(MiniButton::Toggle.center(MINI_WIDTH as i32), MINI_WIDTH as i32 / 2);
        assert_eq!(mini_button_at(MINI_WIDTH as i32, f64::from(MINI_WIDTH / 2 + 16), f64::from(MINI_TRANSPORT_Y)), None);
    }

    #[test]
    fn only_visible_result_cards_are_clickable() {
        assert_eq!(search_result_at(WIDTH, 80.0, f64::from(TOP_RESULT_Y + 2), 1), Some(0));
        assert_eq!(search_result_at(WIDTH, 2.0, f64::from(TOP_RESULT_Y + 2), 1), None);
        assert_eq!(search_result_at(WIDTH, 80.0, f64::from(SONGS_START - 1), 2), None);
        assert_eq!(search_result_at(WIDTH, 80.0, f64::from(SONGS_START), 2), Some(1));
        assert_eq!(search_result_at(WIDTH, 80.0, f64::from(SONGS_START), 1), None);
        assert_eq!(search_result_at(WIDTH, 80.0, f64::from(SONGS_START + (MAX_ROWS as u32 - 1) * SONG_ROW_HEIGHT), MAX_ROWS + 1), None);
    }

    #[test]
    fn fractional_output_scale_uses_higher_resolution_buffers() {
        assert_eq!(scaled_dimension(410, 120), 410);
        assert_eq!(scaled_dimension(410, 150), 513);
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
        assert_eq!(all, ["/login", "/quality", "/eq", "/playlist", "/addons", "/theme", "/settings", "/queue", "/mini", "/update"]);
        let eq: Vec<_> = filtered_commands("eq").into_iter().map(|index| COMMANDS[index].name).collect();
        assert_eq!(eq, ["/eq"]);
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
    }
}
