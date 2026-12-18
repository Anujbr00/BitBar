use super::*;
use crate::search as yt_search;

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

pub(super) fn cover_client() -> Option<&'static Client> {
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

pub(super) fn cover_cache() -> &'static std::sync::Mutex<std::collections::HashMap<String, Vec<u8>>>
{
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

pub(super) fn send_popup_prefetch(video_id: String) {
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

pub(super) fn fetch_cover(client: &Client, url: &str) -> Option<Vec<u8>> {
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

impl PopupCore {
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

    pub(super) fn poll_highlight_prefetch(&mut self) {
        self.sync_highlight_prefetch();
        if let Some(vid) = self.highlight_prefetch.take_due(Instant::now()) {
            send_popup_prefetch(vid);
        }
    }

    pub(super) fn queue_cover_url(&mut self, url: &str) {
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

    pub(super) fn poll_covers(&mut self) -> bool {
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

    pub(super) fn record_history(&mut self, query: &str) {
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

    pub(super) fn search(&mut self, flush_wait: &mut dyn FnMut(&mut PopupCore)) {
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
        match yt_search::search_songs(&query, MAX_ROWS) {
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

    pub(super) fn submit(&mut self, mods: KeyMods, flush_wait: &mut dyn FnMut(&mut PopupCore)) {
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

    pub(super) fn adjust_search_scroll(&mut self) {
        let total = self.visible_search_count();
        let max_px = ScrollState::max_px(total, VISIBLE_ROWS, SONG_ROW_HEIGHT);
        self.search_scroll
            .ensure_visible(self.selected, VISIBLE_ROWS, SONG_ROW_HEIGHT, max_px);
    }

    pub(super) fn reset_home_view(&mut self) {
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
}
