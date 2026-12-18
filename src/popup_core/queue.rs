use super::*;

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

pub fn mini_play_label(status: Option<&daemon::Status>) -> &'static str {
    if status.is_some_and(|status| status.playing && !status.paused) {
        "PAUSE"
    } else {
        "PLAY"
    }
}

impl PopupCore {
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

    pub(super) fn load_mini_playlists(&mut self) {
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

    pub(super) fn toggle_mini_panel(&mut self, target: MiniPanel) {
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

    pub(super) fn submit_mini_new_playlist(&mut self) {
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

    pub(super) fn mini_request(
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

    pub(super) fn mini_command(&mut self, command: &str, value: Option<f64>) {
        self.mini_request(command, "", value, Vec::new(), 0);
    }

    pub(super) fn mini_command_at(&mut self, command: &str, value: Option<f64>, index: usize) {
        self.mini_request(command, "", value, Vec::new(), index);
    }

    pub(super) fn add_current_track_to_playlist_row(&mut self, total_idx: usize) {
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

    pub(super) fn click_mini(&mut self, x: f64, y: f64) {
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
}
