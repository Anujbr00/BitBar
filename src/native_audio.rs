//! Streaming native audio playback through Symphonia, an incremental resampler,
//! a lock-free SPSC ring buffer, atomic EQ snapshots, and a persistent warm CPAL stream.
//! MPV remains the last-resort fallback when a format or device output cannot be opened.

use crate::eq::{Equalizer, MAX_GAIN_DB};
use crate::timing::{PlayTiming, BACKEND_NATIVE};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream};
use std::fs::File;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use symphonia::core::codecs::audio::well_known::{
    CODEC_ID_AAC, CODEC_ID_ALAC, CODEC_ID_FLAC, CODEC_ID_MP3, CODEC_ID_OPUS, CODEC_ID_PCM_F32BE,
    CODEC_ID_PCM_F32LE, CODEC_ID_PCM_S16BE, CODEC_ID_PCM_S16LE, CODEC_ID_PCM_S24BE,
    CODEC_ID_PCM_S24LE, CODEC_ID_PCM_S32BE, CODEC_ID_PCM_S32LE, CODEC_ID_VORBIS,
};
use symphonia::core::codecs::audio::{AudioCodecId, AudioDecoder, AudioDecoderOptions};
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::common::Tier;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::Time;

const RING_BUFFER_SECONDS: usize = 4;
const PREBUFFER_MS: u64 = 160;
/// Prebuffer for byte sources that are already local (files, prefetched streams):
/// the ring absorbs jitter afterwards, so we can start much sooner.
const PREBUFFER_FAST_MS: u64 = 50;
const CLEAR_SENTINEL: usize = 1;

fn codec_registry() -> &'static CodecRegistry {
    static REGISTRY: OnceLock<CodecRegistry> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let mut codecs = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut codecs);
        #[cfg(feature = "opus-libopus")]
        codecs.register_audio_decoder_at_tier::<symphonia_adapter_libopus::OpusDecoder>(
            Tier::Fallback,
        );
        #[cfg(all(feature = "opus-rust", not(feature = "opus-libopus")))]
        codecs.register_audio_decoder_at_tier::<symphonia_opus::OpusDecoder>(Tier::Fallback);
        codecs
    })
}

fn codec_labels(codec: AudioCodecId) -> (&'static str, &'static str) {
    match codec {
        c if c == CODEC_ID_FLAC => ("FLAC", "Symphonia FLAC"),
        c if c == CODEC_ID_ALAC => ("ALAC", "Symphonia ALAC"),
        c if c == CODEC_ID_AAC => ("AAC", "Symphonia AAC"),
        c if c == CODEC_ID_MP3 => ("MP3", "Symphonia MP3"),
        c if c == CODEC_ID_VORBIS => ("Vorbis", "Symphonia Vorbis"),
        c if c == CODEC_ID_OPUS => (
            "Opus",
            if cfg!(feature = "opus-libopus") {
                "libopus"
            } else {
                "Symphonia Opus"
            },
        ),
        c if c == CODEC_ID_PCM_S16LE
            || c == CODEC_ID_PCM_S16BE
            || c == CODEC_ID_PCM_S24LE
            || c == CODEC_ID_PCM_S24BE
            || c == CODEC_ID_PCM_S32LE
            || c == CODEC_ID_PCM_S32BE
            || c == CODEC_ID_PCM_F32LE
            || c == CODEC_ID_PCM_F32BE =>
        {
            ("PCM", "Symphonia PCM")
        }
        _ => ("Audio", "Symphonia"),
    }
}

/// Lock-free packed 5-band EQ gains + 24-bit change counter in one `AtomicU64`.
/// Audio callbacks read one `AtomicU64` with `Acquire` and never skip EQ.
pub struct AtomicEqSnapshot(AtomicU64);

impl AtomicEqSnapshot {
    pub fn new(gains: [i8; 5]) -> Self {
        Self(AtomicU64::new(Self::encode(1, gains)))
    }

    pub fn set(&self, gains: [i8; 5]) {
        let mut old = self.0.load(Ordering::Relaxed);
        loop {
            let ver = ((old >> 40) as u32).wrapping_add(1).max(1);
            let next = Self::encode(ver, gains);
            match self
                .0
                .compare_exchange_weak(old, next, Ordering::Release, Ordering::Relaxed)
            {
                Ok(_) => break,
                Err(cur) => old = cur,
            }
        }
    }

    pub fn load_raw(&self) -> u64 {
        self.0.load(Ordering::Acquire)
    }

    pub fn decode_gains(raw: u64) -> [i8; 5] {
        let mut out = [0_i8; 5];
        for (i, slot) in out.iter_mut().enumerate() {
            let byte = ((raw >> (i * 8)) & 0xFF) as u8;
            *slot = (byte as i8).clamp(-MAX_GAIN_DB, MAX_GAIN_DB);
        }
        out
    }

    fn encode(version: u32, gains: [i8; 5]) -> u64 {
        let mut packed = (u64::from(version & 0x00FF_FFFF)) << 40;
        for (i, &g) in gains.iter().enumerate() {
            let clamped = g.clamp(-MAX_GAIN_DB, MAX_GAIN_DB) as u8;
            packed |= u64::from(clamped) << (i * 8);
        }
        packed
    }
}

/// Zero-unsafe wait-free single-producer single-consumer `f32` ring buffer.
pub struct SpscRing {
    buf: Box<[AtomicU32]>,
    mask: usize,
    head: AtomicUsize,
    tail: AtomicUsize,
}

impl SpscRing {
    pub fn with_capacity(requested: usize) -> Self {
        let cap = requested.max(1024).next_power_of_two();
        let mut storage = Vec::with_capacity(cap);
        for _ in 0..cap {
            storage.push(AtomicU32::new(0));
        }
        Self {
            buf: storage.into_boxed_slice(),
            mask: cap - 1,
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
        }
    }

    pub fn len(&self) -> usize {
        let tail = self.tail.load(Ordering::Acquire);
        let head = self.head.load(Ordering::Acquire);
        tail.wrapping_sub(head)
    }

    /// Producer-only write; returns count of pushed samples.
    pub fn push_slice(&self, src: &[f32]) -> usize {
        let head = self.head.load(Ordering::Acquire);
        let tail = self.tail.load(Ordering::Relaxed);
        let avail = self.buf.len() - tail.wrapping_sub(head);
        let n = src.len().min(avail);
        for (i, sample) in src[..n].iter().enumerate() {
            self.buf[tail.wrapping_add(i) & self.mask].store(sample.to_bits(), Ordering::Relaxed);
        }
        if n > 0 {
            self.tail.store(tail.wrapping_add(n), Ordering::Release);
        }
        n
    }

    /// Consumer-only read; returns count of popped samples.
    pub fn pop_slice(&self, dst: &mut [f32]) -> usize {
        let tail = self.tail.load(Ordering::Acquire);
        let head = self.head.load(Ordering::Relaxed);
        let avail = tail.wrapping_sub(head);
        let n = dst.len().min(avail);
        for (i, slot) in dst[..n].iter_mut().enumerate() {
            *slot =
                f32::from_bits(self.buf[head.wrapping_add(i) & self.mask].load(Ordering::Relaxed));
        }
        if n > 0 {
            self.head.store(head.wrapping_add(n), Ordering::Release);
        }
        n
    }
}

/// Packet-by-packet interleaved linear resampler + channel mapper.
pub struct IncrementalResampler {
    input_rate: u32,
    input_channels: usize,
    output_rate: u32,
    output_channels: usize,
    frac_pos: f64,
    step: f64,
    carry_frame: [f32; 2],
    has_carry: bool,
}

impl IncrementalResampler {
    pub fn new(
        input_rate: u32,
        input_channels: usize,
        output_rate: u32,
        output_channels: usize,
    ) -> Result<Self, String> {
        if input_rate == 0
            || output_rate == 0
            || input_channels == 0
            || output_channels == 0
            || input_channels > 2
            || output_channels > 2
        {
            return Err("native audio supports non-zero mono/stereo sample rates".into());
        }
        Ok(Self {
            input_rate,
            input_channels,
            output_rate,
            output_channels,
            frac_pos: 0.0,
            step: input_rate as f64 / output_rate as f64,
            carry_frame: [0.0; 2],
            has_carry: false,
        })
    }

    pub fn reset(&mut self) {
        self.frac_pos = 0.0;
        self.carry_frame = [0.0; 2];
        self.has_carry = false;
    }

    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        out.clear();
        let in_frames = input.len() / self.input_channels;
        if in_frames == 0 {
            return;
        }
        if self.input_rate == self.output_rate {
            if self.input_channels == self.output_channels {
                out.extend_from_slice(&input[..in_frames * self.input_channels]);
                return;
            }
            out.reserve(in_frames * self.output_channels);
            for frame in 0..in_frames {
                let sample = self.map_channels(input, frame);
                out.extend_from_slice(&sample[..self.output_channels]);
            }
            return;
        }

        let in_ch = self.input_channels;
        let out_ch = self.output_channels;
        let offset = usize::from(self.has_carry);
        let total_v = offset + in_frames;
        let carry = self.carry_frame;
        let has_carry = self.has_carry;
        let frame_at = |v_idx: usize| -> [f32; 2] {
            if has_carry && v_idx == 0 {
                carry
            } else {
                map_frame_channels(input, in_ch, out_ch, v_idx - offset)
            }
        };

        let mut pos = self.frac_pos;
        // Catmull-Rom cubic interpolation (clamped at both ends) — noticeably
        // cleaner than linear at a negligible cost at audio rates.
        let frame_clamped = |v_idx: usize| -> [f32; 2] { frame_at(v_idx.min(total_v - 1)) };
        while pos < total_v as f64 {
            let left = pos.floor() as usize;
            let right = left + 1;
            if right >= total_v {
                break;
            }
            let p0 = frame_clamped(left.saturating_sub(1));
            let p1 = frame_at(left);
            let p2 = frame_at(right);
            let p3 = frame_clamped(right + 1);
            let t = (pos - left as f64) as f32;
            let t2 = t * t;
            let t3 = t2 * t;
            for ch in 0..out_ch {
                let a = p0[ch];
                let b = p1[ch];
                let c = p2[ch];
                let d = p3[ch];
                out.push(
                    0.5 * (2.0 * b
                        + (-a + c) * t
                        + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2
                        + (-a + 3.0 * b - 3.0 * c + d) * t3),
                );
            }
            pos += self.step;
        }

        let last_frame = frame_at(total_v - 1);
        let consumed = total_v - 1;
        self.carry_frame = last_frame;
        self.has_carry = true;
        self.frac_pos = (pos - consumed as f64).max(0.0);
    }

    pub fn flush(&mut self, out: &mut Vec<f32>) {
        out.clear();
        if self.input_rate == self.output_rate || !self.has_carry {
            return;
        }
        while self.frac_pos < 1.0 {
            out.extend_from_slice(&self.carry_frame[..self.output_channels]);
            self.frac_pos += self.step;
        }
        self.has_carry = false;
        self.frac_pos = 0.0;
    }

    fn map_channels(&self, buf: &[f32], frame: usize) -> [f32; 2] {
        map_frame_channels(buf, self.input_channels, self.output_channels, frame)
    }
}

fn map_frame_channels(
    buf: &[f32],
    input_channels: usize,
    output_channels: usize,
    frame: usize,
) -> [f32; 2] {
    match (input_channels, output_channels) {
        (1, 2) => {
            let s = buf[frame];
            [s, s]
        }
        (2, 1) => {
            let s = (buf[frame * 2] + buf[frame * 2 + 1]) * 0.5;
            [s, s]
        }
        _ => {
            let base = frame * input_channels;
            let left = buf[base];
            let right = if input_channels > 1 {
                buf[base + 1]
            } else {
                left
            };
            [left, right]
        }
    }
}

struct AtomicArcSlot<T> {
    raw: AtomicUsize,
    _marker: std::marker::PhantomData<Arc<T>>,
}

impl<T> AtomicArcSlot<T> {
    fn new() -> Self {
        assert!(std::mem::align_of::<T>() >= 4);
        Self {
            raw: AtomicUsize::new(0),
            _marker: std::marker::PhantomData,
        }
    }

    fn swap_in(&self, value: Option<Arc<T>>) {
        let next = match value {
            Some(arc) => Arc::into_raw(arc) as usize,
            None => CLEAR_SENTINEL,
        };
        let prev = self.raw.swap(next, Ordering::AcqRel);
        if prev > CLEAR_SENTINEL {
            drop(unsafe { Arc::from_raw(prev as *const T) });
        }
    }

    fn take_in_callback(&self) -> Option<Option<Arc<T>>> {
        let ptr = self.raw.swap(0, Ordering::AcqRel);
        match ptr {
            0 => None,
            CLEAR_SENTINEL => Some(None),
            addr => Some(Some(unsafe { Arc::from_raw(addr as *const T) })),
        }
    }
}

impl<T> Drop for AtomicArcSlot<T> {
    fn drop(&mut self) {
        let prev = self.raw.swap(0, Ordering::AcqRel);
        if prev > CLEAR_SENTINEL {
            drop(unsafe { Arc::from_raw(prev as *const T) });
        }
    }
}

struct TrackCounters {
    generation: AtomicU64,
    cursor_samples: AtomicUsize,
    total_samples: AtomicUsize,
    paused: AtomicBool,
    finished: AtomicBool,
    panicked: AtomicBool,
    sample_rate: u32,
    channels: usize,
    timing: Option<Arc<PlayTiming>>,
}

impl TrackCounters {
    fn read_state(&self, volume: &AtomicU32) -> super::mpv::PlaybackState {
        let total_samples = self.total_samples.load(Ordering::Acquire);
        let raw_cursor = self.cursor_samples.load(Ordering::Relaxed);
        let sample_position = if total_samples > 0 {
            raw_cursor.min(total_samples)
        } else {
            raw_cursor
        };
        let samples_per_second = self.sample_rate as usize * self.channels;
        super::mpv::PlaybackState {
            position: if samples_per_second == 0 {
                0.0
            } else {
                sample_position as f64 / samples_per_second as f64
            },
            duration: if samples_per_second == 0 {
                0.0
            } else {
                total_samples as f64 / samples_per_second as f64
            },
            paused: self.paused.load(Ordering::Relaxed),
            idle: self.finished.load(Ordering::Acquire),
            volume: f32::from_bits(volume.load(Ordering::Relaxed)) as f64 * 100.0,
        }
    }
}

struct TrackPlaybackSource {
    ring: SpscRing,
    generation: u64,
    eof: AtomicBool,
    counters: Arc<TrackCounters>,
}

#[derive(Clone)]
struct WarmSpec {
    sample_rate: u32,
    channels: usize,
    output_format_name: &'static str,
    device_name: String,
    buffer_info: String,
}

enum WarmCommand {
    SetPlaying(bool),
    Shutdown,
}

struct WarmInitState {
    spec: Result<WarmSpec, String>,
    tx: std::sync::mpsc::Sender<WarmCommand>,
}

struct WarmShared {
    lock: Mutex<Option<Result<WarmInitState, ()>>>,
    cv: Condvar,
}

/// Persistent daemon-scoped audio output stream opened once at daemon startup
/// (or lazily on standalone callers) and shared across tracks without reopening CPAL.
pub struct WarmAudioEngine {
    shared: Arc<WarmShared>,
    swap_slot: Arc<AtomicArcSlot<TrackPlaybackSource>>,
    active_token: AtomicU64,
    volume: Arc<AtomicU32>,
    eq_snapshot: Arc<AtomicEqSnapshot>,
    worker: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl WarmAudioEngine {
    pub fn spawn_init(initial_volume: u8, initial_gains: [i8; 5]) -> Self {
        let shared = Arc::new(WarmShared {
            lock: Mutex::new(None),
            cv: Condvar::new(),
        });
        let swap_slot = Arc::new(AtomicArcSlot::new());
        let volume = Arc::new(AtomicU32::new(
            (f32::from(initial_volume.min(130)) / 100.0).to_bits(),
        ));
        let eq_snapshot = Arc::new(AtomicEqSnapshot::new(initial_gains));

        let w_shared = Arc::clone(&shared);
        let w_slot = Arc::clone(&swap_slot);
        let w_vol = Arc::clone(&volume);
        let w_eq = Arc::clone(&eq_snapshot);
        let handle = std::thread::Builder::new()
            .name("bitbar-cpal-warm".into())
            .spawn(move || run_warm_cpal_thread(&w_shared, w_slot, w_vol, w_eq))
            .ok();

        Self {
            shared,
            swap_slot,
            active_token: AtomicU64::new(0),
            volume,
            eq_snapshot,
            worker: Mutex::new(handle),
        }
    }

    fn wait_spec(&self) -> Result<(WarmSpec, std::sync::mpsc::Sender<WarmCommand>), String> {
        let mut guard = self
            .shared
            .lock
            .lock()
            .map_err(|_| "warm audio lock poisoned".to_owned())?;
        loop {
            match guard.as_ref() {
                Some(Ok(init)) => match &init.spec {
                    Ok(spec) => return Ok((spec.clone(), init.tx.clone())),
                    Err(e) => return Err(e.clone()),
                },
                Some(Err(())) => return Err("warm audio output stopped".into()),
                None => {
                    guard = self
                        .shared
                        .cv
                        .wait(guard)
                        .map_err(|_| "warm audio wait failed".to_owned())?;
                }
            }
        }
    }

    fn allocate_token(&self) -> u64 {
        self.active_token.fetch_add(1, Ordering::AcqRel) + 1
    }

    fn install_source(&self, source: Arc<TrackPlaybackSource>) {
        self.swap_slot.swap_in(Some(source));
    }

    fn clear_if_token(&self, token: u64, tx: &std::sync::mpsc::Sender<WarmCommand>) {
        if token != 0 && self.active_token.load(Ordering::Acquire) == token {
            self.swap_slot.swap_in(None);
            let _ = tx.send(WarmCommand::SetPlaying(false));
        }
    }

    pub fn set_volume_atomic(&self, volume: f64) {
        self.volume.store(
            (volume.clamp(0.0, 130.0) as f32 / 100.0).to_bits(),
            Ordering::Relaxed,
        );
    }

    pub fn set_eq_atomic(&self, gains: [i8; 5]) {
        self.eq_snapshot.set(gains);
    }
}

impl Drop for WarmAudioEngine {
    fn drop(&mut self) {
        if let Ok(guard) = self.shared.lock.lock() {
            if let Some(Ok(init)) = guard.as_ref() {
                let _ = init.tx.send(WarmCommand::Shutdown);
            }
        }
        if let Ok(mut w) = self.worker.lock() {
            if let Some(handle) = w.take() {
                let _ = handle.join();
            }
        }
    }
}

/// Build the CPAL output stream for one concrete buffer-size attempt. Each call
/// creates its own callback state (the closures own it).
#[allow(clippy::too_many_arguments)]
fn build_warm_attempt(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    format: SampleFormat,
    swap_slot: &Arc<AtomicArcSlot<TrackPlaybackSource>>,
    volume: &Arc<AtomicU32>,
    eq_snapshot: &Arc<AtomicEqSnapshot>,
    sample_rate: u32,
    channels: usize,
) -> Result<(&'static str, Stream), String> {
    let mut eq = Equalizer::new(
        sample_rate,
        channels,
        AtomicEqSnapshot::decode_gains(eq_snapshot.load_raw()),
    );
    let mut eq_raw = eq_snapshot.load_raw();
    let mut active: Option<Arc<TrackPlaybackSource>> = None;
    let mut scratch: Vec<f32> = Vec::with_capacity(4096);
    let swap_slot = Arc::clone(swap_slot);
    let volume = Arc::clone(volume);
    let eq_snapshot = Arc::clone(eq_snapshot);

    let (output_format_name, stream_res) = match format {
        SampleFormat::F32 => (
            "Float32",
            device.build_output_stream::<f32, _, _>(
                config,
                move |output, _| {
                    render_callback_f32(
                        output,
                        &swap_slot,
                        &mut active,
                        &volume,
                        &eq_snapshot,
                        &mut eq,
                        &mut eq_raw,
                        &mut scratch,
                    );
                },
                |_| {},
                None,
            ),
        ),
        SampleFormat::I16 => (
            "PCM16",
            device.build_output_stream::<i16, _, _>(
                config,
                move |output, _| {
                    render_callback_i16(
                        output,
                        &swap_slot,
                        &mut active,
                        &volume,
                        &eq_snapshot,
                        &mut eq,
                        &mut eq_raw,
                        &mut scratch,
                    );
                },
                |_| {},
                None,
            ),
        ),
        SampleFormat::U16 => (
            "U16",
            device.build_output_stream::<u16, _, _>(
                config,
                move |output, _| {
                    render_callback_u16(
                        output,
                        &swap_slot,
                        &mut active,
                        &volume,
                        &eq_snapshot,
                        &mut eq,
                        &mut eq_raw,
                        &mut scratch,
                    );
                },
                |_| {},
                None,
            ),
        ),
        _ => {
            return Err(format!(
                "unsupported native output sample format: {format:?}"
            ))
        }
    };
    let stream =
        stream_res.map_err(|_| "could not open the default audio output stream".to_owned())?;
    Ok((output_format_name, stream))
}

fn build_warm_stream(
    swap_slot: Arc<AtomicArcSlot<TrackPlaybackSource>>,
    volume: Arc<AtomicU32>,
    eq_snapshot: Arc<AtomicEqSnapshot>,
) -> Result<(WarmSpec, Stream), String> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| "no default audio output device".to_owned())?;
    let device_name = device.name().unwrap_or_else(|_| "Default Output".into());
    let supported = device
        .default_output_config()
        .map_err(|_| "could not read the default audio format".to_owned())?;
    let format = supported.sample_format();
    let default_buffer_info = match supported.buffer_size() {
        cpal::SupportedBufferSize::Range { min, max } => format!("{min}-{max} frames"),
        cpal::SupportedBufferSize::Unknown => "Auto (CPAL)".into(),
    };
    let config = supported.config();
    let sample_rate = config.sample_rate.0;
    let channels = config.channels as usize;
    // Let the stream resolver prefer formats that decode at the device rate
    // (no resampling on the hot path).
    crate::stream::note_output_sample_rate(sample_rate);

    // Attempt a small fixed period (~10 ms) for lower output latency, falling
    // back to the device default when the backend refuses it.
    let fixed_frames = match supported.buffer_size() {
        cpal::SupportedBufferSize::Range { min, max } => 480_u32.clamp(*min, *max),
        cpal::SupportedBufferSize::Unknown => 480,
    };
    let mut small_config = config.clone();
    small_config.buffer_size = cpal::BufferSize::Fixed(fixed_frames);

    let (output_format_name, stream, buffer_info) = match build_warm_attempt(
        &device,
        &small_config,
        format,
        &swap_slot,
        &volume,
        &eq_snapshot,
        sample_rate,
        channels,
    ) {
        Ok((name, stream)) => (name, stream, format!("{fixed_frames} frames")),
        Err(_) => {
            let (name, stream) = build_warm_attempt(
                &device,
                &config,
                format,
                &swap_slot,
                &volume,
                &eq_snapshot,
                sample_rate,
                channels,
            )?;
            (name, stream, default_buffer_info)
        }
    };
    // Keep stream paused while idle so daemon uses 0% CPU until audio starts playing.
    let _ = stream.pause();
    Ok((
        WarmSpec {
            sample_rate,
            channels,
            output_format_name,
            device_name,
            buffer_info,
        },
        stream,
    ))
}

fn run_warm_cpal_thread(
    shared: &WarmShared,
    swap_slot: Arc<AtomicArcSlot<TrackPlaybackSource>>,
    volume: Arc<AtomicU32>,
    eq_snapshot: Arc<AtomicEqSnapshot>,
) {
    let (tx, rx) = std::sync::mpsc::channel();
    let built = build_warm_stream(swap_slot, volume, eq_snapshot);
    let stream = match built {
        Ok((spec, stream)) => {
            if let Ok(mut g) = shared.lock.lock() {
                *g = Some(Ok(WarmInitState { spec: Ok(spec), tx }));
                shared.cv.notify_all();
            }
            stream
        }
        Err(err) => {
            if let Ok(mut g) = shared.lock.lock() {
                *g = Some(Ok(WarmInitState { spec: Err(err), tx }));
                shared.cv.notify_all();
            }
            return;
        }
    };

    while let Ok(cmd) = rx.recv() {
        match cmd {
            WarmCommand::SetPlaying(playing) => {
                if playing {
                    let _ = stream.play();
                } else {
                    let _ = stream.pause();
                }
            }
            WarmCommand::Shutdown => break,
        }
    }
    let _ = stream.pause();
    drop(stream);
    if let Ok(mut g) = shared.lock.lock() {
        *g = Some(Err(()));
        shared.cv.notify_all();
    }
}

#[allow(clippy::too_many_arguments)]
fn fill_pcm_scratch(
    len: usize,
    swap_slot: &AtomicArcSlot<TrackPlaybackSource>,
    active: &mut Option<Arc<TrackPlaybackSource>>,
    volume: &AtomicU32,
    eq_snapshot: &AtomicEqSnapshot,
    eq: &mut Equalizer,
    eq_raw: &mut u64,
    scratch: &mut Vec<f32>,
) -> usize {
    if let Some(next) = swap_slot.take_in_callback() {
        *active = next;
    }
    let current_raw = eq_snapshot.load_raw();
    if current_raw != *eq_raw {
        *eq_raw = current_raw;
        eq.set_gains(AtomicEqSnapshot::decode_gains(current_raw));
    }
    let Some(src) = active.as_ref() else {
        return 0;
    };
    if src.counters.paused.load(Ordering::Relaxed) {
        return 0;
    }
    if scratch.len() < len {
        scratch.resize(len, 0.0);
    }
    let popped = src.ring.pop_slice(&mut scratch[..len]);
    if popped > 0 {
        if let Some(t) = src.counters.timing.as_ref() {
            t.mark_first_sample(BACKEND_NATIVE);
        }
        let gain = f32::from_bits(volume.load(Ordering::Relaxed));
        let start_idx = if src.generation == src.counters.generation.load(Ordering::Acquire) {
            src.counters
                .cursor_samples
                .fetch_add(popped, Ordering::Relaxed)
        } else {
            0
        };
        for (i, sample) in scratch[..popped].iter_mut().enumerate() {
            *sample = eq.process_sample(start_idx.wrapping_add(i), *sample * gain);
        }
    }
    if popped == 0 && src.eof.load(Ordering::Acquire) && src.ring.len() == 0 {
        src.counters.finished.store(true, Ordering::Release);
    }
    popped
}

#[allow(clippy::too_many_arguments)]
fn render_callback_f32(
    output: &mut [f32],
    swap_slot: &AtomicArcSlot<TrackPlaybackSource>,
    active: &mut Option<Arc<TrackPlaybackSource>>,
    volume: &AtomicU32,
    eq_snapshot: &AtomicEqSnapshot,
    eq: &mut Equalizer,
    eq_raw: &mut u64,
    scratch: &mut Vec<f32>,
) {
    let n = fill_pcm_scratch(
        output.len(),
        swap_slot,
        active,
        volume,
        eq_snapshot,
        eq,
        eq_raw,
        scratch,
    );
    output[..n].copy_from_slice(&scratch[..n]);
    output[n..].fill(0.0);
}

#[allow(clippy::too_many_arguments)]
fn render_callback_i16(
    output: &mut [i16],
    swap_slot: &AtomicArcSlot<TrackPlaybackSource>,
    active: &mut Option<Arc<TrackPlaybackSource>>,
    volume: &AtomicU32,
    eq_snapshot: &AtomicEqSnapshot,
    eq: &mut Equalizer,
    eq_raw: &mut u64,
    scratch: &mut Vec<f32>,
) {
    let n = fill_pcm_scratch(
        output.len(),
        swap_slot,
        active,
        volume,
        eq_snapshot,
        eq,
        eq_raw,
        scratch,
    );
    for (dst, src) in output[..n].iter_mut().zip(&scratch[..n]) {
        *dst = (src.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
    }
    output[n..].fill(0);
}

#[allow(clippy::too_many_arguments)]
fn render_callback_u16(
    output: &mut [u16],
    swap_slot: &AtomicArcSlot<TrackPlaybackSource>,
    active: &mut Option<Arc<TrackPlaybackSource>>,
    volume: &AtomicU32,
    eq_snapshot: &AtomicEqSnapshot,
    eq: &mut Equalizer,
    eq_raw: &mut u64,
    scratch: &mut Vec<f32>,
) {
    let n = fill_pcm_scratch(
        output.len(),
        swap_slot,
        active,
        volume,
        eq_snapshot,
        eq,
        eq_raw,
        scratch,
    );
    for (dst, src) in output[..n].iter_mut().zip(&scratch[..n]) {
        *dst = ((src.clamp(-1.0, 1.0) + 1.0) * 0.5 * u16::MAX as f32) as u16;
    }
    output[n..].fill(u16::MAX / 2);
}

enum AudioCommand {
    Toggle,
    Pause(bool),
    Volume(f64),
    SeekRelative(f64),
    SeekAbsolute(f64),
    StageSeek(
        f64,
        Arc<AtomicBool>,
        std::sync::mpsc::SyncSender<Result<(), String>>,
    ),
    SeekTo(
        f64,
        bool,
        Arc<AtomicBool>,
        std::sync::mpsc::SyncSender<Result<(), String>>,
    ),
    Eq([i8; 5]),
    Stop,
}

enum AudioInput {
    File(std::path::PathBuf),
    Source {
        source: Box<dyn MediaSource>,
        hint_ext: Option<&'static str>,
        /// Bytes are already warm (prefetched stream) — start with the fast prebuffer.
        fast_start: bool,
    },
}

/// Sendable handle to the streaming Symphonia decode thread + warm CPAL engine.
pub struct NativeAudioHandle {
    commands: std::sync::mpsc::Sender<AudioCommand>,
    counters: Arc<TrackCounters>,
    warm_volume: Arc<AtomicU32>,
    pipeline: crate::daemon::AudioPipelineInfo,
    worker: Option<std::thread::JoinHandle<()>>,
    _owned_engine: Option<Arc<WarmAudioEngine>>,
}

impl NativeAudioHandle {
    #[allow(dead_code)]
    pub fn start(path: std::path::PathBuf, volume: u8, gains: [i8; 5]) -> Result<Self, String> {
        Self::start_input_on_engine(None, AudioInput::File(path), volume, gains, false, None)
    }

    #[allow(dead_code)]
    pub fn start_timed(
        path: std::path::PathBuf,
        volume: u8,
        gains: [i8; 5],
        timing: Option<Arc<PlayTiming>>,
    ) -> Result<Self, String> {
        Self::start_input_on_engine(None, AudioInput::File(path), volume, gains, false, timing)
    }

    #[allow(dead_code)]
    pub fn start_paused(
        path: std::path::PathBuf,
        volume: u8,
        gains: [i8; 5],
    ) -> Result<Self, String> {
        Self::start_input_on_engine(None, AudioInput::File(path), volume, gains, true, None)
    }

    #[allow(dead_code)]
    pub fn start_paused_timed(
        path: std::path::PathBuf,
        volume: u8,
        gains: [i8; 5],
        timing: Option<Arc<PlayTiming>>,
    ) -> Result<Self, String> {
        Self::start_input_on_engine(None, AudioInput::File(path), volume, gains, true, timing)
    }

    #[allow(dead_code)]
    pub fn start_stream_timed(
        source: Box<dyn MediaSource>,
        hint_ext: Option<&'static str>,
        volume: u8,
        gains: [i8; 5],
        timing: Option<Arc<PlayTiming>>,
    ) -> Result<Self, String> {
        Self::start_input_on_engine(
            None,
            AudioInput::Source {
                source,
                hint_ext,
                fast_start: false,
            },
            volume,
            gains,
            false,
            timing,
        )
    }

    #[allow(dead_code)]
    pub fn start_stream_paused_timed(
        source: Box<dyn MediaSource>,
        hint_ext: Option<&'static str>,
        volume: u8,
        gains: [i8; 5],
        timing: Option<Arc<PlayTiming>>,
    ) -> Result<Self, String> {
        Self::start_input_on_engine(
            None,
            AudioInput::Source {
                source,
                hint_ext,
                fast_start: false,
            },
            volume,
            gains,
            true,
            timing,
        )
    }

    pub fn start_file_on_engine(
        engine: Option<Arc<WarmAudioEngine>>,
        path: std::path::PathBuf,
        volume: u8,
        gains: [i8; 5],
        initial_paused: bool,
        timing: Option<Arc<PlayTiming>>,
    ) -> Result<Self, String> {
        Self::start_input_on_engine(
            engine,
            AudioInput::File(path),
            volume,
            gains,
            initial_paused,
            timing,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn start_stream_on_engine(
        engine: Option<Arc<WarmAudioEngine>>,
        source: Box<dyn MediaSource>,
        hint_ext: Option<&'static str>,
        volume: u8,
        gains: [i8; 5],
        initial_paused: bool,
        fast_start: bool,
        timing: Option<Arc<PlayTiming>>,
    ) -> Result<Self, String> {
        Self::start_input_on_engine(
            engine,
            AudioInput::Source {
                source,
                hint_ext,
                fast_start,
            },
            volume,
            gains,
            initial_paused,
            timing,
        )
    }

    fn start_input_on_engine(
        shared_engine: Option<Arc<WarmAudioEngine>>,
        input: AudioInput,
        volume: u8,
        gains: [i8; 5],
        initial_paused: bool,
        timing: Option<Arc<PlayTiming>>,
    ) -> Result<Self, String> {
        let owned_engine = if shared_engine.is_none() {
            Some(Arc::new(WarmAudioEngine::spawn_init(volume, gains)))
        } else {
            None
        };
        let engine = shared_engine.unwrap_or_else(|| Arc::clone(owned_engine.as_ref().unwrap()));
        engine.set_volume_atomic(f64::from(volume));
        engine.set_eq_atomic(gains);

        let (commands, receiver) = std::sync::mpsc::channel();
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<
            Result<(Arc<TrackCounters>, crate::daemon::AudioPipelineInfo), String>,
        >(0);
        let worker_engine = Arc::clone(&engine);
        let warm_volume = Arc::clone(&engine.volume);
        let worker = std::thread::spawn(move || {
            let ready_fallback = ready_tx.clone();
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                run_decode_worker(
                    worker_engine,
                    input,
                    initial_paused,
                    timing,
                    receiver,
                    ready_tx,
                );
            }))
            .is_err()
            {
                let _ = ready_fallback.send(Err("native audio decoder panicked".into()));
            }
        });

        match ready_rx.recv_timeout(std::time::Duration::from_secs(20)) {
            Ok(Ok((counters, pipeline))) => Ok(Self {
                commands,
                counters,
                warm_volume,
                pipeline,
                worker: Some(worker),
                _owned_engine: owned_engine,
            }),
            Ok(Err(error)) => {
                let _ = worker.join();
                Err(error)
            }
            Err(_) => Err("native audio initialization timed out".into()),
        }
    }

    pub fn pipeline_info(&self) -> crate::daemon::AudioPipelineInfo {
        self.pipeline.clone()
    }

    pub fn stage_seek_sync(
        &self,
        seconds: f64,
        timeout: std::time::Duration,
    ) -> Result<(), String> {
        let abandoned = Arc::new(AtomicBool::new(false));
        let mut guard = SeekCancelGuard::new(Arc::clone(&abandoned));
        let (ack_tx, ack_rx) = std::sync::mpsc::sync_channel(0);
        self.send(AudioCommand::StageSeek(seconds, abandoned, ack_tx))?;
        let res = ack_rx
            .recv_timeout(timeout)
            .map_err(|_| "native audio seek timed out".to_owned())?;
        guard.disarm();
        res
    }

    pub fn seek_to_sync(&self, seconds: f64, paused: bool) -> Result<(), String> {
        let abandoned = Arc::new(AtomicBool::new(false));
        let mut guard = SeekCancelGuard::new(Arc::clone(&abandoned));
        let (ack_tx, ack_rx) = std::sync::mpsc::sync_channel(0);
        self.send(AudioCommand::SeekTo(seconds, paused, abandoned, ack_tx))?;
        let res = ack_rx
            .recv_timeout(std::time::Duration::from_secs(6))
            .map_err(|_| "native audio seek timed out".to_owned())?;
        guard.disarm();
        res
    }

    pub fn duration_secs(&self) -> f64 {
        self.state().duration
    }

    pub fn set_eq(&self, gains: [i8; 5]) -> Result<(), String> {
        self.send(AudioCommand::Eq(gains))
    }

    pub fn state(&self) -> super::mpv::PlaybackState {
        self.counters.read_state(&self.warm_volume)
    }

    pub fn take_panicked(&self) -> bool {
        self.counters.panicked.swap(false, Ordering::AcqRel)
    }

    fn send(&self, command: AudioCommand) -> Result<(), String> {
        self.commands
            .send(command)
            .map_err(|_| "native audio worker stopped".to_owned())
    }

    pub fn toggle(&self) -> Result<(), String> {
        self.send(AudioCommand::Toggle)
    }
    pub fn set_paused(&self, paused: bool) -> Result<(), String> {
        self.send(AudioCommand::Pause(paused))
    }
    pub fn set_volume(&self, volume: f64) -> Result<(), String> {
        self.send(AudioCommand::Volume(volume))
    }
    pub fn seek_relative(&self, seconds: f64) -> Result<(), String> {
        self.send(AudioCommand::SeekRelative(seconds))
    }
    pub fn seek_absolute(&self, seconds: f64) -> Result<(), String> {
        self.send(AudioCommand::SeekAbsolute(seconds))
    }
    pub fn stop(&self) -> Result<(), String> {
        self.send(AudioCommand::Stop)
    }
}

impl Drop for NativeAudioHandle {
    fn drop(&mut self) {
        let _ = self.commands.send(AudioCommand::Stop);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

struct OpenedFormat {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    sample_rate_in: u32,
    channels_in: usize,
    codec_label: &'static str,
    decoder_name: &'static str,
    bits_per_sample: u32,
    bitrate_kbps: Option<u32>,
    est_duration_secs: Option<f64>,
    first_packet_pcm: Vec<f32>,
}

fn open_symphonia_decoder(
    media: Box<dyn MediaSource>,
    hint_ext: Option<&str>,
    timing: Option<&PlayTiming>,
) -> Result<OpenedFormat, String> {
    let byte_len = media.byte_len().unwrap_or(0);
    let mut hint = Hint::new();
    if let Some(ext) = hint_ext {
        hint.with_extension(ext);
    }
    let mss = MediaSourceStream::new(media, Default::default());
    let mut format = symphonia::default::get_probe()
        .probe(
            &hint,
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|err| format!("Symphonia could not identify the audio format ({err})"))?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| "audio file has no audio track".to_owned())?;
    let track_id = track.id;
    let est_duration_secs = track.time_base.and_then(|tb| {
        track
            .duration
            .map(|dur| tb.calc_duration_saturating(dur).as_secs_f64())
    });
    let audio_params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or_else(|| "audio track has no audio codec parameters".to_owned())?
        .clone();
    let (codec_label, decoder_name) = codec_labels(audio_params.codec);
    let bits_per_sample = audio_params.bits_per_sample.unwrap_or(0);
    let mut sample_rate_in = audio_params.sample_rate.unwrap_or(0);
    let mut channels_in = audio_params
        .channels
        .as_ref()
        .map(|c| c.count())
        .unwrap_or(0);
    let mut decoder = codec_registry()
        .make_audio_decoder(&audio_params, &AudioDecoderOptions::default())
        .map_err(|_| "Symphonia could not create an audio decoder".to_owned())?;
    if let Some(t) = timing {
        t.mark_decode_start();
    }

    let mut first_packet_pcm = Vec::new();
    let mut pkt_scratch = Vec::new();
    while first_packet_pcm.is_empty() {
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(SymphoniaError::IoError(err))
                if err.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break
            }
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(_) => return Err("Symphonia could not read the audio stream".into()),
        };
        if packet.track_id != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(_) => return Err("Symphonia could not decode the audio stream".into()),
        };
        if sample_rate_in == 0 {
            sample_rate_in = decoded.spec().rate();
        }
        if channels_in == 0 {
            channels_in = decoded.spec().channels().count();
        }
        if channels_in == 0 || channels_in > 2 {
            return Err(format!(
                "native playback supports mono/stereo audio; decoded track reports {channels_in} channels"
            ));
        }
        decoded.copy_to_vec_interleaved::<f32>(&mut pkt_scratch);
        first_packet_pcm.extend_from_slice(&pkt_scratch);
    }
    if sample_rate_in == 0 || channels_in == 0 || first_packet_pcm.is_empty() {
        return Err("Symphonia found no decoded audio samples".into());
    }
    let bitrate_kbps = est_duration_secs
        .filter(|&d| byte_len > 0 && d > 0.5)
        .map(|d| ((byte_len as f64 * 8.0) / d / 1000.0).round() as u32);

    Ok(OpenedFormat {
        format,
        decoder,
        track_id,
        sample_rate_in,
        channels_in,
        codec_label,
        decoder_name,
        bits_per_sample,
        bitrate_kbps,
        est_duration_secs,
        first_packet_pcm,
    })
}

fn push_blocking_or_commands(
    src: &[f32],
    ring: &SpscRing,
    ctx: &mut DecodeLoopCtx,
) -> DecodeStepResult {
    let mut offset = 0;
    while offset < src.len() {
        let written = ring.push_slice(&src[offset..]);
        offset += written;
        if offset >= src.len() {
            break;
        }
        match ctx
            .receiver
            .recv_timeout(std::time::Duration::from_millis(8))
        {
            Ok(cmd) => match ctx.handle_command(cmd) {
                CmdOutcome::Continue => {}
                CmdOutcome::Sought => return DecodeStepResult::Sought,
                CmdOutcome::Stop => return DecodeStepResult::Stop,
            },
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return DecodeStepResult::Stop,
        }
    }
    DecodeStepResult::Ok
}

enum CmdOutcome {
    Continue,
    Sought,
    Stop,
}

struct SeekCancelGuard {
    flag: Arc<AtomicBool>,
    active: bool,
}

impl SeekCancelGuard {
    fn new(flag: Arc<AtomicBool>) -> Self {
        Self { flag, active: true }
    }

    fn disarm(&mut self) {
        self.active = false;
    }
}

impl Drop for SeekCancelGuard {
    fn drop(&mut self) {
        if self.active {
            self.flag.store(true, Ordering::Release);
        }
    }
}

enum DecodeStepResult {
    Ok,
    Sought,
    Stop,
}

struct DecodeLoopCtx {
    engine: Arc<WarmAudioEngine>,
    warm_tx: std::sync::mpsc::Sender<WarmCommand>,
    token: u64,
    counters: Arc<TrackCounters>,
    current_source: Arc<TrackPlaybackSource>,
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    resampler: IncrementalResampler,
    track_id: u32,
    sample_rate_out: u32,
    channels_out: usize,
    ring_capacity: usize,
    decoded_samples_total: usize,
    hit_eof: bool,
    receiver: std::sync::mpsc::Receiver<AudioCommand>,
    timing: Option<Arc<PlayTiming>>,
}

impl DecodeLoopCtx {
    fn ensure_installed(&mut self, next_source: Option<Arc<TrackPlaybackSource>>) {
        if self.token == 0 {
            self.token = self.engine.allocate_token();
            let src = next_source.unwrap_or_else(|| Arc::clone(&self.current_source));
            self.engine.install_source(src);
        } else if let Some(src) = next_source {
            self.engine.install_source(src);
        }
    }

    fn handle_command(&mut self, cmd: AudioCommand) -> CmdOutcome {
        match cmd {
            AudioCommand::Toggle => {
                let next = !self.counters.paused.load(Ordering::Relaxed);
                self.counters.paused.store(next, Ordering::Release);
                if !next {
                    self.ensure_installed(None);
                } else if self.token == 0 {
                    return CmdOutcome::Continue;
                }
                let _ = self.warm_tx.send(WarmCommand::SetPlaying(!next));
                CmdOutcome::Continue
            }
            AudioCommand::Pause(paused) => {
                self.counters.paused.store(paused, Ordering::Release);
                if !paused {
                    self.ensure_installed(None);
                } else if self.token == 0 {
                    return CmdOutcome::Continue;
                }
                let _ = self.warm_tx.send(WarmCommand::SetPlaying(!paused));
                CmdOutcome::Continue
            }
            AudioCommand::Volume(volume) => {
                self.engine.set_volume_atomic(volume);
                CmdOutcome::Continue
            }
            AudioCommand::Eq(gains) => {
                self.engine.set_eq_atomic(gains);
                CmdOutcome::Continue
            }
            AudioCommand::SeekRelative(seconds) => {
                let cur = self.counters.read_state(&self.engine.volume).position;
                let was_paused = self.counters.paused.load(Ordering::Relaxed);
                self.perform_seek((cur + seconds).max(0.0), was_paused, true, None)
                    .0
            }
            AudioCommand::SeekAbsolute(seconds) => {
                self.perform_seek(seconds.max(0.0), false, true, None).0
            }
            AudioCommand::StageSeek(seconds, abandoned, ack) => {
                let (outcome, res) =
                    self.perform_seek(seconds.max(0.0), true, false, Some(&abandoned));
                let _ = ack.send(res);
                outcome
            }
            AudioCommand::SeekTo(seconds, paused, abandoned, ack) => {
                let (outcome, res) =
                    self.perform_seek(seconds.max(0.0), paused, true, Some(&abandoned));
                let _ = ack.send(res);
                outcome
            }
            AudioCommand::Stop => CmdOutcome::Stop,
        }
    }

    fn perform_seek(
        &mut self,
        seconds: f64,
        paused: bool,
        install: bool,
        abandoned: Option<&AtomicBool>,
    ) -> (CmdOutcome, Result<(), String>) {
        let samples_per_second = self.sample_rate_out as usize * self.channels_out;
        let current_cursor = self.counters.cursor_samples.load(Ordering::Relaxed);
        // Fast path: unpausing/starting right at byte 0 without throwing away pre-buffered ring!
        if seconds <= 0.05
            && current_cursor <= self.channels_out * 64
            && (!self.hit_eof || self.token == 0)
        {
            if abandoned.is_some_and(|a| a.load(Ordering::Acquire)) {
                return (CmdOutcome::Stop, Err("native audio seek canceled".into()));
            }
            self.counters.paused.store(paused, Ordering::Release);
            if install {
                self.ensure_installed(None);
                let _ = self.warm_tx.send(WarmCommand::SetPlaying(!paused));
            }
            return (CmdOutcome::Continue, Ok(()));
        }
        let whole_secs = seconds.floor() as i64;
        let nanos = ((seconds - whole_secs as f64) * 1_000_000_000.0)
            .round()
            .clamp(0.0, 999_999_999.0) as u32;
        let target_time = Time::try_new(whole_secs, nanos).unwrap_or_else(|| Time::from(0_u32));
        if self
            .format
            .seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time: target_time,
                    track_id: Some(self.track_id),
                },
            )
            .is_err()
        {
            if self.token == 0 || !install {
                // Keep any active track undisturbed when a staged seek fails.
                return (CmdOutcome::Continue, Err("native audio seek failed".into()));
            }
            self.counters.paused.store(paused, Ordering::Release);
            let _ = self.warm_tx.send(WarmCommand::SetPlaying(!paused));
            return (CmdOutcome::Continue, Ok(()));
        }
        if abandoned.is_some_and(|a| a.load(Ordering::Acquire)) {
            return (CmdOutcome::Stop, Err("native audio seek canceled".into()));
        }
        self.decoder.reset();
        self.resampler.reset();
        self.hit_eof = false;

        let target_samples = ((seconds * samples_per_second as f64).round() as usize
            / self.channels_out)
            * self.channels_out;
        let next_gen = self.counters.generation.fetch_add(1, Ordering::AcqRel) + 1;
        self.counters
            .cursor_samples
            .store(target_samples, Ordering::Release);
        self.counters.finished.store(false, Ordering::Release);
        self.counters.paused.store(paused, Ordering::Release);
        self.decoded_samples_total = target_samples;

        let next_source = Arc::new(TrackPlaybackSource {
            ring: SpscRing::with_capacity(self.ring_capacity),
            generation: next_gen,
            eof: AtomicBool::new(false),
            counters: Arc::clone(&self.counters),
        });
        self.current_source = Arc::clone(&next_source);
        if install {
            self.ensure_installed(Some(next_source));
            let _ = self.warm_tx.send(WarmCommand::SetPlaying(!paused));
        }
        (CmdOutcome::Sought, Ok(()))
    }
}

fn run_decode_worker(
    engine: Arc<WarmAudioEngine>,
    input: AudioInput,
    initial_paused: bool,
    timing: Option<Arc<PlayTiming>>,
    receiver: std::sync::mpsc::Receiver<AudioCommand>,
    ready_tx: std::sync::mpsc::SyncSender<
        Result<(Arc<TrackCounters>, crate::daemon::AudioPipelineInfo), String>,
    >,
) {
    // Local files and prefetched streams carry bytes already: start after a short
    // prebuffer; cold network streams keep the conservative one.
    let fast_start = match &input {
        AudioInput::File(_) => true,
        AudioInput::Source { fast_start, .. } => *fast_start,
    };
    let media_res: Result<(Box<dyn MediaSource>, Option<&str>), String> = match input {
        AudioInput::File(path) => File::open(&path)
            .map(|f| {
                let ext = path.extension().and_then(|e| e.to_str()).map(|s| {
                    if s.eq_ignore_ascii_case("m4a") {
                        "m4a"
                    } else if s.eq_ignore_ascii_case("webm") {
                        "webm"
                    } else if s.eq_ignore_ascii_case("mp3") {
                        "mp3"
                    } else if s.eq_ignore_ascii_case("flac") {
                        "flac"
                    } else if s.eq_ignore_ascii_case("ogg") {
                        "ogg"
                    } else if s.eq_ignore_ascii_case("wav") {
                        "wav"
                    } else {
                        ""
                    }
                });
                (
                    Box::new(f) as Box<dyn MediaSource>,
                    ext.filter(|s| !s.is_empty()),
                )
            })
            .map_err(|_| "could not open the audio file".to_owned()),
        AudioInput::Source {
            source, hint_ext, ..
        } => Ok((source, hint_ext)),
    };
    let (media, hint_ext) = match media_res {
        Ok(m) => m,
        Err(e) => {
            let _ = ready_tx.send(Err(e));
            return;
        }
    };

    let opened = match open_symphonia_decoder(media, hint_ext, timing.as_deref()) {
        Ok(o) => o,
        Err(e) => {
            let _ = ready_tx.send(Err(e));
            return;
        }
    };
    let (warm_spec, warm_tx) = match engine.wait_spec() {
        Ok(s) => s,
        Err(e) => {
            let _ = ready_tx.send(Err(e));
            return;
        }
    };
    let sample_rate_out = warm_spec.sample_rate;
    let channels_out = warm_spec.channels;
    let mut resampler = match IncrementalResampler::new(
        opened.sample_rate_in,
        opened.channels_in,
        sample_rate_out,
        channels_out,
    ) {
        Ok(r) => r,
        Err(e) => {
            let _ = ready_tx.send(Err(e));
            return;
        }
    };

    let ring_capacity =
        (sample_rate_out as usize * channels_out * RING_BUFFER_SECONDS).next_power_of_two();
    let est_total_samples = opened
        .est_duration_secs
        .map(|d| {
            ((d * sample_rate_out as f64 * channels_out as f64).round() as usize / channels_out)
                * channels_out
        })
        .unwrap_or(0);
    let counters = Arc::new(TrackCounters {
        generation: AtomicU64::new(1),
        cursor_samples: AtomicUsize::new(0),
        total_samples: AtomicUsize::new(est_total_samples),
        paused: AtomicBool::new(initial_paused),
        finished: AtomicBool::new(false),
        panicked: AtomicBool::new(false),
        sample_rate: sample_rate_out,
        channels: channels_out,
        timing: timing.clone(),
    });
    let current_source = Arc::new(TrackPlaybackSource {
        ring: SpscRing::with_capacity(ring_capacity),
        generation: 1,
        eof: AtomicBool::new(false),
        counters: Arc::clone(&counters),
    });

    let mut resampled_buf = Vec::new();
    resampler.process(&opened.first_packet_pcm, &mut resampled_buf);
    let mut prefill_samples = current_source.ring.push_slice(&resampled_buf);
    let mut decoded_samples_total = resampled_buf.len();

    let prebuffer_ms = if fast_start {
        PREBUFFER_FAST_MS
    } else {
        PREBUFFER_MS
    };
    let prebuffer_target =
        ((sample_rate_out as u64 * channels_out as u64 * prebuffer_ms) / 1000) as usize;
    let mut format = opened.format;
    let mut decoder = opened.decoder;
    let track_id = opened.track_id;
    let mut pkt_scratch = Vec::new();
    let mut prebuffer_eof = false;

    while prefill_samples < prebuffer_target {
        match format.next_packet() {
            Ok(Some(pkt)) => {
                if pkt.track_id != track_id {
                    continue;
                }
                match decoder.decode(&pkt) {
                    Ok(decoded) => {
                        decoded.copy_to_vec_interleaved::<f32>(&mut pkt_scratch);
                        resampler.process(&pkt_scratch, &mut resampled_buf);
                        if !resampled_buf.is_empty() {
                            decoded_samples_total += resampled_buf.len();
                            prefill_samples += current_source.ring.push_slice(&resampled_buf);
                        }
                    }
                    Err(SymphoniaError::DecodeError(_)) => continue,
                    Err(_) => break,
                }
            }
            Ok(None) => {
                prebuffer_eof = true;
                break;
            }
            Err(SymphoniaError::IoError(err))
                if err.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                prebuffer_eof = true;
                break;
            }
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(_) => break,
        }
    }
    if prebuffer_eof {
        resampler.flush(&mut resampled_buf);
        if !resampled_buf.is_empty() {
            decoded_samples_total += resampled_buf.len();
            current_source.ring.push_slice(&resampled_buf);
        }
        counters
            .total_samples
            .store(decoded_samples_total, Ordering::Release);
        current_source.eof.store(true, Ordering::Release);
    }

    let passthrough =
        opened.sample_rate_in == sample_rate_out && opened.channels_in == channels_out;
    let bits = if opened.bits_per_sample > 0 {
        opened.bits_per_sample
    } else {
        16
    };
    let pcm_kbps = (u64::from(opened.sample_rate_in) * u64::from(bits) * opened.channels_in as u64
        / 1000) as u32;
    let pipeline = crate::daemon::AudioPipelineInfo {
        source: String::new(),
        format: opened.codec_label.into(),
        bit_depth: if opened.bits_per_sample > 0 {
            format!("{}-bit", opened.bits_per_sample)
        } else {
            "Float32".into()
        },
        sample_rate_in: opened.sample_rate_in,
        bitrate_kbps: opened.bitrate_kbps,
        pcm_kbps: Some(pcm_kbps),
        channels_in: opened.channels_in as u8,
        decoder_name: opened.decoder_name.into(),
        decoder_format: if opened.bits_per_sample > 0 {
            format!("{}-bit PCM", opened.bits_per_sample)
        } else {
            "Float32 PCM".into()
        },
        sample_rate_out,
        channels_out: channels_out as u8,
        resampler_type: if passthrough {
            "None".into()
        } else {
            "Incremental Linear".into()
        },
        resampler_quality: if passthrough {
            "Passthrough".into()
        } else {
            "Resampled".into()
        },
        dsp_format: "Float32".into(),
        buffer_info: warm_spec.buffer_info,
        output_api: "CPAL (Linux)".into(),
        device_name: warm_spec.device_name,
        transport: "CPAL".into(),
        output_format: format!(
            "{} / {:.1} kHz",
            warm_spec.output_format_name,
            f64::from(sample_rate_out) / 1000.0
        ),
    };

    // Staged (`initial_paused = true`) handles stay isolated until explicitly seeked/resumed,
    // so a background add-on probe never pauses or replaces an active playing track.
    let token = if initial_paused {
        0
    } else {
        let allocated = engine.allocate_token();
        engine.install_source(Arc::clone(&current_source));
        let _ = warm_tx.send(WarmCommand::SetPlaying(true));
        allocated
    };

    if ready_tx
        .send(Ok((Arc::clone(&counters), pipeline)))
        .is_err()
    {
        engine.clear_if_token(token, &warm_tx);
        return;
    }

    let engine_ref = Arc::clone(&engine);
    let warm_tx_ref = warm_tx.clone();
    let counters_ref = Arc::clone(&counters);

    let mut ctx = DecodeLoopCtx {
        engine: Arc::clone(&engine),
        warm_tx: warm_tx.clone(),
        token,
        counters,
        current_source,
        format,
        decoder,
        resampler,
        track_id,
        sample_rate_out,
        channels_out,
        ring_capacity,
        decoded_samples_total,
        hit_eof: prebuffer_eof,
        receiver,
        timing,
    };

    run_guarded_decode_loop(&engine_ref, token, &warm_tx_ref, &counters_ref, || {
        decode_packet_loop(&mut ctx, &mut pkt_scratch, &mut resampled_buf);
    });
}

fn panic_summary(payload: &(dyn std::any::Any + Send)) -> &'static str {
    if let Some(s) = payload.downcast_ref::<&str>() {
        if s.contains("://") {
            return "internal decoder error";
        }
        return match s {
            _ if s.contains("index out of bounds") => "index out of bounds",
            _ => "unexpected panic",
        };
    }
    "unexpected panic"
}

fn run_guarded_decode_loop<F>(
    engine: &WarmAudioEngine,
    token: u64,
    warm_tx: &std::sync::mpsc::Sender<WarmCommand>,
    counters: &TrackCounters,
    loop_fn: F,
) where
    F: FnOnce(),
{
    if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(loop_fn)) {
        let summary = panic_summary(payload.as_ref());
        eprintln!("[bitbar ERROR] native audio decoder panicked ({summary}); dropping stream");
        crate::timing::log_debug(&format!("native decode panicked ({summary})"));
        engine.clear_if_token(token, warm_tx);
        counters.panicked.store(true, Ordering::Release);
        counters.finished.store(true, Ordering::Release);
    }
}

fn decode_packet_loop(
    ctx: &mut DecodeLoopCtx,
    pkt_scratch: &mut Vec<f32>,
    resampled_buf: &mut Vec<f32>,
) {
    loop {
        while let Ok(cmd) = ctx.receiver.try_recv() {
            match ctx.handle_command(cmd) {
                CmdOutcome::Continue | CmdOutcome::Sought => {}
                CmdOutcome::Stop => {
                    if let Some(t) = ctx.timing.as_ref() {
                        let _ = t.maybe_emit_summary();
                    }
                    ctx.engine.clear_if_token(ctx.token, &ctx.warm_tx);
                    return;
                }
            }
        }
        if let Some(t) = ctx.timing.as_ref() {
            let _ = t.maybe_emit_summary();
        }
        if ctx.hit_eof {
            let timeout = if ctx.timing.as_ref().is_some_and(|t| !t.is_logged()) {
                std::time::Duration::from_millis(5)
            } else {
                std::time::Duration::from_millis(50)
            };
            match ctx.receiver.recv_timeout(timeout) {
                Ok(cmd) => match ctx.handle_command(cmd) {
                    CmdOutcome::Continue | CmdOutcome::Sought => continue,
                    CmdOutcome::Stop => {
                        ctx.engine.clear_if_token(ctx.token, &ctx.warm_tx);
                        return;
                    }
                },
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    ctx.engine.clear_if_token(ctx.token, &ctx.warm_tx);
                    return;
                }
            }
        }

        match ctx.format.next_packet() {
            Ok(Some(packet)) => {
                if packet.track_id != ctx.track_id {
                    continue;
                }
                let decoded = match ctx.decoder.decode(&packet) {
                    Ok(d) => d,
                    Err(SymphoniaError::DecodeError(_)) => continue,
                    Err(_) => {
                        ctx.hit_eof = true;
                        ctx.current_source.eof.store(true, Ordering::Release);
                        continue;
                    }
                };
                decoded.copy_to_vec_interleaved::<f32>(pkt_scratch);
                ctx.resampler.process(pkt_scratch, resampled_buf);
                if !resampled_buf.is_empty() {
                    ctx.decoded_samples_total += resampled_buf.len();
                    let ring = Arc::clone(&ctx.current_source);
                    match push_blocking_or_commands(resampled_buf, &ring.ring, ctx) {
                        DecodeStepResult::Ok | DecodeStepResult::Sought => {}
                        DecodeStepResult::Stop => {
                            ctx.engine.clear_if_token(ctx.token, &ctx.warm_tx);
                            return;
                        }
                    }
                }
            }
            Ok(None) => {
                ctx.resampler.flush(resampled_buf);
                if !resampled_buf.is_empty() {
                    ctx.decoded_samples_total += resampled_buf.len();
                    let ring = Arc::clone(&ctx.current_source);
                    if let DecodeStepResult::Stop =
                        push_blocking_or_commands(resampled_buf, &ring.ring, ctx)
                    {
                        ctx.engine.clear_if_token(ctx.token, &ctx.warm_tx);
                        return;
                    }
                }
                ctx.hit_eof = true;
                ctx.counters
                    .total_samples
                    .store(ctx.decoded_samples_total, Ordering::Release);
                ctx.current_source.eof.store(true, Ordering::Release);
            }
            Err(SymphoniaError::IoError(err))
                if err.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                ctx.resampler.flush(resampled_buf);
                if !resampled_buf.is_empty() {
                    ctx.decoded_samples_total += resampled_buf.len();
                    let ring = Arc::clone(&ctx.current_source);
                    let _ = push_blocking_or_commands(resampled_buf, &ring.ring, ctx);
                }
                ctx.hit_eof = true;
                ctx.counters
                    .total_samples
                    .store(ctx.decoded_samples_total, Ordering::Release);
                ctx.current_source.eof.store(true, Ordering::Release);
            }
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(_) => {
                ctx.hit_eof = true;
                ctx.current_source.eof.store(true, Ordering::Release);
            }
        }
    }
}

#[cfg(test)]
struct TestDecodedMeta {
    sample_rate: u32,
    channels: usize,
    codec_label: &'static str,
    decoder_name: &'static str,
}

#[cfg(test)]
fn decode_file(path: &std::path::Path) -> Result<(Vec<f32>, TestDecodedMeta), String> {
    let file = File::open(path).map_err(|_| "could not open test audio file".to_owned())?;
    let ext = path.extension().and_then(|e| e.to_str());
    let mut opened = open_symphonia_decoder(Box::new(file), ext, None)?;
    let mut samples = opened.first_packet_pcm;
    let mut pkt_scratch = Vec::new();
    loop {
        let packet = match opened.format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(SymphoniaError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                break
            }
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(_) => return Err("Symphonia failed reading test file".into()),
        };
        if packet.track_id != opened.track_id {
            continue;
        }
        let decoded = match opened.decoder.decode(&packet) {
            Ok(d) => d,
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(_) => return Err("Symphonia failed decoding test file".into()),
        };
        decoded.copy_to_vec_interleaved::<f32>(&mut pkt_scratch);
        samples.extend_from_slice(&pkt_scratch);
    }
    Ok((
        samples,
        TestDecodedMeta {
            sample_rate: opened.sample_rate_in,
            channels: opened.channels_in,
            codec_label: opened.codec_label,
            decoder_name: opened.decoder_name,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::{
        decode_file, render_callback_f32, AtomicArcSlot, AtomicEqSnapshot, IncrementalResampler,
        SpscRing, TrackCounters, TrackPlaybackSource,
    };
    use crate::eq::Equalizer;
    use std::io::Write;
    use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
    use std::sync::Arc;

    #[test]
    fn symphonia_decodes_a_local_pcm_wav() {
        let path =
            std::env::temp_dir().join(format!("bitchord-native-audio-{}.wav", std::process::id()));
        let sample_count = 800_u32;
        let data_len = sample_count * 2;
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_len).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16_u32.to_le_bytes());
        wav.extend_from_slice(&1_u16.to_le_bytes());
        wav.extend_from_slice(&1_u16.to_le_bytes());
        wav.extend_from_slice(&8_000_u32.to_le_bytes());
        wav.extend_from_slice(&16_000_u32.to_le_bytes());
        wav.extend_from_slice(&2_u16.to_le_bytes());
        wav.extend_from_slice(&16_u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_len.to_le_bytes());
        for n in 0..sample_count {
            let sample = if n % 2 == 0 { 1200_i16 } else { -1200_i16 };
            wav.extend_from_slice(&sample.to_le_bytes());
        }
        std::fs::File::create(&path)
            .unwrap()
            .write_all(&wav)
            .unwrap();

        let (samples, meta) = decode_file(&path).unwrap();
        assert_eq!(meta.sample_rate, 8_000);
        assert_eq!(meta.channels, 1);
        assert_eq!(samples.len(), sample_count as usize);
        assert!(samples.iter().any(|sample| *sample != 0.0));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn native_eq_boosts_samples_and_keeps_output_bounded() {
        let slot = AtomicArcSlot::<TrackPlaybackSource>::new();
        let counters = Arc::new(TrackCounters {
            generation: AtomicU64::new(1),
            cursor_samples: AtomicUsize::new(0),
            total_samples: AtomicUsize::new(512),
            paused: AtomicBool::new(false),
            finished: AtomicBool::new(false),
            panicked: AtomicBool::new(false),
            sample_rate: 48_000,
            channels: 2,
            timing: None,
        });
        let source = Arc::new(TrackPlaybackSource {
            ring: SpscRing::with_capacity(1024),
            generation: 1,
            eof: AtomicBool::new(true),
            counters: Arc::clone(&counters),
        });
        assert_eq!(source.ring.push_slice(&[0.8_f32; 256]), 256);
        slot.swap_in(Some(source));

        let volume = AtomicU32::new(1.0_f32.to_bits());
        let eq_snapshot = AtomicEqSnapshot::new([12; 5]);
        let mut eq = Equalizer::new(48_000, 2, [0; 5]);
        let mut eq_raw = 0;
        let mut active = None;
        let mut scratch = Vec::new();

        let mut boosted = vec![0.0_f32; 128];
        render_callback_f32(
            &mut boosted,
            &slot,
            &mut active,
            &volume,
            &eq_snapshot,
            &mut eq,
            &mut eq_raw,
            &mut scratch,
        );
        assert!(boosted
            .iter()
            .all(|sample| sample.is_finite() && sample.abs() <= 1.0));
        assert!(boosted.iter().any(|sample| sample.abs() > 0.8));

        // Changing the atomic EQ snapshot to flat + 0.5 volume takes effect immediately on next tick.
        eq_snapshot.set([0; 5]);
        volume.store(0.5_f32.to_bits(), Ordering::Relaxed);
        let mut passthrough = vec![0.0_f32; 16];
        render_callback_f32(
            &mut passthrough,
            &slot,
            &mut active,
            &volume,
            &eq_snapshot,
            &mut eq,
            &mut eq_raw,
            &mut scratch,
        );
        assert!(passthrough
            .iter()
            .all(|sample| (*sample - 0.4).abs() < 1e-6));
        assert_eq!(counters.cursor_samples.load(Ordering::Relaxed), 144);
    }

    #[test]
    fn resampler_matches_device_rate_and_duplicates_mono_to_stereo() {
        let mut resampler = IncrementalResampler::new(1, 1, 2, 2).unwrap();
        let mut out = Vec::new();
        let mut all = Vec::new();
        resampler.process(&[0.0], &mut out);
        all.extend_from_slice(&out);
        resampler.process(&[1.0], &mut out);
        all.extend_from_slice(&out);
        resampler.flush(&mut out);
        all.extend_from_slice(&out);

        assert_eq!(all.len(), 8);
        assert_eq!(&all[0..2], &[0.0, 0.0]);
        assert_eq!(&all[2..4], &[0.5, 0.5]);
        assert_eq!(&all[6..8], &[1.0, 1.0]);
    }

    #[test]
    fn symphonia_decodes_opus_webm_fixture() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join("tiny.webm");
        let (samples, meta) = decode_file(&path).expect("Opus/WebM fixture should decode natively");
        assert_eq!(meta.codec_label, "Opus");
        assert_eq!(meta.channels, 2);
        assert_eq!(meta.sample_rate, 48_000);
        assert!(!samples.is_empty());
        assert!(samples.iter().any(|sample| sample.abs() > 0.01));
    }

    #[test]
    fn symphonia_decodes_aac_m4a_fixture() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join("tiny.m4a");
        let (samples, meta) = decode_file(&path).expect("AAC/M4A fixture should decode natively");
        assert_eq!(meta.codec_label, "AAC");
        assert_eq!(meta.channels, 2);
        assert_eq!(meta.sample_rate, 44_100);
        assert!(!samples.is_empty());
        assert!(samples.iter().any(|sample| sample.abs() > 0.01));
    }

    #[test]
    fn spsc_ring_handles_underrun_overrun_and_wraparound() {
        let ring = SpscRing::with_capacity(1024);
        // Empty read -> underrun returns 0 without blocking or panicking.
        let mut empty = [99.0_f32; 8];
        assert_eq!(ring.pop_slice(&mut empty), 0);
        assert_eq!(ring.len(), 0);

        // Overrun: push 1500 into a 1024 ring -> accepts exactly 1024 samples.
        let batch: Vec<f32> = (0..1500).map(|i| i as f32).collect();
        assert_eq!(ring.push_slice(&batch), 1024);
        assert_eq!(ring.len(), 1024);
        assert_eq!(ring.push_slice(&[1.0_f32; 16]), 0);

        // Partial drain + wraparound push.
        let mut head = [0.0_f32; 512];
        assert_eq!(ring.pop_slice(&mut head), 512);
        assert_eq!(head[0], 0.0);
        assert_eq!(head[511], 511.0);

        let extra: Vec<f32> = (2000..2512).map(|i| i as f32).collect();
        assert_eq!(ring.push_slice(&extra), 512);
        assert_eq!(ring.len(), 1024);

        let mut rest = vec![0.0_f32; 1200];
        let popped = ring.pop_slice(&mut rest);
        assert_eq!(popped, 1024);
        assert_eq!(rest[0], 512.0);
        assert_eq!(rest[511], 1023.0);
        assert_eq!(rest[512], 2000.0);
        assert_eq!(rest[1023], 2511.0);
        assert_eq!(ring.len(), 0);
    }

    #[test]
    fn decode_worker_catches_panic_drops_stream_and_marks_finished() {
        let shared = Arc::new(super::WarmShared {
            lock: std::sync::Mutex::new(None),
            cv: std::sync::Condvar::new(),
        });
        let slot = Arc::new(AtomicArcSlot::new());
        let engine = super::WarmAudioEngine {
            shared,
            swap_slot: Arc::clone(&slot),
            active_token: AtomicU64::new(1),
            volume: Arc::new(AtomicU32::new(1.0_f32.to_bits())),
            eq_snapshot: Arc::new(AtomicEqSnapshot::new([0; 5])),
            worker: std::sync::Mutex::new(None),
        };
        let counters = Arc::new(TrackCounters {
            generation: AtomicU64::new(1),
            cursor_samples: AtomicUsize::new(0),
            total_samples: AtomicUsize::new(4800),
            paused: AtomicBool::new(false),
            finished: AtomicBool::new(false),
            panicked: AtomicBool::new(false),
            sample_rate: 48_000,
            channels: 2,
            timing: None,
        });
        let src = Arc::new(TrackPlaybackSource {
            ring: SpscRing::with_capacity(1024),
            generation: 1,
            eof: AtomicBool::new(false),
            counters: Arc::clone(&counters),
        });
        engine.install_source(src);
        let _ = slot.take_in_callback();

        let (tx, rx) = std::sync::mpsc::channel();
        super::run_guarded_decode_loop(&engine, 1, &tx, &counters, || {
            panic!("synthetic corrupt frame panic");
        });

        assert!(counters.panicked.load(Ordering::Acquire));
        assert!(counters.finished.load(Ordering::Acquire));
        assert!(matches!(
            rx.try_recv(),
            Ok(super::WarmCommand::SetPlaying(false))
        ));
        assert!(matches!(slot.take_in_callback(), Some(None)));
    }

    #[test]
    fn staged_initial_paused_handle_does_not_interrupt_active_warm_source() {
        let (tx, rx) = std::sync::mpsc::channel();
        let spec = super::WarmSpec {
            sample_rate: 44_100,
            channels: 2,
            output_format_name: "Float32",
            device_name: "test-device".into(),
            buffer_info: "Auto (CPAL)".into(),
        };
        let shared = Arc::new(super::WarmShared {
            lock: std::sync::Mutex::new(Some(Ok(super::WarmInitState { spec: Ok(spec), tx }))),
            cv: std::sync::Condvar::new(),
        });
        let slot = Arc::new(AtomicArcSlot::new());
        let engine = Arc::new(super::WarmAudioEngine {
            shared,
            swap_slot: Arc::clone(&slot),
            active_token: AtomicU64::new(0),
            volume: Arc::new(AtomicU32::new(1.0_f32.to_bits())),
            eq_snapshot: Arc::new(AtomicEqSnapshot::new([0; 5])),
            worker: std::sync::Mutex::new(None),
        });

        let active_token = engine.allocate_token();
        let active_counters = Arc::new(TrackCounters {
            generation: AtomicU64::new(1),
            cursor_samples: AtomicUsize::new(0),
            total_samples: AtomicUsize::new(44_100),
            paused: AtomicBool::new(false),
            finished: AtomicBool::new(false),
            panicked: AtomicBool::new(false),
            sample_rate: 44_100,
            channels: 2,
            timing: None,
        });
        let active_src = Arc::new(TrackPlaybackSource {
            ring: SpscRing::with_capacity(1024),
            generation: 1,
            eof: AtomicBool::new(false),
            counters: Arc::clone(&active_counters),
        });
        engine.install_source(Arc::clone(&active_src));
        assert!(slot.take_in_callback().is_some());

        let fixture =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tiny.m4a");
        let staged = super::NativeAudioHandle::start_file_on_engine(
            Some(Arc::clone(&engine)),
            fixture.clone(),
            100,
            [0; 5],
            true,
            None,
        )
        .expect("start staged handle");

        // Staging an `initial_paused = true` handle must neither touch active_token, swap_slot, nor CPAL pause state.
        assert_eq!(engine.active_token.load(Ordering::Acquire), active_token);
        assert!(slot.take_in_callback().is_none());
        assert!(rx.try_recv().is_err());

        // Dropping an unactivated staged handle must also leave the active source playing.
        drop(staged);
        assert_eq!(engine.active_token.load(Ordering::Acquire), active_token);
        assert!(slot.take_in_callback().is_none());
        assert!(rx.try_recv().is_err());

        // Activating via seek_to_sync(0.0, false) installs the source and starts CPAL.
        let staged2 = super::NativeAudioHandle::start_file_on_engine(
            Some(Arc::clone(&engine)),
            fixture,
            100,
            [0; 5],
            true,
            None,
        )
        .expect("start staged handle 2");
        staged2.seek_to_sync(0.0, false).expect("activate staged2");
        assert!(engine.active_token.load(Ordering::Acquire) > active_token);
        assert!(matches!(slot.take_in_callback(), Some(Some(_))));
        assert!(matches!(
            rx.try_recv(),
            Ok(super::WarmCommand::SetPlaying(true))
        ));
        staged2.stop().ok();
    }

    #[test]
    #[ignore = "CPU benchmark requiring BITBAR_BENCH_FILE path"]
    fn bench_decode_opus_env() {
        let path = std::env::var("BITBAR_BENCH_FILE")
            .expect("set BITBAR_BENCH_FILE to an Opus/WebM track path");
        let p = std::path::Path::new(&path);
        let _ = decode_file(p).expect("warmup decode");
        let iterations = 5_usize;
        #[cfg(unix)]
        let cpu_time = || -> f64 {
            let mut usage = std::mem::MaybeUninit::<libc::rusage>::uninit();
            let rc = unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) };
            if rc != 0 {
                return 0.0;
            }
            let u = unsafe { usage.assume_init() };
            let user = u.ru_utime.tv_sec as f64 + u.ru_utime.tv_usec as f64 / 1_000_000.0;
            let sys = u.ru_stime.tv_sec as f64 + u.ru_stime.tv_usec as f64 / 1_000_000.0;
            user + sys
        };
        #[cfg(not(unix))]
        let cpu_time = || -> f64 { 0.0 };
        let c0 = cpu_time();
        let t0 = std::time::Instant::now();
        let mut total_samples = 0_usize;
        let mut label = "";
        for _ in 0..iterations {
            let (samples, meta) = decode_file(p).expect("bench decode");
            total_samples += samples.len();
            label = meta.decoder_name;
        }
        let elapsed = t0.elapsed();
        let cpu_ms = (cpu_time() - c0) * 1000.0;
        println!(
            "decoder={label} iterations={iterations} samples={total_samples} wall_ms={} cpu_ms={cpu_ms:.2} cpu_per_track_ms={:.2}",
            elapsed.as_millis(),
            cpu_ms / iterations as f64
        );
    }
}
