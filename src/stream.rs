//! Resolve a YouTube Music song: native InnerTube player clients first,
//! then yt-dlp with JavaScript runtimes. Native URLs are downloaded to a private runtime file so
//! Symphonia/CPAL can decode them without relying on MPV's optional ytdl hook.

use reqwest::blocking::Client;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use url::Url;

use crate::cipher;
use crate::stream_source::{HttpStreamConfig, StreamingMediaSource, DEFAULT_PREFETCH_CHUNK_BYTES};
use crate::timing::{
    self, PlayTiming, PATH_NATIVE_CIPHER, PATH_NATIVE_READY, PATH_YTDLP, SOURCE_YTDLP,
};
use crate::track::Track;

const YOUTUBE_PLAYER: &str = "https://www.youtube.com/youtubei/v1/player?prettyPrint=false";
const YOUTUBE_VISITOR_EP: &str = "https://www.youtube.com/youtubei/v1/visitor_id?prettyPrint=false";
const USER_AGENT_VISIONOS: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15";
const USER_AGENT_ANDROID_VR: &str =
    "com.google.android.apps.youtube.vr.pico/1.73.21 (Linux; U; Android 10; A8110 Build/QKQ1) gzip";

static VISITOR_DATA: std::sync::OnceLock<std::sync::Mutex<Option<String>>> =
    std::sync::OnceLock::new();

/// Output device sample rate reported by the warm audio engine. Used to prefer
/// stream formats that decode without resampling (0 = unknown).
static OUTPUT_SAMPLE_RATE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Called once by the audio engine when the output device format is known.
pub fn note_output_sample_rate(rate: u32) {
    OUTPUT_SAMPLE_RATE.store(rate, std::sync::atomic::Ordering::Relaxed);
}

fn output_sample_rate() -> Option<u32> {
    match OUTPUT_SAMPLE_RATE.load(std::sync::atomic::Ordering::Relaxed) {
        0 => None,
        rate => Some(rate),
    }
}

pub fn remember_visitor_data(visitor: &str) {
    let trimmed = visitor.trim();
    if trimmed.is_empty() || trimmed.len() > 512 || trimmed.bytes().any(|b| b.is_ascii_control()) {
        return;
    }
    let cache = VISITOR_DATA.get_or_init(|| std::sync::Mutex::new(None));
    if let Ok(mut guard) = cache.lock() {
        *guard = Some(trimmed.to_owned());
    }
}

fn cached_visitor_data() -> Option<String> {
    let cache = VISITOR_DATA.get_or_init(|| std::sync::Mutex::new(None));
    cache.lock().ok().and_then(|guard| guard.clone())
}

fn fetch_visitor_data(client: &Client) -> Option<String> {
    if let Some(cached) = cached_visitor_data() {
        return Some(cached);
    }
    let body = json!({
        "context": {
            "client": {
                "clientName": "WEB",
                "clientVersion": "2.20250101.00.00"
            }
        }
    });
    let response = client
        .post(YOUTUBE_VISITOR_EP)
        .header("Content-Type", "application/json")
        .json(&body)
        .send()
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let json: Value = response.json().ok()?;
    let visitor = json
        .pointer("/responseContext/visitorData")
        .and_then(Value::as_str)?;
    remember_visitor_data(visitor);
    Some(visitor.to_owned())
}

#[derive(Clone, Copy)]
struct PlayerProfile {
    name: &'static str,
    version: &'static str,
    client_id: &'static str,
    user_agent: &'static str,
    os_name: &'static str,
    os_version: &'static str,
    make: &'static str,
    model: &'static str,
    sdk: u32,
}

const NATIVE_PROFILES: &[PlayerProfile] = &[
    PlayerProfile {
        name: "VISIONOS",
        version: "1.02",
        client_id: "101",
        user_agent: USER_AGENT_VISIONOS,
        os_name: "visionOS",
        os_version: "26.5.23O471",
        make: "Apple",
        model: "RealityDevice17,1",
        sdk: 0,
    },
    PlayerProfile {
        name: "ANDROID_VR",
        version: "1.73.21",
        client_id: "28",
        user_agent: USER_AGENT_ANDROID_VR,
        os_name: "Android",
        os_version: "10",
        make: "Pico",
        model: "A8110",
        sdk: 29,
    },
];

const CIPHER_PROFILES: &[PlayerProfile] = &[
    PlayerProfile {
        name: "TVHTML5",
        version: "7.20250101.00.00",
        client_id: "7",
        user_agent: "Mozilla/5.0 (ChromiumStylePlatform) Cobalt/Version",
        os_name: "Linux",
        os_version: "0",
        make: "Generic",
        model: "SmartTV",
        sdk: 0,
    },
    PlayerProfile {
        name: "WEB_REMIX",
        version: "1.20250101.01.00",
        client_id: "67",
        user_agent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/131.0 Safari/537.36",
        os_name: "Linux",
        os_version: "0",
        make: "",
        model: "",
        sdk: 0,
    },
];

#[derive(Clone, Debug)]
struct ResolvedStream {
    profile_name: &'static str,
    path_code: u8,
    url: String,
    user_agent: String,
    origin: String,
    referer: String,
    #[cfg_attr(not(test), allow(dead_code))]
    visitor: Option<String>,
    hint_ext: Option<&'static str>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum ResolveStage {
    Ready,
    Deciphered,
}

type ResolveKey = (usize, String, String, ResolveStage);

struct SharedResolveState {
    done: bool,
    stream: Option<ResolvedStream>,
}

struct SharedResolveEntry {
    state: Mutex<SharedResolveState>,
    changed: Condvar,
}

fn shared_resolves() -> &'static Mutex<HashMap<ResolveKey, Arc<SharedResolveEntry>>> {
    static RESOLVES: OnceLock<Mutex<HashMap<ResolveKey, Arc<SharedResolveEntry>>>> =
        OnceLock::new();
    RESOLVES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn finish_shared_resolve(
    key: &ResolveKey,
    entry: &Arc<SharedResolveEntry>,
    stream: Option<ResolvedStream>,
) {
    if let Ok(mut state) = entry.state.lock() {
        state.stream = stream;
        state.done = true;
        entry.changed.notify_all();
    }
    if let Ok(mut entries) = shared_resolves().lock() {
        entries.remove(key);
    }
}

fn run_shared_resolve<F>(
    resolver: &'static Client,
    video_id: &str,
    quality: &str,
    stage: ResolveStage,
    resolve: F,
) -> Option<ResolvedStream>
where
    F: FnOnce() -> Option<ResolvedStream>,
{
    let key = (
        resolver as *const Client as usize,
        video_id.to_owned(),
        quality.to_owned(),
        stage,
    );
    let (entry, leader) = {
        let mut entries = match shared_resolves().lock() {
            Ok(entries) => entries,
            Err(_) => return resolve(),
        };
        match entries.entry(key.clone()) {
            std::collections::hash_map::Entry::Occupied(occupied) => {
                (Arc::clone(occupied.get()), false)
            }
            std::collections::hash_map::Entry::Vacant(vacant) => {
                let entry = Arc::new(SharedResolveEntry {
                    state: Mutex::new(SharedResolveState {
                        done: false,
                        stream: None,
                    }),
                    changed: Condvar::new(),
                });
                vacant.insert(Arc::clone(&entry));
                (entry, true)
            }
        }
    };
    if !leader {
        let mut state = entry.state.lock().ok()?;
        while !state.done {
            state = entry.changed.wait(state).ok()?;
        }
        return state.stream.clone();
    }
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(resolve)) {
        Ok(stream) => {
            finish_shared_resolve(&key, &entry, stream.clone());
            stream
        }
        Err(payload) => {
            finish_shared_resolve(&key, &entry, None);
            std::panic::resume_unwind(payload)
        }
    }
}

struct NativeResolve {
    resolver: &'static Client,
    video_id: String,
    profile: PlayerProfile,
    quality: String,
    visitor: Option<String>,
    cookie: Option<reqwest::header::HeaderValue>,
    allow_cipher: bool,
    sts: Option<u32>,
}

struct ResolveJob {
    request: NativeResolve,
    response: std::sync::mpsc::Sender<Result<Option<ResolvedStream>, String>>,
}

const RESOLVER_WORKERS: usize = 2;

fn resolver_sender() -> &'static std::sync::mpsc::Sender<ResolveJob> {
    static SENDER: OnceLock<std::sync::mpsc::Sender<ResolveJob>> = OnceLock::new();
    SENDER.get_or_init(|| {
        let (sender, receiver) = std::sync::mpsc::channel();
        let receiver = Arc::new(Mutex::new(receiver));
        for index in 0..RESOLVER_WORKERS {
            let receiver = Arc::clone(&receiver);
            let _ = std::thread::Builder::new()
                .name(format!("bitbar-resolver-{index}"))
                .spawn(move || loop {
                    let job = {
                        let Ok(receiver) = receiver.lock() else {
                            return;
                        };
                        receiver.recv()
                    };
                    let Ok(job) = job else {
                        return;
                    };
                    let ResolveJob { request, response } = job;
                    let NativeResolve {
                        resolver,
                        video_id,
                        profile,
                        quality,
                        visitor,
                        cookie,
                        allow_cipher,
                        sts,
                    } = request;
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        resolve_native_at(
                            resolver,
                            YOUTUBE_PLAYER,
                            &video_id,
                            &profile,
                            &quality,
                            visitor.as_deref(),
                            cookie.as_ref(),
                            allow_cipher,
                            sts,
                        )
                    }));
                    let result = match result {
                        Ok(result) => result,
                        Err(_) => Err("native resolver worker panicked".to_owned()),
                    };
                    let _ = response.send(result);
                });
        }
        sender
    })
}

fn enqueue_native_resolve(
    request: NativeResolve,
    response: std::sync::mpsc::Sender<Result<Option<ResolvedStream>, String>>,
) -> Result<(), String> {
    resolver_sender()
        .send(ResolveJob { request, response })
        .map_err(|_| "native resolver workers are unavailable".to_owned())
}

#[allow(clippy::too_many_arguments)]
fn resolve_native_at_pooled(
    resolver: &'static Client,
    video_id: &str,
    profile: &PlayerProfile,
    quality: &str,
    visitor: Option<&str>,
    cookie: Option<&reqwest::header::HeaderValue>,
    allow_cipher: bool,
    sts: Option<u32>,
) -> Result<Option<ResolvedStream>, String> {
    let (sender, receiver) = std::sync::mpsc::channel();
    enqueue_native_resolve(
        NativeResolve {
            resolver,
            video_id: video_id.to_owned(),
            profile: *profile,
            quality: quality.to_owned(),
            visitor: visitor.map(str::to_owned),
            cookie: cookie.cloned(),
            allow_cipher,
            sts,
        },
        sender,
    )?;
    receiver
        .recv()
        .map_err(|_| "native resolver worker stopped".to_owned())?
}

const URL_CACHE_CAPACITY: usize = 32;
const URL_CACHE_MAX_TTL_SECS: u64 = 3600;
const URL_CACHE_DEFAULT_TTL_SECS: u64 = 3540;
const URL_CACHE_SAFETY_MARGIN_SECS: u64 = 60;

struct UrlCacheEntry {
    stream: ResolvedStream,
    expires_at: Instant,
    last_used: u64,
}

struct UrlLruCache {
    clock: u64,
    entries: HashMap<(String, String), UrlCacheEntry>,
}

impl UrlLruCache {
    fn new() -> Self {
        Self {
            clock: 0,
            entries: HashMap::with_capacity(URL_CACHE_CAPACITY),
        }
    }

    fn get(&mut self, video_id: &str, quality: &str, now: Instant) -> Option<ResolvedStream> {
        let key = (video_id.to_owned(), quality.to_owned());
        if self
            .entries
            .get(&key)
            .is_some_and(|entry| entry.expires_at <= now)
        {
            self.entries.remove(&key);
            return None;
        }
        self.clock = self.clock.wrapping_add(1);
        let tick = self.clock;
        let entry = self.entries.get_mut(&key)?;
        entry.last_used = tick;
        Some(entry.stream.clone())
    }

    fn put(
        &mut self,
        video_id: &str,
        quality: &str,
        stream: ResolvedStream,
        now: Instant,
        ttl: Duration,
    ) {
        if ttl.is_zero() {
            return;
        }
        let key = (video_id.to_owned(), quality.to_owned());
        self.entries.retain(|_, entry| entry.expires_at > now);
        if !self.entries.contains_key(&key) && self.entries.len() >= URL_CACHE_CAPACITY {
            if let Some(lru_key) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(k, _)| k.clone())
            {
                self.entries.remove(&lru_key);
            }
        }
        self.clock = self.clock.wrapping_add(1);
        self.entries.insert(
            key,
            UrlCacheEntry {
                stream,
                expires_at: now + ttl,
                last_used: self.clock,
            },
        );
    }

    fn remove(&mut self, video_id: &str, quality: &str) {
        self.entries
            .remove(&(video_id.to_owned(), quality.to_owned()));
    }
}

fn parse_url_ttl(raw_url: &str, now_epoch_secs: u64) -> Duration {
    let expire_secs = Url::parse(raw_url).ok().and_then(|parsed| {
        parsed
            .query_pairs()
            .find(|(k, _)| k == "expire")
            .and_then(|(_, v)| v.parse::<u64>().ok())
    });
    match expire_secs {
        Some(expire) => {
            let remaining = expire.saturating_sub(now_epoch_secs);
            if remaining <= URL_CACHE_SAFETY_MARGIN_SECS {
                Duration::ZERO
            } else {
                let safe = (remaining - URL_CACHE_SAFETY_MARGIN_SECS).min(URL_CACHE_MAX_TTL_SECS);
                Duration::from_secs(safe)
            }
        }
        None => Duration::from_secs(URL_CACHE_DEFAULT_TTL_SECS),
    }
}

fn url_cache() -> &'static Mutex<UrlLruCache> {
    static CACHE: OnceLock<Mutex<UrlLruCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(UrlLruCache::new()))
}

fn url_cache_get(video_id: &str, quality: &str) -> Option<ResolvedStream> {
    url_cache()
        .lock()
        .ok()
        .and_then(|mut c| c.get(video_id, quality, Instant::now()))
}

fn url_cache_put(video_id: &str, quality: &str, stream: ResolvedStream) {
    let now_epoch = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let ttl = parse_url_ttl(&stream.url, now_epoch);
    if let Ok(mut c) = url_cache().lock() {
        c.put(video_id, quality, stream, Instant::now(), ttl);
    }
}

fn url_cache_invalidate(video_id: &str, quality: &str) {
    if let Ok(mut c) = url_cache().lock() {
        c.remove(video_id, quality);
    }
}

struct PrefetchSlot {
    generation: u64,
    pending: Option<(u64, String, String)>,
}

fn prefetch_coordinator() -> &'static Arc<(Mutex<PrefetchSlot>, Condvar)> {
    static COORD: OnceLock<Arc<(Mutex<PrefetchSlot>, Condvar)>> = OnceLock::new();
    COORD.get_or_init(|| {
        let shared = Arc::new((
            Mutex::new(PrefetchSlot {
                generation: 0,
                pending: None,
            }),
            Condvar::new(),
        ));
        let worker_shared = Arc::clone(&shared);
        let _ = std::thread::Builder::new()
            .name("bitbar-url-prefetch".into())
            .spawn(move || prefetch_worker_loop(&worker_shared));
        shared
    })
}

fn prefetch_worker_loop(shared: &Arc<(Mutex<PrefetchSlot>, Condvar)>) {
    let (lock, cv) = (&shared.0, &shared.1);
    loop {
        let (job_gen, video_id, quality) = {
            let mut guard = match lock.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            while guard.pending.is_none() {
                guard = match cv.wait(guard) {
                    Ok(g) => g,
                    Err(_) => return,
                };
            }
            guard.pending.take().unwrap()
        };
        if url_cache_get(&video_id, &quality).is_some() {
            continue;
        }
        let Ok(resolver) = resolver_client() else {
            continue;
        };
        if let Some(stream) = resolve_stream_native(resolver, &video_id, &quality) {
            let still_current = lock.lock().ok().is_some_and(|g| g.generation == job_gen);
            if still_current {
                url_cache_put(&video_id, &quality, stream);
            }
        }
    }
}

/// Queue a background URL resolution for `video_id`, cancelling any unstarted previous
/// prefetch target and enforcing at most one in-flight resolve at a time.
pub fn request_prefetch_resolve(video_id: &str, quality: &str) {
    if validate_video_id(video_id).is_err() || url_cache_get(video_id, quality).is_some() {
        return;
    }
    let shared = prefetch_coordinator();
    if let Ok(mut guard) = shared.0.lock() {
        guard.generation = guard.generation.wrapping_add(1);
        let next_gen = guard.generation;
        guard.pending = Some((next_gen, video_id.to_owned(), quality.to_owned()));
        shared.1.notify_one();
    }
}

fn stream_client() -> Result<&'static Client, String> {
    static CLIENT: std::sync::OnceLock<Result<Client, String>> = std::sync::OnceLock::new();
    CLIENT
        .get_or_init(|| {
            crate::tls::ensure_ring_provider();
            Client::builder()
                .connect_timeout(Duration::from_secs(6))
                .timeout(Duration::from_secs(12))
                .build()
                .map_err(|_| "could not initialize the stream client".to_owned())
        })
        .as_ref()
        .map_err(Clone::clone)
}

fn resolver_client() -> Result<&'static Client, String> {
    static CLIENT: std::sync::OnceLock<Result<Client, String>> = std::sync::OnceLock::new();
    CLIENT
        .get_or_init(|| {
            crate::tls::ensure_ring_provider();
            Client::builder()
                .timeout(Duration::from_secs(20))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .map_err(|_| "could not initialize the YouTube player client".to_owned())
        })
        .as_ref()
        .map_err(Clone::clone)
}

/// Last player profile that produced a stream this session; tried first on the
/// next resolve so the steady state costs one round trip.
static LAST_GOOD_PROFILE: OnceLock<Mutex<Option<&'static str>>> = OnceLock::new();

fn last_good_profile() -> Option<&'static str> {
    let cache = LAST_GOOD_PROFILE.get_or_init(|| Mutex::new(None));
    cache.lock().ok().and_then(|guard| *guard)
}

fn remember_good_profile(name: &'static str) {
    let cache = LAST_GOOD_PROFILE.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = cache.lock() {
        *guard = Some(name);
    }
}

/// Profile order with the sticky winner first (stable within the rest).
fn profile_order(base: &'static [PlayerProfile]) -> Vec<&'static PlayerProfile> {
    let last = last_good_profile();
    let mut out: Vec<&'static PlayerProfile> = Vec::with_capacity(base.len());
    if let Some(name) = last {
        out.extend(base.iter().filter(|p| p.name == name));
    }
    out.extend(base.iter().filter(|p| Some(p.name) != last));
    out
}

/// Submit one unauthenticated request per native profile to the bounded worker
/// pool; the first result that yields a stream wins. Remaining queued requests
/// finish in the pool and their results are dropped.
fn race_native_profiles(
    resolver: &'static Client,
    video_id: &str,
    quality: &str,
    visitor: Option<&str>,
) -> Option<ResolvedStream> {
    let profiles = profile_order(NATIVE_PROFILES);
    if profiles.is_empty() {
        return None;
    }
    let (tx, rx) = std::sync::mpsc::channel::<Result<Option<ResolvedStream>, String>>();
    let mut submitted = 0usize;
    for profile in profiles {
        let request = NativeResolve {
            resolver,
            video_id: video_id.to_owned(),
            profile: *profile,
            quality: quality.to_owned(),
            visitor: visitor.map(str::to_owned),
            cookie: None,
            allow_cipher: false,
            sts: None,
        };
        if enqueue_native_resolve(request, tx.clone()).is_err() {
            break;
        }
        submitted += 1;
    }
    drop(tx);
    for _ in 0..submitted {
        match rx.recv() {
            Ok(Ok(Some(stream))) => {
                remember_good_profile(stream.profile_name);
                return Some(stream);
            }
            Ok(Ok(None)) | Ok(Err(_)) => continue,
            Err(_) => break,
        }
    }
    None
}

fn resolve_stream_native(
    resolver: &'static Client,
    video_id: &str,
    quality: &str,
) -> Option<ResolvedStream> {
    resolve_stream_ready(resolver, video_id, quality)
        .or_else(|| resolve_stream_deciphered(resolver, video_id, quality))
}

fn resolve_stream_ready(
    resolver: &'static Client,
    video_id: &str,
    quality: &str,
) -> Option<ResolvedStream> {
    run_shared_resolve(resolver, video_id, quality, ResolveStage::Ready, || {
        resolve_stream_ready_uncached(resolver, video_id, quality)
    })
}

fn resolve_stream_ready_uncached(
    resolver: &'static Client,
    video_id: &str,
    quality: &str,
) -> Option<ResolvedStream> {
    // Stage 1: native ready-URLs (VISIONOS -> ANDROID_VR) raced in parallel.
    // The visitor token is used when already cached but only fetched lazily so a
    // cold resolve does not pay an extra blocking round trip up front.
    let visitor = cached_visitor_data();
    if let Some(stream) = race_native_profiles(resolver, video_id, quality, visitor.as_deref()) {
        return Some(stream);
    }
    let visitor = if visitor.is_none() {
        fetch_visitor_data(resolver)
    } else {
        visitor
    };
    if visitor.is_some() {
        if let Some(stream) = race_native_profiles(resolver, video_id, quality, visitor.as_deref())
        {
            return Some(stream);
        }
    }
    if let Some(cookie) = crate::auth::cookie_header() {
        for profile in profile_order(NATIVE_PROFILES) {
            if let Ok(Some(stream)) = resolve_native_at_pooled(
                resolver,
                video_id,
                profile,
                quality,
                visitor.as_deref(),
                Some(&cookie),
                false,
                None,
            ) {
                remember_good_profile(stream.profile_name);
                return Some(stream);
            }
        }
    }
    None
}

fn resolve_stream_deciphered(
    resolver: &'static Client,
    video_id: &str,
    quality: &str,
) -> Option<ResolvedStream> {
    run_shared_resolve(
        resolver,
        video_id,
        quality,
        ResolveStage::Deciphered,
        || resolve_stream_deciphered_uncached(resolver, video_id, quality),
    )
}

fn resolve_stream_deciphered_uncached(
    resolver: &'static Client,
    video_id: &str,
    quality: &str,
) -> Option<ResolvedStream> {
    let visitor = fetch_visitor_data(resolver);
    let sts = cipher::load_player_program(resolver)
        .ok()
        .and_then(|p| p.sts);
    let cookie = crate::auth::cookie_header();

    let mut profiles = profile_order(NATIVE_PROFILES);
    profiles.extend(profile_order(CIPHER_PROFILES));
    for profile in profiles {
        if let Ok(Some(stream)) = resolve_native_at_pooled(
            resolver,
            video_id,
            profile,
            quality,
            visitor.as_deref(),
            None,
            true,
            sts,
        ) {
            remember_good_profile(stream.profile_name);
            return Some(stream);
        }
        if let Some(ref c) = cookie {
            if let Ok(Some(stream)) = resolve_native_at_pooled(
                resolver,
                video_id,
                profile,
                quality,
                visitor.as_deref(),
                Some(c),
                true,
                sts,
            ) {
                remember_good_profile(stream.profile_name);
                return Some(stream);
            }
        }
    }
    None
}

pub enum PreparedStream {
    Streaming {
        source: StreamingMediaSource,
        hint_ext: Option<&'static str>,
        /// True when the bytes are already warm (prefetched stream) so the
        /// decoder can use the fast prebuffer.
        fast_start: bool,
    },
    File(PathBuf),
}

fn open_resolved_stream(
    client: &Client,
    stream: &ResolvedStream,
    timing: Option<&Arc<PlayTiming>>,
    prefetch_limit_bytes: Option<u64>,
) -> Result<StreamingMediaSource, String> {
    let mut cfg = HttpStreamConfig::for_native(
        stream.url.clone(),
        stream.user_agent.clone(),
        stream.origin.clone(),
        stream.referer.clone(),
        None,
        timing.map(Arc::clone),
    );
    cfg.prefetch_limit_bytes = prefetch_limit_bytes;
    StreamingMediaSource::open(client, cfg)
}

pub fn open_track_timed(
    track: &Track,
    directory: &Path,
    quality: &str,
    timing: Option<&Arc<PlayTiming>>,
) -> Result<PreparedStream, String> {
    if let Some(addon_url) = track.playback_url.as_deref().filter(|s| !s.is_empty()) {
        let source = open_addon_stream_timed(addon_url, timing)?;
        return Ok(PreparedStream::Streaming {
            source,
            hint_ext: None,
            fast_start: false,
        });
    }
    validate_video_id(&track.video_id)?;
    let client = stream_client()?;
    let resolver = resolver_client()?;
    let watch = format!("https://music.youtube.com/watch?v={}", track.video_id);
    if let Some(cached_stream) = url_cache_get(&track.video_id, quality) {
        if let Some(t) = timing {
            t.mark_resolved_path(
                timing::source_from_profile(cached_stream.profile_name),
                cached_stream.path_code,
            );
        }
        if let Ok(source) = open_resolved_stream(client, &cached_stream, timing, None) {
            return Ok(PreparedStream::Streaming {
                source,
                hint_ext: cached_stream.hint_ext,
                fast_start: false,
            });
        }
        url_cache_invalidate(&track.video_id, quality);
    }
    // Fallback chain: (1) native ready-URL -> (2) native with deciphering -> (3) yt-dlp -> (4) mpv.
    for stage in 0..2 {
        let stream_opt = if stage == 0 {
            resolve_stream_ready(resolver, &track.video_id, quality)
        } else {
            resolve_stream_deciphered(resolver, &track.video_id, quality)
        };
        let Some(stream) = stream_opt else {
            continue;
        };
        url_cache_put(&track.video_id, quality, stream.clone());
        if let Some(t) = timing {
            t.mark_resolved_path(
                timing::source_from_profile(stream.profile_name),
                stream.path_code,
            );
        }
        if let Ok(source) = open_resolved_stream(client, &stream, timing, None) {
            timing::log_debug(&format!(
                "resolve video={} path={} client={}",
                track.video_id,
                if stream.path_code == PATH_NATIVE_CIPHER {
                    "native-cipher"
                } else {
                    "native-ready"
                },
                stream.profile_name
            ));
            return Ok(PreparedStream::Streaming {
                source,
                hint_ext: stream.hint_ext,
                fast_start: false,
            });
        }
        url_cache_invalidate(&track.video_id, quality);
    }
    prepare_directory(directory)?;
    timing::log_debug(&format!("resolve video={} path=yt-dlp", track.video_id));
    let path = download_ytdlp(&watch, directory, &track.video_id, quality)?;
    if let Some(t) = timing {
        t.mark_resolved_path(SOURCE_YTDLP, PATH_YTDLP);
        t.mark_first_byte();
    }
    Ok(PreparedStream::File(path))
}

pub fn prefetch_native_chunk(
    video_id: &str,
    quality: &str,
) -> Result<(StreamingMediaSource, Option<&'static str>), String> {
    validate_video_id(video_id)?;
    let client = stream_client()?;
    let resolver = resolver_client()?;
    if let Some(cached_stream) = url_cache_get(video_id, quality) {
        if let Ok(source) = open_resolved_stream(
            client,
            &cached_stream,
            None,
            Some(DEFAULT_PREFETCH_CHUNK_BYTES),
        ) {
            if source.wait_initial_chunk().is_ok() {
                return Ok((source, cached_stream.hint_ext));
            }
        }
        url_cache_invalidate(video_id, quality);
    }
    let stream = resolve_stream_native(resolver, video_id, quality)
        .ok_or_else(|| "could not resolve upcoming track natively".to_owned())?;
    let hint_ext = stream.hint_ext;
    url_cache_put(video_id, quality, stream.clone());
    let source = open_resolved_stream(client, &stream, None, Some(DEFAULT_PREFETCH_CHUNK_BYTES))?;
    source.wait_initial_chunk()?;
    Ok((source, hint_ext))
}

pub fn download_ytdlp_fallback(
    track: &Track,
    directory: &Path,
    quality: &str,
) -> Result<PathBuf, String> {
    validate_video_id(&track.video_id)?;
    prepare_directory(directory)?;
    let watch = format!("https://music.youtube.com/watch?v={}", track.video_id);
    download_ytdlp(&watch, directory, &track.video_id, quality)
}

pub fn open_addon_stream_timed(
    raw_url: &str,
    timing: Option<&Arc<PlayTiming>>,
) -> Result<StreamingMediaSource, String> {
    let url =
        Url::parse(raw_url).map_err(|_| "add-on returned an invalid stream URL".to_owned())?;
    if !matches!(url.scheme(), "http" | "https") || url.username() != "" || url.password().is_some()
    {
        return Err("add-on returned an unsupported stream URL".into());
    }
    let path = url.path().to_ascii_lowercase();
    if path.ends_with(".mpd") || path.ends_with(".m3u8") {
        return Err("manifest streams are handed directly to the MPV fallback".into());
    }
    let client = stream_client()?;
    let cfg = HttpStreamConfig::for_addon(raw_url.to_owned(), timing.map(Arc::clone));
    StreamingMediaSource::open(client, cfg)
}

pub fn write_mpv_url_file(
    raw_url: &str,
    directory: &Path,
    identity: &str,
) -> Result<PathBuf, String> {
    prepare_directory(directory)?;
    let path = unique_output_path(directory, identity, "m3u");
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|_| "could not create temporary MPV playlist".to_owned())?;
    crate::platform::set_private_file_permissions(&path)
        .map_err(|_| "could not secure temporary MPV playlist".to_owned())?;
    writeln!(file, "#EXTM3U\n{raw_url}")
        .map_err(|_| "could not write temporary MPV playlist".to_owned())?;
    file.flush()
        .map_err(|_| "could not flush temporary MPV playlist".to_owned())?;
    Ok(path)
}

fn prepare_directory(directory: &Path) -> Result<(), String> {
    crate::platform::create_private_dir(directory)
        .map_err(|_| "could not secure the private audio directory".to_owned())
}

fn validate_video_id(id: &str) -> Result<(), String> {
    if id.is_empty()
        || id.len() > 128
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err("YouTube Music returned an invalid video identity".into());
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn resolve_native_at(
    client: &Client,
    endpoint: &str,
    video: &str,
    profile: &PlayerProfile,
    quality: &str,
    visitor_in: Option<&str>,
    cookie: Option<&reqwest::header::HeaderValue>,
    allow_cipher: bool,
    sts: Option<u32>,
) -> Result<Option<ResolvedStream>, String> {
    let mut client_context = json!({
        "clientName": profile.name,
        "clientVersion": profile.version,
        "userAgent": profile.user_agent,
        "hl": "en",
        "gl": "US",
        "osName": profile.os_name,
        "osVersion": profile.os_version,
        "deviceMake": profile.make,
        "deviceModel": profile.model,
        "androidSdkVersion": if profile.sdk == 0 { Value::Null } else { json!(profile.sdk) }
    });
    if let Some(v) = visitor_in {
        client_context["visitorData"] = Value::String(v.to_owned());
    }
    let mut body = json!({
        "context": { "client": client_context, "user": {} },
        "videoId": video,
        "contentCheckOk": true,
        "racyCheckOk": true
    });
    if let Some(ts) = sts {
        body["playbackContext"] = json!({
            "contentPlaybackContext": { "signatureTimestamp": ts }
        });
    }
    let mut req = client
        .post(endpoint)
        .header("Content-Type", "application/json")
        .header("User-Agent", profile.user_agent)
        .header("Origin", "https://www.youtube.com")
        .header("Referer", "https://www.youtube.com/")
        .header("X-YouTube-Client-Name", profile.client_id)
        .header("X-YouTube-Client-Version", profile.version);
    if let Some(v) = visitor_in {
        req = req.header("X-Goog-Visitor-Id", v);
    }
    if let Some(cookie) = cookie {
        req = req.header("Cookie", cookie.clone());
    }
    let response = req
        .json(&body)
        .send()
        .map_err(|_| format!("{} InnerTube request failed", profile.name))?;
    if !response.status().is_success() {
        return Ok(None);
    }
    let json: Value = response
        .json()
        .map_err(|_| "YouTube Player response was invalid JSON".to_owned())?;
    let visitor_out = json
        .pointer("/responseContext/visitorData")
        .and_then(Value::as_str)
        .map(str::to_owned);
    if let Some(ref v) = visitor_out {
        remember_visitor_data(v);
    }
    if json
        .pointer("/playabilityStatus/status")
        .and_then(Value::as_str)
        != Some("OK")
    {
        return Ok(None);
    }
    let Some((url, hint_ext, path_code)) =
        choose_audio_format(&json, quality, allow_cipher, || {
            cipher::load_player_program(client)
        })
    else {
        return Ok(None);
    };
    let parsed =
        Url::parse(&url).map_err(|_| "YouTube Player returned an invalid stream URL".to_owned())?;
    if parsed.scheme() != "https"
        || parsed.host_str().is_none()
        || parsed.username() != ""
        || parsed.password().is_some()
    {
        return Ok(None);
    }
    Ok(Some(ResolvedStream {
        profile_name: profile.name,
        path_code,
        url,
        user_agent: profile.user_agent.to_owned(),
        origin: "https://www.youtube.com".into(),
        referer: "https://www.youtube.com/".into(),
        visitor: visitor_out.or_else(|| visitor_in.map(str::to_owned)),
        hint_ext,
    }))
}

#[cfg(test)]
fn choose_audio_url(response: &Value, quality: &str) -> Option<String> {
    choose_audio_format(response, quality, false, || {
        Err("no cipher in ready-url helper".into())
    })
    .map(|(url, _, _)| url)
}

fn choose_audio_format<F>(
    response: &Value,
    quality: &str,
    allow_cipher: bool,
    load_program: F,
) -> Option<(String, Option<&'static str>, u8)>
where
    F: FnOnce() -> Result<cipher::PlayerCipherProgram, String>,
{
    let streaming = response.get("streamingData")?;
    let rank = |format: &Value| -> u64 {
        let itag = format.get("itag").and_then(Value::as_u64).unwrap_or(0);
        // All listed AAC/MP4 and Opus/WebM formats decode natively via Symphonia 0.6.
        match itag {
            140 => 4,
            139 => 3,
            774 => 2,
            251 => 1,
            _ => 0,
        }
    };
    let bitrate = |format: &Value| -> u64 {
        format
            .get("averageBitrate")
            .or_else(|| format.get("bitrate"))
            .and_then(Value::as_u64)
            .unwrap_or(0)
    };
    // Prefer formats whose decoded rate matches the output device (no resampling).
    let format_rate = |format: &Value| -> Option<u32> {
        let raw = format.get("audioSamplingRate")?;
        if let Some(text) = raw.as_str() {
            text.parse::<u32>().ok()
        } else {
            raw.as_u64().map(|rate| rate as u32)
        }
    };
    let rate_match = |format: &Value| -> bool {
        match output_sample_rate() {
            Some(rate) => format_rate(format) == Some(rate),
            None => true,
        }
    };
    let has_direct_url = |f: &&Value| f.get("url").and_then(Value::as_str).is_some();
    let has_cipher = |f: &&Value| {
        f.get("signatureCipher")
            .or_else(|| f.get("cipher"))
            .and_then(Value::as_str)
            .is_some()
    };
    let mut formats: Vec<&Value> = streaming
        .get("adaptiveFormats")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .chain(
            streaming
                .get("formats")
                .and_then(Value::as_array)
                .into_iter()
                .flatten(),
        )
        .filter(|format| {
            format
                .get("mimeType")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .starts_with("audio/")
        })
        .filter(|format| has_direct_url(format) || (allow_cipher && has_cipher(format)))
        .collect();
    match quality {
        "high" => formats.sort_by(|a, b| {
            has_direct_url(a)
                .cmp(&has_direct_url(b))
                .then(rate_match(a).cmp(&rate_match(b)))
                .then(bitrate(a).cmp(&bitrate(b)))
                .then(rank(a).cmp(&rank(b)))
        }),
        "low" => formats.sort_by(|a, b| {
            has_direct_url(a)
                .cmp(&has_direct_url(b))
                .then(bitrate(b).cmp(&bitrate(a)))
                .then(rate_match(a).cmp(&rate_match(b)))
                .then(rank(a).cmp(&rank(b)))
        }),
        _ => formats.sort_by(|a, b| {
            has_direct_url(a)
                .cmp(&has_direct_url(b))
                .then(rate_match(a).cmp(&rate_match(b)))
                .then(rank(a).cmp(&rank(b)))
                .then(bitrate(a).cmp(&bitrate(b)))
        }),
    }
    let chosen = formats.last()?;
    let mime = chosen
        .get("mimeType")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let hint_ext = if mime.contains("audio/mp4") {
        Some("m4a")
    } else if mime.contains("audio/webm") {
        Some("webm")
    } else {
        None
    };
    if let Some(direct) = chosen.get("url").and_then(Value::as_str) {
        return Some((direct.to_owned(), hint_ext, PATH_NATIVE_READY));
    }
    let deciphered = cipher::decipher_format_url(chosen, load_program).ok()?;
    Some((deciphered, hint_ext, PATH_NATIVE_CIPHER))
}

fn download_ytdlp(
    watch_url: &str,
    directory: &Path,
    video: &str,
    quality: &str,
) -> Result<PathBuf, String> {
    let format = match quality {
        "high" => "bestaudio/best",
        "low" => "worstaudio/worst",
        _ => "bestaudio[ext=m4a]/bestaudio[acodec^=mp4a]/bestaudio/best",
    };
    let prefix = file_key(video, "ytdlp");
    let template = directory.join(format!("{prefix}.%(ext)s"));
    let cache_dir = directory.join(".ytdlp-cache");
    let _ = crate::platform::create_private_dir(&cache_dir);
    let mut cmd = Command::new("yt-dlp");
    crate::platform::configure_no_window(&mut cmd);
    let output = cmd
        .args([
            "--no-config",
            "--no-playlist",
            "--no-warnings",
            "--quiet",
            "--no-progress",
            "--socket-timeout",
            "20",
            "--retries",
            "3",
            "--fragment-retries",
            "3",
            "--concurrent-fragments",
            "8",
            "--extractor-args",
            "youtube:player_client=visionos,default",
            "--js-runtimes",
            "deno,quickjs,node",
            "--cache-dir",
        ])
        .arg(&cache_dir)
        .args(["-f", format, "--output"])
        .arg(template)
        .args(["--print", "after_move:filepath"])
        .arg(watch_url)
        .output()
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                "yt-dlp is not installed; install it to play YouTube Music tracks".to_owned()
            } else {
                "could not start yt-dlp".to_owned()
            }
        })?;
    if !output.status.success() {
        cleanup_prefix(directory, &prefix);
        return Err(format!(
            "yt-dlp could not download the audio (exit {})",
            output.status.code().unwrap_or(1)
        ));
    }
    let reported = String::from_utf8_lossy(&output.stdout);
    if let Some(path) = reported
        .lines()
        .map(str::trim)
        .map(PathBuf::from)
        .find(|path| path.is_file())
    {
        crate::platform::set_private_file_permissions(&path)
            .map_err(|_| "could not secure the temporary audio file".to_owned())?;
        return Ok(path);
    }
    let found = fs::read_dir(directory).ok().and_then(|entries| {
        entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .find(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with(&prefix))
            })
    });
    found.ok_or_else(|| {
        cleanup_prefix(directory, &prefix);
        "yt-dlp completed but created no audio file".into()
    })
}

fn unique_output_path(directory: &Path, video: &str, source: &str) -> PathBuf {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    directory.join(format!("{}-{nonce}.audio", file_key(video, source)))
}

fn file_key(video: &str, source: &str) -> String {
    let safe: String = video
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
                ch
            } else {
                '_'
            }
        })
        .collect();
    format!(
        "stream-{source}-{}",
        if safe.is_empty() { "track" } else { &safe }
    )
}

fn cleanup_prefix(directory: &Path, prefix: &str) {
    if let Ok(entries) = fs::read_dir(directory) {
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy().starts_with(prefix) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

#[cfg(test)]
pub fn live_fetch_m4a_and_webm_for_test(
    video_id: &str,
) -> Result<Vec<(&'static str, crate::stream_source::HttpStreamConfig)>, String> {
    let resolver = resolver_client()?;
    let visitor = fetch_visitor_data(resolver);
    let profile = &NATIVE_PROFILES[0];
    let mut client_context = json!({
        "clientName": profile.name,
        "clientVersion": profile.version,
        "userAgent": profile.user_agent,
        "hl": "en",
        "gl": "US",
        "osName": profile.os_name,
        "osVersion": profile.os_version,
        "deviceMake": profile.make,
        "deviceModel": profile.model,
    });
    if let Some(ref v) = visitor {
        client_context["visitorData"] = Value::String(v.clone());
    }
    let body = json!({
        "context": { "client": client_context, "user": {} },
        "videoId": video_id,
        "contentCheckOk": true,
        "racyCheckOk": true
    });
    let mut req = resolver
        .post(YOUTUBE_PLAYER)
        .header("Content-Type", "application/json")
        .header("User-Agent", profile.user_agent)
        .header("Origin", "https://www.youtube.com")
        .header("Referer", "https://www.youtube.com/")
        .header("X-YouTube-Client-Name", profile.client_id)
        .header("X-YouTube-Client-Version", profile.version);
    if let Some(ref v) = visitor {
        req = req.header("X-Goog-Visitor-Id", v);
    }
    let response = req
        .json(&body)
        .send()
        .map_err(|_| "InnerTube test request failed".to_owned())?;
    let json: Value = response
        .json()
        .map_err(|_| "Invalid InnerTube JSON".to_owned())?;
    let formats = json
        .pointer("/streamingData/adaptiveFormats")
        .and_then(Value::as_array)
        .ok_or("no adaptiveFormats")?;
    let mut out = Vec::new();
    for (itag, label) in [(140_u64, "DASH_M4A_140"), (251_u64, "DASH_WEBM_251")] {
        if let Some(url) = formats
            .iter()
            .find(|f| f.get("itag").and_then(Value::as_u64) == Some(itag))
            .and_then(|f| f.get("url").and_then(Value::as_str))
        {
            out.push((
                label,
                crate::stream_source::HttpStreamConfig::for_native(
                    url.to_owned(),
                    profile.user_agent.to_owned(),
                    "https://www.youtube.com".to_owned(),
                    "https://www.youtube.com/".to_owned(),
                    None,
                    None,
                ),
            ));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn selects_ranked_direct_audio_url_and_ignores_cipher_without_decoder() {
        let response = json!({"streamingData":{"adaptiveFormats":[
            {"itag":140,"mimeType":"audio/mp4","url":"https://media.example/aac"},
            {"itag":251,"mimeType":"audio/webm; codecs=\"opus\"","url":"https://media.example/opus"},
            {"itag":251,"mimeType":"audio/webm; codecs=\"opus\"","signatureCipher":"s=secret"}
        ]}});
        assert_eq!(
            choose_audio_url(&response, "auto").as_deref(),
            Some("https://media.example/aac")
        );
        assert_eq!(
            choose_audio_url(&response, "high").as_deref(),
            Some("https://media.example/aac")
        );
    }

    #[test]
    fn quality_mode_selects_high_or_low_bitrate() {
        let response = json!({"streamingData":{"adaptiveFormats":[
            {"itag":140,"mimeType":"audio/mp4","url":"https://media.example/aac-128","bitrate":128000},
            {"itag":251,"mimeType":"audio/webm; codecs=\"opus\"","url":"https://media.example/opus-160","bitrate":160000},
            {"itag":139,"mimeType":"audio/mp4","url":"https://media.example/aac-48","bitrate":48000}
        ]}});
        assert_eq!(
            choose_audio_url(&response, "high").as_deref(),
            Some("https://media.example/opus-160")
        );
        assert_eq!(
            choose_audio_url(&response, "low").as_deref(),
            Some("https://media.example/aac-48")
        );
        assert_eq!(
            choose_audio_url(&response, "auto").as_deref(),
            Some("https://media.example/aac-128")
        );
    }

    #[test]
    fn stream_filenames_do_not_include_paths_or_query_text() {
        assert_eq!(file_key("a/b?secret", "test"), "stream-test-a_b_secret");
    }

    #[test]
    fn unauthenticated_native_resolver_uses_visitor_data_without_cookie() {
        use std::io::Write;
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0_u8; 4096];
            let n = stream.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).into_owned();
            let resp_body = serde_json::json!({
                "playabilityStatus": { "status": "OK" },
                "responseContext": { "visitorData": "vis-out-123" },
                "streamingData": {
                    "adaptiveFormats": [
                        { "itag": 140, "mimeType": "audio/mp4", "url": "https://media.example/audio.m4a" }
                    ]
                }
            })
            .to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{resp_body}",
                resp_body.len()
            );
            stream.write_all(resp.as_bytes()).unwrap();
            req
        });

        let client = Client::builder()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap();
        let endpoint = format!("http://{addr}/youtubei/v1/player");
        let resolved = resolve_native_at(
            &client,
            &endpoint,
            "LfgNorryffc",
            &NATIVE_PROFILES[0],
            "auto",
            Some("vis-in-999"),
            None,
            false,
            None,
        )
        .unwrap()
        .unwrap();

        let captured = handle.join().unwrap();
        let lower = captured.to_ascii_lowercase();
        assert!(lower.contains("x-goog-visitor-id: vis-in-999"));
        assert!(!lower.contains("\ncookie:") && !lower.contains("\r\ncookie:"));
        assert!(captured.contains("\"visitorData\":\"vis-in-999\""));
        assert_eq!(resolved.profile_name, "VISIONOS");
        assert_eq!(resolved.visitor.as_deref(), Some("vis-out-123"));
    }

    #[test]
    fn url_cache_parses_expire_caps_ttl_and_evicts_lru() {
        let now_epoch = 1_700_000_000;
        // Too close to expiry -> zero TTL.
        assert_eq!(
            parse_url_ttl("https://media.example/a?expire=1700000030", now_epoch),
            Duration::ZERO
        );
        // Valid expiry -> minus 60s safety margin, capped at 3600s.
        assert_eq!(
            parse_url_ttl("https://media.example/a?expire=1700001060", now_epoch),
            Duration::from_secs(1000)
        );
        assert_eq!(
            parse_url_ttl("https://media.example/a?expire=1700050000", now_epoch),
            Duration::from_secs(URL_CACHE_MAX_TTL_SECS)
        );
        // Missing expire -> capped under 1 hour.
        assert_eq!(
            parse_url_ttl("https://media.example/a", now_epoch),
            Duration::from_secs(URL_CACHE_DEFAULT_TTL_SECS)
        );

        let now = Instant::now();
        let mut cache = UrlLruCache::new();
        let dummy = |n: usize| ResolvedStream {
            profile_name: "VISIONOS",
            path_code: PATH_NATIVE_READY,
            url: format!("https://media.example/{n}"),
            user_agent: "ua".into(),
            origin: "https://www.youtube.com".into(),
            referer: "https://www.youtube.com/".into(),
            visitor: None,
            hint_ext: Some("m4a"),
        };
        for i in 0..URL_CACHE_CAPACITY {
            cache.put(
                &format!("vid{i}"),
                "auto",
                dummy(i),
                now,
                Duration::from_secs(600),
            );
        }
        // Touch vid0 so vid1 becomes least-recently-used.
        assert!(cache.get("vid0", "auto", now).is_some());
        cache.put("vid_new", "auto", dummy(999), now, Duration::from_secs(600));
        assert!(cache.get("vid0", "auto", now).is_some());
        assert!(cache.get("vid1", "auto", now).is_none());
        assert!(cache.get("vid_new", "auto", now).is_some());
        // Expired entries are dropped immediately on read.
        cache.put("expired", "auto", dummy(1000), now, Duration::from_secs(5));
        assert!(cache
            .get("expired", "auto", now + Duration::from_secs(6))
            .is_none());
    }

    #[test]
    fn decipher_fallback_resolves_signature_cipher_when_ready_url_absent() {
        let response = json!({"streamingData":{"adaptiveFormats":[
            {"itag":140,"mimeType":"audio/mp4; codecs=\"mp4a.40.2\"","signatureCipher":"s=ABCDE&sp=sig&url=https%3A%2F%2Fmedia.example%2Faudio%3Fitag%3D140"}
        ]}});
        // Ready-URL pass discards cipher formats.
        assert!(choose_audio_url(&response, "auto").is_none());

        // Cipher pass deciphers the URL cleanly and tags PATH_NATIVE_CIPHER.
        let prog = cipher::PlayerCipherProgram {
            player_id: "test".into(),
            sts: Some(20000),
            ops: vec![cipher::CipherOp::Reverse, cipher::CipherOp::Splice(1)],
        };
        let (url, hint, path) = choose_audio_format(&response, "auto", true, || Ok(prog))
            .expect("cipher fallback resolved");
        assert_eq!(url, "https://media.example/audio?itag=140&sig=DCBA");
        assert_eq!(hint, Some("m4a"));
        assert_eq!(path, PATH_NATIVE_CIPHER);
    }

    #[test]
    fn fallback_order_tries_ready_then_cipher_then_ytdlp_then_mpv() {
        // 1. Both ready URL and cipher present -> ready URL wins (PATH_NATIVE_READY).
        let both = json!({"streamingData":{"adaptiveFormats":[
            {"itag":140,"mimeType":"audio/mp4","url":"https://media.example/ready"},
            {"itag":140,"mimeType":"audio/mp4","signatureCipher":"s=ABC&sp=sig&url=https%3A%2F%2Fmedia.example%2Fcipher"}
        ]}});
        let (u1, _, p1) =
            choose_audio_format(&both, "auto", true, || unreachable!("cipher unused"))
                .expect("ready URL stage");
        assert_eq!(u1, "https://media.example/ready");
        assert_eq!(p1, PATH_NATIVE_READY);

        // 2. Only cipher present -> ready stage returns None, cipher stage resolves PATH_NATIVE_CIPHER.
        let cipher_only = json!({"streamingData":{"adaptiveFormats":[
            {"itag":140,"mimeType":"audio/mp4","signatureCipher":"s=ABCD&sp=sig&url=https%3A%2F%2Fmedia.example%2Fcipher"}
        ]}});
        assert!(choose_audio_url(&cipher_only, "auto").is_none());
        let (u2, _, p2) = choose_audio_format(&cipher_only, "auto", true, || {
            Ok(cipher::PlayerCipherProgram {
                player_id: "t".into(),
                sts: None,
                ops: vec![cipher::CipherOp::Reverse],
            })
        })
        .expect("cipher stage");
        assert_eq!(u2, "https://media.example/cipher?sig=DCBA");
        assert_eq!(p2, PATH_NATIVE_CIPHER);

        // 3. Cipher decode fails -> returns None so caller falls through to yt-dlp -> mpv.
        let failed = choose_audio_format(&cipher_only, "auto", true, || {
            Err("unsupported player script".into())
        });
        assert!(failed.is_none());

        // Verify timing milestone labels reflect exact chain without exposing URLs.
        let t_ytdlp = PlayTiming::new("abc");
        t_ytdlp.mark_resolved_path(SOURCE_YTDLP, PATH_YTDLP);
        t_ytdlp.mark_first_sample(crate::timing::BACKEND_MPV);
        let summary = t_ytdlp.summary_line();
        assert!(summary.contains("path=yt-dlp"));
        assert!(summary.contains("backend=mpv"));
        assert!(!summary.contains("https://"));
    }

    #[test]
    #[ignore = "hits live YouTube Music search and player endpoints"]
    fn live_search_resolves_audio_url() {
        let tracks = crate::search::search_songs("Kavinsky Nightcall", 5).expect("live search");
        assert!(!tracks.is_empty(), "search returned no tracks");
        let resolver = resolver_client().expect("resolver client");
        let resolved = resolve_stream_native(resolver, &tracks[0].video_id, "auto")
            .expect("native resolver returned no stream");
        assert!(resolved.url.starts_with("https://"));
    }
}
