use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// mpv scales `volume` cubically (`(v/100)^3`), whereas native CPAL scales
/// PCM gain linearly (`v/100`). Convert so MPV fallback matches CPAL loudness.
fn linear_to_mpv_volume(percent: f64) -> f64 {
    let linear = percent.clamp(0.0, 130.0) / 100.0;
    (linear.cbrt() * 100.0).clamp(0.0, 130.0)
}

fn mpv_to_linear_volume(mpv_percent: f64) -> f64 {
    let ratio = mpv_percent.clamp(0.0, 130.0) / 100.0;
    (ratio.powi(3) * 100.0).clamp(0.0, 130.0)
}

enum IpcStream {
    #[cfg(unix)]
    Unix(std::os::unix::net::UnixStream),
    #[cfg(windows)]
    Pipe(fs::File),
}

impl Read for IpcStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            #[cfg(unix)]
            Self::Unix(s) => s.read(buf),
            #[cfg(windows)]
            Self::Pipe(f) => f.read(buf),
        }
    }
}

impl Write for IpcStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            #[cfg(unix)]
            Self::Unix(s) => s.write(buf),
            #[cfg(windows)]
            Self::Pipe(f) => f.write(buf),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            #[cfg(unix)]
            Self::Unix(s) => s.flush(),
            #[cfg(windows)]
            Self::Pipe(f) => f.flush(),
        }
    }
}

impl IpcStream {
    fn try_clone(&self) -> std::io::Result<Self> {
        match self {
            #[cfg(unix)]
            Self::Unix(s) => s.try_clone().map(Self::Unix),
            #[cfg(windows)]
            Self::Pipe(f) => f.try_clone().map(Self::Pipe),
        }
    }

    fn set_read_timeout(&self, dur: Option<Duration>) -> std::io::Result<()> {
        match self {
            #[cfg(unix)]
            Self::Unix(s) => s.set_read_timeout(dur),
            #[cfg(windows)]
            Self::Pipe(_) => {
                let _ = dur;
                Ok(())
            }
        }
    }
}

pub struct Mpv {
    child: Child,
    writer: IpcStream,
    reader: BufReader<IpcStream>,
    socket_path: PathBuf,
    request_id: u64,
    loaded: bool,
    end: Option<PlaybackEnd>,
    pipeline: Option<crate::daemon::AudioPipelineInfo>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PlaybackEnd {
    Finished,
    Failed,
    Panicked,
}

#[derive(Clone, Debug)]
pub struct PlaybackState {
    pub position: f64,
    pub duration: f64,
    pub paused: bool,
    pub idle: bool,
    pub volume: f64,
}

impl Default for PlaybackState {
    fn default() -> Self {
        Self {
            position: 0.0,
            duration: 0.0,
            paused: false,
            idle: true,
            volume: 100.0,
        }
    }
}

impl Mpv {
    pub fn start(socket_path: impl AsRef<Path>, volume: u8) -> Result<Self, String> {
        Self::start_with_args(socket_path.as_ref(), volume, &[])
    }

    fn start_with_args(socket_path: &Path, volume: u8, extra: &[&str]) -> Result<Self, String> {
        let socket_path = socket_path.to_path_buf();
        #[cfg(unix)]
        let ipc_target = {
            if socket_path.exists() {
                fs::remove_file(&socket_path)
                    .map_err(|_| "could not remove stale mpv socket".to_owned())?;
            }
            socket_path.to_string_lossy().into_owned()
        };
        #[cfg(windows)]
        let ipc_target = {
            let key = socket_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("ipc");
            format!("\\\\.\\pipe\\bitbar-mpv-{}-{key}", std::process::id())
        };
        let socket_arg = format!("--input-ipc-server={ipc_target}");
        let volume_arg = format!("--volume={:.2}", linear_to_mpv_volume(f64::from(volume)));
        let mut cmd = Command::new("mpv");
        crate::platform::configure_no_window(&mut cmd);
        let child = cmd
            .args([
                "--no-config",
                "--idle=yes",
                "--no-video",
                "--no-terminal",
                "--really-quiet",
                "--msg-level=all=no",
            ])
            .arg(socket_arg)
            .arg(volume_arg)
            .args(extra)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "mpv is not installed or could not be started".to_owned())?;
        let deadline = Instant::now() + Duration::from_secs(5);
        let stream = loop {
            #[cfg(unix)]
            let attempt = std::os::unix::net::UnixStream::connect(&ipc_target).map(|s| {
                let _ = s.set_read_timeout(Some(Duration::from_secs(8)));
                let _ = s.set_write_timeout(Some(Duration::from_secs(8)));
                IpcStream::Unix(s)
            });
            #[cfg(windows)]
            let attempt = fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&ipc_target)
                .map(IpcStream::Pipe);
            match attempt {
                Ok(stream) => break stream,
                Err(_) if Instant::now() < deadline => thread::sleep(Duration::from_millis(40)),
                Err(_) => {
                    let mut child = child;
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("mpv did not open its IPC socket".into());
                }
            }
        };
        let reader_stream = stream
            .try_clone()
            .map_err(|_| "could not open mpv socket reader".to_owned())?;
        Ok(Self {
            child,
            writer: stream,
            reader: BufReader::new(reader_stream),
            socket_path,
            request_id: 0,
            loaded: false,
            end: None,
            pipeline: None,
        })
    }

    fn command(&mut self, parts: Vec<Value>) -> Result<Value, String> {
        self.request_id += 1;
        let id = self.request_id;
        let request = json!({ "command": parts, "request_id": id });
        serde_json::to_writer(&mut self.writer, &request)
            .map_err(|_| "could not send command to mpv".to_owned())?;
        self.writer
            .write_all(b"\n")
            .map_err(|_| "mpv IPC write failed".to_owned())?;
        self.writer
            .flush()
            .map_err(|_| "mpv IPC flush failed".to_owned())?;
        loop {
            let message = self.read_message()?;
            if message.get("request_id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            if message.get("error").and_then(Value::as_str) != Some("success") {
                let reason = message
                    .get("error")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown error");
                return Err(format!("mpv command failed: {reason}"));
            }
            return Ok(message.get("data").cloned().unwrap_or(Value::Null));
        }
    }

    fn read_message(&mut self) -> Result<Value, String> {
        let mut line = String::new();
        let count = self
            .reader
            .read_line(&mut line)
            .map_err(|_| "mpv IPC read failed".to_owned())?;
        if count == 0 {
            return Err("mpv closed its IPC socket".into());
        }
        let message: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
        match message.get("event").and_then(Value::as_str) {
            Some("file-loaded") => self.loaded = true,
            Some("end-file") => match message.get("reason").and_then(Value::as_str) {
                Some("eof") => self.end = Some(PlaybackEnd::Finished),
                Some("error" | "unknown") => self.end = Some(PlaybackEnd::Failed),
                _ => {}
            },
            _ => {}
        }
        Ok(message)
    }

    pub fn load(&mut self, url: &str) -> Result<(), String> {
        self.loaded = false;
        self.end = None;
        self.command(vec![json!("loadfile"), json!(url), json!("replace")])?;
        let deadline = Instant::now() + Duration::from_secs(20);
        while !self.loaded && self.end.is_none() {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err("mpv timed out opening audio".into());
            }
            self.reader
                .get_ref()
                .set_read_timeout(Some(remaining))
                .map_err(|_| "could not configure mpv socket")?;
            self.read_message()
                .map_err(|_| "mpv could not open audio before its deadline")?;
        }
        self.reader
            .get_ref()
            .set_read_timeout(Some(Duration::from_secs(8)))
            .map_err(|_| "could not configure mpv socket")?;
        if !self.loaded || self.end == Some(PlaybackEnd::Failed) {
            return Err("mpv could not open the audio stream".into());
        }
        self.pipeline = Some(self.collect_pipeline_info());
        Ok(())
    }

    pub fn take_end(&mut self) -> Result<Option<PlaybackEnd>, String> {
        if self.end.is_none() {
            // IPC delivers events while reading replies; a cheap probe also runs when no UI is connected.
            self.command(vec![json!("get_property"), json!("idle-active")])?;
        }
        Ok(self.end.take())
    }

    pub fn toggle(&mut self) -> Result<bool, String> {
        let paused = self
            .property("pause")
            .and_then(|value| value.as_bool())
            .unwrap_or(false);
        self.command(vec![json!("set_property"), json!("pause"), json!(!paused)])?;
        Ok(!paused)
    }

    pub fn set_paused(&mut self, paused: bool) -> Result<(), String> {
        self.command(vec![json!("set_property"), json!("pause"), json!(paused)])?;
        Ok(())
    }

    pub fn set_volume(&mut self, volume: f64) -> Result<(), String> {
        let value = linear_to_mpv_volume(volume);
        self.command(vec![json!("set_property"), json!("volume"), json!(value)])?;
        Ok(())
    }

    pub fn seek_relative(&mut self, seconds: f64) -> Result<(), String> {
        self.command(vec![json!("seek"), json!(seconds), json!("relative")])?;
        Ok(())
    }

    pub fn seek_absolute(&mut self, seconds: f64) -> Result<(), String> {
        self.command(vec![
            json!("seek"),
            json!(seconds.max(0.0)),
            json!("absolute"),
        ])?;
        Ok(())
    }

    pub fn stop(&mut self) -> Result<(), String> {
        self.pipeline = None;
        self.command(vec![json!("stop")])?;
        Ok(())
    }

    /// Apply the same five-band gains as the native path through mpv's audio filter chain.
    pub fn set_eq(&mut self, gains: &[i8; 5]) -> Result<(), String> {
        let bands = [60, 230, 910, 3600, 14000];
        let filters: Vec<String> = gains
            .iter()
            .enumerate()
            .filter(|(_, gain)| **gain != 0)
            .map(|(index, gain)| {
                format!(
                    "equalizer=f={}:t=q:w=1:g={}",
                    bands[index],
                    (*gain).clamp(-12, 12)
                )
            })
            .collect();
        let chain = if filters.is_empty() {
            String::new()
        } else {
            format!("lavfi=[{}]", filters.join(","))
        };
        self.command(vec![json!("af"), json!("set"), json!(chain)])?;
        Ok(())
    }

    fn property(&mut self, name: &str) -> Option<Value> {
        self.command(vec![json!("get_property"), json!(name)]).ok()
    }

    pub fn state(&mut self) -> Result<PlaybackState, String> {
        Ok(PlaybackState {
            // mpv can report time-pos/duration unavailable while the stream is buffering.
            position: self
                .property("time-pos")
                .and_then(|value| value.as_f64())
                .unwrap_or(0.0),
            duration: self
                .property("duration")
                .and_then(|value| value.as_f64())
                .unwrap_or(0.0),
            paused: self
                .property("pause")
                .and_then(|value| value.as_bool())
                .unwrap_or(false),
            idle: self
                .property("idle-active")
                .and_then(|value| value.as_bool())
                .unwrap_or(true),
            volume: self
                .property("volume")
                .and_then(|value| value.as_f64())
                .map(mpv_to_linear_volume)
                .unwrap_or(100.0),
        })
    }

    pub fn cached_pipeline_info(&self) -> Option<crate::daemon::AudioPipelineInfo> {
        self.pipeline.clone()
    }

    fn collect_pipeline_info(&mut self) -> crate::daemon::AudioPipelineInfo {
        let codec = self
            .property("audio-codec-name")
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_else(|| "opus".into());
        let rate_in = self
            .property("audio-params/samplerate")
            .and_then(|v| v.as_u64())
            .unwrap_or(48_000) as u32;
        let ch_in = self
            .property("audio-params/channel-count")
            .and_then(|v| v.as_u64())
            .unwrap_or(2) as u8;
        let fmt_in = self
            .property("audio-params/format")
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_else(|| "floatp".into());
        let bitrate_kbps = self
            .property("audio-bitrate")
            .and_then(|v| v.as_f64())
            .map(|b| (b / 1000.0).round() as u32)
            .filter(|k| *k > 0);
        let rate_out = self
            .property("ao-params/samplerate")
            .and_then(|v| v.as_u64())
            .unwrap_or(u64::from(rate_in)) as u32;
        let ch_out = self
            .property("ao-params/channel-count")
            .and_then(|v| v.as_u64())
            .unwrap_or(u64::from(ch_in)) as u8;
        let fmt_out = self
            .property("ao-params/format")
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_else(|| fmt_in.clone());
        let ao = self
            .property("current-ao")
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_else(|| "pipewire".into());
        let device = self
            .property("audio-device")
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_else(|| "auto".into());
        let passthrough = rate_in == rate_out && ch_in == ch_out;
        let bits = match fmt_in.as_str() {
            "s16" | "s16p" => ("16-bit", 16u32),
            "s24" | "s32" | "s32p" => ("24/32-bit", 24u32),
            _ => ("Float32", 32u32),
        };
        let pcm_kbps =
            (u64::from(rate_in) * u64::from(bits.1) * u64::from(ch_in.max(1)) / 1000) as u32;
        let out_fmt_label = match fmt_out.as_str() {
            "s16" | "s16p" => "PCM16",
            "s32" | "s32p" => "PCM32",
            _ => "Float32",
        };
        crate::daemon::AudioPipelineInfo {
            source: String::new(),
            format: codec.to_ascii_uppercase(),
            bit_depth: bits.0.into(),
            sample_rate_in: rate_in,
            bitrate_kbps,
            pcm_kbps: Some(pcm_kbps),
            channels_in: ch_in,
            decoder_name: format!("MPV ({codec})"),
            decoder_format: format!("{} PCM", bits.0),
            sample_rate_out: rate_out,
            channels_out: ch_out,
            resampler_type: if passthrough {
                "None".into()
            } else {
                "SwResample".into()
            },
            resampler_quality: if passthrough {
                "Passthrough".into()
            } else {
                "Resampled".into()
            },
            dsp_format: "Float32".into(),
            buffer_info: "MPV ao-buffer".into(),
            output_api: format!("MPV ({ao})"),
            device_name: device,
            transport: "MPV".into(),
            output_format: format!("{out_fmt_label} / {:.1} kHz", f64::from(rate_out) / 1000.0),
        }
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_file(&self.socket_path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mpv_null_output_distinguishes_file_loaded_eof_and_load_failure() {
        if Command::new("mpv").arg("--version").output().is_err() {
            eprintln!("skipping MPV integration: missing mpv");
            return;
        }
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("bc-mpv-{nonce}"));
        crate::platform::create_private_dir(&root).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(root.clone());
        let file = root.join("silence.wav");
        let bytes = 16_000_u32;
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + bytes).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16_u32.to_le_bytes());
        wav.extend_from_slice(&[1, 0, 1, 0]); // 16-bit PCM, mono
        wav.extend_from_slice(&8000_u32.to_le_bytes());
        wav.extend_from_slice(&16_000_u32.to_le_bytes());
        wav.extend_from_slice(&[2, 0, 16, 0]);
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&bytes.to_le_bytes());
        wav.resize(wav.len() + bytes as usize, 0);
        fs::write(&file, wav).unwrap();

        let mut player =
            Mpv::start_with_args(&root.join("good.sock"), 50, &["--ao=null", "--pause=yes"])
                .unwrap();
        player.load(file.to_str().unwrap()).unwrap();
        assert!(player.state().unwrap().paused);
        assert!(player.take_end().unwrap().is_none());
        player.seek_absolute(0.2).unwrap();
        player.set_paused(false).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match player.take_end().unwrap() {
                Some(PlaybackEnd::Finished) => break,
                Some(PlaybackEnd::Failed | PlaybackEnd::Panicked) => {
                    panic!("valid local audio failed")
                }
                None => {
                    assert!(Instant::now() < deadline, "expected natural EOF");
                    thread::sleep(Duration::from_millis(25));
                }
            }
        }
        assert!(player.take_end().unwrap().is_none());

        let mut failed = Mpv::start_with_args(&root.join("bad.sock"), 50, &["--ao=null"]).unwrap();
        assert!(failed
            .load(root.join("missing.wav").to_str().unwrap())
            .is_err());
    }
}
