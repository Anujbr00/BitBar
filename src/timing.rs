//! Instant-based playback pipeline timing and gated debug diagnostics.
//! Never logs signed URLs, cookies, or secrets.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Instant;

const UNSET: u64 = u64::MAX;

pub const SOURCE_UNKNOWN: u8 = 0;
pub const SOURCE_CACHE: u8 = 1;
pub const SOURCE_VISIONOS: u8 = 2;
pub const SOURCE_ANDROID_VR: u8 = 3;
pub const SOURCE_YTDLP: u8 = 4;
pub const SOURCE_ADDON: u8 = 5;
pub const SOURCE_TVHTML5: u8 = 6;
pub const SOURCE_WEB_REMIX: u8 = 7;

pub const PATH_UNKNOWN: u8 = 0;
pub const PATH_CACHE: u8 = 1;
pub const PATH_NATIVE_READY: u8 = 2;
pub const PATH_NATIVE_CIPHER: u8 = 3;
pub const PATH_YTDLP: u8 = 4;
pub const PATH_ADDON: u8 = 5;
pub const PATH_MPV: u8 = 6;

pub const BACKEND_UNKNOWN: u8 = 0;
pub const BACKEND_NATIVE: u8 = 1;
pub const BACKEND_MPV: u8 = 2;

pub fn debug_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        let matches_var = |name: &str| {
            std::env::var(name).ok().is_some_and(|raw| {
                let lower = raw.to_ascii_lowercase();
                lower.contains("debug")
                    || lower.contains("trace")
                    || (name == "BITBAR_LOG" && lower.trim() == "1")
            })
        };
        matches_var("BITBAR_LOG") || matches_var("RUST_LOG")
    })
}

pub fn log_debug(msg: &str) {
    if debug_enabled() {
        eprintln!("[bitbar DEBUG] {msg}");
    }
}

pub fn source_from_profile(name: &str) -> u8 {
    match name {
        "VISIONOS" => SOURCE_VISIONOS,
        "ANDROID_VR" => SOURCE_ANDROID_VR,
        "TVHTML5" => SOURCE_TVHTML5,
        "WEB_REMIX" => SOURCE_WEB_REMIX,
        _ => SOURCE_UNKNOWN,
    }
}

fn source_label(code: u8) -> &'static str {
    match code {
        SOURCE_CACHE => "cache",
        SOURCE_VISIONOS => "visionos",
        SOURCE_ANDROID_VR => "android_vr",
        SOURCE_YTDLP => "yt-dlp",
        SOURCE_ADDON => "addon",
        SOURCE_TVHTML5 => "tvhtml5",
        SOURCE_WEB_REMIX => "web_remix",
        _ => "unknown",
    }
}

fn path_label(code: u8) -> &'static str {
    match code {
        PATH_CACHE => "cache",
        PATH_NATIVE_READY => "native-ready",
        PATH_NATIVE_CIPHER => "native-cipher",
        PATH_YTDLP => "yt-dlp",
        PATH_ADDON => "addon",
        PATH_MPV => "mpv",
        _ => "unknown",
    }
}

fn backend_label(code: u8) -> &'static str {
    match code {
        BACKEND_NATIVE => "native",
        BACKEND_MPV => "mpv",
        _ => "unknown",
    }
}

fn sanitize_id(video_id: &str) -> String {
    let clean: String = video_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(64)
        .collect();
    if clean.is_empty() {
        "track".into()
    } else {
        clean
    }
}

/// Lock-free latency tracker for one track play (`Enter` -> first audio sample).
pub struct PlayTiming {
    started_at: Instant,
    video_id: String,
    source: AtomicU8,
    resolve_path: AtomicU8,
    backend: AtomicU8,
    resolve_ms: AtomicU64,
    first_byte_ms: AtomicU64,
    decode_start_ms: AtomicU64,
    first_sample_ms: AtomicU64,
    logged: AtomicBool,
}

impl PlayTiming {
    pub fn new(video_id: &str) -> Arc<Self> {
        Arc::new(Self {
            started_at: Instant::now(),
            video_id: sanitize_id(video_id),
            source: AtomicU8::new(SOURCE_UNKNOWN),
            resolve_path: AtomicU8::new(PATH_UNKNOWN),
            backend: AtomicU8::new(BACKEND_UNKNOWN),
            resolve_ms: AtomicU64::new(UNSET),
            first_byte_ms: AtomicU64::new(UNSET),
            decode_start_ms: AtomicU64::new(UNSET),
            first_sample_ms: AtomicU64::new(UNSET),
            logged: AtomicBool::new(false),
        })
    }

    fn elapsed_ms(&self) -> u64 {
        self.started_at.elapsed().as_millis() as u64
    }

    fn record_once(slot: &AtomicU64, value: u64) {
        let _ = slot.compare_exchange(UNSET, value, Ordering::AcqRel, Ordering::Relaxed);
    }

    pub fn mark_resolved(&self, source: u8) {
        let default_path = match source {
            SOURCE_CACHE => PATH_CACHE,
            SOURCE_YTDLP => PATH_YTDLP,
            SOURCE_ADDON => PATH_ADDON,
            SOURCE_VISIONOS | SOURCE_ANDROID_VR => PATH_NATIVE_READY,
            _ => PATH_UNKNOWN,
        };
        self.mark_resolved_path(source, default_path);
    }

    pub fn mark_resolved_path(&self, source: u8, path: u8) {
        if source != SOURCE_UNKNOWN {
            self.source.store(source, Ordering::Relaxed);
        }
        if path != PATH_UNKNOWN {
            self.resolve_path.store(path, Ordering::Relaxed);
        }
        Self::record_once(&self.resolve_ms, self.elapsed_ms());
    }

    pub fn mark_first_byte(&self) {
        Self::record_once(&self.first_byte_ms, self.elapsed_ms());
    }

    pub fn mark_decode_start(&self) {
        Self::record_once(&self.decode_start_ms, self.elapsed_ms());
    }

    /// Wait-free, allocation-free marker safe to invoke inside the real-time CPAL callback.
    pub fn mark_first_sample(&self, backend: u8) {
        if self.first_sample_ms.load(Ordering::Relaxed) != UNSET {
            return;
        }
        if backend != BACKEND_UNKNOWN {
            self.backend.store(backend, Ordering::Relaxed);
            if backend == BACKEND_MPV && self.resolve_path.load(Ordering::Relaxed) == PATH_UNKNOWN {
                self.resolve_path.store(PATH_MPV, Ordering::Relaxed);
            }
        }
        Self::record_once(&self.first_sample_ms, self.elapsed_ms());
    }

    pub fn is_logged(&self) -> bool {
        self.logged.load(Ordering::Acquire)
    }

    pub fn summary_line(&self) -> String {
        let fmt_ms = |slot: &AtomicU64| -> String {
            match slot.load(Ordering::Acquire) {
                UNSET => "na".into(),
                ms => ms.to_string(),
            }
        };
        format!(
            "play video={} source={} path={} backend={} resolve_ms={} first_byte_ms={} decode_start_ms={} first_sample_ms={}",
            self.video_id,
            source_label(self.source.load(Ordering::Relaxed)),
            path_label(self.resolve_path.load(Ordering::Relaxed)),
            backend_label(self.backend.load(Ordering::Relaxed)),
            fmt_ms(&self.resolve_ms),
            fmt_ms(&self.first_byte_ms),
            fmt_ms(&self.decode_start_ms),
            fmt_ms(&self.first_sample_ms),
        )
    }

    pub fn maybe_emit_summary(&self) -> bool {
        if self.first_sample_ms.load(Ordering::Acquire) == UNSET {
            return false;
        }
        if !self.logged.swap(true, Ordering::AcqRel) {
            log_debug(&self.summary_line());
        }
        true
    }

    pub fn emit_summary(&self) {
        if !self.logged.swap(true, Ordering::AcqRel) {
            log_debug(&self.summary_line());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn play_timing_records_monotonic_milestones_once_without_urls() {
        let timing = PlayTiming::new("dQw4w9WgXcQ?secret=https://bad");
        timing.mark_resolved(SOURCE_VISIONOS);
        timing.mark_first_byte();
        timing.mark_decode_start();
        timing.mark_first_sample(BACKEND_NATIVE);
        // Subsequent duplicate markers preserve the earliest timestamp.
        let r0 = timing.resolve_ms.load(Ordering::Acquire);
        std::thread::sleep(std::time::Duration::from_millis(2));
        timing.mark_resolved(SOURCE_ANDROID_VR);
        assert_eq!(timing.resolve_ms.load(Ordering::Acquire), r0);

        let line = timing.summary_line();
        assert!(line.contains("video=dQw4w9WgXcQsecrethttpsbad"));
        assert!(!line.contains("://"));
        assert!(line.contains("resolve_ms="));
        assert!(line.contains("first_byte_ms="));
        assert!(line.contains("decode_start_ms="));
        assert!(line.contains("first_sample_ms="));
        assert!(timing.maybe_emit_summary());
        assert!(timing.is_logged());
    }
}
