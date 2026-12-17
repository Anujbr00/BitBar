//! Native offline-file playback through Symphonia decoding and CPAL output.
//! MPV remains the fallback when a codec or audio-device format is unsupported.

use crate::eq::Equalizer;
use crate::timing::{PlayTiming, BACKEND_NATIVE};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream};
use std::fs::File;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use symphonia::core::codecs::audio::well_known::{
    CODEC_ID_AAC, CODEC_ID_ALAC, CODEC_ID_FLAC, CODEC_ID_MP3, CODEC_ID_OPUS, CODEC_ID_PCM_F32BE,
    CODEC_ID_PCM_F32LE, CODEC_ID_PCM_S16BE, CODEC_ID_PCM_S16LE, CODEC_ID_PCM_S24BE,
    CODEC_ID_PCM_S24LE, CODEC_ID_PCM_S32BE, CODEC_ID_PCM_S32LE, CODEC_ID_VORBIS,
};
use symphonia::core::codecs::audio::{AudioCodecId, AudioDecoderOptions};
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::common::Tier;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;

const MAX_DECODED_BYTES: usize = 256 * 1024 * 1024;

struct DecodedMeta {
    sample_rate: u32,
    channels: usize,
    codec_label: &'static str,
    decoder_name: &'static str,
    bits_per_sample: u32,
    bitrate_kbps: Option<u32>,
}

pub struct NativePlayer {
    _stream: Stream,
    samples: Arc<Vec<f32>>,
    cursor: Arc<AtomicUsize>,
    paused: Arc<AtomicBool>,
    volume: Arc<AtomicU32>,
    eq: Arc<Mutex<Equalizer>>,
    sample_rate: u32,
    channels: usize,
    pipeline: crate::daemon::AudioPipelineInfo,
}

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

impl NativePlayer {
    #[allow(dead_code)]
    pub fn open_timed(
        path: &Path,
        volume: u8,
        gains: [i8; 5],
        timing: Option<Arc<PlayTiming>>,
    ) -> Result<Self, String> {
        let file =
            File::open(path).map_err(|_| "could not open the downloaded audio file".to_owned())?;
        let ext = path.extension().and_then(|e| e.to_str());
        Self::open_source_timed(Box::new(file), ext, volume, gains, timing)
    }

    pub fn open_source_timed(
        source: Box<dyn MediaSource>,
        hint_ext: Option<&str>,
        volume: u8,
        gains: [i8; 5],
        timing: Option<Arc<PlayTiming>>,
    ) -> Result<Self, String> {
        let (decoded, meta) = decode_source_timed(source, hint_ext, timing.as_deref())?;
        if decoded.is_empty() {
            return Err("decoded audio file is empty".into());
        }
        let input_rate = meta.sample_rate;
        let input_channels = meta.channels;

        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| "no default audio output device".to_owned())?;
        let device_name = device.name().unwrap_or_else(|_| "Default Output".into());
        let supported = device
            .default_output_config()
            .map_err(|_| "could not read the default audio format".to_owned())?;
        let format = supported.sample_format();
        let buffer_info = match supported.buffer_size() {
            cpal::SupportedBufferSize::Range { min, max } => format!("{min}-{max} frames"),
            cpal::SupportedBufferSize::Unknown => "Auto (CPAL)".into(),
        };
        let config = supported.config();
        let sample_rate = config.sample_rate.0;
        let channels = config.channels as usize;
        let passthrough = input_rate == sample_rate && input_channels == channels;
        let raw_samples = if passthrough {
            decoded
        } else {
            resample_interleaved(&decoded, input_rate, input_channels, sample_rate, channels)?
        };
        let samples = Arc::new(raw_samples);
        if samples.is_empty() {
            return Err("decoded audio is too short for the output format".into());
        }
        let cursor = Arc::new(AtomicUsize::new(0));
        // Keep the callback silent until the daemon accepts this worker's startup handshake.
        let paused = Arc::new(AtomicBool::new(true));
        let volume = Arc::new(AtomicU32::new(
            (f32::from(volume.min(130)) / 100.0).to_bits(),
        ));
        let eq = Arc::new(Mutex::new(Equalizer::new(sample_rate, channels, gains)));
        let (out_fmt_name, stream) = match format {
            SampleFormat::F32 => {
                let (data, pos, pause, gain) = (
                    samples.clone(),
                    cursor.clone(),
                    paused.clone(),
                    volume.clone(),
                );
                let filter = eq.clone();
                let track_timing = timing.clone();
                (
                    "Float32",
                    device.build_output_stream::<f32, _, _>(
                        &config,
                        move |output, _| {
                            fill_f32(
                                output,
                                &data,
                                &pos,
                                &pause,
                                &gain,
                                &filter,
                                track_timing.as_deref(),
                            )
                        },
                        |_| {},
                        None,
                    ),
                )
            }
            SampleFormat::I16 => {
                let (data, pos, pause, gain) = (
                    samples.clone(),
                    cursor.clone(),
                    paused.clone(),
                    volume.clone(),
                );
                let filter = eq.clone();
                let track_timing = timing.clone();
                (
                    "PCM16",
                    device.build_output_stream::<i16, _, _>(
                        &config,
                        move |output, _| {
                            fill_i16(
                                output,
                                &data,
                                &pos,
                                &pause,
                                &gain,
                                &filter,
                                track_timing.as_deref(),
                            )
                        },
                        |_| {},
                        None,
                    ),
                )
            }
            SampleFormat::U16 => {
                let (data, pos, pause, gain) = (
                    samples.clone(),
                    cursor.clone(),
                    paused.clone(),
                    volume.clone(),
                );
                let filter = eq.clone();
                let track_timing = timing;
                (
                    "U16",
                    device.build_output_stream::<u16, _, _>(
                        &config,
                        move |output, _| {
                            fill_u16(
                                output,
                                &data,
                                &pos,
                                &pause,
                                &gain,
                                &filter,
                                track_timing.as_deref(),
                            )
                        },
                        |_| {},
                        None,
                    ),
                )
            }
            _ => {
                return Err(format!(
                    "unsupported native output sample format: {format:?}"
                ))
            }
        };
        let stream =
            stream.map_err(|_| "could not open the default audio output stream".to_owned())?;
        stream
            .play()
            .map_err(|_| "could not start the default audio output stream".to_owned())?;

        let bits = if meta.bits_per_sample > 0 {
            meta.bits_per_sample
        } else {
            16
        };
        let pcm_kbps =
            (u64::from(input_rate) * u64::from(bits) * input_channels as u64 / 1000) as u32;
        let pipeline = crate::daemon::AudioPipelineInfo {
            source: String::new(),
            format: meta.codec_label.into(),
            bit_depth: if meta.bits_per_sample > 0 {
                format!("{}-bit", meta.bits_per_sample)
            } else {
                "Float32".into()
            },
            sample_rate_in: input_rate,
            bitrate_kbps: meta.bitrate_kbps,
            pcm_kbps: Some(pcm_kbps),
            channels_in: input_channels as u8,
            decoder_name: meta.decoder_name.into(),
            decoder_format: if meta.bits_per_sample > 0 {
                format!("{}-bit PCM", meta.bits_per_sample)
            } else {
                "Float32 PCM".into()
            },
            sample_rate_out: sample_rate,
            channels_out: channels as u8,
            resampler_type: if passthrough {
                "None".into()
            } else {
                "Linear".into()
            },
            resampler_quality: if passthrough {
                "Passthrough".into()
            } else {
                "Resampled".into()
            },
            dsp_format: "Float32".into(),
            buffer_info,
            output_api: "CPAL (Linux)".into(),
            device_name,
            transport: "CPAL".into(),
            output_format: format!(
                "{out_fmt_name} / {:.1} kHz",
                f64::from(sample_rate) / 1000.0
            ),
        };

        Ok(Self {
            _stream: stream,
            samples,
            cursor,
            paused,
            volume,
            eq,
            sample_rate,
            channels,
            pipeline,
        })
    }

    pub fn state(&self) -> super::mpv::PlaybackState {
        let total_samples = self.samples.len();
        let sample_position = self.cursor.load(Ordering::Relaxed).min(total_samples);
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
            idle: sample_position >= total_samples,
            volume: f32::from_bits(self.volume.load(Ordering::Relaxed)) as f64 * 100.0,
        }
    }

    pub fn toggle(&self) -> bool {
        let next = !self.paused.load(Ordering::Relaxed);
        self.paused.store(next, Ordering::Relaxed);
        next
    }

    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Relaxed);
    }

    pub fn set_volume(&self, volume: f64) {
        self.volume.store(
            (volume.clamp(0.0, 130.0) as f32 / 100.0).to_bits(),
            Ordering::Relaxed,
        );
    }

    pub fn seek_relative(&self, seconds: f64) {
        let current = self.state().position;
        self.seek_absolute((current + seconds).max(0.0));
    }

    pub fn seek_absolute(&self, seconds: f64) {
        self.seek_to(seconds, false);
    }

    pub fn seek_to(&self, seconds: f64, paused: bool) {
        let samples_per_second = self.sample_rate as usize * self.channels;
        let target = (seconds.max(0.0) * samples_per_second as f64) as usize;
        self.cursor
            .store(target.min(self.samples.len()), Ordering::Relaxed);
        self.paused.store(paused, Ordering::Relaxed);
    }

    pub fn stop(&self) {
        self.paused.store(true, Ordering::Relaxed);
        self.cursor.store(self.samples.len(), Ordering::Relaxed);
    }
}

enum AudioCommand {
    Toggle,
    Pause(bool),
    Volume(f64),
    SeekRelative(f64),
    SeekAbsolute(f64),
    SeekTo(f64, bool, std::sync::mpsc::SyncSender<()>),
    Eq([i8; 5]),
    Stop,
}

#[derive(Clone)]
struct AtomicSnapshot {
    total_samples: usize,
    sample_rate: u32,
    channels: usize,
    cursor: Arc<AtomicUsize>,
    paused: Arc<AtomicBool>,
    volume: Arc<AtomicU32>,
}

impl AtomicSnapshot {
    fn from_player(player: &NativePlayer) -> Self {
        Self {
            total_samples: player.samples.len(),
            sample_rate: player.sample_rate,
            channels: player.channels,
            cursor: Arc::clone(&player.cursor),
            paused: Arc::clone(&player.paused),
            volume: Arc::clone(&player.volume),
        }
    }

    fn read(&self) -> super::mpv::PlaybackState {
        let sample_position = self.cursor.load(Ordering::Relaxed).min(self.total_samples);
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
                self.total_samples as f64 / samples_per_second as f64
            },
            paused: self.paused.load(Ordering::Relaxed),
            idle: sample_position >= self.total_samples,
            volume: f32::from_bits(self.volume.load(Ordering::Relaxed)) as f64 * 100.0,
        }
    }
}

enum AudioInput {
    File(std::path::PathBuf),
    Source {
        source: Box<dyn MediaSource>,
        hint_ext: Option<&'static str>,
    },
}

/// Sendable handle; the non-Send CPAL stream stays on the thread that created it.
pub struct NativeAudioHandle {
    commands: std::sync::mpsc::Sender<AudioCommand>,
    snapshot: AtomicSnapshot,
    pipeline: crate::daemon::AudioPipelineInfo,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl NativeAudioHandle {
    #[allow(dead_code)]
    pub fn start(path: std::path::PathBuf, volume: u8, gains: [i8; 5]) -> Result<Self, String> {
        Self::start_mode_timed(path, volume, gains, false, None)
    }

    pub fn start_timed(
        path: std::path::PathBuf,
        volume: u8,
        gains: [i8; 5],
        timing: Option<Arc<PlayTiming>>,
    ) -> Result<Self, String> {
        Self::start_mode_timed(path, volume, gains, false, timing)
    }

    #[allow(dead_code)]
    pub fn start_paused(
        path: std::path::PathBuf,
        volume: u8,
        gains: [i8; 5],
    ) -> Result<Self, String> {
        Self::start_mode_timed(path, volume, gains, true, None)
    }

    pub fn start_paused_timed(
        path: std::path::PathBuf,
        volume: u8,
        gains: [i8; 5],
        timing: Option<Arc<PlayTiming>>,
    ) -> Result<Self, String> {
        Self::start_mode_timed(path, volume, gains, true, timing)
    }

    pub fn start_stream_timed(
        source: Box<dyn MediaSource>,
        hint_ext: Option<&'static str>,
        volume: u8,
        gains: [i8; 5],
        timing: Option<Arc<PlayTiming>>,
    ) -> Result<Self, String> {
        Self::start_input_mode_timed(
            AudioInput::Source { source, hint_ext },
            volume,
            gains,
            false,
            timing,
        )
    }

    pub fn start_stream_paused_timed(
        source: Box<dyn MediaSource>,
        hint_ext: Option<&'static str>,
        volume: u8,
        gains: [i8; 5],
        timing: Option<Arc<PlayTiming>>,
    ) -> Result<Self, String> {
        Self::start_input_mode_timed(
            AudioInput::Source { source, hint_ext },
            volume,
            gains,
            true,
            timing,
        )
    }

    fn start_mode_timed(
        path: std::path::PathBuf,
        volume: u8,
        gains: [i8; 5],
        initial_paused: bool,
        timing: Option<Arc<PlayTiming>>,
    ) -> Result<Self, String> {
        Self::start_input_mode_timed(
            AudioInput::File(path),
            volume,
            gains,
            initial_paused,
            timing,
        )
    }

    fn start_input_mode_timed(
        input: AudioInput,
        volume: u8,
        gains: [i8; 5],
        initial_paused: bool,
        timing: Option<Arc<PlayTiming>>,
    ) -> Result<Self, String> {
        let (commands, receiver) = std::sync::mpsc::channel();
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<
            Result<(AtomicSnapshot, crate::daemon::AudioPipelineInfo), String>,
        >(0);
        let worker = std::thread::spawn(move || {
            let open_res = match input {
                AudioInput::File(path) => {
                    let file = match File::open(&path) {
                        Ok(f) => f,
                        Err(_) => {
                            let _ = ready_tx
                                .send(Err("could not open the downloaded audio file".into()));
                            return;
                        }
                    };
                    let ext = path.extension().and_then(|e| e.to_str());
                    NativePlayer::open_source_timed(
                        Box::new(file),
                        ext,
                        volume,
                        gains,
                        timing.clone(),
                    )
                }
                AudioInput::Source { source, hint_ext } => {
                    NativePlayer::open_source_timed(source, hint_ext, volume, gains, timing.clone())
                }
            };
            let player = match open_res {
                Ok(player) => player,
                Err(error) => {
                    let _ = ready_tx.send(Err(error));
                    return;
                }
            };
            if !initial_paused {
                player.set_paused(false);
            }
            let ready_info = (
                AtomicSnapshot::from_player(&player),
                player.pipeline.clone(),
            );
            if ready_tx.send(Ok(ready_info)).is_err() {
                return;
            }
            loop {
                let waiting_first_sample = timing.as_ref().is_some_and(|t| !t.is_logged());
                let command = if waiting_first_sample {
                    match receiver.recv_timeout(std::time::Duration::from_millis(5)) {
                        Ok(cmd) => cmd,
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                            if let Some(t) = timing.as_ref() {
                                let _ = t.maybe_emit_summary();
                            }
                            continue;
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                } else {
                    match receiver.recv() {
                        Ok(cmd) => cmd,
                        Err(_) => break,
                    }
                };
                match command {
                    AudioCommand::Toggle => {
                        player.toggle();
                    }
                    AudioCommand::Pause(paused) => {
                        player.set_paused(paused);
                    }
                    AudioCommand::Volume(volume) => {
                        player.set_volume(volume);
                    }
                    AudioCommand::SeekRelative(seconds) => {
                        player.seek_relative(seconds);
                    }
                    AudioCommand::SeekAbsolute(seconds) => {
                        player.seek_absolute(seconds);
                    }
                    AudioCommand::SeekTo(seconds, paused, ack) => {
                        player.seek_to(seconds, paused);
                        let _ = ack.send(());
                    }
                    AudioCommand::Eq(gains) => {
                        if let Ok(mut filter) = player.eq.lock() {
                            filter.set_gains(gains);
                        }
                    }
                    AudioCommand::Stop => {
                        if let Some(t) = timing.as_ref() {
                            let _ = t.maybe_emit_summary();
                        }
                        player.stop();
                        return;
                    }
                }
                if let Some(t) = timing.as_ref() {
                    let _ = t.maybe_emit_summary();
                }
            }
            player.stop();
        });
        match ready_rx.recv_timeout(std::time::Duration::from_secs(30)) {
            Ok(Ok((snapshot, pipeline))) => Ok(Self {
                commands,
                snapshot,
                pipeline,
                worker: Some(worker),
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

    pub fn seek_to_sync(&self, seconds: f64, paused: bool) -> Result<(), String> {
        let (ack_tx, ack_rx) = std::sync::mpsc::sync_channel(0);
        self.send(AudioCommand::SeekTo(seconds, paused, ack_tx))?;
        ack_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .map_err(|_| "native audio seek timed out".to_owned())
    }

    pub fn duration_secs(&self) -> f64 {
        self.state().duration
    }

    pub fn set_eq(&self, gains: [i8; 5]) -> Result<(), String> {
        self.send(AudioCommand::Eq(gains))
    }

    pub fn state(&self) -> super::mpv::PlaybackState {
        self.snapshot.read()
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

fn resample_interleaved(
    input: &[f32],
    input_rate: u32,
    input_channels: usize,
    output_rate: u32,
    output_channels: usize,
) -> Result<Vec<f32>, String> {
    if input_rate == 0
        || output_rate == 0
        || input_channels == 0
        || output_channels == 0
        || input_channels > 2
        || output_channels > 2
    {
        return Err("native audio supports non-zero mono/stereo sample rates".into());
    }
    let input_frames = input.len() / input_channels;
    if input_frames == 0 {
        return Ok(Vec::new());
    }
    let output_frames =
        ((input_frames as u128 * output_rate as u128) / input_rate as u128) as usize;
    let output_len = output_frames.saturating_mul(output_channels);
    if output_len.saturating_mul(std::mem::size_of::<f32>()) > MAX_DECODED_BYTES {
        return Err("resampled audio is too large for native playback".into());
    }
    let mut output = Vec::with_capacity(output_len);
    for frame in 0..output_frames {
        let source_position = frame as f64 * input_rate as f64 / output_rate as f64;
        let left = (source_position.floor() as usize).min(input_frames - 1);
        let right = (left + 1).min(input_frames - 1);
        let fraction = (source_position - left as f64) as f32;
        for channel in 0..output_channels {
            let sample_at = |source_frame: usize| -> f32 {
                match (input_channels, output_channels) {
                    (1, 2) => input[source_frame],
                    (2, 1) => (input[source_frame * 2] + input[source_frame * 2 + 1]) * 0.5,
                    _ => input[source_frame * input_channels + channel.min(input_channels - 1)],
                }
            };
            let a = sample_at(left);
            let b = sample_at(right);
            output.push(a + (b - a) * fraction);
        }
    }
    Ok(output)
}

#[cfg(test)]
fn decode_file(path: &Path) -> Result<(Vec<f32>, DecodedMeta), String> {
    let file =
        File::open(path).map_err(|_| "could not open the downloaded audio file".to_owned())?;
    let ext = path.extension().and_then(|e| e.to_str());
    decode_source_timed(Box::new(file), ext, None)
}

fn decode_source_timed(
    media: Box<dyn MediaSource>,
    hint_ext: Option<&str>,
    timing: Option<&PlayTiming>,
) -> Result<(Vec<f32>, DecodedMeta), String> {
    let file_len = media.byte_len().unwrap_or(0);
    let mut hint = Hint::new();
    if let Some(extension) = hint_ext {
        hint.with_extension(extension);
    }
    let source = MediaSourceStream::new(media, Default::default());
    let mut format = symphonia::default::get_probe()
        .probe(
            &hint,
            source,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|_| "Symphonia could not identify the audio format".to_owned())?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| "audio file has no audio track".to_owned())?;
    let track_id = track.id;
    let audio_params = track
        .codec_params
        .as_ref()
        .and_then(|params| params.audio())
        .ok_or_else(|| "audio track has no audio codec parameters".to_owned())?
        .clone();
    let codec_id = audio_params.codec;
    let (codec_label, decoder_name) = codec_labels(codec_id);
    let bits_per_sample = audio_params.bits_per_sample.unwrap_or(0);
    let mut sample_rate = audio_params.sample_rate.unwrap_or(0);
    let mut channels = audio_params
        .channels
        .as_ref()
        .map(|channels| channels.count())
        .unwrap_or(0);
    let mut decoder = codec_registry()
        .make_audio_decoder(&audio_params, &AudioDecoderOptions::default())
        .map_err(|_| "Symphonia could not create an audio decoder".to_owned())?;
    if let Some(t) = timing {
        t.mark_decode_start();
    }
    let mut pkt_samples = Vec::new();
    let mut samples = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            Err(SymphoniaError::IoError(error))
                if error.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break
            }
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(_) => return Err("Symphonia could not read the downloaded audio".into()),
        };
        if packet.track_id != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(_) => return Err("Symphonia could not decode the downloaded audio".into()),
        };
        if sample_rate == 0 {
            sample_rate = decoded.spec().rate();
        }
        if channels == 0 {
            channels = decoded.spec().channels().count();
        }
        if channels == 0 || channels > 2 {
            return Err(format!("native playback supports mono/stereo audio; decoded track reports {channels} channels"));
        }
        decoded.copy_to_vec_interleaved::<f32>(&mut pkt_samples);
        samples.extend_from_slice(&pkt_samples);
        if samples.len().saturating_mul(std::mem::size_of::<f32>()) > MAX_DECODED_BYTES {
            return Err("decoded audio is too large for native playback".into());
        }
    }
    if sample_rate == 0 || channels == 0 {
        return Err("Symphonia found no decoded audio format".into());
    }
    samples.shrink_to_fit();
    let duration_secs = samples.len() as f64 / (sample_rate as f64 * channels as f64);
    let bitrate_kbps = (file_len > 0 && duration_secs > 0.5)
        .then(|| ((file_len as f64 * 8.0) / duration_secs / 1000.0).round() as u32);
    Ok((
        samples,
        DecodedMeta {
            sample_rate,
            channels,
            codec_label,
            decoder_name,
            bits_per_sample,
            bitrate_kbps,
        },
    ))
}

fn next_sample(
    samples: &[f32],
    cursor: &AtomicUsize,
    paused: &AtomicBool,
    volume: &AtomicU32,
    eq: Option<&mut Equalizer>,
) -> f32 {
    if paused.load(Ordering::Relaxed) {
        return 0.0;
    }
    let index = cursor.fetch_add(1, Ordering::Relaxed);
    let raw = samples.get(index).copied().unwrap_or(0.0);
    let filtered = match eq {
        Some(filter) => filter.process_sample(index, raw),
        None => raw,
    };
    let output = filtered * f32::from_bits(volume.load(Ordering::Relaxed));
    if output.is_finite() {
        output.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

fn fill_f32(
    output: &mut [f32],
    samples: &[f32],
    cursor: &AtomicUsize,
    paused: &AtomicBool,
    volume: &AtomicU32,
    eq: &Arc<Mutex<Equalizer>>,
    timing: Option<&PlayTiming>,
) {
    if !paused.load(Ordering::Relaxed) {
        if let Some(t) = timing {
            t.mark_first_sample(BACKEND_NATIVE);
        }
    }
    let mut guard = eq.try_lock().ok();
    for sample in output {
        *sample = next_sample(samples, cursor, paused, volume, guard.as_deref_mut());
    }
}

fn fill_i16(
    output: &mut [i16],
    samples: &[f32],
    cursor: &AtomicUsize,
    paused: &AtomicBool,
    volume: &AtomicU32,
    eq: &Arc<Mutex<Equalizer>>,
    timing: Option<&PlayTiming>,
) {
    if !paused.load(Ordering::Relaxed) {
        if let Some(t) = timing {
            t.mark_first_sample(BACKEND_NATIVE);
        }
    }
    let mut guard = eq.try_lock().ok();
    for sample in output {
        *sample = (next_sample(samples, cursor, paused, volume, guard.as_deref_mut())
            .clamp(-1.0, 1.0)
            * i16::MAX as f32) as i16;
    }
}

fn fill_u16(
    output: &mut [u16],
    samples: &[f32],
    cursor: &AtomicUsize,
    paused: &AtomicBool,
    volume: &AtomicU32,
    eq: &Arc<Mutex<Equalizer>>,
    timing: Option<&PlayTiming>,
) {
    if !paused.load(Ordering::Relaxed) {
        if let Some(t) = timing {
            t.mark_first_sample(BACKEND_NATIVE);
        }
    }
    let mut guard = eq.try_lock().ok();
    for sample in output {
        *sample = ((next_sample(samples, cursor, paused, volume, guard.as_deref_mut())
            .clamp(-1.0, 1.0)
            + 1.0)
            * 0.5
            * u16::MAX as f32) as u16;
    }
}

#[cfg(test)]
mod tests {
    use super::{decode_file, fill_f32, resample_interleaved};
    use std::io::Write;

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
        use crate::eq::Equalizer;
        use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize};
        use std::sync::{Arc, Mutex};
        let samples = vec![0.8_f32; 256];
        let eq = Arc::new(Mutex::new(Equalizer::new(48_000, 2, [12; 5])));
        let output = {
            let mut buffer = vec![0.0_f32; 128];
            fill_f32(
                &mut buffer,
                &samples,
                &AtomicUsize::new(0),
                &AtomicBool::new(false),
                &AtomicU32::new(1.0_f32.to_bits()),
                &eq,
                None,
            );
            buffer
        };
        assert!(output
            .iter()
            .all(|sample| sample.is_finite() && sample.abs() <= 1.0));
        assert!(output.iter().any(|sample| sample.abs() > 0.8));
        let flat = Arc::new(Mutex::new(Equalizer::new(48_000, 2, [0; 5])));
        let mut passthrough = vec![0.0_f32; 16];
        fill_f32(
            &mut passthrough,
            &samples,
            &AtomicUsize::new(0),
            &AtomicBool::new(false),
            &AtomicU32::new(0.5_f32.to_bits()),
            &flat,
            None,
        );
        assert!(passthrough
            .iter()
            .all(|sample| (*sample - 0.4).abs() < 1e-6));
    }

    #[test]
    fn resampler_matches_device_rate_and_duplicates_mono_to_stereo() {
        let output = resample_interleaved(&[0.0, 1.0], 1, 1, 2, 2).unwrap();
        assert_eq!(output.len(), 8);
        assert_eq!(&output[0..2], &[0.0, 0.0]);
        assert_eq!(&output[6..8], &[1.0, 1.0]);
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
