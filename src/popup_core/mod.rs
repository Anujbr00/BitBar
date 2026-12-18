//! Platform-neutral Spotlight search popup, slash command palette, and mini-player core.
//! Shared pixel-for-pixel by Wayland (`native_popup` on Unix) and Win32 (`win_popup` on Windows).

use crate::daemon;
use crate::ipc::{self, Listener};
mod keys;
mod queue;
mod render;
mod search;

pub use keys::{KeyMods, PopupKey};
#[allow(unused_imports)]
pub use queue::{
    home_tracks, mini_button_at, mini_control_path, mini_pipeline_stage_at,
    mini_pipeline_stage_rects, mini_play_label, mini_tab_at, mini_window_height, spawn_mini,
    toggle_existing_mini, MiniButton, MiniControl, MiniDrag, MiniLaunchOptions, MiniPanel, MiniTab,
};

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
#[allow(unused_imports)]
pub use search::{
    cached_cover, ghost_completion, load_search_history, search_result_at, HighlightDebouncer,
};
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

#[cfg(unix)]
fn load_font_paths(candidates: &[&str]) -> Option<Font> {
    for raw in candidates {
        if let Ok(bytes) = fs::read(raw) {
            if let Ok(font) = Font::from_bytes(bytes, FontSettings::default()) {
                return Some(font);
            }
        }
    }
    None
}

pub fn load_ui_fonts() -> Result<(Font, Font), String> {
    #[cfg(unix)]
    {
        let ui = load_font_fc("Inter")
            .or_else(|| load_font_fc("Noto Sans"))
            .or_else(|| load_font_fc("DejaVu Sans"))
            .or_else(|| load_font_fc("JetBrains Mono"))
            .or_else(|| load_font_fc("sans-serif"))
            .or_else(|| {
                load_font_paths(&[
                    "/usr/share/fonts/noto/NotoSans-Regular.ttf",
                    "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
                    "/usr/share/fonts/TTF/DejaVuSans.ttf",
                    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
                    "/usr/share/fonts/liberation/LiberationSans-Regular.ttf",
                    "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
                ])
            })
            .ok_or_else(|| {
                "could not find a sans-serif TTF/OTF font through fontconfig or /usr/share/fonts"
                    .to_owned()
            })?;
        let mono = load_font_fc("JetBrains Mono")
            .or_else(|| load_font_fc("monospace"))
            .unwrap_or_else(|| ui.clone());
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

    pub(super) fn adjust_command_scroll(&mut self, total: usize) {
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

    pub(super) fn activate_command(&mut self) {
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

    pub(super) fn send_palette(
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

    pub(super) fn start_inline_update(&mut self) {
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

    pub(super) fn dismiss_update_strip(&mut self) {
        if let Some(info) = &self.available_update {
            self.dismissed_update_tag = Some(info.tag.clone());
        }
        self.update_state = None;
        self.update_progress_rx = None;
    }

    pub(super) fn start_update_view(&mut self) {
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

    pub(super) fn restart_after_update(&mut self) -> Result<(), String> {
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

    pub(super) fn back_page(&mut self) -> bool {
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

    pub(super) fn submit_input(&mut self) -> Result<String, String> {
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

    pub(super) fn activate_selected_menu(&mut self) {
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
