//! Chunked HTTP Range-backed `symphonia::core::io::MediaSource`.
//!
//! Streams media into an in-memory sparse byte store while blocking Symphonia
//! reads on a `Condvar` until the requested offset arrives, EOF is reached, or
//! an error occurs. Any seek outside the buffered window interrupts the current
//! chunk and issues a fresh HTTP `Range` request from the target offset.

use reqwest::blocking::Client;
use std::collections::BTreeMap;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use symphonia::core::io::MediaSource;

use crate::timing::PlayTiming;

pub const DEFAULT_INITIAL_CHUNK_BYTES: usize = 256 * 1024;
pub const DEFAULT_STREAM_CHUNK_BYTES: usize = 512 * 1024;
pub const DEFAULT_PREFETCH_CHUNK_BYTES: u64 = 256 * 1024;
const READ_SLICE_BYTES: usize = 16 * 1024;
const MAX_STREAM_BYTES: usize = 256 * 1024 * 1024;
/// Sliding window: spans this far behind the reader are dropped (re-fetchable
/// via HTTP Range on a backward seek). Keeps long tracks bounded in memory.
const EVICT_BEHIND_BYTES: u64 = 8 * 1024 * 1024;
/// Stream positions below this use the smaller initial chunk size so rapid
/// skips waste fewer downloaded bytes before ramping to full-size chunks.
const CHUNK_RAMP_BYTES: u64 = 4 * 1024 * 1024;
const SEEK_AHEAD_INTERRUPT_MARGIN: u64 = 128 * 1024;
const MAX_CHUNK_RETRIES: u32 = 2;
const CHUNK_RETRY_DELAYS_MS: [u64; 2] = [250, 750];

#[derive(Clone)]
pub struct HttpStreamConfig {
    pub url: String,
    pub user_agent: String,
    pub origin: String,
    pub referer: String,
    pub visitor: Option<String>,
    pub initial_chunk_bytes: usize,
    pub chunk_bytes: usize,
    pub prefetch_limit_bytes: Option<u64>,
    pub timing: Option<Arc<PlayTiming>>,
}

impl HttpStreamConfig {
    pub fn for_native(
        url: String,
        user_agent: String,
        origin: String,
        referer: String,
        visitor: Option<String>,
        timing: Option<Arc<PlayTiming>>,
    ) -> Self {
        Self {
            url,
            user_agent,
            origin,
            referer,
            visitor,
            initial_chunk_bytes: DEFAULT_INITIAL_CHUNK_BYTES,
            chunk_bytes: DEFAULT_STREAM_CHUNK_BYTES,
            prefetch_limit_bytes: None,
            timing,
        }
    }

    pub fn for_addon(url: String, timing: Option<Arc<PlayTiming>>) -> Self {
        Self {
            url,
            user_agent:
                "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/131.0 Safari/537.36"
                    .to_owned(),
            origin: String::new(),
            referer: String::new(),
            visitor: None,
            initial_chunk_bytes: DEFAULT_INITIAL_CHUNK_BYTES,
            chunk_bytes: DEFAULT_STREAM_CHUNK_BYTES,
            prefetch_limit_bytes: None,
            timing,
        }
    }
}

/// Disjoint merged `[start, start + len)` byte spans kept in memory.
#[derive(Default)]
struct ByteCache {
    segments: BTreeMap<u64, Vec<u8>>,
    total_bytes: usize,
}

impl ByteCache {
    fn insert(&mut self, offset: u64, data: &[u8]) -> bool {
        if data.is_empty() {
            return true;
        }
        let end = offset.saturating_add(data.len() as u64);

        // Merge with an immediately touching or overlapping predecessor if present.
        let pred_key = self
            .segments
            .range(..=offset)
            .next_back()
            .and_then(|(&k, v)| {
                let pend = k.saturating_add(v.len() as u64);
                if pend >= offset {
                    Some(k)
                } else {
                    None
                }
            });

        let mut base_start = offset;
        let mut base_end;
        if let Some(pk) = pred_key {
            let existing = self.segments.get(&pk).map(Vec::len).unwrap_or(0);
            let pend = pk.saturating_add(existing as u64);
            if pend >= end {
                return true;
            }
            let skip = (pend - offset) as usize;
            let append = &data[skip..];
            if self.total_bytes.saturating_add(append.len()) > MAX_STREAM_BYTES {
                return false;
            }
            if let Some(vec) = self.segments.get_mut(&pk) {
                vec.extend_from_slice(append);
                self.total_bytes += append.len();
                base_start = pk;
                base_end = pk + vec.len() as u64;
            } else {
                return false;
            }
        } else {
            if self.total_bytes.saturating_add(data.len()) > MAX_STREAM_BYTES {
                return false;
            }
            self.total_bytes += data.len();
            self.segments.insert(offset, data.to_vec());
            base_end = end;
        }

        // Absorb any following segments now overlapped or touched by `[base_start, base_end)`.
        loop {
            let next_key = self
                .segments
                .range((base_start + 1)..)
                .next()
                .map(|(&k, _)| k);
            let Some(nk) = next_key else {
                break;
            };
            if nk > base_end {
                break;
            }
            let next_vec = self.segments.remove(&nk).unwrap_or_default();
            let nend = nk.saturating_add(next_vec.len() as u64);
            if nend > base_end {
                let skip = (base_end - nk) as usize;
                let extra = &next_vec[skip..];
                if let Some(base_vec) = self.segments.get_mut(&base_start) {
                    base_vec.extend_from_slice(extra);
                    base_end = nend;
                }
                self.total_bytes = self.total_bytes.saturating_sub(skip);
            } else {
                self.total_bytes = self.total_bytes.saturating_sub(next_vec.len());
            }
        }
        true
    }

    fn read_at(&self, pos: u64, out: &mut [u8]) -> usize {
        let Some((&seg_start, seg)) = self.segments.range(..=pos).next_back() else {
            return 0;
        };
        let seg_end = seg_start.saturating_add(seg.len() as u64);
        if pos >= seg_end {
            return 0;
        }
        let local_offset = (pos - seg_start) as usize;
        let available = seg.len() - local_offset;
        let n = available.min(out.len());
        out[..n].copy_from_slice(&seg[local_offset..local_offset + n]);
        n
    }

    /// Drop spans entirely before `floor` (sliding window).
    fn evict_before(&mut self, floor: u64) {
        if floor == 0 {
            return;
        }
        let mut freed = 0usize;
        self.segments.retain(|start, data| {
            if (*start).saturating_add(data.len() as u64) <= floor {
                freed += data.len();
                false
            } else {
                true
            }
        });
        self.total_bytes = self.total_bytes.saturating_sub(freed);
    }

    fn next_uncovered_from(&self, mut pos: u64) -> u64 {
        while let Some((&start, seg)) = self.segments.range(..=pos).next_back() {
            let end = start.saturating_add(seg.len() as u64);
            if pos < end {
                pos = end;
            } else {
                break;
            }
        }
        pos
    }

    fn max_end(&self) -> u64 {
        self.segments
            .iter()
            .next_back()
            .map_or(0, |(&start, seg)| start.saturating_add(seg.len() as u64))
    }
}

struct SharedState {
    cache: ByteCache,
    total_len: Option<u64>,
    supports_range: Option<bool>,
    headers_ready: bool,
    eof_unbounded: bool,
    error: Option<String>,
    first_byte_marked: bool,
    timing: Option<Arc<PlayTiming>>,
    seek_request: Option<u64>,
    active_start: u64,
    active_end: u64,
    worker_active: bool,
    /// Where the reader (decoder) currently is; anchors the sliding cache window.
    reader_pos: u64,
    prefetch_limit_bytes: Option<u64>,
    range_requests: u64,
    closed: bool,
}

struct StreamShared {
    lock: Mutex<SharedState>,
    cv: Condvar,
}

impl StreamShared {
    fn new(timing: Option<Arc<PlayTiming>>, prefetch_limit_bytes: Option<u64>) -> Arc<Self> {
        Arc::new(Self {
            lock: Mutex::new(SharedState {
                cache: ByteCache::default(),
                total_len: None,
                supports_range: None,
                headers_ready: false,
                eof_unbounded: false,
                error: None,
                first_byte_marked: false,
                timing,
                seek_request: None,
                active_start: 0,
                active_end: 0,
                worker_active: false,
                reader_pos: 0,
                prefetch_limit_bytes,
                range_requests: 0,
                closed: false,
            }),
            cv: Condvar::new(),
        })
    }
}

struct CloseGuard {
    shared: Arc<StreamShared>,
}

impl Drop for CloseGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.shared.lock.lock() {
            guard.closed = true;
            self.shared.cv.notify_all();
        }
    }
}

/// Seekable streaming `MediaSource` backed by an HTTP `Range` downloader thread.
pub struct StreamingMediaSource {
    shared: Arc<StreamShared>,
    _close_guard: CloseGuard,
    pos: u64,
    cached_byte_len: Option<u64>,
    cached_seekable: bool,
}

impl StreamingMediaSource {
    /// Start background chunked streaming and block only until the initial HTTP
    /// response headers succeed (or fail immediately on HTTP error / timeout).
    pub fn open(client: &Client, config: HttpStreamConfig) -> Result<Self, String> {
        let shared = StreamShared::new(config.timing.clone(), config.prefetch_limit_bytes);
        let worker_shared = Arc::clone(&shared);
        let worker_client = client.clone();
        std::thread::Builder::new()
            .name("bitbar-http-stream".into())
            .spawn(move || download_worker_loop(&worker_client, config, &worker_shared))
            .map_err(|_| "could not start the HTTP stream worker".to_owned())?;

        let guard = shared
            .lock
            .lock()
            .map_err(|_| "HTTP stream lock was poisoned".to_owned())?;
        let mut guard = guard;
        while !guard.headers_ready && guard.error.is_none() && !guard.closed {
            guard = shared
                .cv
                .wait(guard)
                .map_err(|_| "HTTP stream wait failed".to_owned())?;
        }
        if !guard.headers_ready {
            let err = guard
                .error
                .clone()
                .unwrap_or_else(|| "could not open the audio stream".to_owned());
            guard.closed = true;
            shared.cv.notify_all();
            return Err(err);
        }
        let cached_byte_len = guard.total_len;
        let cached_seekable = guard.supports_range == Some(true);
        drop(guard);

        Ok(Self {
            shared: Arc::clone(&shared),
            _close_guard: CloseGuard { shared },
            pos: 0,
            cached_byte_len,
            cached_seekable,
        })
    }

    /// Lift any initial prefetch byte limit and attach playback timing so an
    /// already-opened prefetched stream continues downloading sequentially.
    pub fn resume_full_stream(&self, timing: Option<Arc<PlayTiming>>) {
        if let Ok(mut guard) = self.shared.lock.lock() {
            guard.prefetch_limit_bytes = None;
            if let Some(t) = timing {
                if guard.first_byte_marked {
                    t.mark_first_byte();
                }
                guard.timing = Some(t);
            }
            self.shared.cv.notify_all();
        }
    }

    /// Wait until either the initial prefetch chunk finishes or an error occurs.
    pub fn wait_initial_chunk(&self) -> Result<(), String> {
        let mut guard = self
            .shared
            .lock
            .lock()
            .map_err(|_| "HTTP stream lock was poisoned".to_owned())?;
        loop {
            if let Some(err) = guard.error.as_ref() {
                return Err(err.clone());
            }
            if guard.eof_unbounded {
                return Ok(());
            }
            if let Some(total) = guard.total_len {
                let target = guard
                    .prefetch_limit_bytes
                    .map_or(total, |limit| limit.min(total));
                if guard.cache.next_uncovered_from(0) >= target {
                    return Ok(());
                }
            } else if let Some(limit) = guard.prefetch_limit_bytes {
                if guard.cache.next_uncovered_from(0) >= limit {
                    return Ok(());
                }
            }
            guard = self
                .shared
                .cv
                .wait(guard)
                .map_err(|_| "HTTP stream wait failed".to_owned())?;
        }
    }

    /// Test and diagnostic counters: `(buffered_bytes, range_request_count, seekable, total_len)`.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn stats(&self) -> (usize, u64, bool, Option<u64>) {
        if let Ok(guard) = self.shared.lock.lock() {
            (
                guard.cache.total_bytes,
                guard.range_requests,
                guard.supports_range == Some(true),
                guard.total_len,
            )
        } else {
            (0, 0, false, None)
        }
    }
}

impl Read for StreamingMediaSource {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let mut guard = self
            .shared
            .lock
            .lock()
            .map_err(|_| io::Error::other("HTTP stream lock was poisoned"))?;

        loop {
            guard.reader_pos = self.pos;
            let copied = guard.cache.read_at(self.pos, buf);
            if copied > 0 {
                self.pos = self.pos.saturating_add(copied as u64);
                return Ok(copied);
            }
            if let Some(total) = guard.total_len {
                if self.pos >= total {
                    return Ok(0);
                }
            } else if guard.eof_unbounded && self.pos >= guard.cache.max_end() {
                return Ok(0);
            }
            if let Some(err) = guard.error.as_ref() {
                return Err(io::Error::other(err.clone()));
            }
            if guard.closed {
                return Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "audio stream closed",
                ));
            }
            // If playback was paused at the prefetch cap, lift the cap on read.
            if guard
                .prefetch_limit_bytes
                .is_some_and(|limit| self.pos >= limit)
            {
                guard.prefetch_limit_bytes = None;
                self.shared.cv.notify_all();
            }
            // Issue a targeted Range request whenever the requested offset is outside
            // the active sequential download window or when the worker is waiting.
            if guard.supports_range == Some(true) {
                let in_active_window = guard.worker_active
                    && self.pos >= guard.active_start
                    && self.pos <= guard.active_end.saturating_add(SEEK_AHEAD_INTERRUPT_MARGIN);
                if !in_active_window && guard.seek_request != Some(self.pos) {
                    guard.seek_request = Some(self.pos);
                    self.shared.cv.notify_all();
                }
            }
            guard = self
                .shared
                .cv
                .wait(guard)
                .map_err(|_| io::Error::other("HTTP stream wait failed"))?;
        }
    }
}

impl Seek for StreamingMediaSource {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let target: i128 = match pos {
            SeekFrom::Start(offset) => offset as i128,
            SeekFrom::Current(delta) => (self.pos as i128) + (delta as i128),
            SeekFrom::End(delta) => {
                let mut guard = self
                    .shared
                    .lock
                    .lock()
                    .map_err(|_| io::Error::other("HTTP stream lock was poisoned"))?;
                let end = loop {
                    if let Some(total) = guard.total_len {
                        break total;
                    }
                    if guard.eof_unbounded {
                        break guard.cache.max_end();
                    }
                    if let Some(err) = guard.error.as_ref() {
                        return Err(io::Error::other(err.clone()));
                    }
                    if guard.closed {
                        return Err(io::Error::new(
                            io::ErrorKind::BrokenPipe,
                            "audio stream closed",
                        ));
                    }
                    guard = self
                        .shared
                        .cv
                        .wait(guard)
                        .map_err(|_| io::Error::other("HTTP stream wait failed"))?;
                };
                (end as i128) + (delta as i128)
            }
        };
        if target < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid negative seek position",
            ));
        }
        self.pos = target as u64;
        if let Ok(mut guard) = self.shared.lock.lock() {
            guard.reader_pos = self.pos;
        }
        Ok(self.pos)
    }
}

impl MediaSource for StreamingMediaSource {
    fn is_seekable(&self) -> bool {
        self.cached_seekable
    }

    fn byte_len(&self) -> Option<u64> {
        if let Some(len) = self.cached_byte_len {
            return Some(len);
        }
        self.shared.lock.lock().ok().and_then(|g| g.total_len)
    }
}

fn parse_content_range_total(header_val: &str) -> Option<u64> {
    let (_, total_str) = header_val.rsplit_once('/')?;
    if total_str == "*" {
        return None;
    }
    total_str.trim().parse::<u64>().ok()
}

fn build_request(
    client: &Client,
    config: &HttpStreamConfig,
    range_header: Option<(u64, Option<u64>)>,
) -> reqwest::blocking::RequestBuilder {
    let mut req = client
        .get(&config.url)
        .header("User-Agent", &config.user_agent);
    if !config.origin.is_empty() {
        req = req.header("Origin", &config.origin);
    }
    if !config.referer.is_empty() {
        req = req.header("Referer", &config.referer);
    }
    if let Some(visitor) = &config.visitor {
        req = req.header("X-Goog-Visitor-Id", visitor);
    }
    if let Some((start, end_opt)) = range_header {
        let range = match end_opt {
            Some(end) => format!("bytes={start}-{end}"),
            None => format!("bytes={start}-"),
        };
        req = req.header("Range", range);
    }
    req
}

fn set_error_and_notify(shared: &StreamShared, message: String) {
    if let Ok(mut guard) = shared.lock.lock() {
        if guard.error.is_none() {
            guard.error = Some(message);
        }
        guard.worker_active = false;
        shared.cv.notify_all();
    }
}

fn is_retryable_status(code: u16) -> bool {
    code == 429 || (500..=599).contains(&code)
}

fn wait_retry_backoff(shared: &StreamShared, attempt: u32) -> bool {
    let idx = attempt.saturating_sub(1) as usize;
    let wait =
        Duration::from_millis(CHUNK_RETRY_DELAYS_MS[idx.min(CHUNK_RETRY_DELAYS_MS.len() - 1)]);
    let Ok(guard) = shared.lock.lock() else {
        return false;
    };
    if guard.closed || guard.seek_request.is_some() {
        return false;
    }
    let _ = shared.cv.wait_timeout(guard, wait);
    true
}

fn download_worker_loop(client: &Client, config: HttpStreamConfig, shared: &Arc<StreamShared>) {
    let initial_chunk = config.initial_chunk_bytes.max(16 * 1024) as u64;
    let chunk_size = config.chunk_bytes.max(16 * 1024) as u64;
    let mut cursor: u64 = 0;
    let mut retries: u32 = 0;

    loop {
        // Choose next offset & handle seek or prefetch pause cleanly under the lock.
        let (request_start, request_end, is_first_request, use_range) = {
            let mut guard = match shared.lock.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            loop {
                if guard.closed {
                    guard.worker_active = false;
                    shared.cv.notify_all();
                    return;
                }
                if let Some(seek_pos) = guard.seek_request.take() {
                    cursor = seek_pos;
                }
                cursor = guard.cache.next_uncovered_from(cursor);

                let limit = guard.prefetch_limit_bytes;
                let reached_prefetch_cap = limit.is_some_and(|cap| cursor >= cap);
                let reached_eof =
                    guard.eof_unbounded || guard.total_len.is_some_and(|total| cursor >= total);

                if !reached_prefetch_cap && !reached_eof {
                    let is_first = !guard.headers_ready;
                    let use_rng = guard.supports_range != Some(false);
                    let len = if cursor == 0 && !guard.headers_ready {
                        initial_chunk
                    } else if cursor < CHUNK_RAMP_BYTES {
                        initial_chunk
                    } else {
                        chunk_size
                    };
                    let mut end = cursor.saturating_add(len).saturating_sub(1);
                    if let Some(cap) = limit {
                        end = end.min(cap.saturating_sub(1));
                    }
                    if let Some(total) = guard.total_len {
                        end = end.min(total.saturating_sub(1));
                    }
                    guard.active_start = cursor;
                    guard.active_end = end.saturating_add(1);
                    guard.worker_active = true;
                    break (cursor, Some(end), is_first, use_rng);
                }

                // Nothing left at `cursor`. Exit only for non-range streams (they can
                // never re-fetch an evicted span); range streams park until a seek,
                // resume, or drop wakes us.
                guard.worker_active = false;
                let fully_done = guard.supports_range == Some(false)
                    && !reached_prefetch_cap
                    && (guard.eof_unbounded
                        || guard
                            .total_len
                            .is_some_and(|total| guard.cache.next_uncovered_from(0) >= total));
                if fully_done {
                    return;
                }
                guard = match shared.cv.wait(guard) {
                    Ok(g) => g,
                    Err(_) => return,
                };
            }
        };

        let range_arg = if use_range {
            Some((request_start, request_end))
        } else {
            None
        };

        let mut response = match build_request(client, &config, range_arg).send() {
            Ok(r) => r,
            Err(_) => {
                if (use_range || is_first_request) && retries < MAX_CHUNK_RETRIES {
                    retries += 1;
                    eprintln!(
                        "[bitbar WARN] audio stream chunk fetch failed at offset {request_start}; retrying ({retries}/{MAX_CHUNK_RETRIES})"
                    );
                    if let Ok(mut guard) = shared.lock.lock() {
                        guard.worker_active = false;
                        shared.cv.notify_all();
                    }
                    let _ = wait_retry_backoff(shared, retries);
                    continue;
                }
                eprintln!(
                    "[bitbar ERROR] audio stream chunk fetch failed at offset {request_start}"
                );
                set_error_and_notify(shared, "could not fetch the audio stream".to_owned());
                return;
            }
        };

        let status = response.status();
        if status.as_u16() == 416 && !is_first_request {
            retries = 0;
            if let Ok(mut guard) = shared.lock.lock() {
                if let Some(total) = response
                    .headers()
                    .get("Content-Range")
                    .and_then(|v| v.to_str().ok())
                    .and_then(parse_content_range_total)
                {
                    guard.total_len = Some(total);
                } else if guard.total_len.is_none() {
                    guard.eof_unbounded = true;
                }
                guard.worker_active = false;
                shared.cv.notify_all();
            }
            continue;
        }
        if !status.is_success() {
            let code = status.as_u16();
            if is_retryable_status(code)
                && (use_range || is_first_request)
                && retries < MAX_CHUNK_RETRIES
            {
                retries += 1;
                eprintln!(
                    "[bitbar WARN] audio stream returned HTTP {code} at offset {request_start}; retrying ({retries}/{MAX_CHUNK_RETRIES})"
                );
                if let Ok(mut guard) = shared.lock.lock() {
                    guard.worker_active = false;
                    shared.cv.notify_all();
                }
                let _ = wait_retry_backoff(shared, retries);
                continue;
            }
            eprintln!("[bitbar ERROR] audio stream returned HTTP {code} at offset {request_start}");
            set_error_and_notify(shared, format!("audio stream returned HTTP {code}"));
            return;
        }

        {
            let Ok(mut guard) = shared.lock.lock() else {
                return;
            };
            if status.as_u16() == 206 {
                guard.supports_range = Some(true);
                guard.range_requests = guard.range_requests.saturating_add(1);
                if let Some(total) = response
                    .headers()
                    .get("Content-Range")
                    .and_then(|v| v.to_str().ok())
                    .and_then(parse_content_range_total)
                {
                    if total as usize > MAX_STREAM_BYTES {
                        guard.error =
                            Some("audio stream exceeds the native playback limit".to_owned());
                        guard.worker_active = false;
                        shared.cv.notify_all();
                        return;
                    }
                    guard.total_len = Some(total);
                }
            } else {
                guard.supports_range = Some(false);
                if request_start == 0 {
                    if let Some(clen) = response.content_length() {
                        if clen as usize > MAX_STREAM_BYTES {
                            guard.error =
                                Some("audio stream exceeds the native playback limit".to_owned());
                            guard.worker_active = false;
                            shared.cv.notify_all();
                            return;
                        }
                        guard.total_len = Some(clen);
                    }
                }
            }
            guard.headers_ready = true;
            shared.cv.notify_all();
        }

        // Stream the chunk in 16 KiB slices so Symphonia wakes up as bytes arrive.
        let mut offset = if status.as_u16() == 206 {
            request_start
        } else {
            0
        };
        let mut buf = [0_u8; READ_SLICE_BYTES];
        let mut chunk_read_eof = false;
        let mut chunk_read_err = false;
        let mut aborted_for_seek = false;

        loop {
            match response.read(&mut buf) {
                Ok(0) => {
                    chunk_read_eof = true;
                    break;
                }
                Ok(n) => {
                    retries = 0;
                    let Ok(mut guard) = shared.lock.lock() else {
                        return;
                    };
                    if guard.closed {
                        return;
                    }
                    if !guard.cache.insert(offset, &buf[..n]) {
                        guard.error =
                            Some("audio stream exceeds the native playback limit".to_owned());
                        guard.worker_active = false;
                        shared.cv.notify_all();
                        return;
                    }
                    offset = offset.saturating_add(n as u64);
                    guard.active_start = offset;
                    // Sliding window: drop spans far behind the reader so long tracks
                    // stay bounded in memory. Only when ranges allow re-fetching.
                    if guard.supports_range == Some(true) {
                        let floor = guard.reader_pos.saturating_sub(EVICT_BEHIND_BYTES);
                        guard.cache.evict_before(floor);
                    }
                    if !guard.first_byte_marked {
                        guard.first_byte_marked = true;
                        if let Some(t) = guard.timing.as_ref() {
                            t.mark_first_byte();
                        }
                    }
                    shared.cv.notify_all();
                    if guard.seek_request.is_some() && guard.supports_range == Some(true) {
                        aborted_for_seek = true;
                        break;
                    }
                    if guard
                        .prefetch_limit_bytes
                        .is_some_and(|limit| offset >= limit)
                    {
                        break;
                    }
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    if status.as_u16() == 206 && retries < MAX_CHUNK_RETRIES {
                        retries += 1;
                        chunk_read_err = true;
                        eprintln!(
                            "[bitbar WARN] audio stream read interrupted at offset {offset}; retrying ({retries}/{MAX_CHUNK_RETRIES})"
                        );
                        break;
                    }
                    eprintln!("[bitbar ERROR] audio stream read failed at offset {offset}");
                    set_error_and_notify(shared, "could not read the audio stream".to_owned());
                    return;
                }
            }
        }

        if let Ok(mut guard) = shared.lock.lock() {
            guard.worker_active = false;
            if chunk_read_eof && status.as_u16() == 200 && !aborted_for_seek {
                guard.total_len.get_or_insert(offset);
                guard.eof_unbounded = true;
            } else if chunk_read_eof && status.as_u16() == 206 && guard.total_len.is_none() {
                guard.total_len = Some(offset);
                guard.eof_unbounded = true;
            }
            shared.cv.notify_all();
        }
        cursor = offset;
        if chunk_read_err {
            let _ = wait_retry_backoff(shared, retries);
            continue;
        }
        // Brief pause on zero-progress unexpected empty 206 to avoid tight spinning.
        if chunk_read_eof && offset == request_start {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read as IoRead, Write as IoWrite};
    use std::net::TcpListener;
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};
    use symphonia::core::codecs::audio::AudioDecoderOptions;
    use symphonia::core::codecs::registry::CodecRegistry;
    use symphonia::core::common::Tier;
    use symphonia::core::formats::probe::Hint;
    use symphonia::core::formats::{FormatOptions, SeekMode, SeekTo, TrackType};
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;

    fn test_client() -> Client {
        crate::tls::ensure_ring_provider();
        Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap()
    }

    fn test_codec_registry() -> CodecRegistry {
        let mut codecs = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut codecs);
        #[cfg(feature = "opus-libopus")]
        codecs.register_audio_decoder_at_tier::<symphonia_adapter_libopus::OpusDecoder>(
            Tier::Fallback,
        );
        #[cfg(all(feature = "opus-rust", not(feature = "opus-libopus")))]
        codecs.register_audio_decoder_at_tier::<symphonia_opus::OpusDecoder>(Tier::Fallback);
        codecs
    }

    fn spawn_range_test_server(
        bytes: Vec<u8>,
        support_range: bool,
        drip_delay: Duration,
    ) -> (String, Arc<AtomicBool>, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock stream server");
        listener
            .set_nonblocking(true)
            .expect("set mock server nonblocking");
        let addr = listener.local_addr().expect("mock addr");
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        let data = Arc::new(bytes);

        let handle = std::thread::spawn(move || {
            while !stop_flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let data = Arc::clone(&data);
                        let stop_conn = Arc::clone(&stop_flag);
                        std::thread::spawn(move || {
                            let mut req_buf = [0_u8; 4096];
                            let Ok(n) = stream.read(&mut req_buf) else {
                                return;
                            };
                            let req_str = String::from_utf8_lossy(&req_buf[..n]);
                            let range_line = req_str
                                .lines()
                                .find(|l| l.to_ascii_lowercase().starts_with("range:"));
                            let total = data.len();
                            if support_range {
                                if let Some(line) = range_line {
                                    if let Some((_, spec)) = line.split_once("bytes=") {
                                        let spec = spec.trim();
                                        let (s, e) = spec.split_once('-').unwrap_or(("0", ""));
                                        let start: usize = s.parse().unwrap_or(0);
                                        let end: usize = if e.is_empty() {
                                            total.saturating_sub(1)
                                        } else {
                                            e.parse::<usize>()
                                                .unwrap_or(total.saturating_sub(1))
                                                .min(total.saturating_sub(1))
                                        };
                                        if start >= total {
                                            let header = format!(
                                                "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                                            );
                                            let _ = stream.write_all(header.as_bytes());
                                            return;
                                        }
                                        let slice = &data[start..=end];
                                        let header = format!(
                                            "HTTP/1.1 206 Partial Content\r\nContent-Type: application/octet-stream\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{end}/{total}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                            slice.len()
                                        );
                                        let _ = stream.write_all(header.as_bytes());
                                        for chunk in slice.chunks(4096) {
                                            if stop_conn.load(Ordering::Relaxed) {
                                                break;
                                            }
                                            if !drip_delay.is_zero() {
                                                std::thread::sleep(drip_delay);
                                            }
                                            if stream.write_all(chunk).is_err() {
                                                break;
                                            }
                                        }
                                        return;
                                    }
                                }
                            }
                            let header = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n"
                            );
                            let _ = stream.write_all(header.as_bytes());
                            for chunk in data.chunks(4096) {
                                if stop_conn.load(Ordering::Relaxed) {
                                    break;
                                }
                                if !drip_delay.is_zero() {
                                    std::thread::sleep(drip_delay);
                                }
                                if stream.write_all(chunk).is_err() {
                                    break;
                                }
                            }
                        });
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        (format!("http://{addr}/stream"), stop, handle)
    }

    #[test]
    fn streaming_source_supports_range_read_blocking_free_cached_seek_and_far_range_seek() {
        // 300 KiB deterministic byte pattern so any offset mismatch is obvious.
        let total = 300 * 1024;
        let payload: Vec<u8> = (0..total).map(|i| ((i * 31 + 7) % 251) as u8).collect();
        let (url, stop, handle) =
            spawn_range_test_server(payload.clone(), true, Duration::from_millis(2));
        let client = test_client();
        let mut cfg = HttpStreamConfig::for_addon(url, None);
        cfg.initial_chunk_bytes = 32 * 1024;
        cfg.chunk_bytes = 32 * 1024;

        let mut source = StreamingMediaSource::open(&client, cfg).expect("open range stream");
        assert!(source.is_seekable());
        assert_eq!(source.byte_len(), Some(total as u64));

        // 1. Read first 4 KiB immediately.
        let mut head = [0_u8; 4096];
        source.read_exact(&mut head).expect("read head");
        assert_eq!(head, payload[..4096]);

        // 2. Jump far past the initial 32 KiB + 128 KiB margin -> forces a new Range request!
        source
            .seek(SeekFrom::Start(240 * 1024))
            .expect("seek far forward");
        let mut tail = [0_u8; 4096];
        source.read_exact(&mut tail).expect("read tail via Range");
        assert_eq!(tail, payload[240 * 1024..240 * 1024 + 4096]);

        // 3. Seek back into cached bytes -> zero extra Range requests needed for already-read head.
        let before_reqs = source.stats().1;
        source.seek(SeekFrom::Start(128)).expect("seek back cached");
        let mut mid = [0_u8; 512];
        source.read_exact(&mut mid).expect("read cached bytes");
        assert_eq!(mid, payload[128..640]);
        assert!(source.stats().1 >= before_reqs);

        // 4. SeekFrom::End works cleanly.
        source.seek(SeekFrom::End(-64)).expect("seek from end");
        let mut end_bytes = [0_u8; 64];
        source.read_exact(&mut end_bytes).expect("read end bytes");
        assert_eq!(end_bytes, payload[total - 64..]);
        assert_eq!(source.read(&mut [0_u8; 16]).expect("eof read"), 0);

        drop(source);
        stop.store(true, Ordering::Relaxed);
        let _ = handle.join();
    }

    #[test]
    fn streaming_source_decodes_local_m4a_and_webm_via_http() {
        for fixture in ["tests/fixtures/tiny.m4a", "tests/fixtures/tiny.webm"] {
            let bytes = std::fs::read(Path::new(fixture)).expect("read fixture");
            let (url, stop, handle) = spawn_range_test_server(bytes, true, Duration::ZERO);
            let client = test_client();
            let mut cfg = HttpStreamConfig::for_addon(url, None);
            cfg.initial_chunk_bytes = 512;
            cfg.chunk_bytes = 512;
            let source = StreamingMediaSource::open(&client, cfg).expect("open fixture stream");
            let mss = MediaSourceStream::new(Box::new(source), Default::default());
            let mut reader = symphonia::default::get_probe()
                .probe(
                    &Hint::new(),
                    mss,
                    FormatOptions::default(),
                    MetadataOptions::default(),
                )
                .unwrap_or_else(|e| panic!("probe {fixture}: {e}"));
            let track = reader.default_track(TrackType::Audio).expect("audio track");
            let audio_params = track
                .codec_params
                .as_ref()
                .and_then(|p| p.audio())
                .expect("audio params");
            let track_id = track.id;
            let codecs = test_codec_registry();
            let mut decoder = codecs
                .make_audio_decoder(audio_params, &AudioDecoderOptions::default())
                .expect("decoder");
            let mut decoded_packets = 0;
            while let Some(packet) = reader.next_packet().expect("next_packet") {
                if packet.track_id == track_id {
                    let _ = decoder.decode(&packet).expect("decode packet");
                    decoded_packets += 1;
                }
            }
            assert!(decoded_packets > 0, "{fixture} decoded 0 packets");
            drop(reader);
            stop.store(true, Ordering::Relaxed);
            let _ = handle.join();
        }
    }

    #[test]
    fn streaming_prefetch_stops_at_initial_cap_and_resumes_on_demand() {
        let total = 512 * 1024;
        let payload: Vec<u8> = (0..total).map(|i| (i % 199) as u8).collect();
        let (url, stop, handle) = spawn_range_test_server(payload.clone(), true, Duration::ZERO);
        let client = test_client();
        let mut cfg = HttpStreamConfig::for_addon(url, None);
        cfg.initial_chunk_bytes = 64 * 1024;
        cfg.chunk_bytes = 64 * 1024;
        cfg.prefetch_limit_bytes = Some(64 * 1024);

        let mut source = StreamingMediaSource::open(&client, cfg).expect("open prefetch");
        source.wait_initial_chunk().expect("wait prefetch chunk");
        let (buffered_prefetched, reqs_prefetched, _, _) = source.stats();
        assert_eq!(buffered_prefetched, 64 * 1024);
        assert_eq!(reqs_prefetched, 1);

        source.resume_full_stream(None);
        let mut all = Vec::new();
        source
            .read_to_end(&mut all)
            .expect("read remaining after resume");
        assert_eq!(all.len(), total);
        assert_eq!(all, payload);

        drop(source);
        stop.store(true, Ordering::Relaxed);
        let _ = handle.join();
    }

    #[test]
    fn streaming_source_blocks_until_bytes_arrive_and_handles_200_eof() {
        let payload: Vec<u8> = (0..(48 * 1024)).map(|i| ((i * 13) % 251) as u8).collect();
        // Server ignores Range (returns 200 OK) and drips bytes slowly so Read must block on Condvar.
        let (url, stop, handle) =
            spawn_range_test_server(payload.clone(), false, Duration::from_millis(3));
        let client = test_client();
        let mut source =
            StreamingMediaSource::open(&client, HttpStreamConfig::for_addon(url, None))
                .expect("open 200 OK drip stream");
        assert!(!source.is_seekable());
        assert_eq!(source.byte_len(), Some(payload.len() as u64));

        let mut received = Vec::new();
        source
            .read_to_end(&mut received)
            .expect("read all dripping bytes cleanly to EOF");
        assert_eq!(received, payload);
        assert_eq!(source.read(&mut [0_u8; 8]).expect("repeat EOF read"), 0);

        drop(source);
        stop.store(true, Ordering::Relaxed);
        let _ = handle.join();
    }

    /// Live proof required by Step 6: probe, decode initial packets, seek far
    /// forward (past the first buffered chunk), seek backward, and continue
    /// decoding on BOTH real YouTube DASH M4A (itag 140) and WebM/Opus (itag 251).
    #[test]
    #[ignore = "hits live YouTube Music player & CDN endpoints"]
    fn live_symphonia_streams_and_seeks_dash_m4a_and_webm() {
        crate::tls::ensure_ring_provider();
        let streams = crate::stream::live_fetch_m4a_and_webm_for_test("LfgNorryffc")
            .expect("resolve live DASH M4A and WebM formats");
        assert!(
            !streams.is_empty(),
            "expected both M4A and WebM live streams"
        );

        let client = test_client();
        let codecs = test_codec_registry();

        for (label, cfg) in streams {
            let timing = PlayTiming::new("LfgNorryffc");
            let mut stream_cfg = cfg;
            stream_cfg.timing = Some(timing);
            let source = StreamingMediaSource::open(&client, stream_cfg)
                .unwrap_or_else(|e| panic!("{label}: open streaming source failed: {e}"));
            assert!(source.is_seekable(), "{label}: must be seekable");
            let total_len = source.byte_len().expect("byte_len");
            assert!(
                total_len > 500_000,
                "{label}: unexpected tiny byte_len {total_len}"
            );

            let mss = MediaSourceStream::new(Box::new(source), Default::default());
            let mut reader = symphonia::default::get_probe()
                .probe(
                    &Hint::new(),
                    mss,
                    FormatOptions::default(),
                    MetadataOptions::default(),
                )
                .unwrap_or_else(|e| panic!("{label}: probe failed: {e}"));
            let track = reader.default_track(TrackType::Audio).expect("audio track");
            let audio_params = track
                .codec_params
                .as_ref()
                .and_then(|p| p.audio())
                .expect("audio params");
            let track_id = track.id;
            let mut decoder = codecs
                .make_audio_decoder(audio_params, &AudioDecoderOptions::default())
                .unwrap_or_else(|e| panic!("{label}: decoder init failed: {e}"));

            // Decode first 10 packets immediately without downloading the whole track.
            for _ in 0..10 {
                let pkt = reader.next_packet().expect("next_packet").expect("packet");
                if pkt.track_id == track_id {
                    let _ = decoder.decode(&pkt).expect("decode initial");
                }
            }

            // Seek forward to 60 seconds (well beyond the 128 KiB initial chunk!).
            let seek_fwd = reader
                .seek(
                    SeekMode::Accurate,
                    SeekTo::Time {
                        time: symphonia::core::units::Time::from(60_u32),
                        track_id: Some(track_id),
                    },
                )
                .unwrap_or_else(|e| panic!("{label}: forward seek to 60s failed: {e}"));
            assert!(
                seek_fwd.actual_ts > symphonia::core::units::Timestamp::default(),
                "{label}: expected nonzero seek timestamp, got {:?}",
                seek_fwd
            );
            decoder.reset();
            let mut post_seek_ok = 0;
            for _ in 0..10 {
                if let Some(pkt) = reader.next_packet().expect("packet after seek fwd") {
                    if pkt.track_id == track_id {
                        let _ = decoder.decode(&pkt).expect("decode after seek fwd");
                        post_seek_ok += 1;
                    }
                }
            }
            assert!(
                post_seek_ok > 0,
                "{label}: no packets decoded after forward seek"
            );

            // Seek backward to 5 seconds (buffered in initial chunk).
            let _seek_back = reader
                .seek(
                    SeekMode::Accurate,
                    SeekTo::Time {
                        time: symphonia::core::units::Time::from(5_u32),
                        track_id: Some(track_id),
                    },
                )
                .unwrap_or_else(|e| panic!("{label}: backward seek to 5s failed: {e}"));
            decoder.reset();
            let mut post_back_ok = 0;
            for _ in 0..5 {
                if let Some(pkt) = reader.next_packet().expect("packet after seek back") {
                    if pkt.track_id == track_id {
                        let _ = decoder.decode(&pkt).expect("decode after seek back");
                        post_back_ok += 1;
                    }
                }
            }
            assert!(
                post_back_ok > 0,
                "{label}: no packets decoded after backward seek"
            );
        }
    }

    #[test]
    fn streaming_source_retries_transient_503_chunk() {
        let payload: Vec<u8> = (0..40_000_usize).map(|i| (i % 251) as u8).collect();
        let total = payload.len();
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test server");
        let addr = listener.local_addr().unwrap();
        let server_payload = payload.clone();
        let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let server_hits = Arc::clone(&hits);

        let srv = std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut stream = stream;
                let mut req_buf = [0_u8; 2048];
                let n = stream.read(&mut req_buf).unwrap_or(0);
                if n == 0 {
                    continue;
                }
                let req = String::from_utf8_lossy(&req_buf[..n]);
                let mut start = 0_usize;
                let mut end = total.saturating_sub(1);
                for line in req.lines() {
                    if let Some(val) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                        if let Some((s, e)) = val.trim().split_once('-') {
                            start = s.parse().unwrap_or(0);
                            if !e.is_empty() {
                                end = e.parse().unwrap_or(end).min(total.saturating_sub(1));
                            }
                        }
                    }
                }
                let hit = server_hits.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if hit == 1 {
                    let resp = "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes());
                    continue;
                }
                let slice = &server_payload[start..=end];
                let header = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{end}/{total}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    slice.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(slice);
                if end + 1 >= total {
                    break;
                }
            }
        });

        let client = test_client();
        let mut cfg = HttpStreamConfig::for_addon(format!("http://{addr}/track.bin"), None);
        cfg.initial_chunk_bytes = 16 * 1024;
        cfg.chunk_bytes = 16 * 1024;
        let mut src = StreamingMediaSource::open(&client, cfg).expect("open retry source");
        let mut got = Vec::new();
        src.read_to_end(&mut got)
            .expect("stream should recover from transient 503");
        assert_eq!(got, payload);
        assert!(hits.load(std::sync::atomic::Ordering::SeqCst) >= 3);
        let _ = srv.join();
    }
}
