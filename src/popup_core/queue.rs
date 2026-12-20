use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MiniDrag {
    Scrub,
    Volume,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MiniLaunchOptions {
    pub anchor_x: Option<i32>,
    pub anchor_y: Option<i32>,
    pub screen_width: Option<i32>,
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

    pub fn mini_pinned_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .mini_playlists
            .iter()
            .map(|item| item.name.clone())
            .collect();
        for account in &self.mini_account_playlists {
            if names.len() >= 4 {
                break;
            }
            if !names
                .iter()
                .any(|name| name.eq_ignore_ascii_case(&account.title))
            {
                names.push(account.title.clone());
            }
        }
        names.truncate(4);
        names
    }

    pub fn mini_pills_geometry(&self) -> Vec<(layout::Rect, String)> {
        let slots = mini_rows_slots(self.status.as_ref());
        let names = self.mini_pinned_names();
        let rects = mini_pill_rects(&self.font, &names, slots);
        rects
            .into_iter()
            .zip(names)
            .collect()
    }

    pub fn picker_row_count(&self) -> usize {
        self.picker_playlists
            .len()
            .clamp(1, SEARCH_PICKER_MAX_ROWS)
    }

    pub fn picker_pop_rect(&self) -> Option<layout::Rect> {
        if !self.picker_open {
            return None;
        }
        let add = if self.mode == PopupMode::Mini {
            let geom = now_playing_geometry(NowPlayingStyle::Mini, mini_np_rect());
            geom.add
        } else {
            let content_top = self.search_content_top();
            let geom = now_playing_geometry(NowPlayingStyle::Search, search_np_rect(content_top));
            geom.add
        };
        let rows = self.picker_row_count();
        Some(if self.mode == PopupMode::Mini {
            floating_picker_pop_rect(
                add,
                rows,
                MINI_PAD,
                MINI_WIDTH as i32 - MINI_PAD,
                MINI_NP_TOP,
            )
        } else {
            search_picker_pop_rect(add, rows)
        })
    }

    pub fn volume_pop_open(&self) -> bool {
        self.drag_target == Some(MiniDrag::Volume)
            || (self.volume_pop_hover && self.status.is_some())
    }

    pub fn open_picker(&mut self, track: Option<Track>) {
        let Some(track) = track.or_else(|| {
            self.status
                .as_ref()
                .and_then(|status| status.track.as_ref())
                .cloned()
        }) else {
            self.set_transient_message("Play a song first".into());
            return;
        };
        let playlists = playlist::list();
        if playlists.is_empty() {
            self.set_transient_message("No saved playlists yet · use /playlist".into());
            return;
        }
        self.picker_playlists = playlists;
        self.picker_track = Some(track);
        self.picker_open = true;
        self.search_actions_open = false;
        self.volume_pop_hover = false;
        self.drag_target = None;
    }

    pub fn close_picker(&mut self) {
        self.picker_open = false;
        self.picker_track = None;
        self.volume_pop_hover = false;
    }

    pub fn set_transient_message(&mut self, message: String) {
        if self.mode == PopupMode::Mini {
            self.mini_added_flash = Some((message, Instant::now()));
        } else {
            self.message = message;
        }
    }

    pub fn add_picker_row(&mut self, row: usize) {
        let Some(track) = self.picker_track.clone() else {
            self.close_picker();
            return;
        };
        let Some(item) = self.picker_playlists.get(row).cloned() else {
            self.close_picker();
            return;
        };
        match playlist::add_track(&item.name, &track) {
            Ok((pl, added)) => {
                let note = if added {
                    format!("Added to {}", pl.name)
                } else {
                    format!("Already in {}", pl.name)
                };
                self.set_transient_message(note);
                let list = playlist::list();
                self.mini_playlists = list.clone();
                self.search_playlists = list;
                self.saved_playlist_names =
                    playlist::list().into_iter().map(|p| p.name).collect();
            }
            Err(error) => self.set_transient_message(error),
        }
        self.close_picker();
    }

    pub fn open_playlist_index(&mut self, index: usize) {
        if let Some(item) = self.mini_playlists.get(index).cloned() {
            self.send_search_or_mini_command("playlist-open", &item.name, None);
            return;
        }
        let local_len = self.mini_playlists.len();
        if let Some(account) = self.mini_account_playlists.get(index.saturating_sub(local_len)).cloned()
        {
            let id = account.id.clone();
            let title = account.title.clone();
            self.message = format!("Loading {title}…");
            self.start_palette_job(move || {
                let listing = account_library::tracks(&id)?;
                Ok(PaletteCompletion::MiniPlayTracks(listing.items))
            });
        }
    }

    pub(super) fn send_search_or_mini_command(&mut self, cmd: &str, query: &str, value: Option<f64>) {
        if self.mode == PopupMode::Mini {
            self.mini_request(cmd, query, value, Vec::new(), 0);
        } else {
            match self.send_palette(cmd, query, value, 0) {
                Ok(()) => {
                    self.outcome = Some("Playing saved playlist".into());
                    self.exit = true;
                }
                Err(error) => self.message = error,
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

    pub(super) fn np_geometry(&self) -> NowPlayingGeometry {
        if self.mode == PopupMode::Mini {
            now_playing_geometry(NowPlayingStyle::Mini, mini_np_rect())
        } else {
            let content_top = self.search_content_top();
            now_playing_geometry(NowPlayingStyle::Search, search_np_rect(content_top))
        }
    }

    /// Current volume shown in the 0..100 popover slider and label.
    pub fn volume_slider_value(&self) -> f64 {
        if self.drag_target == Some(MiniDrag::Volume) {
            self.drag_value.clamp(0.0, 100.0)
        } else {
            self.status
                .as_ref()
                .map(|s| s.volume.clamp(0.0, 100.0))
                .unwrap_or(100.0)
        }
    }

    pub fn seek_ratio(&self) -> f32 {
        let duration = self.status.as_ref().map(|s| s.duration).unwrap_or(0.0);
        if duration <= 0.0 {
            return 0.0;
        }
        let pos = if self.drag_target == Some(MiniDrag::Scrub) {
            self.drag_value
        } else {
            self.status.as_ref().map(|s| s.position).unwrap_or(0.0)
        };
        ((pos / duration).clamp(0.0, 1.0)) as f32
    }

    pub(super) fn click_mini(&mut self, x: f64, y: f64) {
        let geom = self.np_geometry();
        if self.picker_open {
            if let Some(pop) = self.picker_pop_rect() {
                if pop.contains(x, y) {
                    for row in 0..self.picker_row_count() {
                        if search_picker_row_rect(pop, row).contains(x, y) {
                            self.add_picker_row(row);
                            return;
                        }
                    }
                    return;
                }
                self.close_picker();
            }
        }
        if self.volume_pop_open() {
            let pop = geom.volume_pop;
            if pop.contains(x, y) {
                if geom.volume_slider.contains(x, y) {
                    self.drag_target = Some(MiniDrag::Volume);
                    self.update_drag(x, false);
                }
                return;
            }
            self.volume_pop_hover = false;
        }
        if let Some(button) = geom.transport_at(x, y) {
            match button {
                TransportButton::Prev => self.mini_command("prev", None),
                TransportButton::Toggle => self.mini_command("toggle", None),
                TransportButton::Next => self.mini_command("next", None),
                TransportButton::Add => self.open_picker(None),
                TransportButton::Volume => self.volume_pop_hover = true,
            }
            return;
        }
        if geom.seek.contains(x, y) {
            self.drag_target = Some(MiniDrag::Scrub);
            self.update_drag(x, false);
            return;
        }
        let slots = mini_rows_slots(self.status.as_ref());
        if let Some(row) = mini_row_at(slots, x, y) {
            if row == 0 {
                self.mini_command("toggle", None);
            } else if let Some(status) = self.status.as_ref() {
                if let Some(index) = daemon::upcoming_index(
                    status.queue_index,
                    status.queue_length,
                    status.repeat,
                    row - 1,
                ) {
                    self.mini_command_at("queue-select", None, index);
                }
            }
            return;
        }
        for (index, (rect, _name)) in self.mini_pills_geometry().into_iter().enumerate() {
            if rect.contains(x, y) {
                self.open_playlist_index(index);
                return;
            }
        }
    }

    pub fn update_drag(&mut self, x: f64, commit: bool) -> bool {
        let Some(target) = self.drag_target else {
            return false;
        };
        let geom = self.np_geometry();
        let (command, value) = match target {
            MiniDrag::Scrub => {
                let duration = self
                    .status
                    .as_ref()
                    .map(|status| status.duration)
                    .unwrap_or(0.0);
                if duration <= 0.0 {
                    if commit {
                        self.drag_target = None;
                    }
                    return commit;
                }
                let left = f64::from(geom.seek.x);
                let width = f64::from(geom.seek.w.max(1));
                let ratio = ((x - left) / width).clamp(0.0, 1.0);
                ("mpris-set-position", ratio * duration)
            }
            MiniDrag::Volume => {
                let slider = geom.volume_slider;
                let left = f64::from(slider.x) + 6.0;
                let width = (f64::from(slider.w) - 12.0).max(1.0);
                let ratio = ((x - left) / width).clamp(0.0, 1.0);
                ("mpris-volume", ratio * 100.0)
            }
        };
        self.drag_value = value;
        if commit {
            self.mini_command(command, Some(value));
        }
        true
    }
}
