use crate::addon;
use crate::ipc::{self, Listener, Stream};
use crate::mpv::{Mpv, PlaybackEnd, PlaybackState};
use crate::native_audio::{NativeAudioHandle, WarmAudioEngine};
use crate::stream::PreparedStream;
use crate::stream_source::StreamingMediaSource;
use crate::timing::{PlayTiming, BACKEND_MPV, SOURCE_ADDON, SOURCE_CACHE};
use crate::track::Track;
use crate::{auth, playlist, search, settings, stream};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::thread;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Request {
    pub cmd: String,
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub value: Option<f64>,
    #[serde(default)]
    pub tracks: Vec<Track>,
    #[serde(default)]
    pub index: usize,
}

impl Request {
    pub fn simple(cmd: &str) -> Self {
        Self {
            cmd: cmd.to_owned(),
            query: String::new(),
            value: None,
            tracks: Vec::new(),
            index: 0,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AudioPipelineInfo {
    pub source: String,
    pub format: String,
    pub bit_depth: String,
    pub sample_rate_in: u32,
    pub bitrate_kbps: Option<u32>,
    pub pcm_kbps: Option<u32>,
    pub channels_in: u8,
    pub decoder_name: String,
    pub decoder_format: String,
    pub sample_rate_out: u32,
    pub channels_out: u8,
    pub resampler_type: String,
    pub resampler_quality: String,
    pub dsp_format: String,
    pub buffer_info: String,
    pub output_api: String,
    pub device_name: String,
    pub transport: String,
    pub output_format: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Status {
    pub text: String,
    pub class: String,
    pub track: Option<Track>,
    #[serde(default)]
    pub next_track: Option<Track>,
    #[serde(default)]
    pub up_next: Vec<Track>,
    #[serde(default)]
    pub queue: Vec<Track>,
    #[serde(default)]
    pub shuffle: bool,
    #[serde(default)]
    pub repeat: bool,
    pub position: f64,
    pub duration: f64,
    pub paused: bool,
    pub playing: bool,
    pub queue_length: usize,
    pub queue_index: Option<usize>,
    pub volume: f64,
    pub audio_backend: String,
    pub audio_backend_reason: String,
    #[serde(default)]
    pub theme: String,
    #[serde(default)]
    pub quality: String,
    #[serde(default)]
    pub eq_preset: String,
    #[serde(default)]
    pub eq_gains: [i8; 5],
    #[serde(default)]
    pub logged_in: bool,
    #[serde(default)]
    pub login_storage: String,
    #[serde(default = "default_true")]
    pub autoplay: bool,
    #[serde(default)]
    pub pipeline: String,
    #[serde(default)]
    pub audio_pipeline: Option<AudioPipelineInfo>,
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Response {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<Status>,
}

impl Response {
    fn success(status: Option<Status>) -> Self {
        Self {
            ok: true,
            error: None,
            status,
        }
    }
    fn failure(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            error: Some(message.into()),
            status: None,
        }
    }
}

enum AudioBackend {
    Native(NativeAudioHandle),
    Mpv(Mpv),
}

impl AudioBackend {
    fn name(&self) -> &'static str {
        match self {
            Self::Native(_) => "Symphonia + CPAL",
            Self::Mpv(_) => "MPV fallback",
        }
    }

    fn pipeline_info(&self) -> Option<AudioPipelineInfo> {
        match self {
            Self::Native(player) => Some(player.pipeline_info()),
            Self::Mpv(player) => player.cached_pipeline_info(),
        }
    }

    fn state(&mut self) -> Result<PlaybackState, String> {
        match self {
            Self::Native(player) => Ok(player.state()),
            Self::Mpv(player) => player.state(),
        }
    }

    fn take_end(&mut self) -> Result<Option<PlaybackEnd>, String> {
        match self {
            Self::Native(player) => {
                if player.take_panicked() {
                    Ok(Some(PlaybackEnd::Panicked))
                } else {
                    Ok(player.state().idle.then_some(PlaybackEnd::Finished))
                }
            }
            Self::Mpv(player) => player.take_end(),
        }
    }

    fn toggle(&mut self) -> Result<(), String> {
        match self {
            Self::Native(player) => player.toggle(),
            Self::Mpv(player) => {
                player.toggle()?;
                Ok(())
            }
        }
    }

    fn set_paused(&mut self, paused: bool) -> Result<(), String> {
        match self {
            Self::Native(player) => player.set_paused(paused),
            Self::Mpv(player) => player.set_paused(paused),
        }
    }

    fn set_volume(&mut self, volume: f64) -> Result<(), String> {
        match self {
            Self::Native(player) => player.set_volume(volume),
            Self::Mpv(player) => player.set_volume(volume),
        }
    }

    fn seek_relative(&mut self, seconds: f64) -> Result<(), String> {
        match self {
            Self::Native(player) => player.seek_relative(seconds),
            Self::Mpv(player) => player.seek_relative(seconds),
        }
    }

    fn seek_absolute(&mut self, seconds: f64) -> Result<(), String> {
        match self {
            Self::Native(player) => player.seek_absolute(seconds),
            Self::Mpv(player) => player.seek_absolute(seconds),
        }
    }

    fn stop(&mut self) -> Result<(), String> {
        match self {
            Self::Native(player) => player.stop(),
            Self::Mpv(player) => player.stop(),
        }
    }

    fn set_eq(&mut self, gains: &[i8; 5]) -> Result<(), String> {
        match self {
            Self::Native(player) => player.set_eq(*gains),
            Self::Mpv(player) => player.set_eq(gains),
        }
    }
}

struct ScrobbleTracker {
    play_generation: u64,
    video_id: String,
    accumulated_secs: f64,
    last_tick: std::time::Instant,
    scrobbled: bool,
}

struct PrefetchedStream {
    video_id: String,
    source: StreamingMediaSource,
    hint_ext: Option<&'static str>,
    upgraded_track: Option<Track>,
}

const MAX_DAEMON_CLIENTS: usize = 32;

#[derive(Default)]
struct ClientLimiter {
    active: Mutex<usize>,
}

struct ClientPermit(Arc<ClientLimiter>);

impl ClientLimiter {
    fn try_acquire(limiter: &Arc<Self>) -> Option<ClientPermit> {
        let mut active = limiter.active.lock().ok()?;
        if *active >= MAX_DAEMON_CLIENTS {
            return None;
        }
        *active += 1;
        Some(ClientPermit(Arc::clone(limiter)))
    }
}

impl Drop for ClientPermit {
    fn drop(&mut self) {
        if let Ok(mut active) = self.0.active.lock() {
            *active = (*active).saturating_sub(1);
        }
    }
}

#[derive(Default)]
struct PlaybackWatch {
    generation: u64,
    active: bool,
}

pub struct DaemonState {
    player: Option<AudioBackend>,
    queue: Vec<Track>,
    index: Option<usize>,
    runtime_dir: PathBuf,
    volume: u8,
    shuffle: bool,
    repeat: bool,
    stream_file: Option<PathBuf>,
    backend_reason: String,
    settings: settings::Settings,
    logged_in: bool,
    login_storage: String,
    mpris_updates: Option<std::sync::mpsc::SyncSender<()>>,
    self_ref: Option<Weak<Mutex<DaemonState>>>,
    play_generation: u64,
    played_history: Vec<String>,
    autoplay_fetching: bool,
    pipeline: String,
    prefetched: Option<PrefetchedStream>,
    prefetching_video: Option<String>,
    /// Selection-hint prefetch: first bytes of the row the user is hovering/selected,
    /// so pressing Enter starts instantly.
    prefetched_hint: Option<PrefetchedStream>,
    hint_prefetching: Option<String>,
    hint_generation: u64,
    scrobble_tracker: Option<ScrobbleTracker>,
    warm_audio: Option<Arc<WarmAudioEngine>>,
    bar_notify: Arc<(Mutex<(u64, bool)>, Condvar)>,
    playback_watch: Arc<(Mutex<PlaybackWatch>, Condvar)>,
    consecutive_failures: u32,
    shutting_down: bool,
}

impl DaemonState {
    fn new(runtime_dir: PathBuf) -> Self {
        let settings = settings::Settings::load();
        let login = auth::status();
        Self::with_config(runtime_dir, settings, login)
    }

    fn with_config(
        runtime_dir: PathBuf,
        settings: settings::Settings,
        login: auth::LoginStatus,
    ) -> Self {
        Self {
            player: None,
            queue: Vec::new(),
            index: None,
            runtime_dir,
            volume: settings.volume,
            shuffle: false,
            repeat: false,
            stream_file: None,
            backend_reason: String::new(),
            settings,
            logged_in: login.logged_in,
            login_storage: login.storage.to_owned(),
            mpris_updates: None,
            self_ref: None,
            play_generation: 0,
            played_history: Vec::new(),
            autoplay_fetching: false,
            pipeline: String::new(),
            prefetched: None,
            prefetching_video: None,
            prefetched_hint: None,
            hint_prefetching: None,
            hint_generation: 0,
            scrobble_tracker: None,
            warm_audio: None,
            bar_notify: Arc::new((Mutex::new((0, false)), Condvar::new())),
            playback_watch: Arc::new((Mutex::new(PlaybackWatch::default()), Condvar::new())),
            consecutive_failures: 0,
            shutting_down: false,
        }
    }

    #[cfg(test)]
    pub(crate) fn test_queue(queue: Vec<Track>) -> Self {
        let settings = settings::Settings {
            autoplay: false,
            ..settings::Settings::default()
        };
        let mut state = Self::with_config(PathBuf::new(), settings, auth::LoginStatus::default());
        state.index = (!queue.is_empty()).then_some(0);
        state.queue = queue;
        state
    }

    fn current(&self) -> Option<&Track> {
        self.index.and_then(|i| self.queue.get(i))
    }

    fn shuffle_upcoming(&mut self) {
        let start = self.index.map(|index| index + 1).unwrap_or(0);
        if self.queue.len().saturating_sub(start) < 2 {
            return;
        }
        let mut random = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64
            | 1;
        for index in (start + 1..self.queue.len()).rev() {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            let target = start + (random as usize % (index - start + 1));
            self.queue.swap(index, target);
        }
    }

    fn load_with_mpv(&mut self, url: &str) -> Result<(), String> {
        // Stage the replacement independently: an MPV load failure must not stop the current player.
        static NEXT_SOCKET: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = NEXT_SOCKET.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = self
            .runtime_dir
            .join(format!("mpv-{}-{id}.sock", std::process::id()));
        let mut player = Mpv::start(path, self.volume)?;
        if self.settings.eq_gains != [0; 5] {
            player.set_eq(&self.settings.eq_gains)?;
        }
        player.load(url)?;
        self.set_player(AudioBackend::Mpv(player));
        Ok(())
    }

    fn load_file_prefer_native(
        &mut self,
        file: &Path,
        timing: Option<Arc<PlayTiming>>,
    ) -> Result<(), String> {
        match NativeAudioHandle::start_file_on_engine(
            self.warm_audio.clone(),
            file.to_path_buf(),
            self.volume,
            self.settings.eq_gains,
            false,
            timing.clone(),
        ) {
            Ok(player) => {
                self.set_player(AudioBackend::Native(player));
                self.backend_reason.clear();
                Ok(())
            }
            Err(native_error) => {
                let file_path = file.to_string_lossy().into_owned();
                self.load_with_mpv(&file_path).map_err(|mpv_error| {
                    format!("native Symphonia/CPAL failed and MPV fallback failed: {mpv_error}; native error: {native_error}")
                })?;
                if let Some(t) = timing {
                    t.mark_first_sample(BACKEND_MPV);
                    t.emit_summary();
                }
                self.backend_reason = native_error;
                Ok(())
            }
        }
    }

    fn clear_prefetched(&mut self) {
        self.prefetched = None;
        self.prefetching_video = None;
    }

    fn take_prefetched(&mut self, video_id: &str) -> Option<PrefetchedStream> {
        if self
            .prefetched
            .as_ref()
            .is_some_and(|p| p.video_id == video_id)
        {
            return self.prefetched.take();
        }
        if self
            .prefetched_hint
            .as_ref()
            .is_some_and(|p| p.video_id == video_id)
        {
            return self.prefetched_hint.take();
        }
        None
    }

    /// Warm the first bytes of a selection-hint track (row highlighted in the
    /// popup) so pressing Enter starts instantly. Superseded hints are dropped.
    fn prefetch_hint_chunk(&mut self, video_id: String) {
        if video_id.is_empty() || video_id.len() > 128 {
            return;
        }
        if self
            .prefetched
            .as_ref()
            .is_some_and(|p| p.video_id == video_id)
        {
            return;
        }
        if self
            .prefetched_hint
            .as_ref()
            .is_some_and(|p| p.video_id == video_id)
        {
            return;
        }
        if self.hint_prefetching.as_deref() == Some(video_id.as_str()) {
            return;
        }
        let Some(weak) = self.self_ref.clone() else {
            return;
        };
        let quality = self.settings.quality.clone();
        self.hint_prefetching = Some(video_id.clone());
        self.hint_generation = self.hint_generation.wrapping_add(1);
        let generation = self.hint_generation;
        thread::spawn(move || {
            let chunk = stream::prefetch_native_chunk(&video_id, &quality).ok();
            let Some(arc) = weak.upgrade() else {
                return;
            };
            let Ok(mut state) = arc.lock() else {
                return;
            };
            if state.hint_prefetching.as_deref() == Some(video_id.as_str()) {
                state.hint_prefetching = None;
            }
            if state.shutting_down || state.hint_generation != generation {
                return;
            }
            if let Some((source, hint_ext)) = chunk {
                state.prefetched_hint = Some(PrefetchedStream {
                    video_id,
                    source,
                    hint_ext,
                    upgraded_track: None,
                });
            }
        });
    }

    fn maybe_prefetch_next_track(&mut self) {
        let Some(weak) = self.self_ref.clone() else {
            return;
        };
        let Some(current_idx) = self.index else {
            return;
        };
        let Some(next_idx) = next_queue_index(current_idx, self.queue.len(), self.repeat) else {
            return;
        };
        let Some(next_track) = self.queue.get(next_idx).cloned() else {
            return;
        };
        if next_track.video_id.is_empty() {
            return;
        }
        if self
            .prefetched
            .as_ref()
            .is_some_and(|p| p.video_id == next_track.video_id)
        {
            return;
        }
        if self.prefetching_video.as_deref() == Some(next_track.video_id.as_str()) {
            return;
        }
        self.clear_prefetched();
        self.prefetching_video = Some(next_track.video_id.clone());
        let quality = self.settings.quality.clone();
        let check_addon = next_track.source == "ytmusic" && addon::has_addons();
        if !check_addon {
            stream::request_prefetch_resolve(&next_track.video_id, &quality);
        }
        thread::spawn(move || {
            let prefetched = if check_addon {
                addon::try_upgrade(&next_track)
                    .and_then(|upgrade| {
                        let url = upgrade.track.playback_url();
                        stream::open_addon_stream_timed(&url, None)
                            .ok()
                            .map(|source| PrefetchedStream {
                                video_id: next_track.video_id.clone(),
                                source,
                                hint_ext: None,
                                upgraded_track: Some(upgrade.track),
                            })
                    })
                    .or_else(|| {
                        stream::prefetch_native_chunk(&next_track.video_id, &quality)
                            .ok()
                            .map(|(source, hint_ext)| PrefetchedStream {
                                video_id: next_track.video_id.clone(),
                                source,
                                hint_ext,
                                upgraded_track: None,
                            })
                    })
            } else {
                stream::prefetch_native_chunk(&next_track.video_id, &quality)
                    .ok()
                    .map(|(source, hint_ext)| PrefetchedStream {
                        video_id: next_track.video_id.clone(),
                        source,
                        hint_ext,
                        upgraded_track: None,
                    })
            };
            let Some(arc) = weak.upgrade() else {
                return;
            };
            let Ok(mut state) = arc.lock() else {
                return;
            };
            if state.prefetching_video.as_deref() == Some(next_track.video_id.as_str()) {
                state.prefetching_video = None;
            }
            if state.shutting_down {
                return;
            }
            let still_next = state
                .index
                .and_then(|idx| next_queue_index(idx, state.queue.len(), state.repeat))
                .and_then(|idx| state.queue.get(idx))
                .is_some_and(|t| t.video_id == next_track.video_id);
            if still_next {
                if let Some(item) = prefetched {
                    state.prefetched = Some(item);
                }
            }
        });
    }

    fn start_load_async(&mut self, index: usize) -> Result<(), String> {
        let Some(mut track) = self.queue.get(index).cloned() else {
            return Err("queue position is invalid".into());
        };
        if track.playback_url.take().is_some() {
            track.source = "ytmusic".into();
            track.quality.clear();
        }
        let Some(weak) = self.self_ref.clone() else {
            return self.load_index(index);
        };
        self.release_player();
        self.index = Some(index);
        self.backend_reason.clear();
        let generation = self.play_generation;
        let cached = self.take_prefetched(&track.video_id);
        self.pipeline = if cached.is_some() {
            "Starting prefetched stream…".into()
        } else {
            "Resolving YouTube Music…".into()
        };
        let directory = self.runtime_dir.join("streams");
        let volume = self.volume;
        let eq_gains = self.settings.eq_gains;
        let quality = self.settings.quality.clone();
        let warm_audio = self.warm_audio.clone();
        let has_addons = track.source == "ytmusic" && addon::has_addons();
        self.maybe_prefetch_similar();
        let timing = PlayTiming::new(&track.video_id);
        thread::spawn(move || {
            let mut active_track = track.clone();
            let prepared = match cached {
                Some(prefetched) => {
                    if let Some(upgraded) = prefetched.upgraded_track {
                        timing.mark_resolved(SOURCE_ADDON);
                        active_track = upgraded;
                    } else {
                        timing.mark_resolved(SOURCE_CACHE);
                    }
                    timing.mark_first_byte();
                    prefetched.source.resume_full_stream(Some(timing.clone()));
                    PreparedStream::Streaming {
                        source: prefetched.source,
                        hint_ext: prefetched.hint_ext,
                        fast_start: true,
                    }
                }
                None => match stream::open_track_timed(
                    &active_track,
                    &directory,
                    &quality,
                    Some(&timing),
                ) {
                    Ok(stream) => stream,
                    Err(yt_error) => {
                        if active_track.source == "ytmusic" {
                            if let Some(upgrade) = addon::try_upgrade(&active_track) {
                                let url = upgrade.track.playback_url();
                                timing.mark_resolved(SOURCE_ADDON);
                                if let Ok(addon_src) =
                                    stream::open_addon_stream_timed(&url, Some(&timing))
                                {
                                    active_track = upgrade.track;
                                    PreparedStream::Streaming {
                                        source: addon_src,
                                        hint_ext: None,
                                        fast_start: false,
                                    }
                                } else {
                                    set_async_load_error(
                                        &weak,
                                        generation,
                                        index,
                                        &track.video_id,
                                        yt_error,
                                    );
                                    return;
                                }
                            } else {
                                set_async_load_error(
                                    &weak,
                                    generation,
                                    index,
                                    &track.video_id,
                                    yt_error,
                                );
                                return;
                            }
                        } else {
                            set_async_load_error(
                                &weak,
                                generation,
                                index,
                                &track.video_id,
                                yt_error,
                            );
                            return;
                        }
                    }
                },
            };
            if !is_generation_active(&weak, generation, index, &track.video_id) {
                if let PreparedStream::File(path) = prepared {
                    let _ = fs::remove_file(&path);
                }
                return;
            }
            update_pipeline(&weak, generation, "Decoding audio…");
            let (native_result, fallback_file) = match prepared {
                PreparedStream::Streaming {
                    source,
                    hint_ext,
                    fast_start,
                } => (
                    NativeAudioHandle::start_stream_on_engine(
                        warm_audio.clone(),
                        Box::new(source),
                        hint_ext,
                        volume,
                        eq_gains,
                        true,
                        fast_start,
                        Some(timing.clone()),
                    ),
                    None,
                ),
                PreparedStream::File(path) => (
                    NativeAudioHandle::start_file_on_engine(
                        warm_audio.clone(),
                        path.clone(),
                        volume,
                        eq_gains,
                        true,
                        Some(timing.clone()),
                    ),
                    Some(path),
                ),
            };
            let Some(arc) = weak.upgrade() else {
                if let Some(path) = fallback_file {
                    let _ = fs::remove_file(&path);
                }
                return;
            };
            let Ok(mut state) = arc.lock() else {
                if let Some(path) = fallback_file {
                    let _ = fs::remove_file(&path);
                }
                return;
            };
            let valid = !state.shutting_down
                && state.play_generation == generation
                && state.index == Some(index)
                && state
                    .current()
                    .is_some_and(|t| t.video_id == track.video_id);
            if !valid {
                if let Some(path) = fallback_file {
                    let _ = fs::remove_file(&path);
                }
                return;
            }
            let committed_file = match native_result {
                Ok(handle) => {
                    if handle.seek_to_sync(0.0, false).is_err() {
                        if let Some(path) = fallback_file {
                            let _ = fs::remove_file(&path);
                        }
                        state.handle_load_failure(
                            &track.video_id,
                            "Could not start native audio".into(),
                        );
                        return;
                    }
                    state.player = Some(AudioBackend::Native(handle));
                    state.backend_reason.clear();
                    fallback_file
                }
                Err(native_error) => {
                    let mpv_file = match fallback_file {
                        Some(path) => path,
                        None => match stream::download_ytdlp_fallback(
                            &active_track,
                            &directory,
                            &quality,
                        ) {
                            Ok(path) => path,
                            Err(fallback_err) => {
                                state.handle_load_failure(
                                    &track.video_id,
                                    format!(
                                        "native Symphonia/CPAL failed and fallback failed: {fallback_err}; native error: {native_error}"
                                    ),
                                );
                                return;
                            }
                        },
                    };
                    let file_path = mpv_file.to_string_lossy().into_owned();
                    if let Err(mpv_error) = state.load_with_mpv(&file_path) {
                        let _ = fs::remove_file(&mpv_file);
                        state.handle_load_failure(
                            &track.video_id,
                            format!(
                                "native Symphonia/CPAL failed and MPV fallback failed: {mpv_error}; native error: {native_error}"
                            ),
                        );
                        return;
                    }
                    timing.mark_first_sample(BACKEND_MPV);
                    timing.emit_summary();
                    state.backend_reason = native_error;
                    Some(mpv_file)
                }
            };
            state.commit_track(index, active_track.clone(), committed_file);
            state.record_played(&active_track.video_id);
            let check_addon = has_addons && active_track.source == "ytmusic";
            state.pipeline = if check_addon {
                "YouTube Music · checking add-on…".into()
            } else {
                pipeline_label_for(&active_track)
            };
            if check_addon {
                spawn_lossless_upgrade(LosslessUpgradeParams {
                    weak: weak.clone(),
                    generation,
                    index,
                    track: active_track,
                    directory,
                    volume: state.volume,
                    eq_gains: state.settings.eq_gains,
                    warm_audio: state.warm_audio.clone(),
                });
            }
            state.maybe_prefetch_similar();
            state.maybe_prefetch_next_track();
            state.notify_mpris();
        });
        Ok(())
    }

    fn load_index(&mut self, index: usize) -> Result<(), String> {
        let Some(mut track) = self.queue.get(index).cloned() else {
            return Err("queue position is invalid".into());
        };
        // Never retry an expired signed URL from an earlier play of this queue entry.
        if track.playback_url.take().is_some() {
            track.source = "ytmusic".into();
            track.quality.clear();
        }
        self.play_generation = self.play_generation.wrapping_add(1);
        let generation = self.play_generation;
        let directory = self.runtime_dir.join("streams");
        let timing = PlayTiming::new(&track.video_id);
        let prepared = if let Some(prefetched) = self.take_prefetched(&track.video_id) {
            if let Some(upgraded) = prefetched.upgraded_track {
                timing.mark_resolved(SOURCE_ADDON);
                track = upgraded;
            } else {
                timing.mark_resolved(SOURCE_CACHE);
            }
            timing.mark_first_byte();
            prefetched.source.resume_full_stream(Some(timing.clone()));
            PreparedStream::Streaming {
                source: prefetched.source,
                hint_ext: prefetched.hint_ext,
                fast_start: true,
            }
        } else {
            match stream::open_track_timed(
                &track,
                &directory,
                &self.settings.quality,
                Some(&timing),
            ) {
                Ok(stream) => stream,
                Err(yt_error) => {
                    if track.source == "ytmusic" {
                        if let Some(upgrade) = addon::try_upgrade(&track) {
                            if let Ok(addon_file) =
                                self.load_addon_fallback(&upgrade.track, &directory, Some(&timing))
                            {
                                self.commit_track(index, upgrade.track.clone(), addon_file);
                                self.pipeline = pipeline_label_for(&upgrade.track);
                                self.record_played(&upgrade.track.video_id);
                                self.maybe_prefetch_similar();
                                self.maybe_prefetch_next_track();
                                return Ok(());
                            }
                        }
                    }
                    self.pipeline.clear();
                    return Err(yt_error);
                }
            }
        };
        let committed_file =
            self.load_prepared_track(&track, &directory, prepared, Some(timing))?;
        self.commit_track(index, track.clone(), committed_file);
        self.record_played(&track.video_id);
        let check_addon = track.source == "ytmusic" && addon::has_addons();
        self.pipeline = if check_addon {
            "YouTube Music · checking add-on…".into()
        } else {
            pipeline_label_for(&track)
        };
        if check_addon {
            if let Some(weak) = self.self_ref.clone() {
                spawn_lossless_upgrade(LosslessUpgradeParams {
                    weak,
                    generation,
                    index,
                    track: track.clone(),
                    directory,
                    volume: self.volume,
                    eq_gains: self.settings.eq_gains,
                    warm_audio: self.warm_audio.clone(),
                });
            }
        }
        self.maybe_prefetch_similar();
        self.maybe_prefetch_next_track();
        Ok(())
    }

    fn load_addon_fallback(
        &mut self,
        track: &Track,
        directory: &Path,
        timing: Option<&Arc<PlayTiming>>,
    ) -> Result<Option<PathBuf>, String> {
        let url = track.playback_url();
        if let Some(t) = timing {
            t.mark_resolved(SOURCE_ADDON);
        }
        if let Ok(source) = stream::open_addon_stream_timed(&url, timing) {
            if let Ok(player) = NativeAudioHandle::start_stream_on_engine(
                self.warm_audio.clone(),
                Box::new(source),
                None,
                self.volume,
                self.settings.eq_gains,
                false,
                false,
                timing.cloned(),
            ) {
                self.set_player(AudioBackend::Native(player));
                self.backend_reason.clear();
                return Ok(None);
            }
        }
        let playlist_file = stream::write_mpv_url_file(&url, directory, &track.video_id)?;
        let playlist_str = playlist_file.to_string_lossy().into_owned();
        self.load_with_mpv(&playlist_str).inspect_err(|_| {
            let _ = fs::remove_file(&playlist_file);
        })?;
        if let Some(t) = timing {
            t.mark_first_sample(BACKEND_MPV);
            t.emit_summary();
        }
        self.backend_reason = "add-on stream opened directly by MPV".into();
        Ok(Some(playlist_file))
    }

    fn load_prepared_track(
        &mut self,
        track: &Track,
        directory: &Path,
        prepared: PreparedStream,
        timing: Option<Arc<PlayTiming>>,
    ) -> Result<Option<PathBuf>, String> {
        match prepared {
            PreparedStream::Streaming {
                source,
                hint_ext,
                fast_start,
            } => {
                match NativeAudioHandle::start_stream_on_engine(
                    self.warm_audio.clone(),
                    Box::new(source),
                    hint_ext,
                    self.volume,
                    self.settings.eq_gains,
                    false,
                    fast_start,
                    timing.clone(),
                ) {
                    Ok(player) => {
                        self.set_player(AudioBackend::Native(player));
                        self.backend_reason.clear();
                        Ok(None)
                    }
                    Err(native_error) => {
                        let fallback_path = stream::download_ytdlp_fallback(
                            track,
                            directory,
                            &self.settings.quality,
                        )?;
                        let file_str = fallback_path.to_string_lossy().into_owned();
                        self.load_with_mpv(&file_str).inspect_err(|_| {
                            let _ = fs::remove_file(&fallback_path);
                        })?;
                        if let Some(t) = timing {
                            t.mark_first_sample(BACKEND_MPV);
                            t.emit_summary();
                        }
                        self.backend_reason = native_error;
                        Ok(Some(fallback_path))
                    }
                }
            }
            PreparedStream::File(file) => {
                self.load_download(&file, timing)?;
                Ok(Some(file))
            }
        }
    }

    fn record_played(&mut self, video_id: &str) {
        if video_id.is_empty() {
            return;
        }
        if self
            .played_history
            .last()
            .is_some_and(|last| last == video_id)
        {
            return;
        }
        self.played_history.push(video_id.to_owned());
        if self.played_history.len() > 50 {
            let excess = self.played_history.len() - 50;
            self.played_history.drain(..excess);
        }
    }

    fn append_similar_tracks(&mut self, similar: Vec<Track>) -> usize {
        let mut added = 0;
        for candidate in similar {
            if candidate.video_id.is_empty() {
                continue;
            }
            if self
                .queue
                .iter()
                .any(|existing| existing.video_id == candidate.video_id)
            {
                continue;
            }
            if self
                .played_history
                .iter()
                .any(|seen| seen == &candidate.video_id)
            {
                continue;
            }
            self.queue.push(candidate);
            added += 1;
        }
        added
    }

    fn maybe_prefetch_similar(&mut self) {
        if !self.settings.autoplay || self.repeat || self.autoplay_fetching {
            return;
        }
        let Some(index) = self.index else {
            return;
        };
        if index + 1 < self.queue.len() {
            return;
        }
        let Some(seed) = self
            .current()
            .map(|t| t.video_id.clone())
            .filter(|id| !id.is_empty())
        else {
            return;
        };
        let Some(weak) = self.self_ref.clone() else {
            return;
        };
        self.autoplay_fetching = true;
        thread::spawn(move || {
            let similar = search::similar_songs(&seed, 12).ok();
            let Some(arc) = weak.upgrade() else {
                return;
            };
            let Ok(mut state) = arc.lock() else {
                return;
            };
            state.autoplay_fetching = false;
            if state.shutting_down || !state.settings.autoplay || state.repeat {
                return;
            }
            if !state.current().is_some_and(|t| t.video_id == seed) {
                return;
            }
            if let Some(tracks) = similar {
                if state.append_similar_tracks(tracks) > 0 {
                    // Only prefetch next track after the current track has actually started playing.
                    if state.player.is_some() {
                        state.maybe_prefetch_next_track();
                    }
                    state.notify_mpris();
                }
            }
        });
    }

    fn fetch_and_append_similar(&mut self) -> usize {
        let Some(seed) = self
            .current()
            .map(|t| t.video_id.clone())
            .filter(|id| !id.is_empty())
        else {
            return 0;
        };
        match search::similar_songs(&seed, 12) {
            Ok(tracks) => self.append_similar_tracks(tracks),
            Err(_) => 0,
        }
    }

    fn load_download(
        &mut self,
        file: &Path,
        timing: Option<Arc<PlayTiming>>,
    ) -> Result<(), String> {
        self.load_file_prefer_native(file, timing).inspect_err(|_| {
            let _ = fs::remove_file(file);
        })
    }

    fn commit_track(&mut self, index: usize, track: Track, new_stream_file: Option<PathBuf>) {
        let old_stream_file = std::mem::replace(&mut self.stream_file, new_stream_file);
        if let Some(file) = old_stream_file {
            let _ = fs::remove_file(file);
        }
        let is_same_play = self.scrobble_tracker.as_ref().is_some_and(|t| {
            t.play_generation == self.play_generation && t.video_id == track.video_id
        });
        if !is_same_play {
            let dur = track.duration.unwrap_or(0) as f64;
            self.scrobble_tracker = Some(ScrobbleTracker {
                play_generation: self.play_generation,
                video_id: track.video_id.clone(),
                accumulated_secs: 0.0,
                last_tick: std::time::Instant::now(),
                scrobbled: false,
            });
            crate::scrobble::notify_now_playing_async(track.clone(), dur);
        }
        self.queue[index] = track;
        self.index = Some(index);
        self.consecutive_failures = 0;
    }

    fn handle_load_failure(&mut self, video_id: &str, error: String) {
        eprintln!("[bitbar ERROR] track {video_id} failed to load: {error}");
        if self.consecutive_failures < 3 {
            self.consecutive_failures += 1;
            let mut next = self
                .index
                .and_then(|idx| next_queue_index(idx, self.queue.len(), self.repeat));
            if next.is_none()
                && self.settings.autoplay
                && !self.repeat
                && self.fetch_and_append_similar() > 0
            {
                next = self
                    .index
                    .and_then(|idx| next_queue_index(idx, self.queue.len(), self.repeat));
            }
            if let Some(next_idx) = next {
                eprintln!(
                    "[bitbar WARN] skipping failed track {video_id} ({}/3); advancing to queue index {next_idx}",
                    self.consecutive_failures
                );
                if let Err(err) = self.start_load_async(next_idx) {
                    eprintln!("[bitbar ERROR] could not advance after failure: {err}");
                    self.pipeline.clear();
                    self.backend_reason = err;
                    self.notify_mpris();
                }
                return;
            }
        }
        self.pipeline.clear();
        self.backend_reason = error;
        self.notify_mpris();
    }

    fn set_player(&mut self, player: AudioBackend) {
        self.player = Some(player);
        self.notify_playback_watch();
    }

    fn notify_playback_watch(&self) {
        if let Ok(mut watch) = self.playback_watch.0.lock() {
            watch.generation = watch.generation.wrapping_add(1);
            watch.active = self.player.is_some();
            self.playback_watch.1.notify_all();
        }
    }

    fn release_player(&mut self) {
        self.play_generation = self.play_generation.wrapping_add(1);
        self.player = None;
        self.notify_playback_watch();
        self.scrobble_tracker = None;
        if let Some(file) = self.stream_file.take() {
            let _ = fs::remove_file(file);
        }
    }

    fn notify_mpris(&self) {
        if let Some(updates) = &self.mpris_updates {
            let _ = updates.try_send(());
        }
        self.notify_playback_watch();
        self.notify_bar();
    }

    fn notify_bar(&self) {
        if let Ok(mut guard) = self.bar_notify.0.lock() {
            guard.0 = guard.0.wrapping_add(1);
            if self.shutting_down {
                guard.1 = true;
            }
            self.bar_notify.1.notify_all();
        }
    }

    fn maybe_scrobble(&mut self, playback: Option<&PlaybackState>, finished: bool) {
        let Some(track) = self.index.and_then(|i| self.queue.get(i)).cloned() else {
            return;
        };
        let Some(tracker) = self.scrobble_tracker.as_mut() else {
            return;
        };
        let now = std::time::Instant::now();
        let dt = now.duration_since(tracker.last_tick).as_secs_f64().min(2.0);
        tracker.last_tick = now;
        if let Some(pb) = playback {
            if !pb.idle && !pb.paused {
                tracker.accumulated_secs += dt;
            }
        }
        if tracker.scrobbled {
            return;
        }
        let eff_dur = playback
            .map(|pb| pb.duration)
            .filter(|d| *d > 0.0)
            .unwrap_or_else(|| track.duration.unwrap_or(0) as f64);
        if let Some(threshold) = crate::scrobble::scrobble_threshold_secs(eff_dur) {
            let min_needed = if finished { threshold * 0.9 } else { threshold };
            if tracker.accumulated_secs >= min_needed {
                tracker.scrobbled = true;
                crate::scrobble::submit_listen_async(track, eff_dur);
            }
        }
    }

    fn watch_playback(&mut self) {
        let (playback, end_result) = {
            let Some(player) = self.player.as_mut() else {
                return;
            };
            (player.state().ok(), player.take_end())
        };
        let finished = matches!(end_result, Ok(Some(PlaybackEnd::Finished)));
        self.maybe_scrobble(playback.as_ref(), finished);
        match end_result {
            Ok(None) => return,
            Ok(Some(end)) => self.handle_playback_end(end, Self::start_load_async),
            Err(_) => self.handle_playback_end(PlaybackEnd::Failed, Self::start_load_async),
        }
        self.notify_mpris();
    }

    fn handle_playback_end(
        &mut self,
        end: PlaybackEnd,
        load: impl FnOnce(&mut Self, usize) -> Result<(), String>,
    ) {
        self.release_player();
        self.backend_reason.clear();
        if end == PlaybackEnd::Failed {
            eprintln!("[bitbar ERROR] playback ended unexpectedly (PlaybackEnd::Failed)");
            self.backend_reason = "Audio stopped unexpectedly; use Play or Next to retry".into();
            return;
        }
        if end == PlaybackEnd::Panicked {
            self.backend_reason = "Decoder recovered from an error; skipped to next track".into();
        }
        let mut next = self
            .index
            .and_then(|index| next_queue_index(index, self.queue.len(), self.repeat));
        if next.is_none()
            && self.settings.autoplay
            && !self.repeat
            && self.fetch_and_append_similar() > 0
        {
            next = self
                .index
                .and_then(|index| next_queue_index(index, self.queue.len(), self.repeat));
        }
        let Some(next) = next else {
            return;
        };
        if let Err(error) = load(self, next) {
            // Leave the prior queue position intact so Next can retry; do not spin on unavailable media.
            eprintln!("[bitbar ERROR] could not advance queue: {error}");
            self.backend_reason = format!("Could not advance queue: {error}");
        }
    }

    fn replace_queue(&mut self, tracks: Vec<Track>, selected: usize) -> Result<(), String> {
        let previous_queue = std::mem::replace(&mut self.queue, tracks);
        let previous_index = self.index.take();
        if let Err(error) = self.start_load_async(selected) {
            self.queue = previous_queue;
            self.index = previous_index;
            return Err(error);
        }
        if self.shuffle {
            self.shuffle_upcoming();
        }
        Ok(())
    }

    fn play_or_toggle(&mut self, toggle: bool) -> Result<(), String> {
        if let Some(player) = self.player.as_mut() {
            if !player.state()?.idle {
                return if toggle {
                    player.toggle()
                } else {
                    player.set_paused(false)
                };
            }
        }
        if self.queue.is_empty() {
            return Err("the queue is empty".into());
        }
        self.load_index(self.index.unwrap_or(0))
    }

    fn status(&mut self) -> Result<Status, String> {
        let track = self.current().cloned();
        let up_next: Vec<Track> = (0..4)
            .map_while(|row| upcoming_index(self.index, self.queue.len(), self.repeat, row))
            .map(|index| self.queue[index].clone())
            .collect();
        let next_track = up_next.first().cloned();
        let mut playback = if let Some(player) = self.player.as_mut() {
            player.state()?
        } else {
            PlaybackState::default()
        };
        if self.player.is_none() {
            playback.volume = self.volume as f64;
        }
        let playing = track.is_some() && !playback.idle;
        let text = track
            .as_ref()
            .map(|track| {
                if track.artist.is_empty() {
                    track.title.clone()
                } else {
                    format!("{} — {}", track.artist, track.title)
                }
            })
            .unwrap_or_default();
        let mut audio_pipeline = self.player.as_ref().and_then(AudioBackend::pipeline_info);
        if let (Some(info), Some(t)) = (audio_pipeline.as_mut(), track.as_ref()) {
            info.source = pipeline_label_for(t);
        }
        Ok(Status {
            text,
            class: if !playing {
                "idle".into()
            } else if playback.paused {
                "paused".into()
            } else {
                "playing".into()
            },
            track,
            next_track,
            up_next,
            queue: self.queue.clone(),
            shuffle: self.shuffle,
            repeat: self.repeat,
            position: playback.position,
            duration: playback.duration,
            paused: playback.paused,
            playing,
            queue_length: self.queue.len(),
            queue_index: self.index,
            volume: playback.volume,
            audio_backend: self
                .player
                .as_ref()
                .map(AudioBackend::name)
                .unwrap_or("none")
                .to_owned(),
            audio_backend_reason: self.backend_reason.clone(),
            theme: self.settings.theme.clone(),
            quality: self.settings.quality.clone(),
            eq_preset: self.settings.eq_preset.clone(),
            eq_gains: self.settings.eq_gains,
            logged_in: self.logged_in,
            login_storage: self.login_storage.clone(),
            autoplay: self.settings.autoplay,
            pipeline: self.pipeline.clone(),
            audio_pipeline,
        })
    }
}

impl Drop for DaemonState {
    fn drop(&mut self) {
        if let Some(player) = self.player.as_mut() {
            let _ = player.stop();
        }
        self.player = None;
        if let Some(file) = self.stream_file.take() {
            let _ = fs::remove_file(file);
        }
        self.clear_prefetched();
        self.notify_playback_watch();
    }
}

fn playback_watcher(
    playback_state: Weak<Mutex<DaemonState>>,
    notify: Arc<(Mutex<PlaybackWatch>, Condvar)>,
) {
    loop {
        if playback_state.strong_count() == 0 {
            return;
        }
        let mut watch = match notify.0.lock() {
            Ok(watch) => watch,
            Err(_) => return,
        };
        let generation = watch.generation;
        if !watch.active {
            while watch.generation == generation {
                watch = match notify.1.wait(watch) {
                    Ok(watch) => watch,
                    Err(_) => return,
                };
            }
            continue;
        }
        let (next, _) = match notify
            .1
            .wait_timeout(watch, std::time::Duration::from_millis(400))
        {
            Ok(wait) => wait,
            Err(_) => return,
        };
        drop(next);
        let Some(state) = playback_state.upgrade() else {
            return;
        };
        let mut state = match state.try_lock() {
            Ok(state) => state,
            Err(_) => continue,
        };
        state.watch_playback();
    }
}

pub fn runtime_dir() -> Result<PathBuf, String> {
    Ok(crate::platform::runtime_root_dir()?.join("bitchord"))
}

pub fn socket_path() -> Result<PathBuf, String> {
    #[cfg(unix)]
    {
        Ok(runtime_dir()?.join("daemon.sock"))
    }
    #[cfg(windows)]
    {
        Ok(runtime_dir()?.join("daemon.addr"))
    }
}

pub fn run() -> Result<(), String> {
    let dir = runtime_dir()?;
    crate::platform::create_private_dir(&dir)
        .map_err(|_| "could not create the private daemon directory".to_owned())?;
    // Serialize startup, stale-socket recovery, and cleanup across concurrent CLI invocations.
    let _lock = acquire_daemon_lock(&dir)?;
    let socket = socket_path()?;
    let _ = ipc::check_stale_socket(&socket)?;
    let listener =
        Listener::bind(&socket).map_err(|_| "could not bind the daemon socket".to_owned())?;
    #[cfg(windows)]
    let _pid_cleanup = {
        struct PidCleanup(PathBuf);
        impl Drop for PidCleanup {
            fn drop(&mut self) {
                let _ = fs::remove_file(&self.0);
            }
        }
        let pid_path = dir.join("daemon.pid");
        let _ = crate::private_file::replace(&pid_path, std::process::id().to_string().as_bytes());
        PidCleanup(pid_path)
    };
    listener
        .set_nonblocking(true)
        .map_err(|_| "could not configure the daemon socket".to_owned())?;
    let state = Arc::new(Mutex::new(DaemonState::new(dir)));
    let mpris_updates = crate::mpris::start(Arc::clone(&state));
    if let Ok(mut state_guard) = state.lock() {
        state_guard.mpris_updates = Some(mpris_updates);
        state_guard.self_ref = Some(Arc::downgrade(&state));
        state_guard.warm_audio = Some(Arc::new(WarmAudioEngine::spawn_init(
            state_guard.volume,
            state_guard.settings.eq_gains,
        )));
    }
    let playback_watch = {
        let guard = state
            .lock()
            .map_err(|_| "daemon state is unavailable".to_owned())?;
        Arc::clone(&guard.playback_watch)
    };
    let playback_state = Arc::downgrade(&state);
    thread::spawn(move || playback_watcher(playback_state, playback_watch));
    let exit_ready = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let client_limiter = Arc::new(ClientLimiter::default());
    while !exit_ready.load(std::sync::atomic::Ordering::Acquire) {
        #[cfg(unix)]
        {
            let mut pfd = libc::pollfd {
                fd: listener.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            let ready = unsafe { libc::poll(&mut pfd, 1, 250) };
            if ready < 0 {
                if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                return Err("daemon socket poll failed".into());
            }
            if ready == 0 {
                continue;
            }
        }
        loop {
            match listener.accept() {
                Ok(mut stream) => {
                    let Some(permit) = ClientLimiter::try_acquire(&client_limiter) else {
                        let _ = stream.set_read_timeout(Some(ipc::REQUEST_TIMEOUT));
                        let _ = stream.set_write_timeout(Some(ipc::REQUEST_TIMEOUT));
                        let response =
                            Response::failure("BitBar is busy; too many clients connected");
                        let _ = serde_json::to_writer(&mut stream, &response);
                        let _ = stream.write_all(b"\n");
                        let _ = stream.flush();
                        continue;
                    };
                    let state = Arc::clone(&state);
                    let exit_ready = Arc::clone(&exit_ready);
                    thread::spawn(move || {
                        let _permit = permit;
                        let _ = serve_client(stream, state, exit_ready);
                    });
                }
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    #[cfg(windows)]
                    thread::sleep(std::time::Duration::from_millis(25));
                    break;
                }
                Err(_) => return Err("could not accept daemon connections".into()),
            }
        }
    }
    Ok(())
}

fn acquire_daemon_lock(dir: &Path) -> Result<fs::File, String> {
    let lock_path = dir.join("daemon.lock");
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        use std::os::unix::fs::OpenOptionsExt;
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(lock_path)
            .map_err(|_| "could not open the daemon lock".to_owned())?;
        if !lock.metadata().is_ok_and(|info| info.is_file()) {
            return Err("daemon lock is not a regular file".into());
        }
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return Err("BitBar daemon is already running or starting".into());
        }
        Ok(lock)
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Exclusive share_mode(0) lock is released automatically by Windows if the process exits.
        fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(lock_path)
            .map_err(|_| "BitBar daemon is already running or starting".to_owned())
    }
}

fn serve_client(
    mut stream: Stream,
    state: Arc<Mutex<DaemonState>>,
    exit_ready: Arc<std::sync::atomic::AtomicBool>,
) -> Result<(), String> {
    stream
        .set_read_timeout(Some(ipc::REQUEST_TIMEOUT))
        .map_err(|_| "could not configure daemon read timeout")?;
    stream
        .set_write_timeout(Some(ipc::REQUEST_TIMEOUT))
        .map_err(|_| "could not configure daemon write timeout")?;
    let mut reader = BufReader::new(
        stream
            .try_clone()
            .map_err(|_| "could not read daemon request")?,
    );
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .map_err(|_| "could not read daemon request")?;
    let (response, shutdown) = match serde_json::from_str::<Request>(&line) {
        Ok(request) if request.cmd == "follow" => return serve_follow_client(stream, &state),
        Ok(request) if request.cmd == "shutdown-idle" => {
            let response = shutdown_idle(&state);
            let shutdown = response.ok;
            (response, shutdown)
        }
        Ok(request) => (dispatch(request, &state), false),
        Err(_) => (Response::failure("invalid request"), false),
    };
    let result = (|| {
        serde_json::to_writer(&mut stream, &response)
            .map_err(|_| "could not encode daemon response")?;
        stream
            .write_all(b"\n")
            .map_err(|_| "could not write daemon response")?;
        Ok(())
    })();
    if shutdown {
        exit_ready.store(true, std::sync::atomic::Ordering::Release);
    }
    result
}

fn shutdown_idle(state: &Arc<Mutex<DaemonState>>) -> Response {
    let Ok(mut state) = state.try_lock() else {
        return Response::failure("BitBar is busy; retry when idle");
    };
    if state.player.is_some() || !state.queue.is_empty() {
        return Response::failure("BitBar has an active, paused, or queued track; stop and clear the queue before restarting");
    }
    state.shutting_down = true;
    state.notify_bar();
    Response::success(None)
}

fn serve_follow_client(mut stream: Stream, state: &Arc<Mutex<DaemonState>>) -> Result<(), String> {
    let notify = {
        let Ok(guard) = state.lock() else {
            return Err("daemon state is unavailable".into());
        };
        Arc::clone(&guard.bar_notify)
    };
    let mut seen_epoch: u64;
    loop {
        seen_epoch = notify.0.lock().map(|g| g.0).unwrap_or(0);
        let (status_res, is_active_playing, shutting_down) = {
            let Ok(mut guard) = state.lock() else {
                break;
            };
            let shutting_down = guard.shutting_down;
            let status_res = guard.status();
            let active = status_res.as_ref().is_ok_and(|s| s.playing && !s.paused);
            (status_res, active, shutting_down)
        };
        if shutting_down {
            break;
        }
        let response = match status_res {
            Ok(status) => Response::success(Some(status)),
            Err(error) => Response::failure(error),
        };
        if serde_json::to_writer(&mut stream, &response).is_err()
            || stream.write_all(b"\n").is_err()
            || stream.flush().is_err()
        {
            break;
        }
        let Ok(mut epoch_guard) = notify.0.lock() else {
            break;
        };
        while epoch_guard.0 == seen_epoch && !epoch_guard.1 {
            if is_active_playing {
                let (next_guard, wait_res) = notify
                    .1
                    .wait_timeout(epoch_guard, std::time::Duration::from_secs(1))
                    .map_err(|_| "follow wait failed".to_owned())?;
                epoch_guard = next_guard;
                if wait_res.timed_out() {
                    break;
                }
            } else {
                epoch_guard = notify
                    .1
                    .wait(epoch_guard)
                    .map_err(|_| "follow wait failed".to_owned())?;
            }
        }
        if epoch_guard.1 {
            break;
        }
    }
    Ok(())
}

pub fn dispatch(request: Request, state: &Arc<Mutex<DaemonState>>) -> Response {
    match request.cmd.as_str() {
        "play" => play_query(&request.query, state),
        "prefetch-url" => {
            let video_id = request.query.trim().to_owned();
            if !video_id.is_empty() {
                if let Ok(mut s) = state.lock() {
                    let quality = s.settings.quality.clone();
                    stream::request_prefetch_resolve(&video_id, &quality);
                    // Also warm the first bytes so Enter on this row starts instantly.
                    s.prefetch_hint_chunk(video_id);
                }
            }
            Response::success(None)
        }
        "play-selection" => play_tracks(request.tracks, request.index, state),
        "enqueue-selection" => enqueue_track(request.tracks, request.index, state),
        "enqueue-next" => enqueue_track_next(request.tracks, request.index, state),
        "status" => with_state_mode(state, false, |state| state.status().map(Some)),
        "toggle" | "mpris-play" => with_state(state, |state| {
            state.play_or_toggle(request.cmd == "toggle")?;
            state.status().map(Some)
        }),
        "mpris-pause" => with_state(state, |state| {
            let player = state
                .player
                .as_mut()
                .ok_or_else(|| "nothing is playing".to_owned())?;
            player.set_paused(true)?;
            state.status().map(Some)
        }),
        "mpris-seek-relative" => with_state(state, |state| {
            let seconds = request
                .value
                .ok_or_else(|| "seek offset is missing".to_owned())?;
            let player = state
                .player
                .as_mut()
                .ok_or_else(|| "nothing is playing".to_owned())?;
            player.seek_relative(seconds)?;
            state.status().map(Some)
        }),
        "mpris-set-position" => with_state(state, |state| {
            if !request.query.is_empty()
                && !state
                    .current()
                    .is_some_and(|track| crate::mpris::track_path(&track.video_id) == request.query)
            {
                return Ok(None);
            }
            let seconds = request
                .value
                .ok_or_else(|| "seek position is missing".to_owned())?;
            let player = state
                .player
                .as_mut()
                .ok_or_else(|| "nothing is playing".to_owned())?;
            player.seek_absolute(seconds)?;
            state.status().map(Some)
        }),
        "mpris-volume" => with_state(state, |state| {
            let volume = request
                .value
                .ok_or_else(|| "volume is missing".to_owned())?
                .clamp(0.0, 130.0);
            state.volume = volume.round() as u8;
            if let Some(warm) = state.warm_audio.as_ref() {
                warm.set_volume_atomic(volume);
            }
            if let Some(player) = state.player.as_mut() {
                player.set_volume(volume)?;
            }
            state.settings.volume = state.volume;
            state.settings.save()?;
            state.status().map(Some)
        }),
        "shuffle" => with_state(state, |state| {
            state.shuffle = !state.shuffle;
            if state.shuffle {
                state.shuffle_upcoming();
            }
            state.status().map(Some)
        }),
        "repeat" => with_state(state, |state| {
            state.repeat = !state.repeat;
            state.status().map(Some)
        }),
        "shuffle-set" => with_state(state, |state| {
            let wanted = parse_toggle(&request.query, state.shuffle)?;
            if wanted && !state.shuffle {
                state.shuffle_upcoming();
            }
            state.shuffle = wanted;
            state.status().map(Some)
        }),
        "repeat-set" => with_state(state, |state| {
            state.repeat = parse_toggle(&request.query, state.repeat)?;
            state.status().map(Some)
        }),
        "theme-set" => with_state(state, |state| {
            state.settings.set_theme(&request.query)?;
            state.settings.save()?;
            state.status().map(Some)
        }),
        "quality-set" => with_state(state, |state| {
            state.settings.set_quality(&request.query)?;
            state.settings.save()?;
            state.status().map(Some)
        }),
        "autoplay" | "autoplay-set" => with_state(state, |state| {
            let query = if request.cmd == "autoplay" && request.query.trim().is_empty() {
                "toggle"
            } else {
                &request.query
            };
            state.settings.set_autoplay(query)?;
            state.settings.save()?;
            if state.settings.autoplay {
                state.maybe_prefetch_similar();
            }
            state.status().map(Some)
        }),
        "eq-set" => with_state(state, |state| {
            state.settings.set_eq_preset(&request.query)?;
            state.settings.save()?;
            let gains = state.settings.eq_gains;
            if let Some(warm) = state.warm_audio.as_ref() {
                warm.set_eq_atomic(gains);
            }
            if let Some(player) = state.player.as_mut() {
                player.set_eq(&gains)?;
            }
            state.status().map(Some)
        }),
        "eq-band" => with_state(state, |state| {
            let gain = request
                .value
                .ok_or_else(|| "equalizer gain is missing".to_owned())?
                .round()
                .clamp(-12.0, 12.0) as i8;
            state.settings.set_band(request.index, gain)?;
            state.settings.save()?;
            let gains = state.settings.eq_gains;
            if let Some(warm) = state.warm_audio.as_ref() {
                warm.set_eq_atomic(gains);
            }
            if let Some(player) = state.player.as_mut() {
                player.set_eq(&gains)?;
            }
            state.status().map(Some)
        }),
        "logout" => with_state(state, |state| {
            auth::clear_cookie()?;
            state.logged_in = false;
            state.login_storage = "none".into();
            state.status().map(Some)
        }),
        "auth-refresh" => with_state(state, |state| {
            let login = auth::status();
            state.logged_in = login.logged_in;
            state.login_storage = login.storage.to_owned();
            state.status().map(Some)
        }),
        "playlist-save" => with_state(state, |state| {
            playlist::save(&request.query, &state.queue)?;
            state.status().map(Some)
        }),
        "playlist-add" => with_state(state, |state| {
            let track = request
                .tracks
                .first()
                .cloned()
                .or_else(|| state.current().cloned())
                .ok_or_else(|| "nothing is playing to add".to_owned())?;
            playlist::add_track(&request.query, &track)?;
            state.status().map(Some)
        }),
        "playlist-open" => with_state(state, |state| {
            let saved = playlist::load(&request.query)?;
            if saved.tracks.is_empty() {
                return Err("the saved playlist has no tracks".into());
            }
            state.replace_queue(saved.tracks, 0)?;
            state.status().map(Some)
        }),
        "queue-select" => with_state(state, |state| {
            let index = request.index;
            if index >= state.queue.len() {
                return Err("queue position is unavailable".into());
            }
            state.start_load_async(index)?;
            state.status().map(Some)
        }),
        "next" => with_state(state, |state| {
            let index = state.index.ok_or_else(|| "nothing is playing".to_owned())?;
            let mut next = next_queue_index(index, state.queue.len(), state.repeat);
            if next.is_none()
                && state.settings.autoplay
                && !state.repeat
                && state.fetch_and_append_similar() > 0
            {
                next = next_queue_index(index, state.queue.len(), state.repeat);
            }
            let next = next.ok_or_else(|| "there is no next track".to_owned())?;
            state.start_load_async(next)?;
            state.status().map(Some)
        }),
        "prev" => with_state(state, |state| {
            let index = state.index.ok_or_else(|| "nothing is playing".to_owned())?;
            let previous = previous_queue_index(index, state.queue.len(), state.repeat)
                .ok_or_else(|| "there is no previous track".to_owned())?;
            state.start_load_async(previous)?;
            state.status().map(Some)
        }),
        "stop" => with_state(state, |state| {
            state.play_generation = state.play_generation.wrapping_add(1);
            if let Some(player) = state.player.as_mut() {
                player.stop()?;
            }
            state.player = None;
            state.scrobble_tracker = None;
            state.queue.clear();
            state.index = None;
            state.pipeline.clear();
            state.backend_reason.clear();
            if let Some(file) = state.stream_file.take() {
                let _ = fs::remove_file(file);
            }
            state.clear_prefetched();
            state.status().map(Some)
        }),
        other => Response::failure(format!("unknown command: {other}")),
    }
}

fn parse_toggle(query: &str, current: bool) -> Result<bool, String> {
    match query.trim().to_ascii_lowercase().as_str() {
        "on" | "true" | "1" => Ok(true),
        "off" | "false" | "0" => Ok(false),
        "toggle" | "" => Ok(!current),
        _ => Err("use on, off or toggle".into()),
    }
}

pub(crate) fn upcoming_index(
    current: Option<usize>,
    len: usize,
    repeat: bool,
    row: usize,
) -> Option<usize> {
    if row >= len {
        return None;
    }
    let Some(current) = current else {
        return Some(row);
    };
    let index = current.checked_add(1)?.checked_add(row)?;
    if repeat {
        Some(index % len)
    } else {
        (index < len).then_some(index)
    }
}

fn next_queue_index(current: usize, len: usize, repeat: bool) -> Option<usize> {
    let next = current.saturating_add(1);
    if next < len {
        Some(next)
    } else if repeat && len > 0 {
        Some(0)
    } else {
        None
    }
}

fn previous_queue_index(current: usize, len: usize, repeat: bool) -> Option<usize> {
    if current > 0 {
        Some(current - 1)
    } else if repeat && len > 0 {
        Some(len - 1)
    } else {
        None
    }
}

fn play_query(query: &str, state: &Arc<Mutex<DaemonState>>) -> Response {
    if query.trim().is_empty() {
        return Response::failure("give a song search query");
    }
    let mut tracks = match search::search_songs(query, 8) {
        Ok(tracks) => tracks,
        Err(error) => return Response::failure(error.to_string()),
    };
    if tracks.is_empty() {
        return Response::failure(format!("no songs found for: {}", query.trim()));
    }
    if settings::Settings::load().autoplay {
        tracks.truncate(1);
    }
    play_tracks(tracks, 0, state)
}

fn is_generation_active(
    weak: &Weak<Mutex<DaemonState>>,
    generation: u64,
    index: usize,
    video_id: &str,
) -> bool {
    let Some(arc) = weak.upgrade() else {
        return false;
    };
    let Ok(state) = arc.lock() else {
        return false;
    };
    !state.shutting_down
        && state.play_generation == generation
        && state.index == Some(index)
        && state
            .current()
            .is_some_and(|track| track.video_id == video_id)
}

fn with_active_upgrade<F>(
    weak: &Weak<Mutex<DaemonState>>,
    generation: u64,
    index: usize,
    video_id: &str,
    apply: F,
) -> bool
where
    F: FnOnce(&mut DaemonState, f64, f64, bool) -> bool,
{
    let Some(arc) = weak.upgrade() else {
        return false;
    };
    let Ok(mut state) = arc.lock() else {
        return false;
    };
    let active = !state.shutting_down
        && state.play_generation == generation
        && state.index == Some(index)
        && state
            .current()
            .is_some_and(|track| track.video_id == video_id);
    if !active {
        return false;
    }
    let Some((pos, dur, was_paused)) = state
        .player
        .as_mut()
        .and_then(|player| player.state().ok())
        .filter(|playback| !playback.idle)
        .map(|playback| {
            (
                playback.position.max(0.0),
                playback.duration.max(0.0),
                playback.paused,
            )
        })
    else {
        return false;
    };
    apply(&mut state, pos, dur, was_paused)
}

fn pipeline_label_for(track: &Track) -> String {
    if track.source == "ytmusic" {
        "YouTube Music".into()
    } else if track.quality.is_empty() {
        track.source.clone()
    } else {
        format!("{} · {}", track.source, track.quality)
    }
}

fn update_pipeline(weak: &Weak<Mutex<DaemonState>>, generation: u64, label: &str) {
    let Some(arc) = weak.upgrade() else {
        return;
    };
    let Ok(mut state) = arc.lock() else {
        return;
    };
    if !state.shutting_down && state.play_generation == generation {
        state.pipeline = label.to_owned();
        state.notify_mpris();
    }
}

fn set_async_load_error(
    weak: &Weak<Mutex<DaemonState>>,
    generation: u64,
    index: usize,
    video_id: &str,
    error: String,
) {
    let Some(arc) = weak.upgrade() else {
        return;
    };
    let Ok(mut state) = arc.lock() else {
        return;
    };
    if !state.shutting_down
        && state.play_generation == generation
        && state.index == Some(index)
        && state.current().is_some_and(|t| t.video_id == video_id)
    {
        state.handle_load_failure(video_id, error);
    }
}

struct MpvUpgrade<'a> {
    generation: u64,
    index: usize,
    video_id: &'a str,
    upgrade_track: Track,
    source: &'a str,
    stream_file: Option<PathBuf>,
    reason: String,
}

fn swap_to_mpv_upgrade(weak: &Weak<Mutex<DaemonState>>, req: MpvUpgrade<'_>) -> bool {
    let MpvUpgrade {
        generation,
        index,
        video_id,
        upgrade_track,
        source,
        stream_file,
        reason,
    } = req;
    with_active_upgrade(
        weak,
        generation,
        index,
        video_id,
        |state, pos, _dur, was_paused| {
            if state.load_with_mpv(source).is_err() {
                return false;
            }
            if let Some(player) = state.player.as_mut() {
                let _ = player.seek_absolute(pos);
                if was_paused {
                    let _ = player.set_paused(true);
                }
            }
            state.backend_reason = reason;
            state.pipeline = pipeline_label_for(&upgrade_track);
            state.commit_track(index, upgrade_track, stream_file);
            state.notify_mpris();
            true
        },
    )
}

struct LosslessUpgradeParams {
    weak: Weak<Mutex<DaemonState>>,
    generation: u64,
    index: usize,
    track: Track,
    directory: PathBuf,
    volume: u8,
    eq_gains: [i8; 5],
    warm_audio: Option<Arc<WarmAudioEngine>>,
}

fn spawn_lossless_upgrade(params: LosslessUpgradeParams) {
    let LosslessUpgradeParams {
        weak,
        generation,
        index,
        track,
        directory,
        volume,
        eq_gains,
        warm_audio,
    } = params;
    thread::spawn(move || {
        let Some(upgrade) = addon::try_upgrade(&track) else {
            update_pipeline(&weak, generation, "YouTube Music");
            return;
        };
        if !is_generation_active(&weak, generation, index, &track.video_id) {
            return;
        }
        let loading_label = if upgrade.track.quality.is_empty() {
            "YouTube Music · loading lossless…".to_owned()
        } else {
            format!("YouTube Music · loading {}…", upgrade.track.quality)
        };
        update_pipeline(&weak, generation, &loading_label);
        let url = upgrade.track.playback_url();
        match stream::open_addon_stream_timed(&url, None) {
            Ok(addon_source) => {
                if !is_generation_active(&weak, generation, index, &track.video_id) {
                    return;
                }
                match NativeAudioHandle::start_stream_on_engine(
                    warm_audio,
                    Box::new(addon_source),
                    None,
                    volume,
                    eq_gains,
                    true,
                    false,
                    None,
                ) {
                    Ok(handle) => {
                        let addon_dur = handle.duration_secs();
                        let label = pipeline_label_for(&upgrade.track);
                        let mut initial_pos = None;
                        let dur_ok = with_active_upgrade(
                            &weak,
                            generation,
                            index,
                            &track.video_id,
                            |_state, pos, current_dur, _was_paused| {
                                if addon_dur < 10.0
                                    || (current_dur > 0.0 && (addon_dur - current_dur).abs() > 8.0)
                                {
                                    return false;
                                }
                                initial_pos = Some(pos);
                                true
                            },
                        );
                        // Warm the FLAC/lossless seek range outside DaemonState so IPC stays responsive
                        // and slow/unseekable streams abort without touching active playback.
                        let pre_seek_ok = if dur_ok {
                            handle
                                .stage_seek_sync(
                                    initial_pos.unwrap_or(0.0),
                                    std::time::Duration::from_secs(12),
                                )
                                .is_ok()
                        } else {
                            false
                        };
                        let swapped = if pre_seek_ok {
                            with_active_upgrade(
                                &weak,
                                generation,
                                index,
                                &track.video_id,
                                |state, pos, current_dur, was_paused| {
                                    if addon_dur < 10.0
                                        || (current_dur > 0.0
                                            && (addon_dur - current_dur).abs() > 8.0)
                                    {
                                        return false;
                                    }
                                    if handle.seek_to_sync(pos, was_paused).is_err() {
                                        return false;
                                    }
                                    state.player = Some(AudioBackend::Native(handle));
                                    state.backend_reason.clear();
                                    state.pipeline = label;
                                    state.commit_track(index, upgrade.track, None);
                                    state.notify_mpris();
                                    true
                                },
                            )
                        } else {
                            false
                        };
                        if !swapped {
                            update_pipeline(&weak, generation, "YouTube Music");
                        }
                    }
                    Err(native_error) => {
                        let Ok(playlist_file) =
                            stream::write_mpv_url_file(&url, &directory, &upgrade.track.video_id)
                        else {
                            update_pipeline(&weak, generation, "YouTube Music");
                            return;
                        };
                        let file_path = playlist_file.to_string_lossy().into_owned();
                        if !swap_to_mpv_upgrade(
                            &weak,
                            MpvUpgrade {
                                generation,
                                index,
                                video_id: &track.video_id,
                                upgrade_track: upgrade.track,
                                source: &file_path,
                                stream_file: Some(playlist_file.clone()),
                                reason: native_error,
                            },
                        ) {
                            let _ = fs::remove_file(&playlist_file);
                            update_pipeline(&weak, generation, "YouTube Music");
                        }
                    }
                }
            }
            Err(_) => {
                // Manifest streams (.m3u8/.mpd) or unstreamable URLs hand off to MPV via a 0600 playlist file.
                let Ok(playlist_file) =
                    stream::write_mpv_url_file(&url, &directory, &upgrade.track.video_id)
                else {
                    update_pipeline(&weak, generation, "YouTube Music");
                    return;
                };
                let playlist_path = playlist_file.to_string_lossy().into_owned();
                if !swap_to_mpv_upgrade(
                    &weak,
                    MpvUpgrade {
                        generation,
                        index,
                        video_id: &track.video_id,
                        upgrade_track: upgrade.track,
                        source: &playlist_path,
                        stream_file: Some(playlist_file.clone()),
                        reason: "add-on stream opened directly by MPV".into(),
                    },
                ) {
                    let _ = fs::remove_file(&playlist_file);
                    update_pipeline(&weak, generation, "YouTube Music");
                }
            }
        }
    });
}

fn play_tracks(tracks: Vec<Track>, selected: usize, state: &Arc<Mutex<DaemonState>>) -> Response {
    if tracks.is_empty() {
        return Response::failure("there are no playable search results");
    }
    if selected >= tracks.len() {
        return Response::failure("the selected search result is no longer available");
    }
    with_state(state, |state| {
        state.replace_queue(tracks, selected)?;
        state.status().map(Some)
    })
}

fn enqueue_track(
    mut tracks: Vec<Track>,
    selected: usize,
    state: &Arc<Mutex<DaemonState>>,
) -> Response {
    if tracks.is_empty() {
        return Response::failure("there are no search results to queue");
    }
    if selected >= tracks.len() {
        return Response::failure("the selected search result is no longer available");
    }
    let track = tracks.swap_remove(selected);
    with_state(state, |state| {
        state.queue.push(track);
        state.status().map(Some)
    })
}

/// Insert the selected track right after the current one ("Play next").
fn enqueue_track_next(
    mut tracks: Vec<Track>,
    selected: usize,
    state: &Arc<Mutex<DaemonState>>,
) -> Response {
    if tracks.is_empty() {
        return Response::failure("there are no search results to queue");
    }
    if selected >= tracks.len() {
        return Response::failure("the selected search result is no longer available");
    }
    let track = tracks.swap_remove(selected);
    with_state(state, |state| {
        let at = match state.index {
            Some(i) => (i + 1).min(state.queue.len()),
            None => 0,
        };
        state.queue.insert(at, track);
        state.status().map(Some)
    })
}

fn with_state<F>(state: &Arc<Mutex<DaemonState>>, action: F) -> Response
where
    F: FnOnce(&mut DaemonState) -> Result<Option<Status>, String>,
{
    with_state_mode(state, true, action)
}

fn with_state_mode<F>(state: &Arc<Mutex<DaemonState>>, notify: bool, action: F) -> Response
where
    F: FnOnce(&mut DaemonState) -> Result<Option<Status>, String>,
{
    match state.lock() {
        Ok(state) if state.shutting_down => {
            Response::failure("BitBar is shutting down; retry in a moment")
        }
        Ok(mut state) => match action(&mut state) {
            Ok(status) => {
                if notify {
                    state.notify_mpris();
                }
                Response::success(status)
            }
            Err(error) => Response::failure(error),
        },
        Err(_) => Response::failure("daemon state is unavailable"),
    }
}

pub fn follow(mut on_status: impl FnMut(Option<Status>) -> bool) {
    loop {
        let Ok(path) = socket_path() else {
            if !on_status(None) {
                return;
            }
            thread::sleep(std::time::Duration::from_millis(500));
            continue;
        };
        let Ok(mut stream) = ipc::connect(&path) else {
            if !on_status(None) {
                return;
            }
            thread::sleep(std::time::Duration::from_millis(500));
            continue;
        };
        let _ = stream.set_write_timeout(Some(ipc::REQUEST_TIMEOUT));
        let req = Request::simple("follow");
        if serde_json::to_writer(&mut stream, &req).is_err()
            || stream.write_all(b"\n").is_err()
            || stream.flush().is_err()
        {
            if !on_status(None) {
                return;
            }
            thread::sleep(std::time::Duration::from_millis(500));
            continue;
        }
        let reader = BufReader::new(stream);
        for line in reader.lines() {
            let Ok(raw) = line else {
                break;
            };
            let Ok(resp) = serde_json::from_str::<Response>(&raw) else {
                continue;
            };
            if resp.ok && !on_status(resp.status) {
                return;
            }
        }
        if !on_status(None) {
            return;
        }
        thread::sleep(std::time::Duration::from_millis(500));
    }
}

pub fn send(request: &Request) -> Result<Response, String> {
    let path = socket_path()?;
    let stream = ipc::connect(&path).map_err(|_| "daemon is not running".to_owned())?;
    exchange(stream, request)
}

pub(crate) fn exchange(mut stream: Stream, request: &Request) -> Result<Response, String> {
    stream
        .set_read_timeout(Some(ipc::REQUEST_TIMEOUT))
        .map_err(|_| "could not configure request read timeout")?;
    stream
        .set_write_timeout(Some(ipc::REQUEST_TIMEOUT))
        .map_err(|_| "could not configure request write timeout")?;
    serde_json::to_writer(&mut stream, request)
        .map_err(|_| "could not encode request".to_owned())?;
    stream
        .write_all(b"\n")
        .map_err(|_| "could not send request")?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .map_err(|_| "daemon did not reply")?;
    serde_json::from_str(&line).map_err(|_| "daemon returned an invalid response".to_owned())
}

pub fn start_if_needed() -> Result<(), String> {
    let executable =
        std::env::current_exe().map_err(|_| "could not locate the bitbar executable")?;
    start_exe_if_needed(&executable)
}

fn open_daemon_log_stderr() -> std::process::Stdio {
    if crate::timing::debug_enabled() {
        return std::process::Stdio::inherit();
    }
    let Ok(dir) = runtime_dir() else {
        return std::process::Stdio::null();
    };
    if crate::platform::create_private_dir(&dir).is_err() {
        return std::process::Stdio::null();
    }
    let log_path = dir.join("daemon.log");
    let truncate = fs::metadata(&log_path).is_ok_and(|m| m.len() > 256 * 1024);
    let mut opts = fs::OpenOptions::new();
    opts.create(true).write(true);
    if truncate {
        opts.truncate(true);
    } else {
        opts.append(true);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(log_path)
        .map(std::process::Stdio::from)
        .unwrap_or_else(|_| std::process::Stdio::null())
}

pub fn start_exe_if_needed(executable: &Path) -> Result<(), String> {
    if let Ok(path) = socket_path() {
        if ipc::connect(&path).is_ok() {
            return Ok(());
        }
    }
    let mut cmd = std::process::Command::new(executable);
    crate::platform::configure_detached(&mut cmd);
    let stderr_cfg = open_daemon_log_stderr();
    cmd.args(["daemon", "run"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(stderr_cfg)
        .spawn()
        .map_err(|_| "could not start the background daemon")?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        if let Ok(path) = socket_path() {
            if ipc::connect(&path).is_ok() {
                return Ok(());
            }
        }
        if std::time::Instant::now() >= deadline {
            return Err(
                "background daemon did not start; run `bitbar daemon run` to see the error".into(),
            );
        }
        thread::sleep(std::time::Duration::from_millis(50));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_limiter_releases_permits() {
        let limiter = Arc::new(ClientLimiter::default());
        let mut permits = Vec::new();
        for _ in 0..MAX_DAEMON_CLIENTS {
            permits.push(
                ClientLimiter::try_acquire(&limiter).expect("client slot should be available"),
            );
        }
        assert!(ClientLimiter::try_acquire(&limiter).is_none());
        drop(permits.pop());
        assert!(ClientLimiter::try_acquire(&limiter).is_some());
    }

    #[test]
    fn bad_json_request_gets_safe_error_response() {
        let request: Result<Request, _> = serde_json::from_str("not-json");
        assert!(request.is_err());
        let response = Response::failure("invalid request");
        let value = serde_json::to_value(response).unwrap();
        assert_eq!(value["ok"], false);
        assert_eq!(value["error"], "invalid request");
    }

    #[test]
    fn status_includes_the_upcoming_track_for_the_mini_player() {
        let track = |video_id: &str, title: &str| Track {
            video_id: video_id.into(),
            title: title.into(),
            artist: "Artist".into(),
            album: String::new(),
            duration: Some(120),
            source: "ytmusic".into(),
            quality: String::new(),
            thumbnail: String::new(),
            playback_url: None,
        };
        let mut state = DaemonState::new(PathBuf::from("/tmp/bitchord-status-test"));
        state.queue = vec![track("current", "Current song"), track("next", "Next song")];
        state.index = Some(0);
        let status = state.status().unwrap();
        assert_eq!(status.text, "Artist — Current song");
        assert_eq!(status.next_track.as_ref().unwrap().title, "Next song");
        assert_eq!(
            status
                .up_next
                .iter()
                .map(|track| track.title.as_str())
                .collect::<Vec<_>>(),
            ["Next song"]
        );
        assert!(!status.shuffle);
        assert!(!status.repeat);
    }

    #[test]
    fn repeat_wraps_next_and_previous_queue_indices() {
        assert_eq!(next_queue_index(1, 3, false), Some(2));
        assert_eq!(next_queue_index(2, 3, false), None);
        assert_eq!(next_queue_index(2, 3, true), Some(0));
        assert_eq!(previous_queue_index(1, 3, false), Some(0));
        assert_eq!(previous_queue_index(0, 3, false), None);
        assert_eq!(previous_queue_index(0, 3, true), Some(2));
    }

    #[test]
    fn mini_queue_rows_and_repeat_share_the_same_indices() {
        assert_eq!(upcoming_index(Some(2), 3, true, 0), Some(0));
        assert_eq!(upcoming_index(Some(1), 3, true, 1), Some(0));
        assert_eq!(upcoming_index(Some(1), 3, false, 1), None);
        assert_eq!(upcoming_index(None, 3, false, 2), Some(2));
        assert_eq!(upcoming_index(Some(0), 0, true, 0), None);
    }

    #[test]
    fn natural_end_advances_wraps_and_preserves_position_on_failure() {
        let track = |id: &str| Track {
            video_id: id.into(),
            title: id.into(),
            artist: String::new(),
            album: String::new(),
            duration: Some(1),
            source: "ytmusic".into(),
            quality: String::new(),
            thumbnail: String::new(),
            playback_url: None,
        };
        let mut state = DaemonState::test_queue(vec![track("first"), track("second")]);
        let loaded = |state: &mut DaemonState, index| {
            state.index = Some(index);
            Ok(())
        };
        state.handle_playback_end(PlaybackEnd::Finished, loaded);
        assert_eq!(state.index, Some(1));
        state.handle_playback_end(PlaybackEnd::Finished, |_, _| panic!("repeat is off"));
        assert_eq!(state.index, Some(1));
        state.repeat = true;
        state.handle_playback_end(PlaybackEnd::Finished, |_, index| {
            assert_eq!(index, 0);
            Err("fixture unavailable".into())
        });
        assert_eq!(state.index, Some(1));
        assert!(state.backend_reason.contains("Could not advance queue"));
        state.handle_playback_end(PlaybackEnd::Finished, loaded);
        assert_eq!(state.index, Some(0));
        state.handle_playback_end(PlaybackEnd::Failed, |_, _| {
            panic!("a backend error is not natural EOF")
        });
        assert_eq!(state.index, Some(0));
    }

    #[test]
    fn follow_stream_emits_initial_and_wakes_on_state_change() {
        let temp = std::env::temp_dir().join(format!(
            "bitchord-follow-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(&temp).unwrap();
        let sock = temp.join("daemon.sock");
        let listener = Listener::bind(&sock).unwrap();

        let state = Arc::new(Mutex::new(DaemonState::test_queue(vec![Track {
            video_id: "vid1".into(),
            title: "Song One".into(),
            artist: "Artist A".into(),
            album: String::new(),
            duration: Some(180),
            source: "ytmusic".into(),
            quality: String::new(),
            thumbnail: String::new(),
            playback_url: None,
        }])));
        let server_state = Arc::clone(&state);
        let exit_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let server_handle = thread::spawn(move || {
            let stream = listener.accept().unwrap();
            let _ = serve_client(stream, server_state, exit_flag);
        });

        let mut client = ipc::connect(&sock).unwrap();
        serde_json::to_writer(&mut client, &Request::simple("follow")).unwrap();
        client.write_all(b"\n").unwrap();
        client.flush().unwrap();

        let mut reader = BufReader::new(client);
        let mut first_line = String::new();
        reader.read_line(&mut first_line).unwrap();
        let first: Response = serde_json::from_str(&first_line).unwrap();
        assert!(first.ok);
        assert_eq!(
            first
                .status
                .as_ref()
                .and_then(|s| s.track.as_ref())
                .map(|t| t.title.as_str()),
            Some("Song One")
        );

        {
            let mut g = state.lock().unwrap();
            g.shuffle = true;
            g.notify_mpris();
        }
        let mut second_line = String::new();
        reader.read_line(&mut second_line).unwrap();
        let second: Response = serde_json::from_str(&second_line).unwrap();
        assert!(second.status.as_ref().unwrap().shuffle);

        {
            let mut g = state.lock().unwrap();
            g.shutting_down = true;
            g.notify_bar();
        }
        let _ = server_handle.join();
        let _ = fs::remove_dir_all(&temp);
    }

    #[test]
    fn decode_panic_recovery_advances_to_next_track() {
        let track = |id: &str| Track {
            video_id: id.into(),
            title: id.into(),
            artist: String::new(),
            album: String::new(),
            duration: Some(120),
            source: "ytmusic".into(),
            quality: String::new(),
            thumbnail: String::new(),
            playback_url: None,
        };
        let mut state = DaemonState::test_queue(vec![track("broken"), track("next_ok")]);
        state.handle_playback_end(PlaybackEnd::Panicked, |state, index| {
            state.index = Some(index);
            Ok(())
        });
        assert_eq!(state.index, Some(1));
    }

    #[test]
    fn shuffle_keeps_the_current_track_and_toggles_status() {
        let track = |id: &str| Track {
            video_id: id.into(),
            title: id.into(),
            artist: "Artist".into(),
            album: String::new(),
            duration: Some(120),
            source: "ytmusic".into(),
            quality: String::new(),
            thumbnail: String::new(),
            playback_url: None,
        };
        let mut state = DaemonState::new(PathBuf::from("/tmp/bitchord-shuffle-test"));
        state.queue = vec![track("current"), track("a"), track("b"), track("c")];
        state.index = Some(0);
        state.shuffle_upcoming();
        assert_eq!(state.current().unwrap().video_id, "current");
        let mut upcoming: Vec<_> = state
            .queue
            .iter()
            .skip(1)
            .map(|track| track.video_id.as_str())
            .collect();
        upcoming.sort_unstable();
        assert_eq!(upcoming, ["a", "b", "c"]);
    }

    #[test]
    fn shuffle_and_repeat_commands_toggle_status_flags() {
        let state = Arc::new(Mutex::new(DaemonState::new(PathBuf::from(
            "/tmp/bitchord-toggle-test",
        ))));
        for command in ["shuffle", "repeat"] {
            let response = dispatch(
                Request {
                    cmd: command.into(),
                    query: String::new(),
                    value: None,
                    tracks: Vec::new(),
                    index: 0,
                },
                &state,
            );
            let status = response.status.expect("toggle returns status");
            if command == "shuffle" {
                assert!(status.shuffle);
            } else {
                assert!(status.repeat);
            }
        }
    }

    #[test]
    fn append_similar_tracks_deduplicates_queue_and_recent_history() {
        let track = |id: &str| Track {
            video_id: id.into(),
            title: id.into(),
            artist: "Artist".into(),
            album: String::new(),
            duration: Some(120),
            source: "ytmusic".into(),
            quality: String::new(),
            thumbnail: String::new(),
            playback_url: None,
        };
        let mut state = DaemonState::test_queue(vec![track("q1"), track("q2")]);
        state.record_played("hist1");
        let added = state.append_similar_tracks(vec![
            track("q1"),
            track("hist1"),
            track("new1"),
            track("new2"),
            track("new1"),
        ]);
        assert_eq!(added, 2);
        let ids: Vec<_> = state.queue.iter().map(|t| t.video_id.as_str()).collect();
        assert_eq!(ids, ["q1", "q2", "new1", "new2"]);
    }
}
