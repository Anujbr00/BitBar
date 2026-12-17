//! Platform-neutral Spotlight search popup, slash command palette, and mini-player core.
//! Shared pixel-for-pixel by Wayland (`native_popup` on Unix) and Win32 (`win_popup` on Windows).

use crate::daemon;
use crate::ipc::{self, Listener};
use crate::search;
use crate::updater::{self, ReleaseInfo, UpdateProgress};
use crate::{
    account_library, addon, daemon_lifecycle,
    palette::{self, Action, Field, Frame, Input, Page as PaletteView, Remove, Row},
    playlist, scrobble,
    settings::{self, Settings},
    track::Track,
    ui::{self, bgra_a, format_clock, initials, text_width, Canvas, DiscLayout, Icon, Theme},
};
use fontdue::{Font, FontSettings};
use reqwest::blocking::Client;
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

pub const WIDTH: u32 = 560;
pub const POPUP_RADIUS: i32 = 16;
pub const INPUT_HEIGHT: u32 = 46;
pub const STRIP_HEIGHT: u32 = 32;
pub const SONG_ROW_HEIGHT: u32 = 44;
pub const COMMAND_ROW_HEIGHT: u32 = 44;
pub const VISIBLE_ROWS: usize = 6;
pub const LIST_HEIGHT: u32 = VISIBLE_ROWS as u32 * SONG_ROW_HEIGHT;
pub const FOOTER_HEIGHT: u32 = 26;
pub const MAX_ROWS: usize = 15;
pub const MAX_HEIGHT: u32 =
    1 + INPUT_HEIGHT + STRIP_HEIGHT + 1 + LIST_HEIGHT + 1 + FOOTER_HEIGHT + 1;

pub const MINI_WIDTH: u32 = 360;
pub const MINI_RADIUS: i32 = 8;
pub const MINI_COLLAPSED_HEIGHT: u32 = 307;
pub const MINI_TABS_Y: i32 = 274;
pub const MINI_TAB_H: i32 = 22;
pub const MINI_DRAWER_Y: u32 = 304;
pub const MINI_DRAWER_HEAD_Y: i32 = 314;
pub const MINI_QUEUE_START: u32 = 334;
pub const MINI_QUEUE_ROW_HEIGHT: u32 = 26;
pub const MINI_MAX_QUEUE_ROWS: usize = 3;
pub const MINI_MAX_PLAYLIST_ROWS: usize = 4;
pub const MINI_PIPELINE_HEADER_H: i32 = 30;
pub const MINI_PIPELINE_COLLAPSED_H: i32 = 22;
pub const MINI_PIPELINE_EXPANDED_H: i32 = 86;
pub const MINI_PIPELINE_TOTAL_H: u32 =
    (MINI_PIPELINE_HEADER_H + 4 * MINI_PIPELINE_COLLAPSED_H + MINI_PIPELINE_EXPANDED_H + 10) as u32;
#[allow(dead_code)]
pub const MINI_BAR_GAP: i32 = 66;

pub const MINI_DISC_CX: i32 = 180;
pub const MINI_DISC_CY: i32 = 71;
pub const MINI_DISC_D: i32 = 120;
pub const MINI_GROOVE_D: i32 = 44;
pub const MINI_HOLE_D: i32 = 14;
pub const MINI_SCRUB_Y: i32 = 192;
pub const MINI_TRANSPORT_Y: i32 = 212;
pub const MINI_TRANSPORT_SIZE: i32 = 34;
pub const MINI_PROGRESS_GUTTER: i32 = 14;
pub const MINI_VOLUME_Y: i32 = 254;
pub const MINI_VOLUME_LEFT: i32 = 39;
pub const MINI_VOLUME_RIGHT: i32 = 52;
pub const MINI_PLAYLIST_ADD_X: f64 = 322.0;

pub const MINI_SCALE_NUM: u32 = 5;
pub const MINI_SCALE_DEN: u32 = 4;

pub fn mini_logical_dim(base: u32) -> u32 {
    (base * MINI_SCALE_NUM + MINI_SCALE_DEN / 2) / MINI_SCALE_DEN
}

pub fn mini_base_coord(logical: f64) -> f64 {
    logical * f64::from(MINI_SCALE_DEN) / f64::from(MINI_SCALE_NUM)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PopupMode {
    Search,
    Mini,
}

#[derive(Clone, Copy)]
pub struct CommandEntry {
    pub name: &'static str,
    pub description: &'static str,
    pub badge: &'static str,
}

pub const COMMANDS: [CommandEntry; 11] = [
    CommandEntry {
        name: "/login",
        description: "Optional YouTube Music sign-in",
        badge: "optional",
    },
    CommandEntry {
        name: "/quality",
        description: "Choose audio quality",
        badge: "auto",
    },
    CommandEntry {
        name: "/eq",
        description: "Five-band equalizer",
        badge: "Flat",
    },
    CommandEntry {
        name: "/playlist",
        description: "Local & YouTube Music playlists",
        badge: "open",
    },
    CommandEntry {
        name: "/addons",
        description: "Manage configured add-ons",
        badge: "manage",
    },
    CommandEntry {
        name: "/scrobble",
        description: "Resonance scrobbling & now playing",
        badge: "off",
    },
    CommandEntry {
        name: "/theme",
        description: "Dark, light, or liquid glass",
        badge: "dark",
    },
    CommandEntry {
        name: "/settings",
        description: "Playback and interface settings",
        badge: "open",
    },
    CommandEntry {
        name: "/queue",
        description: "View current & autoplay queue",
        badge: "open",
    },
    CommandEntry {
        name: "/mini",
        description: "Open floating mini-player",
        badge: "open",
    },
    CommandEntry {
        name: "/update",
        description: "Check & install BitBar updates",
        badge: "check",
    },
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MiniDrag {
    Scrub,
    Volume,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MiniPanel {
    Collapsed,
    Queue,
    Playlists,
    Pipeline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MiniTab {
    Queue,
    Playlists,
    Pipeline,
    Autoplay,
}

impl MiniTab {
    pub const ALL: [Self; 4] = [Self::Queue, Self::Playlists, Self::Pipeline, Self::Autoplay];

    pub fn rect(self) -> (i32, i32, i32, i32) {
        let y = MINI_TABS_Y;
        match self {
            Self::Queue => (10, y, 88, MINI_TAB_H),
            Self::Playlists => (104, y, 88, MINI_TAB_H),
            Self::Pipeline => (198, y, 88, MINI_TAB_H),
            Self::Autoplay => (292, y, 58, MINI_TAB_H),
        }
    }
}

pub fn mini_tab_at(x: f64, y: f64) -> Option<MiniTab> {
    MiniTab::ALL.into_iter().find(|tab| {
        let (rx, ry, rw, rh) = tab.rect();
        (f64::from(rx)..=f64::from(rx + rw)).contains(&x)
            && (f64::from(ry)..=f64::from(ry + rh)).contains(&y)
    })
}

pub fn mini_pipeline_stage_rects(expanded: usize) -> [(usize, i32, i32); 5] {
    let mut out = [(0, 0, 0); 5];
    let mut y = MINI_QUEUE_START as i32;
    for (stage, slot) in out.iter_mut().enumerate() {
        let h = if stage == expanded {
            MINI_PIPELINE_EXPANDED_H
        } else {
            MINI_PIPELINE_COLLAPSED_H
        };
        *slot = (stage, y, h);
        y += h;
    }
    out
}

pub fn mini_pipeline_stage_at(x: f64, y: f64, expanded: usize) -> Option<usize> {
    if !(10.0..=f64::from(MINI_WIDTH - 10)).contains(&x) {
        return None;
    }
    mini_pipeline_stage_rects(expanded)
        .into_iter()
        .find_map(|(stage, sy, sh)| {
            (f64::from(sy)..=f64::from(sy + sh))
                .contains(&y)
                .then_some(stage)
        })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MiniButton {
    Shuffle,
    Prev,
    Toggle,
    Next,
    Repeat,
}

impl MiniButton {
    pub const ALL: [Self; 5] = [
        Self::Shuffle,
        Self::Prev,
        Self::Toggle,
        Self::Next,
        Self::Repeat,
    ];

    pub fn center(self, width: i32) -> i32 {
        let offset = width / 2 - 180;
        match self {
            Self::Shuffle => 68 + offset,
            Self::Prev => 137 + offset,
            Self::Toggle => width / 2,
            Self::Next => 223 + offset,
            Self::Repeat => 293 + offset,
        }
    }

    pub fn hit_half_width(self) -> f64 {
        match self {
            Self::Prev | Self::Toggle | Self::Next => f64::from(MINI_TRANSPORT_SIZE / 2),
            Self::Shuffle | Self::Repeat => 14.0,
        }
    }

    pub fn command(self) -> &'static str {
        match self {
            Self::Prev => "prev",
            Self::Toggle => "toggle",
            Self::Next => "next",
            Self::Shuffle => "shuffle",
            Self::Repeat => "repeat",
        }
    }
}

pub fn mini_button_at(width: i32, x: f64, y: f64) -> Option<MiniButton> {
    if !(f64::from(MINI_TRANSPORT_Y)..f64::from(MINI_TRANSPORT_Y + MINI_TRANSPORT_SIZE))
        .contains(&y)
    {
        return None;
    }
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
pub struct ScrollState {
    pub current: f64,
    pub target: f64,
}

impl ScrollState {
    pub fn reset(&mut self) {
        self.current = 0.0;
        self.target = 0.0;
    }

    pub fn max_px(total: usize, visible: usize, row_h: u32) -> f64 {
        total.saturating_sub(visible) as f64 * f64::from(row_h)
    }

    pub fn scroll_by(&mut self, delta_px: f64, max_px: f64, immediate_fraction: f64) {
        self.target = (self.target + delta_px).clamp(0.0, max_px);
        if immediate_fraction > 0.0 {
            self.current = (self.current + delta_px * immediate_fraction).clamp(0.0, max_px);
        }
    }

    pub fn ensure_visible(&mut self, index: usize, visible: usize, row_h: u32, max_px: f64) {
        let rh = f64::from(row_h);
        let top = index as f64 * rh;
        let view_h = visible as f64 * rh;
        if top < self.target {
            self.target = top.clamp(0.0, max_px);
        } else if top + rh > self.target + view_h {
            self.target = (top + rh - view_h).clamp(0.0, max_px);
        }
    }

    pub fn step(&mut self, dt_secs: f64) -> bool {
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

    #[allow(dead_code)]
    pub fn animating(&self) -> bool {
        (self.target - self.current).abs() >= 0.35
    }
}

pub fn scroll_delta_for_wheel(absolute: f64, discrete: i32, row_h: u32) -> Option<(f64, f64)> {
    if discrete == 0 {
        if absolute.abs() > 0.01 {
            Some((absolute * 1.45, 0.85))
        } else {
            None
        }
    } else {
        Some((f64::from(discrete) * (f64::from(row_h) * 1.35), 0.25))
    }
}

pub fn search_result_at(
    width: u32,
    x: f64,
    y: f64,
    list_top: u32,
    visible: usize,
    scroll_px: f64,
    total: usize,
) -> Option<usize> {
    if total == 0 || !(1.0..f64::from(width.saturating_sub(1))).contains(&x) {
        return None;
    }
    let list_bottom = f64::from(list_top) + f64::from(visible.min(total) as u32 * SONG_ROW_HEIGHT);
    if y < f64::from(list_top) || y >= list_bottom {
        return None;
    }
    let index =
        ((y - f64::from(list_top) + scroll_px.max(0.0)) / f64::from(SONG_ROW_HEIGHT)) as usize;
    (index < total).then_some(index)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StripHit {
    Action,
    Dismiss,
}

pub fn update_strip_hit(width: u32, x: f64, y: f64, strip_top: u32) -> Option<StripHit> {
    if y < f64::from(strip_top) || y >= f64::from(strip_top + STRIP_HEIGHT) {
        return None;
    }
    let x_btn_left = f64::from(width.saturating_sub(34));
    let x_btn_right = f64::from(width.saturating_sub(6));
    if (x_btn_left..=x_btn_right).contains(&x) {
        return Some(StripHit::Dismiss);
    }
    let act_left = f64::from(width.saturating_sub(124));
    if (act_left..x_btn_left).contains(&x) {
        return Some(StripHit::Action);
    }
    None
}

pub enum PaletteCompletion {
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MiniLaunchOptions {
    pub anchor_x: Option<i32>,
    pub anchor_y: Option<i32>,
    pub screen_width: Option<i32>,
}

pub fn mini_window_height(
    panel: MiniPanel,
    status: Option<&daemon::Status>,
    playlist_rows: usize,
) -> u32 {
    match panel {
        MiniPanel::Collapsed => MINI_COLLAPSED_HEIGHT,
        MiniPanel::Queue => {
            let rows = status
                .map(|s| s.up_next.len().min(MINI_MAX_QUEUE_ROWS))
                .unwrap_or(0)
                .max(1) as u32;
            MINI_QUEUE_START + rows * MINI_QUEUE_ROW_HEIGHT + 11
        }
        MiniPanel::Playlists => {
            let visible_lists = playlist_rows.clamp(1, MINI_MAX_PLAYLIST_ROWS);
            MINI_QUEUE_START + (visible_lists as u32 + 1) * MINI_QUEUE_ROW_HEIGHT + 11
        }
        MiniPanel::Pipeline => MINI_DRAWER_Y + MINI_PIPELINE_TOTAL_H,
    }
}

pub fn spawn_mini() -> Result<(), String> {
    let executable =
        std::env::current_exe().map_err(|_| "could not locate the bitbar executable".to_owned())?;
    let mut cmd = Command::new(executable);
    crate::platform::configure_detached(&mut cmd);
    cmd.arg("mini")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "could not open the mini-player".to_owned())?;
    Ok(())
}

pub fn mini_control_path() -> Result<PathBuf, String> {
    #[cfg(unix)]
    {
        Ok(daemon::runtime_dir()?.join("mini.sock"))
    }
    #[cfg(windows)]
    {
        Ok(daemon::runtime_dir()?.join("mini.addr"))
    }
}

pub fn toggle_existing_mini() -> Result<bool, String> {
    let path = mini_control_path()?;
    match ipc::connect(&path) {
        Ok(_stream) => Ok(true),
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound
                    | std::io::ErrorKind::ConnectionRefused
                    | std::io::ErrorKind::TimedOut
            ) =>
        {
            Ok(false)
        }
        Err(_) => Err("could not contact the running mini-player".into()),
    }
}

pub struct MiniControl {
    pub listener: Listener,
}

impl MiniControl {
    pub fn bind() -> Result<Self, String> {
        let directory = daemon::runtime_dir()?;
        crate::platform::create_private_dir(&directory)
            .map_err(|_| "could not create the mini-player runtime directory".to_owned())?;
        let path = mini_control_path()?;
        if ipc::check_stale_socket(&path).is_err() {
            return Err("mini-player is already open".into());
        }
        let listener = Listener::bind(&path)
            .map_err(|_| "could not create the mini-player toggle socket".to_owned())?;
        listener
            .set_nonblocking(true)
            .map_err(|_| "could not configure the mini-player toggle socket".to_owned())?;
        Ok(Self { listener })
    }
}

#[derive(Clone, Default)]
pub struct UpdateUiState {
    pub stage: String,
    pub downloaded: u64,
    pub total: Option<u64>,
    pub ready_exe: Option<PathBuf>,
    pub ready_tag: String,
    pub up_to_date: bool,
    pub error: Option<String>,
}

impl UpdateUiState {
    pub fn restart_exe_if_ready(&self) -> Option<PathBuf> {
        self.ready_exe.clone()
    }
}

fn format_mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
}

fn history_path() -> Option<PathBuf> {
    crate::platform::cache_base_dir().map(|base| base.join("bitchord").join("search_history.txt"))
}

pub fn load_search_history() -> Vec<String> {
    let Some(path) = history_path() else {
        return Vec::new();
    };
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('/'))
        .take(64)
        .map(str::to_owned)
        .collect()
}

fn save_search_history(history: &[String]) {
    let Some(path) = history_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = crate::platform::create_private_dir(parent);
    }
    let content = history
        .iter()
        .take(64)
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    let _ = fs::write(path, content);
}

pub fn ghost_completion(query: &str, candidates: &[String]) -> Option<String> {
    if query.is_empty() || query.starts_with('/') {
        return None;
    }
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

pub fn fetch_status() -> Option<daemon::Status> {
    daemon::send(&daemon::Request {
        cmd: "status".into(),
        query: String::new(),
        value: None,
        tracks: Vec::new(),
        index: 0,
    })
    .ok()?
    .status
}

#[cfg(unix)]
fn load_font_fc(family: &str) -> Option<Font> {
    let output = Command::new("fc-match")
        .args(["-f", "%{file}", family])
        .output()
        .ok()?;
    let path = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
    let bytes = fs::read(path).ok()?;
    Font::from_bytes(bytes, FontSettings::default()).ok()
}

#[cfg(windows)]
fn load_font_paths(candidates: &[&str]) -> Option<Font> {
    let mut dirs = Vec::new();
    if let Some(windir) = std::env::var_os("WINDIR").map(PathBuf::from) {
        dirs.push(windir.join("Fonts"));
    } else {
        dirs.push(PathBuf::from("C:\\Windows\\Fonts"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        dirs.push(local.join("Microsoft").join("Windows").join("Fonts"));
    }
    for name in candidates {
        for dir in &dirs {
            let path = dir.join(name);
            if let Ok(bytes) = fs::read(&path) {
                if let Ok(font) = Font::from_bytes(bytes, FontSettings::default()) {
                    return Some(font);
                }
            }
        }
    }
    None
}

pub fn load_ui_fonts() -> Result<(Font, Font), String> {
    #[cfg(unix)]
    {
        let ui = load_font_fc("Inter")
            .or_else(|| load_font_fc("JetBrains Mono"))
            .ok_or_else(|| {
                "could not find Inter or JetBrains Mono through fontconfig".to_owned()
            })?;
        let mono = load_font_fc("JetBrains Mono").unwrap_or_else(|| ui.clone());
        Ok((ui, mono))
    }
    #[cfg(windows)]
    {
        let ui = load_font_paths(&[
            "Inter-Regular.ttf",
            "segoeui.ttf",
            "arial.ttf",
            "tahoma.ttf",
        ])
        .ok_or_else(|| "could not find Segoe UI or Arial in Windows Fonts".to_owned())?;
        let mono = load_font_paths(&[
            "JetBrainsMono-Regular.ttf",
            "CascadiaMono.ttf",
            "consola.ttf",
            "lucon.ttf",
        ])
        .unwrap_or_else(|| ui.clone());
        Ok((ui, mono))
    }
}

fn cover_client() -> Option<&'static Client> {
    static CLIENT: std::sync::OnceLock<Option<Client>> = std::sync::OnceLock::new();
    CLIENT
        .get_or_init(|| {
            crate::tls::ensure_ring_provider();
            Client::builder()
                .connect_timeout(Duration::from_secs(1))
                .timeout(Duration::from_secs(3))
                .user_agent(concat!("bitbar/", env!("CARGO_PKG_VERSION")))
                .build()
                .ok()
        })
        .as_ref()
}

fn cover_cache() -> &'static std::sync::Mutex<std::collections::HashMap<String, Vec<u8>>> {
    static CACHE: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, Vec<u8>>>,
    > = std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

pub fn cached_cover(url: &str) -> Option<Vec<u8>> {
    if url.is_empty() {
        return None;
    }
    cover_cache().lock().ok()?.get(url).cloned()
}

const PREFETCH_DEBOUNCE: Duration = Duration::from_millis(150);

#[derive(Default)]
pub struct HighlightDebouncer {
    pending: Option<(String, Instant)>,
    last_sent: Option<String>,
}

impl HighlightDebouncer {
    pub fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    pub fn sync_at(&mut self, video_id: Option<&str>, now: Instant) {
        let Some(vid) = video_id.filter(|v| !v.is_empty()) else {
            self.pending = None;
            return;
        };
        if self.pending.as_ref().is_some_and(|(p, _)| p == vid) {
            return;
        }
        if self.last_sent.as_deref() == Some(vid) {
            self.pending = None;
            return;
        }
        self.pending = Some((vid.to_owned(), now));
    }

    pub fn take_due(&mut self, now: Instant) -> Option<String> {
        let (vid, since) = self.pending.as_ref()?;
        if now.saturating_duration_since(*since) < PREFETCH_DEBOUNCE {
            return None;
        }
        let vid = vid.clone();
        self.pending = None;
        self.last_sent = Some(vid.clone());
        Some(vid)
    }
}

fn send_popup_prefetch(video_id: String) {
    use std::sync::{Arc, Condvar, Mutex, OnceLock};
    static SENDER: OnceLock<Arc<(Mutex<Option<String>>, Condvar)>> = OnceLock::new();
    let shared = SENDER.get_or_init(|| {
        let cell = Arc::new((Mutex::new(None), Condvar::new()));
        let worker_cell = Arc::clone(&cell);
        let _ = std::thread::Builder::new()
            .name("bitbar-popup-prefetch".into())
            .spawn(move || {
                let (lock, cv) = (&worker_cell.0, &worker_cell.1);
                loop {
                    let vid: String = {
                        let mut guard = match lock.lock() {
                            Ok(g) => g,
                            Err(_) => return,
                        };
                        while guard.is_none() {
                            guard = match cv.wait(guard) {
                                Ok(g) => g,
                                Err(_) => return,
                            };
                        }
                        guard.take().unwrap()
                    };
                    if daemon::start_if_needed().is_ok() {
                        let _ = daemon::send(&daemon::Request {
                            cmd: "prefetch-url".into(),
                            query: vid,
                            value: None,
                            tracks: Vec::new(),
                            index: 0,
                        });
                    }
                }
            });
        cell
    });
    if let Ok(mut guard) = shared.0.lock() {
        *guard = Some(video_id);
        shared.1.notify_one();
    }
}

fn fetch_cover(client: &Client, url: &str) -> Option<Vec<u8>> {
    if !url.starts_with("https://") {
        return None;
    }
    let response = client.get(url).send().ok()?;
    if !response.status().is_success()
        || response
            .content_length()
            .is_some_and(|size| size > 2_000_000)
    {
        return None;
    }
    let bytes = response.bytes().ok()?;
    if bytes.len() > 2_000_000 {
        return None;
    }
    image::load_from_memory(&bytes).ok().map(|image| {
        image
            .resize_exact(
                ui::COVER_CACHE_SIZE,
                ui::COVER_CACHE_SIZE,
                image::imageops::FilterType::Triangle,
            )
            .to_rgba8()
            .into_raw()
    })
}

pub fn home_tracks(status: Option<&daemon::Status>) -> Vec<Track> {
    let Some(status) = status else {
        return Vec::new();
    };
    let Some(current) = status.track.as_ref() else {
        return Vec::new();
    };
    let mut list = Vec::with_capacity(1 + status.up_next.len().min(MAX_ROWS - 1));
    list.push(current.clone());
    list.extend(status.up_next.iter().take(MAX_ROWS - 1).cloned());
    list
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PopupKey {
    Escape,
    Enter,
    BackSpace,
    Tab,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    Space,
    Char(String),
}

#[derive(Clone, Copy, Debug, Default)]
pub struct KeyMods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

pub struct PopupCore {
    pub mode: PopupMode,
    pub exit: bool,
    pub dirty: bool,
    pub last_anim_tick: Instant,
    pub drag_target: Option<MiniDrag>,
    pub drag_value: f64,
    pub mini_hover: Option<MiniButton>,
    pub mini_hover_row: Option<usize>,
    pub mini_hover_plus: bool,
    pub mini_panel: MiniPanel,
    pub mini_pipeline_stage: usize,
    pub mini_playlists: Vec<playlist::Playlist>,
    pub mini_account_playlists: Vec<account_library::Playlist>,
    pub mini_playlists_loaded: bool,
    pub mini_playlist_scroll: ScrollState,
    pub mini_queue_scroll: ScrollState,
    pub mini_added_flash: Option<(String, Instant)>,
    pub mini_new_playlist: Option<String>,
    pub disc_angle: f32,
    pub disc_last_tick: Instant,
    pub font: Font,
    pub mono_font: Font,
    pub query: String,
    pub searched_query: String,
    pub search_scroll: ScrollState,
    pub search_hover_row: Option<usize>,
    pub search_strip_hover: Option<StripHit>,
    pub search_history: Vec<String>,
    pub saved_playlist_names: Vec<String>,
    pub command_palette: bool,
    pub command_query: String,
    pub command_selected: usize,
    pub command_scroll: ScrollState,
    pub palette_view: PaletteView,
    pub palette_items: Vec<Row>,
    pub palette_history: Vec<Frame>,
    pub page_filter: Option<String>,
    pub palette_input: Option<Input>,
    pub palette_job: Option<Receiver<Result<PaletteCompletion, String>>>,
    pub eq_band: Option<usize>,
    pub settings: Settings,
    pub results: Vec<Track>,
    pub covers: Vec<Option<Vec<u8>>>,
    pub cover_tx: Sender<(String, Option<Vec<u8>>)>,
    pub cover_rx: Receiver<(String, Option<Vec<u8>>)>,
    pub covers_pending: HashSet<String>,
    pub status: Option<daemon::Status>,
    pub last_status_poll: Instant,
    pub selected: usize,
    pub message: String,
    pub outcome: Option<String>,
    pub available_update: Option<ReleaseInfo>,
    pub dismissed_update_tag: Option<String>,
    pub update_check_rx: Option<Receiver<Option<ReleaseInfo>>>,
    pub update_progress_rx: Option<Receiver<UpdateProgress>>,
    pub update_state: Option<UpdateUiState>,
    pub restart_on_exit: Option<PathBuf>,
    pub highlight_prefetch: HighlightDebouncer,
}

impl PopupCore {
    pub fn new(
        mode: PopupMode,
        font: Font,
        mono_font: Font,
        initial_status: Option<daemon::Status>,
        available_update: Option<ReleaseInfo>,
        update_check_rx: Option<Receiver<Option<ReleaseInfo>>>,
    ) -> Self {
        let (cover_tx, cover_rx) = mpsc::channel();
        let mut core = Self {
            mode,
            exit: false,
            dirty: false,
            last_anim_tick: Instant::now(),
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
            font,
            mono_font,
            query: String::new(),
            searched_query: String::new(),
            search_scroll: ScrollState::default(),
            search_hover_row: None,
            search_strip_hover: None,
            search_history: if mode == PopupMode::Search {
                load_search_history()
            } else {
                Vec::new()
            },
            saved_playlist_names: if mode == PopupMode::Search {
                playlist::list().into_iter().map(|p| p.name).collect()
            } else {
                Vec::new()
            },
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
            highlight_prefetch: HighlightDebouncer::default(),
        };
        core.sync_visible_covers();
        core.sync_highlight_prefetch();
        core
    }

    pub fn showing_home_queue(&self) -> bool {
        self.mode == PopupMode::Search
            && !self.command_palette
            && self.query.trim().is_empty()
            && self.results.is_empty()
            && self
                .status
                .as_ref()
                .is_some_and(|status| status.track.is_some())
    }

    pub fn visible_search_tracks(&self) -> Vec<Track> {
        if !self.results.is_empty() {
            self.results.clone()
        } else if self.showing_home_queue() {
            home_tracks(self.status.as_ref())
        } else {
            Vec::new()
        }
    }

    pub fn visible_search_count(&self) -> usize {
        if !self.results.is_empty() {
            self.results.len().min(MAX_ROWS)
        } else if self.showing_home_queue() {
            home_tracks(self.status.as_ref()).len().min(MAX_ROWS)
        } else {
            0
        }
    }

    pub fn has_update_strip(&self) -> bool {
        if self.command_palette {
            return false;
        }
        if self.update_state.is_some() {
            return true;
        }
        self.available_update
            .as_ref()
            .is_some_and(|info| self.dismissed_update_tag.as_deref() != Some(info.tag.as_str()))
    }

    pub fn search_list_top(&self) -> u32 {
        1 + INPUT_HEIGHT
            + if self.has_update_strip() {
                STRIP_HEIGHT
            } else {
                0
            }
            + 1
    }

    pub fn ghost_suffix(&self) -> Option<String> {
        if self.command_palette || self.query.is_empty() || self.query.starts_with('/') {
            return None;
        }
        let mut candidates = Vec::new();
        for t in &self.results {
            candidates.push(t.title.clone());
            if !t.artist.is_empty() {
                candidates.push(t.artist.clone());
            }
        }
        candidates.extend(self.search_history.iter().cloned());
        if let Some(status) = self.status.as_ref() {
            if let Some(track) = status.track.as_ref() {
                candidates.push(track.title.clone());
                if !track.artist.is_empty() {
                    candidates.push(track.artist.clone());
                }
            }
            for t in &status.up_next {
                candidates.push(t.title.clone());
            }
        }
        candidates.extend(self.saved_playlist_names.iter().cloned());
        ghost_completion(&self.query, &candidates)
    }

    pub fn desired_base_size(&self) -> (u32, u32) {
        if self.mode == PopupMode::Mini {
            return (
                MINI_WIDTH,
                mini_window_height(
                    self.mini_panel,
                    self.status.as_ref(),
                    self.mini_playlist_rows_len(),
                ),
            );
        }
        if self.command_palette {
            let content = if self.palette_input.is_some() {
                58
            } else {
                match self.palette_view {
                    PaletteView::Commands => {
                        self.matching_commands().len().clamp(1, VISIBLE_ROWS) as u32
                            * COMMAND_ROW_HEIGHT
                    }
                    PaletteView::Eq => COMMAND_ROW_HEIGHT + 128,
                    PaletteView::Update => 104,
                    _ => {
                        self.matching_rows().len().clamp(1, VISIBLE_ROWS) as u32
                            * COMMAND_ROW_HEIGHT
                    }
                }
            };
            let err_foot = if !self.message.is_empty() && self.palette_view != PaletteView::Update {
                FOOTER_HEIGHT + 1
            } else {
                0
            };
            return (
                WIDTH,
                (1 + INPUT_HEIGHT + 1 + content + err_foot + 1).min(MAX_HEIGHT),
            );
        }
        let strip = if self.has_update_strip() {
            STRIP_HEIGHT
        } else {
            0
        };
        let visible = self.visible_search_count();
        let h = if visible == 0 {
            let msg_strip =
                if !self.message.is_empty() && self.message != "Type a song, artist, or album" {
                    STRIP_HEIGHT
                } else {
                    0
                };
            (1 + INPUT_HEIGHT + strip + msg_strip + 1).min(MAX_HEIGHT)
        } else {
            let shown = visible.min(VISIBLE_ROWS) as u32;
            let footer = if visible > VISIBLE_ROWS {
                1 + FOOTER_HEIGHT
            } else {
                0
            };
            (1 + INPUT_HEIGHT + strip + 1 + shown * SONG_ROW_HEIGHT + footer + 1).min(MAX_HEIGHT)
        };
        (WIDTH, h)
    }

    pub fn desired_logical_size(&self) -> (u32, u32) {
        let (base_w, base_h) = self.desired_base_size();
        if self.mode == PopupMode::Mini {
            (mini_logical_dim(base_w), mini_logical_dim(base_h))
        } else {
            (base_w, base_h)
        }
    }

    #[allow(dead_code)]
    pub fn wants_exclusive_keyboard(&self) -> bool {
        self.mode == PopupMode::Search || self.mini_new_playlist.is_some()
    }

    #[allow(dead_code)]
    pub fn has_active_scroll(&self) -> bool {
        self.search_scroll.animating()
            || self.command_scroll.animating()
            || self.mini_playlist_scroll.animating()
            || self.mini_queue_scroll.animating()
    }

    #[allow(dead_code)]
    pub fn needs_background_tick(&self) -> bool {
        let is_actively_playing = self.mode == PopupMode::Mini
            && self.status.as_ref().is_some_and(|s| s.playing && !s.paused);
        self.mode == PopupMode::Mini
            || self.showing_home_queue()
            || self.palette_job.is_some()
            || self.update_check_rx.is_some()
            || self.update_progress_rx.is_some()
            || !self.covers_pending.is_empty()
            || is_actively_playing
            || self.has_active_scroll()
            || self.highlight_prefetch.has_pending()
            || self.dirty
    }

    pub fn highlighted_track_id(&self) -> Option<&str> {
        if self.mode != PopupMode::Search || self.command_palette {
            return None;
        }
        let track = if !self.results.is_empty() {
            self.results.get(self.selected)
        } else if self.showing_home_queue() {
            let status = self.status.as_ref()?;
            if self.selected == 0 {
                status.track.as_ref()
            } else {
                status.up_next.get(self.selected - 1)
            }
        } else {
            None
        }?;
        (!track.video_id.is_empty()).then_some(track.video_id.as_str())
    }

    pub fn sync_highlight_prefetch(&mut self) {
        let now = Instant::now();
        let vid = self.highlighted_track_id().map(str::to_owned);
        self.highlight_prefetch.sync_at(vid.as_deref(), now);
    }

    fn poll_highlight_prefetch(&mut self) {
        self.sync_highlight_prefetch();
        if let Some(vid) = self.highlight_prefetch.take_due(Instant::now()) {
            send_popup_prefetch(vid);
        }
    }

    pub fn step_animations(&mut self) -> bool {
        let dt = self.last_anim_tick.elapsed().as_secs_f64();
        self.last_anim_tick = Instant::now();
        let a = self.search_scroll.step(dt);
        let b = self.command_scroll.step(dt);
        let c = self.mini_playlist_scroll.step(dt);
        let d = self.mini_queue_scroll.step(dt);
        a || b || c || d
    }

    pub fn tick_background(&mut self) -> bool {
        let mut updated = self.step_animations();
        if (self.mode == PopupMode::Mini || self.showing_home_queue())
            && self.last_status_poll.elapsed() >= Duration::from_millis(500)
        {
            self.refresh_status();
            updated = true;
        }
        let is_actively_playing = self.mode == PopupMode::Mini
            && self.status.as_ref().is_some_and(|s| s.playing && !s.paused);
        if is_actively_playing {
            let dt = self.disc_last_tick.elapsed().as_secs_f32();
            if dt >= 0.08 {
                self.disc_angle =
                    (self.disc_angle + dt * (std::f32::consts::TAU / 20.0)) % std::f32::consts::TAU;
                self.disc_last_tick = Instant::now();
                updated = true;
            }
        } else {
            self.disc_last_tick = Instant::now();
        }
        if self.finish_palette_job() {
            updated = true;
        }
        if self.poll_covers() {
            updated = true;
        }
        if self.poll_update_check() {
            updated = true;
        }
        if self.poll_update_progress() {
            updated = true;
        }
        self.poll_highlight_prefetch();
        updated
    }

    pub fn paint(&self, canvas: &mut [u8], buffer_width: u32, buffer_height: u32, scale_120: u32) {
        let (base_w, base_h) = self.desired_base_size();
        let scale = if self.mode == PopupMode::Mini {
            (scale_120.max(120) * MINI_SCALE_NUM) / MINI_SCALE_DEN
        } else {
            scale_120.max(120)
        };
        let cover = if self.mode == PopupMode::Mini {
            self.status
                .as_ref()
                .and_then(|s| s.track.as_ref())
                .and_then(|t| cached_cover(&t.thumbnail))
                .or_else(|| self.covers.first().and_then(Option::as_ref).cloned())
        } else {
            self.covers
                .get(self.selected)
                .and_then(Option::as_ref)
                .cloned()
                .or_else(|| {
                    self.status
                        .as_ref()
                        .and_then(|s| s.track.as_ref())
                        .and_then(|t| cached_cover(&t.thumbnail))
                })
        };
        let accent = ui::accent_from_cover(cover.as_deref());
        let theme = Theme::from_name(&self.settings.theme, accent);
        let tracks = if self.mode == PopupMode::Search && !self.command_palette {
            self.visible_search_tracks()
        } else {
            Vec::new()
        };
        let ghost = if self.mode == PopupMode::Search && !self.command_palette {
            self.ghost_suffix()
        } else {
            None
        };
        let show_strip = self.mode == PopupMode::Search && self.has_update_strip();

        let frame = FrameMetrics {
            buffer_width,
            buffer_height,
            logical_width: base_w,
            logical_height: base_h,
            scale_120: scale,
        };
        let mut cv = Canvas::new(canvas, buffer_width as usize, buffer_height as usize);
        if self.mode == PopupMode::Mini {
            let flash_msg = self
                .mini_added_flash
                .as_ref()
                .and_then(|(m, t)| (t.elapsed() < Duration::from_secs(3)).then_some(m.as_str()));
            render_mini(
                &mut cv,
                frame,
                &self.font,
                &self.mono_font,
                &theme,
                MiniRender {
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
                },
            );
        } else if self.command_palette {
            render_commands(
                &mut cv,
                frame,
                &theme,
                PaletteRender {
                    ui_font: &self.font,
                    mono_font: &self.mono_font,
                    query: &self.command_query,
                    selected: self.command_selected,
                    scroll_px: self.command_scroll.current,
                    message: &self.message,
                    settings: &self.settings,
                    view: self.palette_view,
                    items: &self.palette_items,
                    eq_band: self.eq_band,
                    filter: self.page_filter.as_deref(),
                    input: self.palette_input.as_ref(),
                    available_update: self.available_update.as_ref(),
                    update_state: self.update_state.as_ref(),
                    cover: cover.as_deref(),
                },
            );
        } else {
            render(
                &mut cv,
                frame,
                &self.font,
                &self.mono_font,
                &theme,
                SearchRender {
                    query: &self.query,
                    ghost: ghost.as_deref(),
                    tracks: &tracks,
                    selected: self.selected,
                    scroll_px: self.search_scroll.current,
                    hover_row: self.search_hover_row,
                    strip_hover: self.search_strip_hover,
                    message: &self.message,
                    available_update: show_strip
                        .then_some(self.available_update.as_ref())
                        .flatten(),
                    update_state: show_strip.then_some(self.update_state.as_ref()).flatten(),
                    cover_bg: cover.as_deref(),
                },
            );
        }
    }

    fn queue_cover_url(&mut self, url: &str) {
        if !url.starts_with("https://")
            || cached_cover(url).is_some()
            || self.covers_pending.contains(url)
        {
            return;
        }
        self.covers_pending.insert(url.to_owned());
        let url_owned = url.to_owned();
        let tx = self.cover_tx.clone();
        std::thread::spawn(move || {
            let loaded = cover_client().and_then(|c| fetch_cover(c, &url_owned));
            if let Some(bytes) = &loaded {
                if let Ok(mut cache) = cover_cache().lock() {
                    if cache.len() >= 48 {
                        cache.clear();
                    }
                    cache.insert(url_owned.clone(), bytes.clone());
                }
            }
            let _ = tx.send((url_owned, loaded));
        });
    }

    pub fn sync_visible_covers(&mut self) {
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
        self.covers = self
            .results
            .iter()
            .map(|t| cached_cover(&t.thumbnail))
            .collect();
    }

    fn poll_covers(&mut self) -> bool {
        let mut changed = false;
        while let Ok((url, _bytes)) = self.cover_rx.try_recv() {
            self.covers_pending.remove(&url);
            changed = true;
        }
        if changed {
            if !self.results.is_empty() {
                self.covers = self
                    .results
                    .iter()
                    .map(|t| cached_cover(&t.thumbnail))
                    .collect();
            } else if let Some(track) = self.status.as_ref().and_then(|s| s.track.as_ref()) {
                self.covers = vec![cached_cover(&track.thumbnail)];
            }
        }
        changed
    }

    pub fn refresh_status(&mut self) {
        self.last_status_poll = Instant::now();
        let status = fetch_status();
        let old_video = self
            .status
            .as_ref()
            .and_then(|s| s.track.as_ref())
            .map(|t| t.video_id.clone());
        let new_video = status
            .as_ref()
            .and_then(|s| s.track.as_ref())
            .map(|t| t.video_id.clone());
        self.status = status;
        if old_video != new_video {
            self.sync_visible_covers();
        }
    }

    pub fn mini_playlist_rows_len(&self) -> usize {
        self.mini_playlists.len() + self.mini_account_playlists.len()
    }

    fn load_mini_playlists(&mut self) {
        self.mini_playlists = playlist::list();
        self.mini_playlists_loaded = true;
        if crate::auth::status().logged_in
            && self.mini_account_playlists.is_empty()
            && self.palette_job.is_none()
        {
            self.start_palette_job(|| {
                account_library::playlists()
                    .map(|listing| PaletteCompletion::MiniAccountPlaylists(listing.items))
            });
        }
    }

    fn toggle_mini_panel(&mut self, target: MiniPanel) {
        if self.mini_new_playlist.is_some() && target != MiniPanel::Playlists {
            self.mini_new_playlist = None;
        }
        self.mini_panel = if self.mini_panel == target {
            MiniPanel::Collapsed
        } else {
            target
        };
        if self.mini_panel == MiniPanel::Playlists && !self.mini_playlists_loaded {
            self.load_mini_playlists();
        }
    }

    fn submit_mini_new_playlist(&mut self) {
        let Some(name) = self.mini_new_playlist.take() else {
            return;
        };
        let name = name.trim().to_owned();
        if name.is_empty() {
            return;
        }
        let Some(track) = self.status.as_ref().and_then(|s| s.track.clone()) else {
            self.mini_added_flash = Some((
                "Play a song first to create a playlist".into(),
                Instant::now(),
            ));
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
    }

    fn mini_request(
        &mut self,
        cmd: &str,
        query: &str,
        value: Option<f64>,
        tracks: Vec<Track>,
        index: usize,
    ) {
        if let Err(error) = daemon::start_if_needed() {
            self.message = error;
            self.drag_target = None;
            return;
        }
        self.message = match daemon::send(&daemon::Request {
            cmd: cmd.into(),
            query: query.into(),
            value,
            tracks,
            index,
        }) {
            Ok(response) if response.ok => String::new(),
            Ok(response) => response
                .error
                .unwrap_or_else(|| "Playback command failed".into()),
            Err(error) => error,
        };
        self.drag_target = None;
        self.refresh_status();
    }

    fn mini_command(&mut self, command: &str, value: Option<f64>) {
        self.mini_request(command, "", value, Vec::new(), 0);
    }

    fn mini_command_at(&mut self, command: &str, value: Option<f64>, index: usize) {
        self.mini_request(command, "", value, Vec::new(), index);
    }

    fn add_current_track_to_playlist_row(&mut self, total_idx: usize) {
        let Some(track) = self.status.as_ref().and_then(|s| s.track.clone()) else {
            self.mini_added_flash = Some(("Play a song first".into(), Instant::now()));
            return;
        };
        let local_len = self.mini_playlists.len();
        if total_idx < local_len {
            let name = self.mini_playlists[total_idx].name.clone();
            match playlist::add_track(&name, &track) {
                Ok((_, added)) => {
                    self.mini_playlists = playlist::list();
                    let note = if added {
                        format!("Added to {name}")
                    } else {
                        format!("Already in {name}")
                    };
                    self.mini_added_flash = Some((note, Instant::now()));
                }
                Err(err) => self.mini_added_flash = Some((err, Instant::now())),
            }
        } else if let Some(acct) = self.mini_account_playlists.get(total_idx - local_len) {
            let id = acct.id.clone();
            let title = acct.title.clone();
            let vid = track.video_id.clone();
            self.mini_added_flash = Some((format!("Adding to {title}…"), Instant::now()));
            self.start_palette_job(move || {
                account_library::add_to_playlist(&id, &vid)?;
                Ok(PaletteCompletion::AddedAccountPlaylist(title))
            });
        }
    }

    fn click_mini(&mut self, x: f64, y: f64) {
        let base_w = MINI_WIDTH as i32;
        if let Some(button) = mini_button_at(base_w, x, y) {
            self.mini_command(button.command(), None);
        } else if (f64::from(MINI_SCRUB_Y - 4)..=f64::from(MINI_SCRUB_Y + 16)).contains(&y)
            && x >= f64::from(MINI_PROGRESS_GUTTER)
            && x <= f64::from(MINI_WIDTH) - f64::from(MINI_PROGRESS_GUTTER)
        {
            self.drag_target = Some(MiniDrag::Scrub);
            self.update_mini_drag(x, false);
        } else if (f64::from(MINI_VOLUME_Y - 4)..=f64::from(MINI_VOLUME_Y + 16)).contains(&y)
            && x >= f64::from(MINI_VOLUME_LEFT)
            && x <= f64::from(MINI_WIDTH) - f64::from(MINI_VOLUME_RIGHT)
        {
            self.drag_target = Some(MiniDrag::Volume);
            self.update_mini_drag(x, false);
        } else if let Some(tab) = mini_tab_at(x, y) {
            match tab {
                MiniTab::Queue => self.toggle_mini_panel(MiniPanel::Queue),
                MiniTab::Playlists => self.toggle_mini_panel(MiniPanel::Playlists),
                MiniTab::Pipeline => self.toggle_mini_panel(MiniPanel::Pipeline),
                MiniTab::Autoplay => {
                    self.mini_request("autoplay-set", "toggle", None, Vec::new(), 0)
                }
            }
        } else if self.mini_panel == MiniPanel::Queue && y >= MINI_QUEUE_START as f64 {
            let q_len = self.status.as_ref().map(|s| s.up_next.len()).unwrap_or(0);
            let visible_q = q_len.clamp(1, MINI_MAX_QUEUE_ROWS);
            let q_bottom = f64::from(MINI_QUEUE_START + visible_q as u32 * MINI_QUEUE_ROW_HEIGHT);
            if y >= q_bottom {
                return;
            }
            let row = ((y - f64::from(MINI_QUEUE_START) + self.mini_queue_scroll.current.max(0.0))
                / f64::from(MINI_QUEUE_ROW_HEIGHT)) as usize;
            if let Some(status) = self.status.as_ref() {
                if row < status.up_next.len() {
                    if let Some(index) = daemon::upcoming_index(
                        status.queue_index,
                        status.queue_length,
                        status.repeat,
                        row,
                    ) {
                        self.mini_command_at("queue-select", None, index);
                    }
                }
            }
        } else if self.mini_panel == MiniPanel::Playlists && y >= MINI_QUEUE_START as f64 {
            let total_lists = self.mini_playlist_rows_len();
            let visible_lists = total_lists.clamp(1, MINI_MAX_PLAYLIST_ROWS);
            let list_bottom =
                f64::from(MINI_QUEUE_START + visible_lists as u32 * MINI_QUEUE_ROW_HEIGHT);
            if y >= list_bottom && y < list_bottom + f64::from(MINI_QUEUE_ROW_HEIGHT) {
                self.mini_new_playlist = Some(String::new());
                return;
            }
            if total_lists == 0 || y >= list_bottom {
                return;
            }
            let row = ((y - f64::from(MINI_QUEUE_START)
                + self.mini_playlist_scroll.current.max(0.0))
                / f64::from(MINI_QUEUE_ROW_HEIGHT)) as usize;
            if row >= total_lists {
                return;
            }
            if x >= MINI_PLAYLIST_ADD_X {
                self.add_current_track_to_playlist_row(row);
                return;
            }
            let local_len = self.mini_playlists.len();
            if row < local_len {
                let name = self.mini_playlists[row].name.clone();
                self.mini_panel = MiniPanel::Queue;
                self.mini_request("playlist-open", &name, None, Vec::new(), 0);
            } else if let Some(acct) = self.mini_account_playlists.get(row - local_len) {
                let id = acct.id.clone();
                self.message = format!("Loading {}…", acct.title);
                self.start_palette_job(move || {
                    let listing = account_library::tracks(&id)?;
                    Ok(PaletteCompletion::MiniPlayTracks(listing.items))
                });
            }
        } else if self.mini_panel == MiniPanel::Pipeline {
            if let Some(stage) = mini_pipeline_stage_at(x, y, self.mini_pipeline_stage) {
                self.mini_pipeline_stage = stage;
            }
        }
    }

    pub fn update_mini_drag(&mut self, x: f64, commit: bool) -> bool {
        let Some(target) = self.drag_target else {
            return false;
        };
        let (command, value) = match target {
            MiniDrag::Scrub => {
                let duration = self
                    .status
                    .as_ref()
                    .map(|status| status.duration)
                    .unwrap_or(0.0);
                if duration <= 0.0 {
                    return false;
                }
                let gutter = f64::from(MINI_PROGRESS_GUTTER);
                let ratio = ((x - gutter) / (f64::from(MINI_WIDTH) - 2.0 * gutter)).clamp(0.0, 1.0);
                ("mpris-set-position", ratio * duration)
            }
            MiniDrag::Volume => {
                let ratio = ((x - f64::from(MINI_VOLUME_LEFT))
                    / (f64::from(MINI_WIDTH) - f64::from(MINI_VOLUME_LEFT + MINI_VOLUME_RIGHT)))
                .clamp(0.0, 1.0);
                ("mpris-volume", ratio * 130.0)
            }
        };
        self.drag_value = value;
        if commit {
            self.mini_command(command, Some(value));
        }
        true
    }

    fn record_history(&mut self, query: &str) {
        let clean = query.trim();
        if clean.is_empty() || clean.starts_with('/') {
            return;
        }
        self.search_history
            .retain(|h| !h.eq_ignore_ascii_case(clean));
        self.search_history.insert(0, clean.to_owned());
        self.search_history.truncate(64);
        save_search_history(&self.search_history);
    }

    fn search(&mut self, flush_wait: &mut dyn FnMut(&mut PopupCore)) {
        let query = self.query.trim().to_owned();
        if query.is_empty() {
            self.message.clear();
            self.results.clear();
            self.covers.clear();
            self.search_scroll.reset();
            return;
        }
        self.record_history(&query);
        self.message = "Searching…".into();
        flush_wait(self);
        match search::search_songs(&query, MAX_ROWS) {
            Ok(results) => {
                self.results = results;
                self.selected = 0;
                self.search_scroll.reset();
                self.searched_query = query.clone();
                self.message = if self.results.is_empty() {
                    format!("No results for: {query}")
                } else {
                    String::new()
                };
                self.sync_visible_covers();
            }
            Err(error) => {
                self.results.clear();
                self.covers.clear();
                self.searched_query = query;
                self.message = error.to_string();
            }
        }
    }

    fn submit(&mut self, mods: KeyMods, flush_wait: &mut dyn FnMut(&mut PopupCore)) {
        if self.showing_home_queue() {
            let Some(status) = self.status.clone() else {
                return;
            };
            let result = if self.selected == 0 {
                self.send_palette("toggle", "", None, 0)
            } else if let Some(target) = daemon::upcoming_index(
                status.queue_index,
                status.queue_length,
                status.repeat,
                self.selected - 1,
            ) {
                self.send_palette("queue-select", "", None, target)
            } else {
                Ok(())
            };
            match result {
                Ok(()) => {
                    self.selected = 0;
                    self.search_scroll.reset();
                    self.refresh_status();
                }
                Err(error) => {
                    self.message = error;
                }
            }
            return;
        }
        if self.results.is_empty() || self.searched_query != self.query.trim() {
            self.search(flush_wait);
            return;
        }
        if self.selected >= self.results.len() {
            return;
        }
        let command = if mods.shift {
            "enqueue-selection"
        } else {
            "play-selection"
        };
        let track = self.results[self.selected].clone();
        if let Err(error) = daemon::start_if_needed() {
            self.message = error;
            return;
        }
        let (tracks, selected) = if command == "play-selection" && self.settings.autoplay {
            (vec![track.clone()], 0)
        } else {
            (self.results.clone(), self.selected)
        };
        let response = daemon::send(&daemon::Request {
            cmd: command.into(),
            query: self.query.clone(),
            value: None,
            tracks,
            index: selected,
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
                self.message = response
                    .error
                    .unwrap_or_else(|| "Could not queue the selected song".into());
            }
            Err(error) => {
                self.message = error;
            }
        }
    }

    fn adjust_search_scroll(&mut self) {
        let total = self.visible_search_count();
        let max_px = ScrollState::max_px(total, VISIBLE_ROWS, SONG_ROW_HEIGHT);
        self.search_scroll
            .ensure_visible(self.selected, VISIBLE_ROWS, SONG_ROW_HEIGHT, max_px);
    }

    fn adjust_command_scroll(&mut self, total: usize) {
        let max_px = ScrollState::max_px(total, VISIBLE_ROWS, COMMAND_ROW_HEIGHT);
        self.command_scroll.ensure_visible(
            self.command_selected,
            VISIBLE_ROWS,
            COMMAND_ROW_HEIGHT,
            max_px,
        );
    }

    pub fn matching_commands(&self) -> Vec<usize> {
        filtered_commands(&self.command_query)
    }

    fn activate_command(&mut self) {
        let matches = self.matching_commands();
        let Some(&index) = matches.get(self.command_selected) else {
            self.message = "No matching command".into();
            return;
        };
        let (_, args) = command_parts(&self.command_query);
        let args = args.to_owned();
        self.message = self
            .run_palette_action(COMMANDS[index].name, &args)
            .unwrap_or_else(|error| error);
    }

    fn send_palette(
        &mut self,
        cmd: &str,
        query: &str,
        value: Option<f64>,
        index: usize,
    ) -> Result<(), String> {
        daemon::start_if_needed()?;
        let response = daemon::send(&daemon::Request {
            cmd: cmd.into(),
            query: query.into(),
            value,
            tracks: Vec::new(),
            index,
        })?;
        self.settings = Settings::load();
        if response.ok {
            return Ok(());
        }
        let error = response.error.unwrap_or_else(|| "Command failed".into());
        if error.starts_with("unknown command:") {
            return Err("Older daemon running; restart it when idle".into());
        }
        Err(error)
    }

    fn set_theme_local_and_notify(&mut self, value: &str) -> Result<String, String> {
        let mut settings = Settings::load();
        let saved = settings.set_theme(value)?;
        settings.save()?;
        self.settings = settings;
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
                if !args.is_empty() {
                    self.send_palette("eq-set", args, None, 0)?;
                }
                Ok(self.open_page(PaletteView::Eq))
            }
            "/playlist" => match action {
                "" | "list" => Ok(self.open_page(PaletteView::Playlists)),
                "account" if name.is_empty() => {
                    self.open_page(PaletteView::Playlists);
                    self.activate_menu(Action::AccountLibrary)
                }
                "save" if name.is_empty() => {
                    self.open_page(PaletteView::Playlists);
                    Ok(self.prompt(Field::PlaylistName))
                }
                "save" => {
                    self.send_palette("playlist-save", name, None, 0)?;
                    Ok("Queue saved as playlist".into())
                }
                "play" => {
                    self.send_palette("playlist-open", name, None, 0)?;
                    Ok("Playing saved playlist".into())
                }
                "remove" if !name.is_empty() => {
                    self.open_page(PaletteView::Playlists);
                    Ok(self.confirm_remove(Remove::Playlist(name.into())))
                }
                _ => Err("Open /playlist to choose an action".into()),
            },
            "/addons" => match action {
                "" | "list" => Ok(self.open_page(PaletteView::Addons)),
                "use" => {
                    addon::use_first(name)?;
                    Ok("Add-on moved to first priority".into())
                }
                "remove" if !name.is_empty() => {
                    self.open_page(PaletteView::Addons);
                    Ok(self.confirm_remove(Remove::Addon(name.into())))
                }
                "add" => {
                    self.open_page(PaletteView::Addons);
                    let help = self.prompt(Field::AddonUrl);
                    if let Some(input) = self.palette_input.as_mut() {
                        input.append(name)?;
                    }
                    self.command_query = "addons".into();
                    Ok(help)
                }
                _ => Err("Open /addon to choose an action".into()),
            },
            "/login" if args == "logout" => {
                crate::auth::sign_out()?;
                Ok("Signed out".into())
            }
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
                        scrobble::connect_api_key(&user, &token, None)
                            .map(PaletteCompletion::ResonanceConnected)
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

    pub fn matching_rows(&self) -> Vec<usize> {
        palette::matching_rows(&self.palette_items, self.page_filter.as_deref())
    }

    fn page_rows(&self, page: PaletteView) -> Vec<Row> {
        let chosen = |current: &str, value: &str| if current == value { "Selected" } else { "" };
        match page {
            PaletteView::Settings => vec![
                Row::new(
                    "/theme",
                    &self.settings.theme,
                    Action::Page(PaletteView::Theme),
                ),
                Row::new(
                    "/quality",
                    &self.settings.quality,
                    Action::Page(PaletteView::Quality),
                ),
                Row::new(
                    "/eq",
                    self.settings.preset_label(),
                    Action::Page(PaletteView::Eq),
                ),
                Row::new(
                    "/volume",
                    format!("{}%", self.settings.volume),
                    Action::Prompt(Field::Volume),
                ),
                Row::new(
                    "/autoplay",
                    if self.settings.autoplay { "on" } else { "off" },
                    Action::ToggleAutoplay,
                ),
                Row::new(
                    "/playlist",
                    "Local and account playlists",
                    Action::Page(PaletteView::Playlists),
                ),
                Row::new(
                    "/addon",
                    "Sources & priorities",
                    Action::Page(PaletteView::Addons),
                ),
                Row::new(
                    "/scrobble · Resonance",
                    scrobble::status().short_label(),
                    Action::Page(PaletteView::Scrobble),
                ),
                Row::new(
                    "/login",
                    "Optional YouTube login",
                    Action::Page(PaletteView::Login),
                ),
            ],
            PaletteView::Theme => [
                ("dark", "Dark"),
                ("light", "Light"),
                ("glass", "Liquid Glass"),
            ]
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
            PaletteView::Quality => settings::QUALITY_MODES
                .into_iter()
                .map(|value| {
                    Row::new(
                        format!("/{value}"),
                        chosen(&self.settings.quality, value),
                        Action::Quality(value),
                    )
                })
                .collect(),
            PaletteView::Playlists => [
                Row::new(
                    "/account · YouTube Music",
                    "Your account playlists",
                    Action::AccountLibrary,
                ),
                Row::new(
                    "/save",
                    "Save the current queue",
                    Action::Prompt(Field::PlaylistName),
                ),
            ]
            .into_iter()
            .chain(playlist::list().into_iter().map(|item| {
                Row::new(
                    &item.name,
                    format!("Local · {} tracks", item.tracks.len()),
                    Action::Playlist(item.name.clone()),
                )
            }))
            .collect(),
            PaletteView::Queue => {
                let status = fetch_status();
                match status {
                    Some(status) if !status.queue.is_empty() => status
                        .queue
                        .iter()
                        .enumerate()
                        .map(|(index, track)| {
                            let prefix = if status.queue_index == Some(index) {
                                "▶ "
                            } else {
                                ""
                            };
                            let detail = if status.queue_index == Some(index) {
                                if track.quality.is_empty() {
                                    "Now playing".into()
                                } else {
                                    format!("Playing · {}", track.quality)
                                }
                            } else {
                                track.display_duration()
                            };
                            Row::new(
                                format!("{prefix}{}. {}", index + 1, track.label()),
                                detail,
                                Action::QueueSelect(index),
                            )
                        })
                        .collect(),
                    _ => Vec::new(),
                }
            }
            PaletteView::Addons => std::iter::once(Row::new(
                "/add",
                "Add from a URL",
                Action::Prompt(Field::AddonUrl),
            ))
            .chain(
                addon::summaries()
                    .into_iter()
                    .map(|item| Row::new(&item.name, item.host, Action::Addon(item.name.clone()))),
            )
            .collect(),
            PaletteView::Scrobble => {
                let st = scrobble::status();
                if st.configured {
                    vec![
                        Row::new(
                            "/toggle · Scrobbling",
                            if st.enabled { "on" } else { "paused" },
                            Action::ToggleScrobble,
                        ),
                        Row::new(
                            "/connect · Update API key",
                            format!("@{} on {}", st.username, st.base_url),
                            Action::Prompt(Field::ResonanceConnect),
                        ),
                        Row::new(
                            "/server · Instance URL",
                            st.base_url,
                            Action::Prompt(Field::ResonanceUrl),
                        ),
                        Row::new(
                            "/disconnect · Remove Resonance",
                            "Clear saved key",
                            Action::ScrobbleDisconnect,
                        ),
                    ]
                } else {
                    vec![Row::new(
                        "/connect · API key",
                        "Format: username:api_key",
                        Action::Prompt(Field::ResonanceConnect),
                    )]
                }
            }
            PaletteView::Login => {
                let status = crate::auth::status();
                if status.logged_in {
                    vec![
                        Row::new(
                            "/logout · Sign out",
                            if status.storage == "keyring" {
                                "Saved in keyring"
                            } else {
                                "Saved in private file"
                            },
                            Action::SignOut,
                        ),
                        Row::new(
                            "/accounts · Choose account",
                            format!(
                                "Account {} selected",
                                crate::auth::account_identity().index + 1
                            ),
                            Action::ChooseAccount,
                        ),
                    ]
                } else {
                    let browsers = crate::auth::browsers();
                    let clip_lbl = if cfg!(windows) || crate::auth::clipboard_available() {
                        "Manual import"
                    } else {
                        "Needs wl-paste"
                    };
                    browsers
                        .iter()
                        .filter(|browser| browser.id != "default")
                        .map(|browser| {
                            Row::new(
                                format!("Import from {}", browser.label),
                                "Use existing session",
                                Action::ImportBrowser(browser.id),
                            )
                        })
                        .chain(
                            browsers
                                .iter()
                                .filter(|browser| browser.id == "default")
                                .map(|browser| {
                                    Row::new(
                                        "/open · Open YouTube Music",
                                        "Manual setup",
                                        Action::OpenBrowser(browser.id),
                                    )
                                }),
                        )
                        .chain(std::iter::once(Row::new(
                            "/import · Clipboard cookie",
                            clip_lbl,
                            Action::ImportCookie,
                        )))
                        .collect()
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
        self.palette_history.push(Frame {
            page: self.palette_view,
            rows: std::mem::take(&mut self.palette_items),
            selected: self.command_selected,
            filter: self.page_filter.take(),
        });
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
        let Some(rx) = self.update_check_rx.as_ref() else {
            return false;
        };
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
        let Some(rx) = self.update_progress_rx.as_ref() else {
            return false;
        };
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
        let Some(exe) = self
            .update_state
            .as_ref()
            .and_then(|s| s.restart_exe_if_ready())
        else {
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
        let Some(frame) = self.palette_history.pop() else {
            return false;
        };
        self.palette_view = frame.page;
        self.page_filter = frame.filter;
        self.palette_items = match frame.page {
            PaletteView::Settings
            | PaletteView::Theme
            | PaletteView::Quality
            | PaletteView::Playlists
            | PaletteView::Queue
            | PaletteView::Addons
            | PaletteView::Scrobble
            | PaletteView::Login => self.page_rows(frame.page),
            _ => frame.rows,
        };
        let count = if frame.page == PaletteView::Commands {
            self.matching_commands().len()
        } else {
            self.matching_rows().len()
        };
        self.command_selected = frame.selected.min(count.saturating_sub(1));
        self.adjust_command_scroll(count);
        self.message.clear();
        true
    }

    fn prompt(&mut self, field: Field) -> String {
        let help = field.placeholder().to_owned();
        self.palette_input = Some(Input {
            field,
            value: String::new(),
        });
        help
    }

    fn confirm_remove(&mut self, removal: Remove) -> String {
        let (kind, name) = match &removal {
            Remove::Addon(name) => ("Add-on", name.as_str()),
            Remove::Playlist(name) => ("Playlist", name.as_str()),
        };
        self.enter_page(
            PaletteView::Confirm,
            vec![Row::new(
                format!("Remove {name}"),
                kind,
                Action::Remove(removal),
            )],
        );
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
                let current = addon::summaries()
                    .into_iter()
                    .find(|item| item.name == name)
                    .ok_or("This add-on was removed")?;
                self.enter_page(
                    PaletteView::AddonDetail,
                    vec![
                        Row::new(
                            "/use",
                            "Try this add-on first",
                            Action::PreferAddon(name.clone()),
                        ),
                        Row::new(
                            "/quality",
                            current.quality,
                            Action::Prompt(Field::AddonQuality(name.clone())),
                        ),
                        Row::new(
                            "/remove",
                            current.host,
                            Action::ConfirmRemove(Remove::Addon(name)),
                        ),
                    ],
                );
                Ok(String::new())
            }
            Action::PreferAddon(name) => {
                addon::use_first(&name)?;
                Ok("Add-on moved to first priority".into())
            }
            Action::Playlist(name) => {
                self.enter_page(
                    PaletteView::PlaylistDetail,
                    vec![
                        Row::new("/play", &name, Action::Play(name.clone())),
                        Row::new(
                            "/remove",
                            &name,
                            Action::ConfirmRemove(Remove::Playlist(name.clone())),
                        ),
                    ],
                );
                Ok(String::new())
            }
            Action::Play(name) => {
                self.send_palette("playlist-open", &name, None, 0)?;
                Ok("Playing saved playlist".into())
            }
            Action::QueueSelect(index) => {
                self.send_palette("queue-select", "", None, index)?;
                self.status = fetch_status();
                self.palette_items = self.page_rows(PaletteView::Queue);
                Ok(String::new())
            }
            Action::AccountLibrary => {
                self.start_palette_job(|| {
                    account_library::playlists().map(PaletteCompletion::AccountLibrary)
                });
                Ok("Loading your YouTube Music playlists…".into())
            }
            Action::ChooseAccount => {
                self.start_palette_job(|| {
                    account_library::accounts().map(PaletteCompletion::Accounts)
                });
                Ok("Finding YouTube Music accounts in this session…".into())
            }
            Action::SelectAccount(identity) => {
                crate::auth::select_account(&identity)?;
                self.back_page();
                Ok("Account selected".into())
            }
            Action::AccountPlaylist(id) => {
                self.start_palette_job(move || {
                    account_library::tracks(&id).map(PaletteCompletion::AccountTracks)
                });
                Ok("Loading playlist tracks…".into())
            }
            Action::AccountPlay(tracks, index) => {
                self.start_palette_job(move || {
                    daemon::start_if_needed()?;
                    let response = daemon::send(&daemon::Request {
                        cmd: "play-selection".into(),
                        query: String::new(),
                        value: None,
                        tracks: tracks.to_vec(),
                        index,
                    })?;
                    if !response.ok {
                        return Err(response
                            .error
                            .unwrap_or_else(|| "Could not play the selected track".into()));
                    }
                    Ok(PaletteCompletion::PlayingAccountPlaylist)
                });
                Ok("Starting playlist playback…".into())
            }
            Action::ConfirmRemove(removal) => Ok(self.confirm_remove(removal)),
            Action::Remove(removal) => {
                let (page, message) = match removal {
                    Remove::Addon(name) => {
                        addon::remove(&name)?;
                        (PaletteView::Addons, "Add-on removed")
                    }
                    Remove::Playlist(name) => {
                        playlist::remove(&name)?;
                        (PaletteView::Playlists, "Playlist removed")
                    }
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
                self.start_palette_job(move || {
                    crate::auth::import_browser(id).map(|_| PaletteCompletion::Login)
                });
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
        let Some(input) = self.palette_input.as_ref() else {
            return Ok(String::new());
        };
        let value = input.value.trim().to_owned();
        let field = input.field.clone();
        if value.is_empty() {
            return Err("Enter a value first".into());
        }
        let message = match field {
            Field::AddonUrl => {
                self.start_palette_job(move || {
                    addon::add_from_url(&value).map(|item| PaletteCompletion::Addon(item.host))
                });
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
                if let Some(row) = self
                    .palette_items
                    .iter_mut()
                    .find(|row| row.label == "/quality")
                {
                    row.detail = updated.quality;
                }
                "Add-on quality saved".into()
            }
            Field::ResonanceConnect => {
                let (user, token) = scrobble::parse_connect_input(&value)?;
                self.start_palette_job(move || {
                    scrobble::connect_api_key(&user, &token, None)
                        .map(PaletteCompletion::ResonanceConnected)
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

    fn start_palette_job(
        &mut self,
        work: impl FnOnce() -> Result<PaletteCompletion, String> + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        self.palette_job = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(work());
        });
    }

    fn finish_palette_job(&mut self) -> bool {
        let Some(rx) = self.palette_job.as_ref() else {
            return false;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err("The action stopped before it finished".into())
            }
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
                let rows = accounts
                    .into_iter()
                    .map(|account| {
                        let suffix = if account.identity == selected {
                            " · Selected"
                        } else {
                            ""
                        };
                        let label = format!("/{} · {}", account.identity.index + 1, account.name);
                        let detail = if account.handle.is_empty() {
                            format!("Account {}{suffix}", account.identity.index + 1)
                        } else {
                            format!("{}{suffix}", account.handle)
                        };
                        Row::new(label, detail, Action::SelectAccount(account.identity))
                    })
                    .collect();
                self.enter_page(PaletteView::Accounts, rows);
                String::new()
            }
            Ok(PaletteCompletion::AccountLibrary(listing)) => {
                let count = listing.items.len();
                let rows = listing
                    .items
                    .into_iter()
                    .map(|item| {
                        Row::new(
                            item.title,
                            "YouTube Music",
                            Action::AccountPlaylist(item.id),
                        )
                    })
                    .collect();
                self.enter_page(PaletteView::AccountPlaylists, rows);
                if count == 0 && !listing.truncated {
                    "No playlists found".into()
                } else if listing.truncated {
                    "Partial results · YTM limit reached".into()
                } else {
                    String::new()
                }
            }
            Ok(PaletteCompletion::AccountTracks(listing)) => {
                let tracks: std::sync::Arc<[Track]> = listing.items.into();
                let mut rows = Vec::new();
                if !tracks.is_empty() {
                    rows.push(Row::new(
                        "/play · Play from start",
                        format!("{} tracks", tracks.len()),
                        Action::AccountPlay(tracks.clone(), 0),
                    ));
                    rows.extend(tracks.iter().enumerate().map(|(index, track)| {
                        Row::new(
                            &track.title,
                            &track.artist,
                            Action::AccountPlay(tracks.clone(), index),
                        )
                    }));
                }
                self.enter_page(PaletteView::AccountTracks, rows);
                if tracks.is_empty() {
                    "No playable tracks found".into()
                } else {
                    String::new()
                }
            }
            Ok(PaletteCompletion::PlayingAccountPlaylist) => {
                "Playing YouTube Music playlist".into()
            }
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
                self.mini_request("play-selection", "", None, tracks, 0);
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
        } else {
            self.message = "No matching action".into();
        }
    }

    fn click_palette(&mut self, y: f64) {
        let list_top = 1 + INPUT_HEIGHT + 1;
        let list_bottom = list_top + VISIBLE_ROWS as u32 * COMMAND_ROW_HEIGHT;
        if self.palette_job.is_some()
            || self.palette_input.is_some()
            || self.palette_view == PaletteView::Eq
            || y < f64::from(list_top)
            || y >= f64::from(list_bottom)
        {
            return;
        }
        let index = ((y - f64::from(list_top) + self.command_scroll.current.max(0.0))
            / f64::from(COMMAND_ROW_HEIGHT)) as usize;
        if self.palette_view == PaletteView::Commands {
            if index < self.matching_commands().len() {
                self.command_selected = index;
                self.activate_command();
            }
        } else if index < self.matching_rows().len() {
            self.command_selected = index;
            self.activate_selected_menu();
        }
    }

    fn handle_command_key(&mut self, key: &PopupKey, mods: KeyMods) -> bool {
        if self.palette_job.is_some() {
            return false;
        }
        if let Some(input) = self.palette_input.as_mut() {
            match key {
                PopupKey::Escape => {
                    self.palette_input = None;
                    self.message.clear();
                }
                PopupKey::Enter => self.message = self.submit_input().unwrap_or_else(|error| error),
                PopupKey::BackSpace => {
                    input.value.pop();
                    self.message.clear();
                }
                PopupKey::Char(ch) if mods.ctrl && ch.eq_ignore_ascii_case("a") => {
                    input.value.clear();
                    self.message.clear();
                }
                PopupKey::Char(ch) if mods.ctrl && ch.eq_ignore_ascii_case("v") => {
                    self.message = crate::clipboard::read_text(16_384)
                        .and_then(|text| input.append(&text))
                        .err()
                        .unwrap_or_default();
                }
                PopupKey::Space if !mods.ctrl && !mods.alt => {
                    self.message = input.append(" ").err().unwrap_or_default();
                }
                PopupKey::Char(text) if !mods.ctrl && !mods.alt => {
                    self.message = input.append(text).err().unwrap_or_default();
                }
                _ => {}
            }
            return true;
        }
        if self.palette_view != PaletteView::Commands {
            if self.palette_view == PaletteView::Update {
                match key {
                    PopupKey::Escape => {
                        self.back_page();
                    }
                    PopupKey::Enter => {
                        let ready = self
                            .update_state
                            .as_ref()
                            .is_some_and(|s| s.ready_exe.is_some());
                        let failed = self
                            .update_state
                            .as_ref()
                            .is_some_and(|s| s.error.is_some());
                        let up_to_date = self.update_state.as_ref().is_some_and(|s| s.up_to_date);
                        if ready {
                            if let Err(err) = self.restart_after_update() {
                                self.message = err;
                                if let Some(st) = self.update_state.as_mut() {
                                    st.error = Some(self.message.clone());
                                }
                            }
                        } else if failed {
                            self.start_update_view();
                        } else if up_to_date {
                            self.back_page();
                        }
                    }
                    _ => {}
                }
                return true;
            }
            let mut result = Ok(());
            let total = self.matching_rows().len();
            match (self.palette_view, key) {
                (_, PopupKey::Escape) => {
                    if self.page_filter.take().is_some() {
                        self.command_selected = 0;
                        self.command_scroll.reset();
                        self.message.clear();
                    } else {
                        self.back_page();
                    }
                }
                (PaletteView::Eq, PopupKey::Tab) => {
                    self.eq_band = Some(self.eq_band.map_or(0, |band| (band + 1) % 5))
                }
                (PaletteView::Eq, PopupKey::Left | PopupKey::Right) => {
                    let step = if *key == PopupKey::Left { 3 } else { 1 };
                    let preset = settings::EQ_PRESETS
                        [(self.settings.preset_index() + step) % settings::EQ_PRESETS.len()];
                    result = self.send_palette("eq-set", preset, None, 0);
                    self.eq_band = None;
                }
                (PaletteView::Eq, PopupKey::Up | PopupKey::Down) => {
                    let band = *self.eq_band.get_or_insert(0);
                    let step = if *key == PopupKey::Up { 1 } else { -1 };
                    result = self.send_palette(
                        "eq-band",
                        "",
                        Some(f64::from(self.settings.eq_gains[band] + step)),
                        band,
                    );
                }
                (_, PopupKey::Up) => {
                    self.command_selected = self.command_selected.saturating_sub(1);
                    self.adjust_command_scroll(total);
                }
                (_, PopupKey::Down) => {
                    self.command_selected =
                        (self.command_selected + 1).min(total.saturating_sub(1));
                    self.adjust_command_scroll(total);
                }
                (_, PopupKey::Home) => {
                    self.command_selected = 0;
                    self.command_scroll.reset();
                }
                (_, PopupKey::End) => {
                    self.command_selected = total.saturating_sub(1);
                    self.adjust_command_scroll(total);
                }
                (PaletteView::Eq, _) => {}
                (_, PopupKey::Enter) => self.activate_selected_menu(),
                (_, PopupKey::BackSpace) => {
                    if let Some(filter) = self.page_filter.as_mut() {
                        if filter.pop().is_none() {
                            self.page_filter = None;
                        }
                        self.command_selected = 0;
                        self.command_scroll.reset();
                    }
                }
                (_, PopupKey::Char(text))
                    if !mods.ctrl && !mods.alt && !text.chars().any(char::is_control) =>
                {
                    let filter = self.page_filter.get_or_insert_with(String::new);
                    if filter.len() + text.len() <= 128 {
                        filter.push_str(text);
                    }
                    self.command_selected = 0;
                    self.command_scroll.reset();
                    self.message.clear();
                }
                _ => {}
            }
            if let Err(error) = result {
                self.message = error;
            }
            return true;
        }
        match key {
            PopupKey::Escape => {
                self.command_palette = false;
                self.command_query.clear();
                self.command_scroll.reset();
                self.message.clear();
            }
            PopupKey::Enter => self.activate_command(),
            PopupKey::Up => {
                let count = self.matching_commands().len();
                self.command_selected = self.command_selected.saturating_sub(1);
                self.adjust_command_scroll(count);
            }
            PopupKey::Down => {
                let count = self.matching_commands().len();
                if count > 0 {
                    self.command_selected = (self.command_selected + 1).min(count - 1);
                    self.adjust_command_scroll(count);
                }
            }
            PopupKey::BackSpace => {
                self.command_query.pop();
                self.command_selected = 0;
                self.command_scroll.reset();
                if self.command_query.is_empty() {
                    self.command_palette = false;
                }
            }
            PopupKey::Space if !mods.ctrl && !mods.alt => {
                self.command_query.push(' ');
                self.command_selected = 0;
                self.command_scroll.reset();
                self.message.clear();
            }
            PopupKey::Char(text)
                if !mods.ctrl && !mods.alt && !text.chars().any(char::is_control) =>
            {
                self.command_query.push_str(text);
                self.command_selected = 0;
                self.command_scroll.reset();
                self.message.clear();
            }
            _ => {}
        }
        true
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

    pub fn handle_key(
        &mut self,
        key: PopupKey,
        mods: KeyMods,
        flush_wait: &mut dyn FnMut(&mut PopupCore),
    ) -> bool {
        let changed = self.handle_key_inner(key, mods, flush_wait);
        self.sync_highlight_prefetch();
        changed
    }

    fn handle_key_inner(
        &mut self,
        key: PopupKey,
        mods: KeyMods,
        flush_wait: &mut dyn FnMut(&mut PopupCore),
    ) -> bool {
        if self.mode == PopupMode::Mini {
            if let Some(input) = self.mini_new_playlist.as_mut() {
                match key {
                    PopupKey::Escape => {
                        self.mini_new_playlist = None;
                        return true;
                    }
                    PopupKey::Enter => {
                        self.submit_mini_new_playlist();
                        return true;
                    }
                    PopupKey::BackSpace => {
                        input.pop();
                        return true;
                    }
                    PopupKey::Space if !mods.ctrl && !mods.alt => {
                        if input.len() < 64 {
                            input.push(' ');
                            return true;
                        }
                    }
                    PopupKey::Char(ref text)
                        if !mods.ctrl
                            && !mods.alt
                            && !text.chars().any(char::is_control)
                            && input.len() + text.len() <= 64 =>
                    {
                        input.push_str(text);
                        return true;
                    }
                    _ => {}
                }
                return false;
            }
            match key {
                PopupKey::Escape => self.exit = true,
                PopupKey::Space => self.mini_command("toggle", None),
                PopupKey::Left => self.mini_command("prev", None),
                PopupKey::Right => self.mini_command("next", None),
                PopupKey::Char(ref s) if s.eq_ignore_ascii_case("q") => {
                    self.toggle_mini_panel(MiniPanel::Queue)
                }
                PopupKey::Char(ref s) if s.eq_ignore_ascii_case("l") => {
                    self.toggle_mini_panel(MiniPanel::Playlists)
                }
                PopupKey::Char(ref s) if s.eq_ignore_ascii_case("p") => {
                    self.toggle_mini_panel(MiniPanel::Pipeline)
                }
                PopupKey::Char(ref s) if s.eq_ignore_ascii_case("a") => {
                    self.mini_request("autoplay-set", "toggle", None, Vec::new(), 0)
                }
                PopupKey::Tab if self.mini_panel == MiniPanel::Pipeline => {
                    self.mini_pipeline_stage = (self.mini_pipeline_stage + 1) % 5;
                }
                PopupKey::Up => {
                    if self.mini_panel == MiniPanel::Pipeline {
                        self.mini_pipeline_stage = self.mini_pipeline_stage.saturating_sub(1);
                    } else {
                        let volume = self
                            .status
                            .as_ref()
                            .map(|status| status.volume)
                            .unwrap_or(100.0);
                        self.mini_command("mpris-volume", Some((volume + 5.0).min(130.0)));
                    }
                }
                PopupKey::Down => {
                    if self.mini_panel == MiniPanel::Pipeline {
                        self.mini_pipeline_stage = (self.mini_pipeline_stage + 1).min(4);
                    } else {
                        let volume = self
                            .status
                            .as_ref()
                            .map(|status| status.volume)
                            .unwrap_or(100.0);
                        self.mini_command("mpris-volume", Some((volume - 5.0).max(0.0)));
                    }
                }
                PopupKey::Char(ref s) if matches!(s.as_str(), "1" | "2" | "3" | "4" | "5") => {
                    self.mini_panel = MiniPanel::Pipeline;
                    self.mini_pipeline_stage = s.as_bytes()[0].saturating_sub(b'1') as usize;
                }
                _ => return false,
            }
            return true;
        }
        if self.command_palette {
            return self.handle_command_key(&key, mods);
        }
        match key {
            PopupKey::Escape => {
                if self.has_update_strip() {
                    self.dismiss_update_strip();
                    return true;
                }
                self.exit = true;
                false
            }
            PopupKey::Enter if mods.ctrl && self.has_update_strip() => {
                if self
                    .update_state
                    .as_ref()
                    .is_some_and(|s| s.ready_exe.is_some())
                {
                    if let Err(err) = self.restart_after_update() {
                        self.message = err;
                        if let Some(st) = self.update_state.as_mut() {
                            st.error = Some(self.message.clone());
                        }
                    }
                } else {
                    self.start_inline_update();
                }
                true
            }
            PopupKey::Tab => {
                if let Some(suffix) = self.ghost_suffix() {
                    self.query.push_str(&suffix);
                    self.results.clear();
                    self.covers.clear();
                    self.searched_query.clear();
                    self.selected = 0;
                    self.search_scroll.reset();
                    return true;
                }
                false
            }
            PopupKey::Enter => {
                self.submit(mods, flush_wait);
                true
            }
            PopupKey::BackSpace => {
                self.query.pop();
                self.reset_home_view();
                true
            }
            PopupKey::Up => {
                let count = self.visible_search_count();
                if count > 0 {
                    self.selected = self.selected.saturating_sub(1);
                    self.adjust_search_scroll();
                    return true;
                }
                false
            }
            PopupKey::Down => {
                let count = self.visible_search_count();
                if count > 0 {
                    self.selected = (self.selected + 1).min(count - 1);
                    self.adjust_search_scroll();
                    return true;
                }
                false
            }
            PopupKey::Char(ref ch) if mods.ctrl && ch.eq_ignore_ascii_case("a") => {
                self.query.clear();
                self.reset_home_view();
                true
            }
            PopupKey::Char(ref ch) if mods.ctrl && ch.eq_ignore_ascii_case("m") => {
                if let Err(error) = spawn_mini() {
                    self.message = error;
                    true
                } else {
                    self.exit = true;
                    false
                }
            }
            PopupKey::Space if !mods.ctrl && !mods.alt => {
                self.query.push(' ');
                self.results.clear();
                self.covers.clear();
                self.searched_query.clear();
                self.selected = 0;
                self.search_scroll.reset();
                self.message.clear();
                true
            }
            PopupKey::Char(ref text)
                if !mods.ctrl && !mods.alt && !text.chars().any(char::is_control) =>
            {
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
                    self.query.push_str(text);
                    self.results.clear();
                    self.covers.clear();
                    self.searched_query.clear();
                    self.selected = 0;
                    self.search_scroll.reset();
                    self.message.clear();
                }
                true
            }
            _ => false,
        }
    }

    pub fn handle_left_down(
        &mut self,
        x: f64,
        y: f64,
        mods: KeyMods,
        flush_wait: &mut dyn FnMut(&mut PopupCore),
    ) -> bool {
        if self.mode == PopupMode::Mini {
            self.click_mini(mini_base_coord(x), mini_base_coord(y));
            return true;
        }
        if self.command_palette {
            self.click_palette(y);
            return true;
        }
        if self.has_update_strip() {
            if let Some(hit) = update_strip_hit(WIDTH, x, y, 1 + INPUT_HEIGHT) {
                match hit {
                    StripHit::Dismiss => self.dismiss_update_strip(),
                    StripHit::Action => {
                        if self
                            .update_state
                            .as_ref()
                            .is_some_and(|s| s.ready_exe.is_some())
                        {
                            if let Err(err) = self.restart_after_update() {
                                self.message = err;
                                if let Some(st) = self.update_state.as_mut() {
                                    st.error = Some(self.message.clone());
                                }
                            }
                        } else {
                            self.start_inline_update();
                        }
                    }
                }
                return true;
            }
        }
        let total = self.visible_search_count();
        let list_top = self.search_list_top();
        if let Some(index) = search_result_at(
            WIDTH,
            x,
            y,
            list_top,
            VISIBLE_ROWS,
            self.search_scroll.current,
            total,
        ) {
            self.selected = index;
            self.submit(mods, flush_wait);
            return true;
        }
        false
    }

    pub fn handle_mouse_move(&mut self, x: f64, y: f64) -> bool {
        if self.drag_target.is_some() {
            return self.update_mini_drag(mini_base_coord(x), false);
        }
        if self.mode == PopupMode::Mini {
            let bx = mini_base_coord(x);
            let by = mini_base_coord(y);
            let hover = mini_button_at(MINI_WIDTH as i32, bx, by);
            let (hover_row, hover_plus) = if self.mini_panel == MiniPanel::Playlists
                && by >= f64::from(MINI_QUEUE_START)
            {
                let total_lists = self.mini_playlist_rows_len();
                let visible_lists = total_lists.clamp(1, MINI_MAX_PLAYLIST_ROWS);
                let list_bottom =
                    f64::from(MINI_QUEUE_START + visible_lists as u32 * MINI_QUEUE_ROW_HEIGHT);
                if by >= list_bottom && by < list_bottom + f64::from(MINI_QUEUE_ROW_HEIGHT) {
                    (Some(total_lists), false)
                } else if total_lists > 0 && by < list_bottom {
                    let row = ((by - f64::from(MINI_QUEUE_START)
                        + self.mini_playlist_scroll.current.max(0.0))
                        / f64::from(MINI_QUEUE_ROW_HEIGHT)) as usize;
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
            if hover != self.mini_hover
                || hover_row != self.mini_hover_row
                || hover_plus != self.mini_hover_plus
            {
                self.mini_hover = hover;
                self.mini_hover_row = hover_row;
                self.mini_hover_plus = hover_plus;
                return true;
            }
            return false;
        }
        if !self.command_palette {
            let strip_hit = if self.has_update_strip() {
                update_strip_hit(WIDTH, x, y, 1 + INPUT_HEIGHT)
            } else {
                None
            };
            let list_top = self.search_list_top();
            let hover_row = search_result_at(
                WIDTH,
                x,
                y,
                list_top,
                VISIBLE_ROWS,
                self.search_scroll.current,
                self.visible_search_count(),
            );
            if strip_hit != self.search_strip_hover || hover_row != self.search_hover_row {
                self.search_strip_hover = strip_hit;
                self.search_hover_row = hover_row;
                return true;
            }
        }
        false
    }

    pub fn handle_left_up(&mut self, x: f64) -> bool {
        if self.drag_target.is_some() {
            return self.update_mini_drag(mini_base_coord(x), true);
        }
        false
    }

    pub fn handle_mouse_leave(&mut self) -> bool {
        self.mini_hover.take().is_some()
            || self.mini_hover_row.take().is_some()
            || std::mem::take(&mut self.mini_hover_plus)
            || self.search_hover_row.take().is_some()
            || self.search_strip_hover.take().is_some()
    }

    pub fn handle_scroll(&mut self, absolute: f64, discrete: i32) -> bool {
        let row_h = if self.mode == PopupMode::Mini {
            MINI_QUEUE_ROW_HEIGHT
        } else if self.command_palette {
            COMMAND_ROW_HEIGHT
        } else {
            SONG_ROW_HEIGHT
        };
        let Some((delta_px, immediate)) = scroll_delta_for_wheel(absolute, discrete, row_h) else {
            return false;
        };
        if self.mode == PopupMode::Mini {
            if self.mini_panel == MiniPanel::Playlists {
                let max_px = ScrollState::max_px(
                    self.mini_playlist_rows_len(),
                    MINI_MAX_PLAYLIST_ROWS,
                    MINI_QUEUE_ROW_HEIGHT,
                );
                self.mini_playlist_scroll
                    .scroll_by(delta_px, max_px, immediate);
                return true;
            } else if self.mini_panel == MiniPanel::Queue {
                let q_len = self.status.as_ref().map(|s| s.up_next.len()).unwrap_or(0);
                let max_px = ScrollState::max_px(q_len, MINI_MAX_QUEUE_ROWS, MINI_QUEUE_ROW_HEIGHT);
                self.mini_queue_scroll
                    .scroll_by(delta_px, max_px, immediate);
                return true;
            }
            return false;
        }
        if !self.command_palette {
            let max_px =
                ScrollState::max_px(self.visible_search_count(), VISIBLE_ROWS, SONG_ROW_HEIGHT);
            self.search_scroll.scroll_by(delta_px, max_px, immediate);
            return true;
        }
        let total = if self.palette_view == PaletteView::Commands {
            self.matching_commands().len()
        } else {
            self.matching_rows().len()
        };
        let max_px = ScrollState::max_px(total, VISIBLE_ROWS, COMMAND_ROW_HEIGHT);
        self.command_scroll.scroll_by(delta_px, max_px, immediate);
        true
    }
}

#[derive(Clone, Copy)]
struct FrameMetrics {
    buffer_width: u32,
    buffer_height: u32,
    logical_width: u32,
    logical_height: u32,
    scale_120: u32,
}

impl FrameMetrics {
    fn scale(self) -> f32 {
        self.scale_120.max(1) as f32 / 120.0
    }

    fn px(self, value: i32) -> i32 {
        (value as f32 * self.scale()).round() as i32
    }
}

struct ScrollbarTrack {
    right_edge_px: i32,
    top_px: i32,
    track_h_px: i32,
    total: usize,
    visible: usize,
    row_h: u32,
    scroll_px: f64,
}

fn draw_field_hints(
    cv: &mut Canvas<'_>,
    mono_font: &Font,
    theme: &Theme,
    right_edge_px: i32,
    field_top_px: i32,
    scale: f32,
    hints: &[(&str, &str)],
) -> i32 {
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
        if idx + 1 < hints.len() {
            total_w += item_gap;
        }
    }
    let start_x = right_edge_px - total_w;
    let rule_x = start_x - px(14);
    cv.fill_rect(
        rule_x,
        field_top_px + px(15),
        px(1).max(1),
        px(16),
        theme.border_strong,
    );

    let mut x = start_x;
    for (idx, &(key, label)) in hints.iter().enumerate() {
        let (kw, lw) = widths[idx];
        cv.draw_text(mono_font, key, (x, baseline), size, theme.text_dim, kw + 4);
        cv.draw_text(
            mono_font,
            label,
            (x + kw + key_gap, baseline),
            size,
            theme.text_muted,
            lw + 4,
        );
        x += kw + key_gap + lw + item_gap;
    }
    rule_x
}

fn draw_scrollbar(
    cv: &mut Canvas<'_>,
    track: ScrollbarTrack,
    theme: &Theme,
    scale: f32,
    thumb_color: ui::Color,
) {
    if track.total <= track.visible || track.track_h_px <= 16 {
        return;
    }
    let px = |value: i32| (value as f32 * scale).round() as i32;
    let bar_w = px(2).max(2);
    let bar_x = track.right_edge_px - px(6);
    let inset_top = track.top_px + px(6);
    let inset_h = track.track_h_px - px(12);
    cv.fill_rounded(bar_x, inset_top, bar_w, inset_h, 1, theme.border);
    let thumb_h = ((inset_h as f64 * track.visible as f64 / track.total as f64).round() as i32)
        .max(px(16))
        .min(inset_h);
    let max_px = ScrollState::max_px(track.total, track.visible, track.row_h);
    let ratio = if max_px <= 0.0 {
        0.0
    } else {
        (track.scroll_px / max_px).clamp(0.0, 1.0)
    };
    let thumb_y = inset_top + ((inset_h - thumb_h) as f64 * ratio).round() as i32;
    cv.fill_rounded(bar_x, thumb_y, bar_w, thumb_h, 1, thumb_color);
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

fn render(
    cv: &mut Canvas<'_>,
    frame: FrameMetrics,
    ui_font: &Font,
    mono_font: &Font,
    theme: &Theme,
    app: SearchRender<'_>,
) {
    let SearchRender {
        query,
        ghost,
        tracks,
        selected,
        scroll_px,
        hover_row,
        strip_hover,
        message,
        available_update,
        update_state,
        cover_bg,
    } = app;
    let width = frame.buffer_width as usize;
    let scale = frame.scale();
    let px = |value: i32| frame.px(value);
    let bw = px(1).max(1);
    let logical_width = frame.logical_width;
    let _ = frame.logical_height;

    cv.draw_panel_frame(px(POPUP_RADIUS), bw, theme, cover_bg);

    let hints: &[(&str, &str)] = &[
        ("tab", "accept"),
        ("enter", "play"),
        ("/", "commands"),
        ("esc", "close"),
    ];
    let rule_x = draw_field_hints(
        cv,
        mono_font,
        theme,
        px(logical_width as i32 - 12),
        px(1),
        scale,
        hints,
    );
    let field_max_w = (rule_x - px(24)).max(px(40));
    let query_size = 14.0 * scale;
    let baseline = px(29);
    let caret_w = (1.5 * scale).ceil().max(1.0) as i32;
    if query.is_empty() {
        cv.fill_rect(px(12), px(16), caret_w, px(16), theme.accent);
        cv.draw_text(
            ui_font,
            "Search songs",
            (px(12) + caret_w + px(1), baseline),
            query_size,
            theme.text_muted,
            field_max_w - caret_w - px(2),
        );
    } else {
        let q_w = text_width(ui_font, query, query_size).ceil() as i32;
        cv.draw_text(
            ui_font,
            query,
            (px(12), baseline),
            query_size,
            theme.text,
            field_max_w,
        );
        if q_w < field_max_w - px(6) {
            let caret_x = px(12) + q_w + px(2);
            cv.fill_rect(caret_x, px(16), caret_w, px(16), theme.accent);
            if let Some(suffix) = ghost {
                let ghost_x = caret_x + caret_w + px(1);
                let ghost_budget = field_max_w - (ghost_x - px(12));
                if ghost_budget > px(8) {
                    cv.draw_text(
                        ui_font,
                        suffix,
                        (ghost_x, baseline),
                        query_size,
                        theme.ghost_text(),
                        ghost_budget,
                    );
                }
            }
        }
    }

    let mut cur_y = 1 + INPUT_HEIGHT as i32;
    let show_strip = update_state.is_some() || available_update.is_some();
    if show_strip {
        cv.fill_rect(
            bw,
            px(cur_y),
            px(logical_width as i32) - bw * 2,
            bw,
            theme.border,
        );
        let strip_base = px(cur_y + 20);
        let ready = update_state.and_then(|s| s.ready_exe.as_ref()).is_some();
        let err_msg = update_state.and_then(|s| s.error.as_deref());
        let downloading =
            update_state.is_some_and(|s| !ready && err_msg.is_none() && !s.up_to_date);
        if let Some(err) = err_msg {
            cv.draw_text_ellipsis(
                ui_font,
                err,
                (px(12), strip_base),
                11.5 * scale,
                theme.error,
                px(logical_width as i32 - 60),
            );
        } else if ready {
            let tag = update_state.map(|s| s.ready_tag.as_str()).unwrap_or("");
            let prefix = "Updated to";
            cv.draw_text(
                ui_font,
                prefix,
                (px(12), strip_base),
                12.0 * scale,
                theme.text_dim,
                px(80),
            );
            let pw = text_width(ui_font, prefix, 12.0 * scale).ceil() as i32;
            cv.draw_text(
                mono_font,
                tag,
                (px(12) + pw + px(8), strip_base),
                11.0 * scale,
                theme.text,
                px(80),
            );
            let tw = text_width(mono_font, tag, 11.0 * scale).ceil() as i32;
            let dot_x = px(12) + pw + px(8) + tw + px(8);
            cv.draw_text(
                ui_font,
                "·",
                (dot_x, strip_base),
                12.0 * scale,
                theme.text_muted,
                px(12),
            );
            cv.draw_text(
                ui_font,
                "restart to apply",
                (dot_x + px(14), strip_base),
                12.0 * scale,
                theme.text_dim,
                px(140),
            );
        } else if downloading {
            let st = update_state.unwrap();
            let pct = st
                .total
                .filter(|t| *t > 0)
                .map(|t| format!(" · {:.0}%", (st.downloaded as f64 / t as f64) * 100.0))
                .unwrap_or_default();
            let line = format!("{}{pct}", st.stage);
            cv.draw_text_ellipsis(
                ui_font,
                &line,
                (px(12), strip_base),
                12.0 * scale,
                theme.text_dim,
                px(logical_width as i32 - 60),
            );
        } else if let Some(info) = available_update {
            let prefix = "Update available";
            cv.draw_text(
                ui_font,
                prefix,
                (px(12), strip_base),
                12.0 * scale,
                theme.text_dim,
                px(120),
            );
            let pw = text_width(ui_font, prefix, 12.0 * scale).ceil() as i32;
            let dot_x = px(12) + pw + px(8);
            cv.draw_text(
                ui_font,
                "·",
                (dot_x, strip_base),
                12.0 * scale,
                theme.text_muted,
                px(12),
            );
            cv.draw_text(
                mono_font,
                &info.tag,
                (dot_x + px(14), strip_base),
                11.0 * scale,
                theme.text,
                px(80),
            );
        }

        let x_box_x = px(logical_width as i32 - 28);
        cv.draw_icon(
            x_box_x + px(3),
            px(cur_y + 11),
            px(10),
            Icon::Close,
            theme.text_dim,
        );
        if !downloading && err_msg.is_none() {
            let act_label = if ready { "restart" } else { "install" };
            let key_label = "ctrl+↵";
            let kw = text_width(mono_font, key_label, 10.0 * scale).ceil() as i32;
            let aw = text_width(mono_font, act_label, 10.0 * scale).ceil() as i32;
            let cluster_w = kw + px(5) + aw + px(12);
            let cluster_x = x_box_x - px(10) - cluster_w;
            let hovered = strip_hover == Some(StripHit::Action);
            if hovered {
                cv.fill_rounded(
                    cluster_x,
                    px(cur_y + 6),
                    cluster_w,
                    px(20),
                    px(4),
                    theme.hover,
                );
            }
            let k_col = if hovered { theme.text } else { theme.text_dim };
            let l_col = if hovered {
                theme.text
            } else {
                theme.text_muted
            };
            cv.draw_text(
                mono_font,
                key_label,
                (cluster_x + px(6), px(cur_y + 19)),
                10.0 * scale,
                k_col,
                kw + 4,
            );
            cv.draw_text(
                mono_font,
                act_label,
                (cluster_x + px(6) + kw + px(5), px(cur_y + 19)),
                10.0 * scale,
                l_col,
                aw + 4,
            );
        }
        cur_y += STRIP_HEIGHT as i32;
    }

    if tracks.is_empty() {
        if !message.is_empty() && message != "Type a song, artist, or album" {
            cv.fill_rect(
                bw,
                px(cur_y),
                px(logical_width as i32) - bw * 2,
                bw,
                theme.border,
            );
            let lower = message.to_ascii_lowercase();
            let color = if lower.contains("error")
                || lower.contains("failed")
                || lower.contains("offline")
                || lower.contains("no results")
            {
                theme.error
            } else {
                theme.text_dim
            };
            cv.draw_text_ellipsis(
                ui_font,
                message,
                (px(12), px(cur_y + 20)),
                12.0 * scale,
                color,
                px(logical_width as i32 - 24),
            );
        }
        return;
    }

    cv.fill_rect(
        bw,
        px(cur_y),
        px(logical_width as i32) - bw * 2,
        bw,
        theme.border,
    );
    cur_y += 1;

    let visible_count = tracks.len().min(VISIBLE_ROWS);
    let clip_top = px(cur_y);
    let row_h_px = px(SONG_ROW_HEIGHT as i32);
    let clip_bottom = clip_top + visible_count as i32 * row_h_px;
    let scroll_scaled = (scroll_px.max(0.0) * f64::from(scale)).round() as i32;

    {
        let mut list_cv = cv.clipped(clip_top, clip_bottom);
        for (track_idx, track) in tracks.iter().enumerate() {
            let row_y_px = clip_top + track_idx as i32 * row_h_px - scroll_scaled;
            if row_y_px + row_h_px <= clip_top {
                continue;
            }
            if row_y_px >= clip_bottom {
                break;
            }
            let is_sel = track_idx == selected;
            let is_hov = hover_row == Some(track_idx);
            if is_sel {
                list_cv.fill_rect(
                    bw,
                    row_y_px,
                    px(logical_width as i32) - bw * 2,
                    row_h_px,
                    theme.selected,
                );
            } else if is_hov {
                list_cv.fill_rect(
                    bw,
                    row_y_px,
                    px(logical_width as i32) - bw * 2,
                    row_h_px,
                    theme.hover,
                );
            }

            let art_x = px(12);
            let art_y = row_y_px + px(6);
            let art_sz = px(32);
            list_cv.fill_rounded(art_x, art_y, art_sz, art_sz, px(4), theme.elevated);
            if let Some(bytes) = cached_cover(&track.thumbnail) {
                list_cv.draw_cover(
                    (art_x, art_y),
                    art_sz,
                    px(4),
                    if is_sel { 255 } else { 230 },
                    &bytes,
                );
            } else {
                list_cv.draw_text(
                    mono_font,
                    &initials(&track.title),
                    (art_x + px(4), art_y + px(21)),
                    10.0 * scale,
                    theme.text_muted,
                    px(24),
                );
            }
            list_cv.stroke_rounded((art_x, art_y, art_sz, art_sz), px(4), bw, theme.border);

            let dur_str = track.display_duration();
            let dur_w = text_width(mono_font, &dur_str, 11.0 * scale).ceil() as i32;
            let dur_x = px(logical_width as i32 - 16) - dur_w;
            list_cv.draw_text(
                mono_font,
                &dur_str,
                (dur_x, row_y_px + px(26)),
                11.0 * scale,
                if is_sel {
                    theme.text_dim
                } else {
                    theme.text_muted
                },
                dur_w + 4,
            );

            let meta_x = px(12 + 32 + 10);
            let meta_max_x = dur_x - px(14);
            let baseline = row_y_px + px(27);
            let t_col = if is_sel { theme.text } else { theme.text_dim };
            let a_col = if is_sel {
                theme.text_dim
            } else {
                theme.text_muted
            };
            let mut cursor_x = meta_x;
            let title_budget = px(230).min((meta_max_x - cursor_x).max(0));
            let title_w = text_width(ui_font, &track.title, 14.0 * scale).ceil() as i32;
            list_cv.draw_text_ellipsis(
                ui_font,
                &track.title,
                (cursor_x, baseline),
                14.0 * scale,
                t_col,
                title_budget,
            );
            cursor_x += title_w.min(title_budget);

            if !track.artist.is_empty() && cursor_x + px(24) < meta_max_x {
                list_cv.draw_text(
                    ui_font,
                    "·",
                    (cursor_x + px(6), baseline),
                    12.0 * scale,
                    theme.border_strong,
                    px(12),
                );
                cursor_x += px(14);
                let artist_budget = (meta_max_x - cursor_x).max(0);
                let artist_w = text_width(ui_font, &track.artist, 12.0 * scale).ceil() as i32;
                list_cv.draw_text_ellipsis(
                    ui_font,
                    &track.artist,
                    (cursor_x, baseline),
                    12.0 * scale,
                    a_col,
                    artist_budget,
                );
                cursor_x += artist_w.min(artist_budget);
            }

            if !track.album.is_empty() && cursor_x + px(30) < meta_max_x {
                list_cv.draw_text(
                    ui_font,
                    "·",
                    (cursor_x + px(6), baseline),
                    12.0 * scale,
                    theme.border_strong,
                    px(12),
                );
                cursor_x += px(14);
                let album_budget = (meta_max_x - cursor_x).max(0);
                list_cv.draw_text_ellipsis(
                    ui_font,
                    &track.album,
                    (cursor_x, baseline),
                    12.0 * scale,
                    theme.text_muted,
                    album_budget,
                );
            }
        }
    }

    draw_scrollbar(
        cv,
        ScrollbarTrack {
            right_edge_px: px(logical_width as i32),
            top_px: clip_top,
            track_h_px: clip_bottom - clip_top,
            total: tracks.len(),
            visible: VISIBLE_ROWS,
            row_h: SONG_ROW_HEIGHT,
            scroll_px,
        },
        theme,
        scale,
        theme.text_muted,
    );

    if tracks.len() > VISIBLE_ROWS {
        let foot_y = cur_y + VISIBLE_ROWS as i32 * SONG_ROW_HEIGHT as i32;
        cv.fill_rect(
            bw,
            px(foot_y),
            px(logical_width as i32) - bw * 2,
            bw,
            theme.border,
        );
        let first_visible = (scroll_px.max(0.0) / f64::from(SONG_ROW_HEIGHT)).round() as usize;
        let remaining = tracks.len().saturating_sub(first_visible + VISIBLE_ROWS);
        let label = if remaining > 0 {
            format!("{remaining} more")
        } else {
            format!("{} total", tracks.len())
        };
        let lw = text_width(mono_font, &label, 10.0 * scale).ceil() as i32;
        cv.draw_text(
            mono_font,
            &label,
            ((width as i32 - lw) / 2, px(foot_y + 17)),
            10.0 * scale,
            theme.text_muted,
            lw + 4,
        );
    }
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

fn render_commands(
    cv: &mut Canvas<'_>,
    frame: FrameMetrics,
    theme: &Theme,
    app: PaletteRender<'_>,
) {
    let PaletteRender {
        ui_font,
        mono_font,
        query,
        selected,
        scroll_px,
        message,
        settings,
        ..
    } = app;
    let eq_preset = settings.preset_index();
    let scale = frame.scale();
    let px = |value: i32| frame.px(value);
    let bw = px(1).max(1);
    let logical_width = frame.logical_width;
    let logical_height = frame.logical_height;
    let _ = frame.buffer_height;
    let _ = frame.buffer_width;

    cv.draw_panel_frame(px(POPUP_RADIUS), bw, theme, app.cover);

    let hints: &[(&str, &str)] = if app.input.is_some() {
        &[("enter", "save"), ("ctrl+v", "paste"), ("esc", "cancel")]
    } else if app.view == PaletteView::Eq {
        &[
            ("←→", "preset"),
            ("tab", "band"),
            ("↑↓", "gain"),
            ("esc", "back"),
        ]
    } else if app.view == PaletteView::Update {
        if app
            .update_state
            .as_ref()
            .is_some_and(|s| s.ready_exe.is_some())
        {
            &[("enter", "restart"), ("esc", "later")]
        } else {
            &[("esc", "back")]
        }
    } else if app.view == PaletteView::Commands {
        &[("enter", "open"), ("esc", "close")]
    } else {
        &[("enter", "open"), ("/", "filter"), ("esc", "back")]
    };
    let rule_x = draw_field_hints(
        cv,
        mono_font,
        theme,
        px(logical_width as i32 - 12),
        px(1),
        scale,
        hints,
    );
    let field_max_w = (rule_x - px(24)).max(px(40));

    let title = if let Some(input) = app.input {
        input.field.title().into()
    } else if let Some(filter) = app.filter {
        let scope = app
            .view
            .title()
            .unwrap_or_default()
            .split(' ')
            .next()
            .unwrap_or_default();
        format!("{scope} › /{}", filter.trim_start_matches('/'))
    } else if app.view == PaletteView::Eq {
        "/eq · Equalizer".into()
    } else if let Some(title) = app.view.title() {
        title.into()
    } else {
        palette_input_label(query)
    };
    cv.draw_text_ellipsis(
        mono_font,
        &title,
        (px(12), px(29)),
        14.0 * scale,
        theme.text,
        field_max_w,
    );
    let tw = text_width(mono_font, &title, 14.0 * scale).ceil() as i32;
    if tw + px(4) < field_max_w {
        cv.fill_rect(
            px(12) + tw + px(2),
            px(16),
            (1.5 * scale).ceil().max(1.0) as i32,
            px(16),
            theme.accent,
        );
    }

    let body_top = 1 + INPUT_HEIGHT as i32;
    cv.fill_rect(
        bw,
        px(body_top),
        px(logical_width as i32) - bw * 2,
        bw,
        theme.border,
    );
    let rows_top = body_top + 1;

    if let Some(input) = app.input {
        let field_y = rows_top + 12;
        cv.fill_rounded(
            px(12),
            px(field_y),
            px(logical_width as i32 - 24),
            px(34),
            px(6),
            theme.selected,
        );
        cv.stroke_rounded(
            (px(12), px(field_y), px(logical_width as i32 - 24), px(34)),
            px(6),
            bw,
            theme.border_strong,
        );
        let color = if input.value.is_empty() {
            theme.text_muted
        } else {
            theme.text
        };
        cv.draw_text_ellipsis(
            mono_font,
            &input.display(),
            (px(22), px(field_y + 21)),
            12.0 * scale,
            color,
            px(logical_width as i32 - 44),
        );
    } else if app.view == PaletteView::Update {
        if let Some(state) = app.update_state {
            let stage_color = if state.error.is_some() {
                theme.error
            } else {
                theme.text
            };
            cv.draw_text_ellipsis(
                ui_font,
                &state.stage,
                (px(14), px(rows_top + 28)),
                13.0 * scale,
                stage_color,
                px(logical_width as i32 - 28),
            );
            let bar_x = px(14);
            let bar_y = px(rows_top + 44);
            let bar_w = px(logical_width as i32 - 28);
            let bar_h = px(6).max(3);
            cv.fill_rounded(bar_x, bar_y, bar_w, bar_h, px(3), theme.border_strong);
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
                cv.fill_rounded(
                    bar_x,
                    bar_y,
                    fill_w.min(bar_w),
                    bar_h,
                    px(3),
                    if state.error.is_some() {
                        theme.error
                    } else {
                        theme.accent
                    },
                );
            }
            let detail = if state.ready_exe.is_some() {
                format!(
                    "BitBar {} ready · Press Enter to restart BitBar & daemon",
                    state.ready_tag
                )
            } else if let Some(err) = state.error.as_deref() {
                err.to_owned()
            } else if state.up_to_date {
                "You are already on the latest release".into()
            } else if let Some(total) = state.total.filter(|t| *t > 0) {
                let pct = ((state.downloaded as f64 / total as f64) * 100.0)
                    .round()
                    .clamp(0.0, 100.0);
                format!(
                    "{} / {} · {pct:.0}%",
                    format_mb(state.downloaded),
                    format_mb(total)
                )
            } else if state.downloaded > 0 {
                format!("Downloaded {}", format_mb(state.downloaded))
            } else {
                format!("Current version: v{}", updater::current_version())
            };
            cv.draw_text_ellipsis(
                mono_font,
                &detail,
                (px(14), px(rows_top + 78)),
                10.5 * scale,
                if state.ready_exe.is_some() {
                    theme.accent
                } else if state.error.is_some() {
                    theme.error
                } else {
                    theme.text_dim
                },
                px(logical_width as i32 - 28),
            );
        }
    } else if app.view.title().is_some() {
        let matches = palette::matching_rows(app.items, app.filter);
        let visible_count = matches.len().min(VISIBLE_ROWS);
        let clip_top = px(rows_top);
        let row_h_px = px(COMMAND_ROW_HEIGHT as i32);
        let clip_bottom = clip_top + visible_count as i32 * row_h_px;
        let scroll_scaled = (scroll_px.max(0.0) * f64::from(scale)).round() as i32;
        {
            let mut list_cv = cv.clipped(clip_top, clip_bottom);
            for (item_pos, &index) in matches.iter().enumerate() {
                let row_y_px = clip_top + item_pos as i32 * row_h_px - scroll_scaled;
                if row_y_px + row_h_px <= clip_top {
                    continue;
                }
                if row_y_px >= clip_bottom {
                    break;
                }
                let item = &app.items[index];
                let active = item_pos == selected;
                if active {
                    list_cv.fill_rect(
                        bw,
                        row_y_px,
                        px(logical_width as i32) - bw * 2,
                        row_h_px,
                        theme.selected,
                    );
                }
                list_cv.draw_text_ellipsis(
                    mono_font,
                    &item.label,
                    (px(54), row_y_px + px(27)),
                    13.0 * scale,
                    if active { theme.text } else { theme.text_dim },
                    px(290),
                );
                let val_w = text_width(mono_font, &item.detail, 11.5 * scale).ceil() as i32;
                list_cv.draw_text(
                    mono_font,
                    &item.detail,
                    (px(logical_width as i32 - 16) - val_w, row_y_px + px(27)),
                    11.5 * scale,
                    if active {
                        theme.text_dim
                    } else {
                        theme.text_muted
                    },
                    val_w + 4,
                );
            }
        }
        draw_scrollbar(
            cv,
            ScrollbarTrack {
                right_edge_px: px(logical_width as i32),
                top_px: clip_top,
                track_h_px: clip_bottom - clip_top,
                total: matches.len(),
                visible: VISIBLE_ROWS,
                row_h: COMMAND_ROW_HEIGHT,
                scroll_px,
            },
            theme,
            scale,
            theme.text_muted,
        );
        if matches.is_empty() {
            cv.draw_text(
                ui_font,
                "No actions match",
                (px(54), px(rows_top + 27)),
                13.0 * scale,
                theme.text_dim,
                px(logical_width as i32 - 68),
            );
        }
    } else {
        let matches = match app.view {
            PaletteView::Commands => filtered_commands(query),
            PaletteView::Eq => filtered_commands("eq"),
            _ => Vec::new(),
        };
        if matches.is_empty() && app.view == PaletteView::Commands {
            cv.draw_text(
                ui_font,
                "No commands match",
                (px(54), px(rows_top + 27)),
                13.0 * scale,
                theme.text_dim,
                px(logical_width as i32 - 68),
            );
        }
        let visible_count = matches.len().min(VISIBLE_ROWS);
        let clip_top = px(rows_top);
        let row_h_px = px(COMMAND_ROW_HEIGHT as i32);
        let clip_bottom = clip_top + visible_count as i32 * row_h_px;
        let scroll_scaled = (scroll_px.max(0.0) * f64::from(scale)).round() as i32;
        {
            let mut list_cv = cv.clipped(clip_top, clip_bottom);
            for (item_pos, &command_index) in matches.iter().enumerate() {
                let row_y_px = clip_top + item_pos as i32 * row_h_px - scroll_scaled;
                if row_y_px + row_h_px <= clip_top {
                    continue;
                }
                if row_y_px >= clip_bottom {
                    break;
                }
                let command = COMMANDS[command_index];
                let active = item_pos == selected || app.view == PaletteView::Eq;
                if active {
                    list_cv.fill_rect(
                        bw,
                        row_y_px,
                        px(logical_width as i32) - bw * 2,
                        row_h_px,
                        theme.selected,
                    );
                }
                list_cv.draw_text(
                    mono_font,
                    command.name,
                    (px(54), row_y_px + px(27)),
                    14.0 * scale,
                    if active { theme.text } else { theme.text_dim },
                    px(110),
                );
                let cmd_w = text_width(mono_font, command.name, 14.0 * scale).ceil() as i32;
                let dynamic_badge;
                let (badge, badge_accent) = match command.name {
                    "/theme" => (settings.theme.as_str(), false),
                    "/quality" => (settings.quality.as_str(), false),
                    "/eq" => (settings.preset_label(), false),
                    "/scrobble" => {
                        let st = scrobble::status();
                        if st.enabled && st.configured {
                            ("on", true)
                        } else if st.configured {
                            ("paused", false)
                        } else {
                            ("off", false)
                        }
                    }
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
                let val_w = text_width(mono_font, badge, 12.0 * scale).ceil() as i32;
                let val_x = px(logical_width as i32 - 16) - val_w;
                let desc_x = px(54) + cmd_w + px(12);
                list_cv.draw_text_ellipsis(
                    ui_font,
                    command.description,
                    (desc_x, row_y_px + px(27)),
                    12.0 * scale,
                    if active {
                        theme.text_dim
                    } else {
                        theme.text_muted
                    },
                    (val_x - px(16) - desc_x).max(0),
                );
                let val_col = if badge_accent {
                    theme.accent
                } else if active {
                    theme.text_dim
                } else {
                    theme.text_muted
                };
                list_cv.draw_text(
                    mono_font,
                    badge,
                    (val_x, row_y_px + px(27)),
                    12.0 * scale,
                    val_col,
                    val_w + 4,
                );
            }
        }
        draw_scrollbar(
            cv,
            ScrollbarTrack {
                right_edge_px: px(logical_width as i32),
                top_px: clip_top,
                track_h_px: clip_bottom - clip_top,
                total: matches.len(),
                visible: VISIBLE_ROWS,
                row_h: COMMAND_ROW_HEIGHT,
                scroll_px,
            },
            theme,
            scale,
            theme.text_muted,
        );
    }

    if app.view == PaletteView::Eq {
        let x = 14;
        let y = rows_top + COMMAND_ROW_HEIGHT as i32 + 6;
        let w = logical_width as i32 - 28;
        let h = 114;
        cv.fill_rounded(px(x), px(y), px(w), px(h), px(6), theme.elevated);
        cv.stroke_rounded((px(x), px(y), px(w), px(h)), px(6), bw, theme.border_strong);
        for (index, preset) in settings::EQ_PRESET_LABELS.iter().enumerate() {
            let tab_width = (w - 14) / 4;
            let tab_x = x + 7 + index as i32 * tab_width;
            if index == eq_preset {
                cv.fill_rounded(
                    px(tab_x),
                    px(y + 6),
                    px(tab_width - 3),
                    px(18),
                    px(4),
                    theme.selected,
                );
            }
            let text_x =
                px(tab_x + tab_width / 2) - text_width(mono_font, preset, 8.5 * scale) as i32 / 2;
            cv.draw_text(
                mono_font,
                preset,
                (text_x, px(y + 18)),
                8.5 * scale,
                if index == eq_preset {
                    theme.text
                } else {
                    theme.text_dim
                },
                px(tab_width - 8),
            );
        }
        for (band, label) in settings::EQ_LABELS.iter().enumerate() {
            let bx = x + 8 + (band as i32 * 2 + 1) * (w - 16) / 10;
            let track_top = y + 34;
            let track_bottom = y + 88;
            cv.fill_rect(
                px(bx),
                px(track_top),
                px(2),
                px(track_bottom - track_top),
                theme.border_strong,
            );
            let gain = i32::from(settings.eq_gains[band]);
            let knob_y = track_top + 3 + (12 - gain) * (track_bottom - track_top - 6) / 24;
            let color = if app.eq_band == Some(band) {
                theme.accent
            } else {
                theme.text
            };
            cv.fill_rounded(px(bx - 3), px(knob_y - 3), px(8), px(8), px(4), color);
            cv.draw_text(
                mono_font,
                label,
                (px(bx - 12), px(y + 104)),
                7.5 * scale,
                color,
                px(28),
            );
        }
    }

    if !message.is_empty() && app.view != PaletteView::Update {
        let foot_y = logical_height as i32 - FOOTER_HEIGHT as i32 - 1;
        cv.fill_rect(
            bw,
            px(foot_y),
            px(logical_width as i32) - bw * 2,
            bw,
            theme.border,
        );
        let col = if message.to_ascii_lowercase().contains("unavailable")
            || message.to_ascii_lowercase().contains("error")
        {
            theme.error
        } else {
            theme.text_dim
        };
        cv.draw_text_ellipsis(
            mono_font,
            message,
            (px(12), px(foot_y + 17)),
            9.0 * scale,
            col,
            px(logical_width as i32 - 24),
        );
    }
}

pub fn command_parts(query: &str) -> (&str, &str) {
    let query = query.trim();
    query
        .split_once(char::is_whitespace)
        .map_or((query, ""), |(name, args)| (name, args.trim()))
}

pub fn palette_input_label(query: &str) -> String {
    let (command, args) = command_parts(query);
    let (action, parameters) = command_parts(args);
    if !args.is_empty()
        && !command.is_empty()
        && "login".starts_with(&command.to_ascii_lowercase())
        && !"logout".starts_with(args)
    {
        "/login [input hidden]".into()
    } else if !parameters.is_empty()
        && !command.is_empty()
        && "addons".starts_with(&command.to_ascii_lowercase())
        && action.eq_ignore_ascii_case("add")
    {
        "/addons add [input hidden]".into()
    } else if !parameters.is_empty()
        && !command.is_empty()
        && "scrobble".starts_with(&command.to_ascii_lowercase())
        && (action.eq_ignore_ascii_case("connect") || action.eq_ignore_ascii_case("login"))
    {
        format!("/scrobble {} [input hidden]", action.to_ascii_lowercase())
    } else {
        format!("/{query}")
    }
}

pub fn filtered_commands(query: &str) -> Vec<usize> {
    let (name, args) = command_parts(query);
    let name = if name.eq_ignore_ascii_case("addon") {
        "addons"
    } else {
        name
    };
    if let Some(exact) = COMMANDS
        .iter()
        .position(|command| command.name[1..].eq_ignore_ascii_case(name))
    {
        return vec![exact];
    }
    let query = if args.is_empty() { query.trim() } else { name }.to_ascii_lowercase();
    COMMANDS
        .iter()
        .enumerate()
        .filter_map(|(index, command)| {
            let name = command.name.trim_start_matches('/').to_ascii_lowercase();
            (query.is_empty()
                || name.contains(&query)
                || command.description.to_ascii_lowercase().contains(&query))
            .then_some(index)
        })
        .collect()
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
    match count {
        1 => "Mono",
        2 => "Stereo",
        _ => "Multi-ch",
    }
}

fn khz_label(hz: u32) -> String {
    if hz == 0 {
        "—".into()
    } else {
        format!("{:.1} kHz", f64::from(hz) / 1000.0)
    }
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
        let eq = if status.eq_preset.is_empty() {
            "Flat"
        } else {
            status.eq_preset.as_str()
        };
        return match stage {
            0 => (
                "TRACK INFO",
                if status.pipeline.is_empty() {
                    "Waiting for stream".into()
                } else {
                    status.pipeline.clone()
                },
            ),
            1 => ("DECODER", status.audio_backend.clone()),
            2 => ("RESAMPLER", "Pending".into()),
            3 => ("DSP", format!("Float32 · EQ {eq}")),
            _ => ("OUTPUT", "System output".into()),
        };
    };
    match stage {
        0 => (
            "TRACK INFO",
            format!(
                "{} {} · {}",
                info.format,
                info.bit_depth,
                khz_label(info.sample_rate_in)
            ),
        ),
        1 => (
            "DECODER",
            format!("{} · {}", info.decoder_name, info.decoder_format),
        ),
        2 => (
            "RESAMPLER",
            format!(
                "{} -> {} · {}",
                khz_label(info.sample_rate_in),
                khz_label(info.sample_rate_out),
                info.resampler_quality
            ),
        ),
        3 => {
            let eq = if status.eq_preset.is_empty() {
                "Flat"
            } else {
                status.eq_preset.as_str()
            };
            let exact = if bit_exact_label(status, info).starts_with("Yes") {
                "Bit-exact"
            } else {
                "Mixed"
            };
            ("DSP", format!("{} · EQ {eq} · {exact}", info.dsp_format))
        }
        _ => (
            "OUTPUT",
            format!("{} · {}", info.transport, info.device_name),
        ),
    }
}

fn pipeline_stage_pairs(
    status: Option<&daemon::Status>,
    stage: usize,
) -> Vec<(&'static str, String)> {
    let Some(status) = status else {
        return vec![("State", "Start a track to inspect signal path".into())];
    };
    let Some(info) = status.audio_pipeline.as_ref() else {
        return vec![
            ("Backend", status.audio_backend.clone()),
            (
                "Pipeline",
                if status.pipeline.is_empty() {
                    "Idle".into()
                } else {
                    status.pipeline.clone()
                },
            ),
        ];
    };
    let eq = if status.eq_preset.is_empty() {
        "Flat"
    } else {
        status.eq_preset.as_str()
    };
    let bitrate = info
        .bitrate_kbps
        .map(|k| format!("{k} kbps"))
        .unwrap_or_else(|| "—".into());
    let pcm_rate = info
        .pcm_kbps
        .map(|k| format!("{k} kbps"))
        .unwrap_or_else(|| "—".into());
    match stage {
        0 => vec![
            (
                "Source",
                if info.source.is_empty() {
                    "YouTube Music".into()
                } else {
                    info.source.clone()
                },
            ),
            ("Format", info.format.clone()),
            ("Bit Depth", info.bit_depth.clone()),
            ("Rate", khz_label(info.sample_rate_in)),
            ("Bitrate", bitrate),
            ("PCM Rate", pcm_rate),
            ("Channels", channel_label(info.channels_in).into()),
            (
                "Status",
                if status.paused {
                    "Paused".into()
                } else {
                    "Playing".into()
                },
            ),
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
            (
                "I/O Rate",
                format!(
                    "{} -> {}",
                    khz_label(info.sample_rate_in),
                    khz_label(info.sample_rate_out)
                ),
            ),
            ("Type", info.resampler_type.clone()),
            ("Quality", info.resampler_quality.clone()),
            (
                "Channels",
                format!("{}ch -> {}ch", info.channels_in, info.channels_out),
            ),
        ],
        3 => vec![
            ("PCM", info.dsp_format.clone()),
            ("Rate", khz_label(info.sample_rate_out)),
            (
                "Gain",
                if (status.volume - 100.0).abs() <= 0.5 {
                    "Off (100%)".into()
                } else {
                    format!("{:.0}%", status.volume)
                },
            ),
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
            (
                "Direct",
                if bit_exact_label(status, info).starts_with("Yes") {
                    "Passthrough".into()
                } else {
                    "Mixed Path".into()
                },
            ),
        ],
    }
}

fn draw_centered_text(
    cv: &mut Canvas<'_>,
    font: &Font,
    text: &str,
    pos: (i32, i32),
    size: f32,
    color: ui::Color,
    max_w_px: i32,
) {
    let (cx_px, baseline_px) = pos;
    let w = text_width(font, text, size).ceil() as i32;
    if w <= max_w_px {
        cv.draw_text(
            font,
            text,
            (cx_px - w / 2, baseline_px),
            size,
            color,
            max_w_px,
        );
    } else {
        cv.draw_text_ellipsis(
            font,
            text,
            (cx_px - max_w_px / 2, baseline_px),
            size,
            color,
            max_w_px,
        );
    }
}

fn render_mini(
    cv: &mut Canvas<'_>,
    frame: FrameMetrics,
    ui_font: &Font,
    mono_font: &Font,
    theme: &Theme,
    app: MiniRender<'_>,
) {
    let MiniRender {
        status,
        cover,
        disc_angle,
        drag_target,
        drag_value,
        hover,
        hover_row,
        hover_plus,
        message,
        panel,
        pipeline_stage,
        playlists,
        account_playlists,
        playlist_scroll_px,
        queue_scroll_px,
        new_playlist_input,
    } = app;
    let scale = frame.scale();
    let px = |value: i32| frame.px(value);
    let bw = px(1).max(1);
    let logical_width = frame.logical_width;
    let logical_height = frame.logical_height;

    cv.draw_panel_frame(px(MINI_RADIUS), bw, theme, cover.map(|c| c.as_slice()));

    let track = status.and_then(|s| s.track.as_ref());
    let init_lbl = initials(track.map(|t| t.title.as_str()).unwrap_or("BitBar"));
    cv.draw_disc_cover(
        DiscLayout {
            cx: px(MINI_DISC_CX),
            cy: px(MINI_DISC_CY),
            diameter: px(MINI_DISC_D),
            groove_d: px(MINI_GROOVE_D),
            hole_d: px(MINI_HOLE_D),
            angle_rad: disc_angle,
        },
        cover.map(|c| c.as_slice()),
        &init_lbl,
        mono_font,
        scale,
        theme,
    );

    let title = track.map(|t| t.title.as_str()).unwrap_or("Nothing playing");
    let artist = track
        .map(|t| t.artist.as_str())
        .unwrap_or("Open popup to search");
    let album = track
        .map(|t| {
            if t.album.is_empty() {
                "Single"
            } else {
                t.album.as_str()
            }
        })
        .unwrap_or("");
    let error = if !message.is_empty() && panel != MiniPanel::Playlists {
        Some(message)
    } else {
        status
            .filter(|s| !s.playing && !s.audio_backend_reason.is_empty())
            .map(|s| s.audio_backend_reason.as_str())
    };
    let pipeline_line = status
        .map(|s| s.pipeline.as_str())
        .filter(|p| !p.is_empty());
    let detail_line = error.or(pipeline_line).unwrap_or(album);
    let detail_color = if error.is_some() {
        theme.error
    } else if pipeline_line
        .is_some_and(|p| p.contains('…') || p.contains("flac") || p.contains("HiRes"))
    {
        theme.accent
    } else {
        theme.text_muted
    };

    let cx = px(MINI_DISC_CX);
    draw_centered_text(
        cv,
        ui_font,
        title,
        (cx, px(152)),
        15.0 * scale,
        theme.text,
        px(320),
    );
    draw_centered_text(
        cv,
        ui_font,
        artist,
        (cx, px(168)),
        11.0 * scale,
        theme.text_dim,
        px(320),
    );
    draw_centered_text(
        cv,
        ui_font,
        detail_line,
        (cx, px(182)),
        10.0 * scale,
        detail_color,
        px(320),
    );

    let duration = status.map(|s| s.duration.max(0.0)).unwrap_or(0.0);
    let actual_pos = status.map(|s| s.position.max(0.0)).unwrap_or(0.0);
    let pos = if drag_target == Some(MiniDrag::Scrub) {
        drag_value
    } else {
        actual_pos
    };
    let time_size = 10.0 * scale;
    let pos_text = format_clock(pos);
    let dur_text = format_clock(duration);
    let pos_w = text_width(mono_font, &pos_text, time_size).ceil() as i32;
    let dur_w = text_width(mono_font, &dur_text, time_size).ceil() as i32;
    cv.draw_text(
        mono_font,
        &pos_text,
        (px(MINI_PROGRESS_GUTTER), px(MINI_SCRUB_Y + 9)),
        time_size,
        theme.text_dim,
        pos_w + 4,
    );
    cv.draw_text(
        mono_font,
        &dur_text,
        (
            px(logical_width as i32 - MINI_PROGRESS_GUTTER) - dur_w,
            px(MINI_SCRUB_Y + 9),
        ),
        time_size,
        theme.text_dim,
        dur_w + 4,
    );
    let scrub_x = px(MINI_PROGRESS_GUTTER) + pos_w + px(10);
    let scrub_end = px(logical_width as i32 - MINI_PROGRESS_GUTTER) - dur_w - px(10);
    let scrub_w = (scrub_end - scrub_x).max(px(20));
    let scrub_y = px(MINI_SCRUB_Y + 5);
    cv.fill_rect(scrub_x, scrub_y, scrub_w, px(2).max(1), theme.border_strong);
    let scrub_ratio = if duration > 0.0 {
        (pos / duration).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let scrub_fill = (scrub_w as f64 * scrub_ratio).round() as i32;
    if scrub_fill > 0 {
        cv.fill_rect(scrub_x, scrub_y, scrub_fill, px(2).max(1), theme.accent);
    }
    if duration > 0.0 {
        cv.fill_rounded(
            scrub_x + scrub_fill - px(4),
            scrub_y - px(3),
            px(8),
            px(8),
            px(4),
            theme.accent,
        );
    }

    let play_icon = if mini_play_label(status) == "PLAY" {
        Icon::Play
    } else {
        Icon::Pause
    };
    let center_y = MINI_TRANSPORT_Y + MINI_TRANSPORT_SIZE / 2;
    for button in MiniButton::ALL {
        let (icon, icon_sz, base_col) = match button {
            MiniButton::Prev => (Icon::Previous, 18, theme.text_dim),
            MiniButton::Toggle => (play_icon, 15, theme.text),
            MiniButton::Next => (Icon::Next, 18, theme.text_dim),
            MiniButton::Shuffle => (
                Icon::Shuffle,
                15,
                if status.is_some_and(|s| s.shuffle) {
                    theme.accent
                } else {
                    theme.text_muted
                },
            ),
            MiniButton::Repeat => (
                Icon::Repeat,
                15,
                if status.is_some_and(|s| s.repeat) {
                    theme.accent
                } else {
                    theme.text_muted
                },
            ),
        };
        let cx_btn = button.center(logical_width as i32);
        let hovered = hover == Some(button);
        if button == MiniButton::Toggle {
            let r = MINI_TRANSPORT_SIZE / 2;
            if theme.is_glass {
                cv.fill_rounded(
                    px(cx_btn - r),
                    px(MINI_TRANSPORT_Y),
                    px(MINI_TRANSPORT_SIZE),
                    px(MINI_TRANSPORT_SIZE),
                    px(r),
                    theme.elevated,
                );
            }
            cv.stroke_rounded(
                (
                    px(cx_btn - r),
                    px(MINI_TRANSPORT_Y),
                    px(MINI_TRANSPORT_SIZE),
                    px(MINI_TRANSPORT_SIZE),
                ),
                px(r),
                bw,
                if hovered {
                    theme.accent
                } else {
                    theme.border_strong
                },
            );
        }
        let col = if hovered { theme.accent } else { base_col };
        let draw_sz = px(icon_sz);
        cv.draw_icon(
            px(cx_btn) - draw_sz / 2,
            px(center_y) - draw_sz / 2,
            draw_sz,
            icon,
            col,
        );
    }

    let volume = if drag_target == Some(MiniDrag::Volume) {
        drag_value
    } else {
        status.map(|s| s.volume).unwrap_or(100.0)
    };
    cv.draw_icon(
        px(14),
        px(MINI_VOLUME_Y - 1),
        px(15),
        Icon::Volume,
        theme.text_dim,
    );
    let vol_x = px(MINI_VOLUME_LEFT);
    let vol_w = px(logical_width as i32 - MINI_VOLUME_LEFT - MINI_VOLUME_RIGHT);
    let vol_y = px(MINI_VOLUME_Y + 5);
    cv.fill_rect(vol_x, vol_y, vol_w, px(2).max(1), theme.border_strong);
    let vol_ratio = volume.clamp(0.0, 130.0) / 130.0;
    let vol_fill = (vol_w as f64 * vol_ratio).round() as i32;
    if vol_fill > 0 {
        cv.fill_rect(vol_x, vol_y, vol_fill, px(2).max(1), theme.accent);
    }
    cv.fill_rect(
        (vol_x + vol_fill - px(1)).clamp(vol_x, vol_x + vol_w - px(2)),
        px(MINI_VOLUME_Y + 1),
        px(2).max(1),
        px(10),
        theme.text,
    );
    let vol_txt = format!("{volume:.0}%");
    let vol_tw = text_width(mono_font, &vol_txt, 10.0 * scale).ceil() as i32;
    cv.draw_text(
        mono_font,
        &vol_txt,
        (
            px(logical_width as i32 - 14) - vol_tw,
            px(MINI_VOLUME_Y + 9),
        ),
        10.0 * scale,
        theme.text_dim,
        vol_tw + 4,
    );

    let q_count = status.map(|s| s.up_next.len()).unwrap_or(0);
    let autoplay_on = status.is_some_and(|s| s.autoplay);
    for tab in MiniTab::ALL {
        let (tx, ty, tw, th) = tab.rect();
        if tab == MiniTab::Autoplay {
            cv.stroke_rounded((px(tx), px(ty), px(tw), px(th)), px(4), bw, theme.border);
            cv.draw_text(
                mono_font,
                "Auto",
                (px(tx + 6), px(ty + 14)),
                7.5 * scale,
                theme.text_dim,
                px(24),
            );
            let sw_x = px(tx + tw - 26);
            let sw_y = px(ty + 5);
            let sw_w = px(22);
            let sw_h = px(12);
            cv.fill_rounded(
                sw_x,
                sw_y,
                sw_w,
                sw_h,
                px(6),
                if autoplay_on {
                    theme.accent
                } else {
                    theme.selected
                },
            );
            cv.stroke_rounded(
                (sw_x, sw_y, sw_w, sw_h),
                px(6),
                bw,
                if autoplay_on {
                    theme.accent
                } else {
                    theme.border_strong
                },
            );
            let knob_x = if autoplay_on {
                sw_x + sw_w - px(11)
            } else {
                sw_x + px(1)
            };
            cv.fill_rounded(
                knob_x,
                sw_y + px(1),
                px(10),
                px(10),
                px(5),
                if autoplay_on {
                    theme.accent_on
                } else {
                    theme.text_dim
                },
            );
        } else {
            let (label, active) = match tab {
                MiniTab::Queue => (format!("Queue ({q_count})"), panel == MiniPanel::Queue),
                MiniTab::Playlists => ("Playlists".into(), panel == MiniPanel::Playlists),
                MiniTab::Pipeline => ("Pipeline".into(), panel == MiniPanel::Pipeline),
                MiniTab::Autoplay => unreachable!(),
            };
            if active {
                cv.fill_rounded(px(tx), px(ty), px(tw), px(th), px(4), theme.selected);
            }
            cv.stroke_rounded(
                (px(tx), px(ty), px(tw), px(th)),
                px(4),
                bw,
                if active { theme.accent } else { theme.border },
            );
            let col = if active { theme.accent } else { theme.text_dim };
            let lw = text_width(mono_font, &label, 7.5 * scale).ceil() as i32;
            cv.draw_text(
                mono_font,
                &label,
                (px(tx) + ((px(tw) - lw).max(0) / 2), px(ty + 14)),
                7.5 * scale,
                col,
                px(tw - 6),
            );
        }
    }

    match panel {
        MiniPanel::Collapsed => {}
        MiniPanel::Queue => {
            cv.fill_rect(
                bw,
                px(MINI_DRAWER_Y as i32),
                px(logical_width as i32) - bw * 2,
                bw,
                theme.border,
            );
            let heading = if status.is_some_and(|s| s.autoplay && !s.repeat) {
                "Up next · autoplay"
            } else {
                "Up next"
            };
            cv.draw_text(
                ui_font,
                heading,
                (px(12), px(MINI_DRAWER_HEAD_Y + 9)),
                9.5 * scale,
                theme.text_dim,
                px(190),
            );
            if let Some(status) = status {
                let q_lbl = format!("{} queued", status.up_next.len());
                let qw = text_width(mono_font, &q_lbl, 9.0 * scale).ceil() as i32;
                cv.draw_text(
                    mono_font,
                    &q_lbl,
                    (
                        px(logical_width as i32 - 12) - qw,
                        px(MINI_DRAWER_HEAD_Y + 9),
                    ),
                    9.0 * scale,
                    theme.text_muted,
                    qw + 4,
                );
                if status.up_next.is_empty() {
                    cv.draw_text(
                        ui_font,
                        "Queue is empty",
                        (px(12), px(MINI_QUEUE_START as i32 + 16)),
                        10.0 * scale,
                        theme.text_muted,
                        px(logical_width as i32 - 24),
                    );
                } else {
                    let visible_q = status.up_next.len().min(MINI_MAX_QUEUE_ROWS);
                    let clip_top = px(MINI_QUEUE_START as i32);
                    let row_h_px = px(MINI_QUEUE_ROW_HEIGHT as i32);
                    let clip_bottom = clip_top + visible_q as i32 * row_h_px;
                    let scroll_scaled =
                        (queue_scroll_px.max(0.0) * f64::from(scale)).round() as i32;
                    {
                        let mut q_cv = cv.clipped(clip_top, clip_bottom);
                        for (row_idx, next) in status.up_next.iter().enumerate() {
                            let y_px = clip_top + row_idx as i32 * row_h_px - scroll_scaled;
                            if y_px + row_h_px <= clip_top {
                                continue;
                            }
                            if y_px >= clip_bottom {
                                break;
                            }
                            let thumb_x = px(12);
                            let thumb_y = y_px + px(3);
                            let thumb_s = px(20);
                            q_cv.fill_rounded(
                                thumb_x,
                                thumb_y,
                                thumb_s,
                                thumb_s,
                                px(4),
                                theme.elevated,
                            );
                            if let Some(bytes) = cached_cover(&next.thumbnail) {
                                q_cv.draw_cover((thumb_x, thumb_y), thumb_s, px(4), 255, &bytes);
                            }
                            q_cv.stroke_rounded(
                                (thumb_x, thumb_y, thumb_s, thumb_s),
                                px(4),
                                bw,
                                theme.border,
                            );

                            let dur = next.display_duration();
                            let dw = text_width(mono_font, &dur, 9.0 * scale).ceil() as i32;
                            let dx = px(logical_width as i32 - 12) - dw;
                            q_cv.draw_text(
                                mono_font,
                                &dur,
                                (dx, y_px + px(16)),
                                9.0 * scale,
                                theme.text_muted,
                                dw + 4,
                            );

                            let tx = px(40);
                            let max_tx = dx - px(10);
                            let tw = text_width(ui_font, &next.title, 10.0 * scale).ceil() as i32;
                            let title_budget = px(172).min((max_tx - tx).max(0));
                            q_cv.draw_text_ellipsis(
                                ui_font,
                                &next.title,
                                (tx, y_px + px(16)),
                                10.0 * scale,
                                theme.text,
                                title_budget,
                            );
                            let mut cx_meta = tx + tw.min(title_budget);
                            if !next.artist.is_empty() && cx_meta + px(20) < max_tx {
                                q_cv.draw_text(
                                    ui_font,
                                    "·",
                                    (cx_meta + px(5), y_px + px(16)),
                                    10.0 * scale,
                                    theme.text_muted,
                                    px(10),
                                );
                                cx_meta += px(12);
                                q_cv.draw_text_ellipsis(
                                    ui_font,
                                    &next.artist,
                                    (cx_meta, y_px + px(16)),
                                    10.0 * scale,
                                    theme.text_dim,
                                    (max_tx - cx_meta).max(0),
                                );
                            }
                        }
                    }
                    draw_scrollbar(
                        cv,
                        ScrollbarTrack {
                            right_edge_px: px(logical_width as i32),
                            top_px: clip_top,
                            track_h_px: clip_bottom - clip_top,
                            total: status.up_next.len(),
                            visible: MINI_MAX_QUEUE_ROWS,
                            row_h: MINI_QUEUE_ROW_HEIGHT,
                            scroll_px: queue_scroll_px,
                        },
                        theme,
                        scale,
                        theme.text_dim,
                    );
                }
            } else {
                cv.draw_text(
                    ui_font,
                    "Queue is empty",
                    (px(12), px(MINI_QUEUE_START as i32 + 16)),
                    10.0 * scale,
                    theme.text_muted,
                    px(logical_width as i32 - 24),
                );
            }
        }
        MiniPanel::Playlists => {
            cv.fill_rect(
                bw,
                px(MINI_DRAWER_Y as i32),
                px(logical_width as i32) - bw * 2,
                bw,
                theme.border,
            );
            let total_rows = playlists.len() + account_playlists.len();
            if !message.is_empty() {
                let col = if message.to_ascii_lowercase().contains("error")
                    || message.contains("first")
                    || message.contains("cannot")
                {
                    theme.error
                } else {
                    theme.accent
                };
                cv.draw_text_ellipsis(
                    ui_font,
                    message,
                    (px(12), px(MINI_DRAWER_HEAD_Y + 9)),
                    9.5 * scale,
                    col,
                    px(262),
                );
            } else if let Some(t) = track {
                let prefix = "Add ";
                let pw = text_width(ui_font, prefix, 9.5 * scale).ceil() as i32;
                cv.draw_text(
                    ui_font,
                    prefix,
                    (px(12), px(MINI_DRAWER_HEAD_Y + 9)),
                    9.5 * scale,
                    theme.text_dim,
                    pw + 2,
                );
                let suffix = " to a playlist";
                let sw = text_width(ui_font, suffix, 9.5 * scale).ceil() as i32;
                let max_tw = (px(262) - pw - sw).max(px(40));
                let tw = text_width(ui_font, &t.title, 9.5 * scale).ceil() as i32;
                cv.draw_text_ellipsis(
                    ui_font,
                    &t.title,
                    (px(12) + pw, px(MINI_DRAWER_HEAD_Y + 9)),
                    9.5 * scale,
                    theme.text,
                    max_tw,
                );
                cv.draw_text(
                    ui_font,
                    suffix,
                    (px(12) + pw + tw.min(max_tw), px(MINI_DRAWER_HEAD_Y + 9)),
                    9.5 * scale,
                    theme.text_dim,
                    sw + 4,
                );
            } else {
                cv.draw_text(
                    ui_font,
                    "Playlists · Click to play",
                    (px(12), px(MINI_DRAWER_HEAD_Y + 9)),
                    9.5 * scale,
                    theme.text_dim,
                    px(220),
                );
            }
            let total_lbl = format!("{total_rows} total");
            let tw_total = text_width(mono_font, &total_lbl, 9.0 * scale).ceil() as i32;
            cv.draw_text(
                mono_font,
                &total_lbl,
                (
                    px(logical_width as i32 - 12) - tw_total,
                    px(MINI_DRAWER_HEAD_Y + 9),
                ),
                9.0 * scale,
                theme.text_muted,
                tw_total + 4,
            );

            let visible_lists = total_rows.clamp(1, MINI_MAX_PLAYLIST_ROWS);
            if total_rows == 0 {
                cv.draw_text(
                    ui_font,
                    "No saved playlists yet",
                    (px(12), px(MINI_QUEUE_START as i32 + 16)),
                    10.0 * scale,
                    theme.text_muted,
                    px(logical_width as i32 - 24),
                );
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
                {
                    let mut p_cv = cv.clipped(clip_top, clip_bottom);
                    for (row_idx, (is_local, name, badge)) in combined.iter().enumerate() {
                        let y_px = clip_top + row_idx as i32 * row_h_px - scroll_scaled;
                        if y_px + row_h_px <= clip_top {
                            continue;
                        }
                        if y_px >= clip_bottom {
                            break;
                        }
                        let hovered = hover_row == Some(row_idx);
                        if hovered {
                            p_cv.fill_rect(
                                bw,
                                y_px,
                                px(logical_width as i32) - bw * 2,
                                row_h_px,
                                theme.hover,
                            );
                        }
                        let play_col = if *is_local {
                            theme.accent
                        } else {
                            theme.text_muted
                        };
                        p_cv.draw_icon(px(12), y_px + px(7), px(12), Icon::Play, play_col);
                        p_cv.draw_text_ellipsis(
                            ui_font,
                            name,
                            (px(32), y_px + px(16)),
                            10.0 * scale,
                            theme.text,
                            px(196),
                        );
                        let bw_txt = text_width(mono_font, badge, 9.0 * scale).ceil() as i32;
                        p_cv.draw_text(
                            mono_font,
                            badge,
                            (px(324) - bw_txt, y_px + px(16)),
                            9.0 * scale,
                            theme.text_muted,
                            bw_txt + 4,
                        );
                        let plus_col = if hovered && hover_plus {
                            theme.accent
                        } else if hovered {
                            theme.text
                        } else {
                            theme.text_muted
                        };
                        p_cv.draw_icon(px(336), y_px + px(7), px(12), Icon::Plus, plus_col);
                    }
                }
                draw_scrollbar(
                    cv,
                    ScrollbarTrack {
                        right_edge_px: px(logical_width as i32),
                        top_px: clip_top,
                        track_h_px: clip_bottom - clip_top,
                        total: total_rows,
                        visible: MINI_MAX_PLAYLIST_ROWS,
                        row_h: MINI_QUEUE_ROW_HEIGHT,
                        scroll_px: playlist_scroll_px,
                    },
                    theme,
                    scale,
                    theme.text_dim,
                );
            }

            let new_y =
                MINI_QUEUE_START as i32 + visible_lists as i32 * MINI_QUEUE_ROW_HEIGHT as i32;
            if let Some(typed) = new_playlist_input {
                cv.fill_rect(
                    bw,
                    px(new_y),
                    px(logical_width as i32) - bw * 2,
                    px(MINI_QUEUE_ROW_HEIGHT as i32),
                    theme.selected,
                );
                cv.draw_icon(px(12), px(new_y + 7), px(12), Icon::Plus, theme.accent);
                let display = if typed.is_empty() {
                    "Name playlist · Enter to save"
                } else {
                    typed
                };
                let col = if typed.is_empty() {
                    theme.text_muted
                } else {
                    theme.text
                };
                cv.draw_text_ellipsis(
                    ui_font,
                    display,
                    (px(32), px(new_y + 16)),
                    10.0 * scale,
                    col,
                    px(logical_width as i32 - 48),
                );
                if !typed.is_empty() {
                    let tw = text_width(ui_font, typed, 10.0 * scale).ceil() as i32;
                    cv.fill_rect(
                        px(32) + tw.min(px(290)) + px(1),
                        px(new_y + 7),
                        px(1).max(1),
                        px(12),
                        theme.accent,
                    );
                }
            } else {
                if hover_row == Some(total_rows) {
                    cv.fill_rect(
                        bw,
                        px(new_y),
                        px(logical_width as i32) - bw * 2,
                        px(MINI_QUEUE_ROW_HEIGHT as i32),
                        theme.hover,
                    );
                }
                cv.draw_icon(px(12), px(new_y + 7), px(12), Icon::Plus, theme.text_muted);
                cv.draw_text(
                    ui_font,
                    "New playlist",
                    (px(32), px(new_y + 16)),
                    10.0 * scale,
                    theme.text_dim,
                    px(180),
                );
            }
        }
        MiniPanel::Pipeline => {
            cv.fill_rect(
                bw,
                px(MINI_DRAWER_Y as i32),
                px(logical_width as i32) - bw * 2,
                bw,
                theme.border,
            );
            cv.draw_text(
                ui_font,
                "Audio Pipeline",
                (px(12), px(MINI_DRAWER_HEAD_Y + 9)),
                9.5 * scale,
                theme.text,
                px(140),
            );
            let hint = "1-5 / Click stage";
            let hw = text_width(mono_font, hint, 9.0 * scale).ceil() as i32;
            cv.draw_text(
                mono_font,
                hint,
                (
                    px(logical_width as i32 - 12) - hw,
                    px(MINI_DRAWER_HEAD_Y + 9),
                ),
                9.0 * scale,
                theme.text_muted,
                hw + 4,
            );

            let rects = mini_pipeline_stage_rects(pipeline_stage);
            let rail_x = px(20);
            let first_cy = px(rects[0].1 + 11);
            let last_cy = px(rects[4].1 + 11);
            cv.fill_rect(
                rail_x,
                first_cy,
                px(1).max(1),
                last_cy - first_cy,
                theme.border_strong,
            );
            let active_cy = px(rects[pipeline_stage.min(4)].1 + 11);
            if active_cy > first_cy {
                cv.fill_rect(
                    rail_x,
                    first_cy,
                    px(1).max(1),
                    active_cy - first_cy,
                    theme.accent,
                );
            }

            for (stage, sy, sh) in rects {
                let expanded = stage == pipeline_stage;
                let (title_lbl, summary) = pipeline_stage_summary(status, stage);
                let node_cy = sy + 11;
                cv.fill_rounded(
                    px(16),
                    px(node_cy - 5),
                    px(10),
                    px(10),
                    px(5),
                    if expanded {
                        theme.accent
                    } else {
                        theme.elevated
                    },
                );
                cv.stroke_rounded(
                    (px(16), px(node_cy - 5), px(10), px(10)),
                    px(5),
                    bw,
                    if expanded {
                        theme.accent
                    } else {
                        theme.border_strong
                    },
                );

                if expanded {
                    cv.fill_rounded(
                        px(34),
                        px(sy + 1),
                        px(logical_width as i32 - 44),
                        px(sh - 2),
                        px(5),
                        theme.elevated,
                    );
                    cv.stroke_rounded(
                        (
                            px(34),
                            px(sy + 1),
                            px(logical_width as i32 - 44),
                            px(sh - 2),
                        ),
                        px(5),
                        bw,
                        theme.border_strong,
                    );
                    cv.draw_text(
                        mono_font,
                        title_lbl,
                        (px(42), px(sy + 14)),
                        7.5 * scale,
                        theme.accent,
                        px(76),
                    );
                    cv.draw_text_ellipsis(
                        mono_font,
                        &summary,
                        (px(120), px(sy + 14)),
                        7.5 * scale,
                        theme.text_dim,
                        px(logical_width as i32 - 134),
                    );
                    let pairs = pipeline_stage_pairs(status, stage);
                    for (idx, (k, v)) in pairs.iter().take(8).enumerate() {
                        let row = idx / 2;
                        let col = idx % 2;
                        let col_x = if col == 0 { 42 } else { 198 };
                        let col_w = if col == 0 { 150 } else { 148 };
                        let ry = sy + 30 + row as i32 * 15;
                        let line = format!("{k}: {v}");
                        cv.draw_text_ellipsis(
                            ui_font,
                            &line,
                            (px(col_x), ry_px(ry, scale)),
                            8.2 * scale,
                            theme.text,
                            px(col_w),
                        );
                    }
                } else {
                    cv.draw_text(
                        mono_font,
                        title_lbl,
                        (px(36), px(sy + 14)),
                        7.5 * scale,
                        theme.text_dim,
                        px(80),
                    );
                    cv.draw_text_ellipsis(
                        mono_font,
                        &summary,
                        (px(120), px(sy + 14)),
                        7.5 * scale,
                        theme.text_muted,
                        px(logical_width as i32 - 132),
                    );
                }
            }
        }
    }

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
        cv.fill_rect(vx, viz_y, (step_x - 1).max(1), viz_h, seg_col);
        vx += step_x;
        idx += 1;
    }
}

fn ry_px(value: i32, scale: f32) -> i32 {
    (value as f32 * scale).round() as i32
}

pub fn mini_play_label(status: Option<&daemon::Status>) -> &'static str {
    if status.is_some_and(|status| status.playing && !status.paused) {
        "PAUSE"
    } else {
        "PLAY"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::scaled_dimension;

    #[test]
    fn mini_tabs_pipeline_and_heights_match_design_tokens() {
        for tab in MiniTab::ALL {
            let (rx, ry, rw, rh) = tab.rect();
            assert_eq!(
                mini_tab_at(f64::from(rx + rw / 2), f64::from(ry + rh / 2)),
                Some(tab)
            );
        }
        assert_eq!(
            mini_window_height(MiniPanel::Collapsed, None, 0),
            MINI_COLLAPSED_HEIGHT
        );
        assert_eq!(mini_window_height(MiniPanel::Playlists, None, 4), 475);
        assert_eq!(mini_window_height(MiniPanel::Pipeline, None, 0), 518);
        assert_eq!(mini_logical_dim(360), 450);
        assert!((mini_base_coord(450.0) - 360.0).abs() < 1e-6);
        for expanded in 0..5 {
            let rects = mini_pipeline_stage_rects(expanded);
            for (stage, sy, sh) in rects {
                assert_eq!(
                    mini_pipeline_stage_at(40.0, f64::from(sy + sh / 2), expanded),
                    Some(stage)
                );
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
        assert_eq!(
            search_result_at(
                WIDTH,
                80.0,
                f64::from(list_top + 2),
                list_top,
                VISIBLE_ROWS,
                0.0,
                15
            ),
            Some(0)
        );
        assert_eq!(
            search_result_at(
                WIDTH,
                80.0,
                f64::from(list_top + 5 * SONG_ROW_HEIGHT + 10),
                list_top,
                VISIBLE_ROWS,
                0.0,
                15
            ),
            Some(5)
        );
        assert_eq!(
            search_result_at(
                WIDTH,
                80.0,
                f64::from(list_top + 5 * SONG_ROW_HEIGHT + 10),
                list_top,
                VISIBLE_ROWS,
                f64::from(3 * SONG_ROW_HEIGHT),
                15
            ),
            Some(8)
        );
        assert_eq!(
            search_result_at(
                WIDTH,
                0.0,
                f64::from(list_top + 2),
                list_top,
                VISIBLE_ROWS,
                0.0,
                15
            ),
            None
        );
        assert_eq!(
            search_result_at(
                WIDTH,
                80.0,
                f64::from(list_top + 6 * SONG_ROW_HEIGHT),
                list_top,
                VISIBLE_ROWS,
                0.0,
                15
            ),
            None
        );
        let strip_top = 1 + INPUT_HEIGHT;
        assert_eq!(
            update_strip_hit(
                WIDTH,
                f64::from(WIDTH - 16),
                f64::from(strip_top + STRIP_HEIGHT / 2),
                strip_top
            ),
            Some(StripHit::Dismiss)
        );
        assert_eq!(
            update_strip_hit(
                WIDTH,
                f64::from(WIDTH - 70),
                f64::from(strip_top + STRIP_HEIGHT / 2),
                strip_top
            ),
            Some(StripHit::Action)
        );
        assert_eq!(
            update_strip_hit(
                WIDTH,
                40.0,
                f64::from(strip_top + STRIP_HEIGHT / 2),
                strip_top
            ),
            None
        );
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
        let all: Vec<_> = filtered_commands("")
            .into_iter()
            .map(|index| COMMANDS[index].name)
            .collect();
        assert_eq!(
            all,
            [
                "/login",
                "/quality",
                "/eq",
                "/playlist",
                "/addons",
                "/scrobble",
                "/theme",
                "/settings",
                "/queue",
                "/mini",
                "/update"
            ]
        );
        let eq: Vec<_> = filtered_commands("eq")
            .into_iter()
            .map(|index| COMMANDS[index].name)
            .collect();
        assert_eq!(eq, ["/eq"]);
        let scr: Vec<_> = filtered_commands("scrobble")
            .into_iter()
            .map(|index| COMMANDS[index].name)
            .collect();
        assert_eq!(scr, ["/scrobble"]);
        let upd: Vec<_> = filtered_commands("update")
            .into_iter()
            .map(|index| COMMANDS[index].name)
            .collect();
        assert_eq!(upd, ["/update"]);
        let playlist = "playlist play Road trip";
        assert_eq!(command_parts(playlist), ("playlist", "play Road trip"));
        assert_eq!(filtered_commands(playlist), vec![3]);
        assert_eq!(filtered_commands("addon"), filtered_commands("addons"));
    }

    #[test]
    fn palette_does_not_render_cookie_or_addon_url_arguments() {
        assert_eq!(palette_input_label("login logout"), "/login logout");
        assert_eq!(
            palette_input_label("login SID=private-cookie"),
            "/login [input hidden]"
        );
        assert_eq!(
            palette_input_label("addons add https://example.test/private-token"),
            "/addons add [input hidden]"
        );
        assert_eq!(
            palette_input_label("addon ADD https://example.test/private-token"),
            "/addons add [input hidden]"
        );
        assert_eq!(
            palette_input_label("scrobble connect anuj:secret-token"),
            "/scrobble connect [input hidden]"
        );
        assert_eq!(
            palette_input_label("scrobble login anuj secret-pass"),
            "/scrobble login [input hidden]"
        );
    }

    #[test]
    fn highlight_prefetch_debounces_150ms_and_cancels_on_move() {
        let t0 = Instant::now();
        let mut debouncer = HighlightDebouncer::default();
        debouncer.sync_at(Some("vid_a"), t0);
        assert_eq!(debouncer.take_due(t0 + Duration::from_millis(100)), None);
        // Moving selection before 150ms cancels vid_a and restarts the timer for vid_b.
        debouncer.sync_at(Some("vid_b"), t0 + Duration::from_millis(100));
        assert_eq!(debouncer.take_due(t0 + Duration::from_millis(200)), None);
        assert_eq!(
            debouncer
                .take_due(t0 + Duration::from_millis(260))
                .as_deref(),
            Some("vid_b")
        );
        // Keeping selection on vid_b does not trigger duplicate requests.
        debouncer.sync_at(Some("vid_b"), t0 + Duration::from_millis(300));
        assert_eq!(debouncer.take_due(t0 + Duration::from_millis(600)), None);
    }
}
