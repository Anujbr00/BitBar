use crate::daemon::Status;
use serde_json::{json, Value};

/// Output dialects understood by common bars and shell status lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// Single line of plain text: works in any `exec`/polling widget.
    Plain,
    /// Pango markup for i3blocks, lemonbar `-p`, or any Pango-aware bar.
    Pango,
    /// One JSON object for Waybar custom modules and generic JSON consumers.
    Json,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icons {
    Unicode,
    Nerd,
    Ascii,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub format: Format,
    pub icons: Icons,
    pub progress: bool,
    pub always: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            format: Format::Plain,
            icons: Icons::Unicode,
            progress: false,
            always: false,
        }
    }
}

impl Format {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "plain" | "text" => Some(Self::Plain),
            "pango" | "markup" => Some(Self::Pango),
            "json" | "waybar" => Some(Self::Json),
            _ => None,
        }
    }
}

impl Icons {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "unicode" => Some(Self::Unicode),
            "nerd" | "nerd-font" => Some(Self::Nerd),
            "ascii" => Some(Self::Ascii),
            "none" | "off" => Some(Self::None),
            _ => None,
        }
    }
}

/// Render the bar-agnostic now-playing line. Returns `None` while idle so bars
/// can run this every second without showing an empty module.
pub fn render(status: &Status, options: Options) -> Option<String> {
    if !status.playing {
        return options.always.then(|| render_idle(options));
    }
    Some(match options.format {
        Format::Plain => plain(status, options),
        Format::Pango => pango(status, options),
        Format::Json => json_output(status, options).to_string(),
    })
}

fn idle_glyph(icons: Icons) -> &'static str {
    match icons {
        Icons::None => "",
        Icons::Ascii => ">",
        Icons::Nerd => "󰎈",
        Icons::Unicode => "♪",
    }
}

fn render_idle(options: Options) -> String {
    let glyph = idle_glyph(options.icons);
    match options.format {
        Format::Plain => line(glyph, "BitBar"),
        Format::Pango => line(glyph, "<b>BitBar</b>"),
        Format::Json => json!({
            "text": line(glyph, "BitBar"),
            "tooltip": "BitBar — idle",
            "class": "idle",
            "alt": "idle",
            "icon": "music",
            "playing": false,
            "paused": false,
        })
        .to_string(),
    }
}

fn icon(paused: bool, icons: Icons) -> &'static str {
    match (icons, paused) {
        (Icons::None, _) => "",
        (Icons::Ascii, false) => ">",
        (Icons::Ascii, true) => "||",
        (Icons::Nerd, false) => "󰐊",
        (Icons::Nerd, true) => "󰏤",
        (Icons::Unicode, false) => "▶",
        (Icons::Unicode, true) => "⏸",
    }
}

fn label(status: &Status) -> String {
    if !status.text.is_empty() {
        return status.text.clone();
    }
    let Some(track) = status.track.as_ref() else {
        return String::new();
    };
    if track.artist.is_empty() {
        track.title.clone()
    } else {
        format!("{} — {}", track.artist, track.title)
    }
}

fn clock(seconds: f64) -> String {
    let total = if seconds.is_finite() && seconds > 0.0 {
        seconds.floor() as u64
    } else {
        0
    };
    let (hours, minutes, secs) = (total / 3600, (total % 3600) / 60, total % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{secs:02}")
    } else {
        format!("{minutes}:{secs:02}")
    }
}

fn fraction(status: &Status) -> f64 {
    if status.duration > 0.0 && status.duration.is_finite() {
        (status.position / status.duration).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// `████░░░░░░ 1:23/3:45`, or `None` when the track has no known length.
fn progress_text(status: &Status) -> Option<String> {
    if status.duration <= 0.0 || !status.duration.is_finite() {
        return None;
    }
    let filled = (fraction(status) * 10.0).round() as usize;
    let bar = format!(
        "{}{}",
        "█".repeat(filled.min(10)),
        "░".repeat(10 - filled.min(10))
    );
    Some(format!(
        "{bar} {}/{}",
        clock(status.position),
        clock(status.duration)
    ))
}

fn line(glyph: &str, text: &str) -> String {
    if glyph.is_empty() {
        text.to_owned()
    } else {
        format!("{glyph} {text}")
    }
}

fn plain(status: &Status, options: Options) -> String {
    let mut text = line(icon(status.paused, options.icons), &label(status));
    if options.progress {
        if let Some(progress) = progress_text(status) {
            text.push(' ');
            text.push_str(&progress);
        }
    }
    text
}

fn escape_pango(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

fn pango(status: &Status, options: Options) -> String {
    let glyph = icon(status.paused, options.icons);
    let escaped = escape_pango(&label(status));
    let mut text = line(glyph, &format!("<b>{escaped}</b>"));
    if options.progress {
        if let Some(progress) = progress_text(status) {
            text.push(' ');
            text.push_str(&progress);
        }
    }
    text
}

fn tooltip(status: &Status) -> String {
    let mut lines = Vec::new();
    if let Some(track) = status.track.as_ref() {
        if !track.title.is_empty() {
            lines.push(track.title.clone());
        }
        if !track.artist.is_empty() {
            lines.push(track.artist.clone());
        }
        if !track.album.is_empty() {
            lines.push(track.album.clone());
        }
    } else if !status.text.is_empty() {
        lines.push(status.text.clone());
    }
    if let Some(progress) = progress_text(status) {
        lines.push(progress);
    }
    let state = if status.paused { "Paused" } else { "Playing" };
    lines.push(format!(
        "{state} · Volume {}%",
        status.volume.round().clamp(0.0, 200.0) as u8
    ));
    if status.shuffle || status.repeat {
        let mut flags = Vec::new();
        if status.shuffle {
            flags.push("Shuffle on");
        }
        if status.repeat {
            flags.push("Repeat on");
        }
        lines.push(flags.join(" · "));
    }
    if status.queue_length > 0 {
        let position = status
            .queue_index
            .map(|index| format!(" {}/{}", index + 1, status.queue_length))
            .unwrap_or_else(|| format!(" {}", status.queue_length));
        lines.push(format!("Queue{position}"));
    }
    if !status.pipeline.is_empty() {
        lines.push(format!("Source: {}", status.pipeline));
    }
    for (index, track) in status.up_next.iter().take(3).enumerate() {
        lines.push(format!(
            "{}: {}",
            if index == 0 { "Up next" } else { "Then" },
            track.label()
        ));
    }
    lines.join("\n")
}

fn json_output(status: &Status, options: Options) -> Value {
    let track = status.track.as_ref();
    let fraction = fraction(status);
    let percentage = (fraction * 100.0).round() as u8;
    json!({
        "text": plain(status, options),
        "tooltip": tooltip(status),
        "class": status.class,
        "alt": if status.paused { "paused" } else { "playing" },
        "icon": if status.paused { "pause" } else { "music" },
        "playing": status.playing,
        "paused": status.paused,
        "title": track.map(|track| track.title.clone()).unwrap_or_default(),
        "artist": track.map(|track| track.artist.clone()).unwrap_or_default(),
        "album": track.map(|track| track.album.clone()).unwrap_or_default(),
        "progress": fraction,
        "percentage": percentage,
        "position": status.position,
        "duration": status.duration,
        "duration_label": track.map(|track| track.display_duration()).unwrap_or_else(|| clock(status.duration)),
        "queue_length": status.queue_length,
        "queue_index": status.queue_index,
        "shuffle": status.shuffle,
        "repeat": status.repeat,
        "volume_percent": status.volume.round().clamp(0.0, 200.0) as u8,
        "up_next": status.up_next.iter().map(|track| track.label()).collect::<Vec<_>>(),
        "next_track": status.next_track.as_ref().map(|track| track.label()),
        "audio_backend": status.audio_backend,
        "pipeline": status.pipeline,
    })
}

#[cfg(test)]
mod tests {
    use super::{render, Format, Icons, Options};
    use crate::daemon::Status;
    use crate::track::Track;

    fn track(title: &str, artist: &str, album: &str) -> Track {
        Track {
            video_id: "fixture-id".into(),
            title: title.into(),
            artist: artist.into(),
            album: album.into(),
            duration: Some(200),
            source: "ytmusic".into(),
            quality: "high".into(),
            thumbnail: String::new(),
            playback_url: Some("https://audio.example/secret-token".into()),
        }
    }

    fn status() -> Status {
        let current = track("A <Song> & \"More\"", "An Artist", "An Album");
        let upcoming = track("Next Song", "Next Artist", "");
        Status {
            text: "An Artist — A <Song> & \"More\"".into(),
            class: "playing".into(),
            track: Some(current),
            next_track: Some(upcoming.clone()),
            up_next: vec![upcoming],
            queue: Vec::new(),
            shuffle: true,
            repeat: false,
            position: 50.0,
            duration: 200.0,
            paused: false,
            playing: true,
            queue_length: 2,
            queue_index: Some(0),
            volume: 80.0,
            audio_backend: "mpv".into(),
            audio_backend_reason: String::new(),
            theme: "dark".into(),
            quality: "high".into(),
            eq_preset: "flat".into(),
            eq_gains: [0; 5],
            logged_in: false,
            login_storage: String::new(),
            autoplay: true,
            pipeline: String::new(),
            audio_pipeline: None,
        }
    }

    #[test]
    fn idle_or_queued_status_is_silent() {
        let mut idle = status();
        idle.playing = false;
        assert_eq!(render(&idle, Options::default()), None);
        let always = Options {
            always: true,
            ..Options::default()
        };
        assert_eq!(render(&idle, always).as_deref(), Some("♪ BitBar"));
    }

    #[test]
    fn plain_text_supports_any_bar_and_icon_styles() {
        let status = status();
        let options = |icons, progress| Options {
            format: Format::Plain,
            icons,
            progress,
            always: false,
        };
        assert_eq!(
            render(&status, options(Icons::Unicode, false)).unwrap(),
            "▶ An Artist — A <Song> & \"More\""
        );
        assert_eq!(
            render(&status, options(Icons::Ascii, true)).unwrap(),
            "> An Artist — A <Song> & \"More\" ███░░░░░░░ 0:50/3:20"
        );
        assert_eq!(
            render(&status, options(Icons::Nerd, false)).unwrap(),
            "󰐊 An Artist — A <Song> & \"More\""
        );
        assert_eq!(
            render(&status, options(Icons::None, false)).unwrap(),
            "An Artist — A <Song> & \"More\""
        );
        let mut paused = status;
        paused.paused = true;
        paused.class = "paused".into();
        assert_eq!(
            render(&paused, options(Icons::Unicode, false)).unwrap(),
            "⏸ An Artist — A <Song> & \"More\""
        );
    }

    #[test]
    fn pango_markup_is_escaped_and_keeps_the_progress_bar() {
        let options = Options {
            format: Format::Pango,
            icons: Icons::Unicode,
            progress: true,
            always: false,
        };
        assert_eq!(
            render(&status(), options).unwrap(),
            "▶ <b>An Artist — A &lt;Song&gt; &amp; &quot;More&quot;</b> ███░░░░░░░ 0:50/3:20"
        );
    }

    #[test]
    fn json_output_carries_waybar_fields_and_bounded_tooltip() {
        let options = Options {
            format: Format::Json,
            icons: Icons::Unicode,
            progress: false,
            always: false,
        };
        let rendered = render(&status(), options).unwrap();
        assert!(!rendered.contains("secret-token"));
        let value: serde_json::Value = serde_json::from_str(&rendered).unwrap();
        assert_eq!(value["text"], "▶ An Artist — A <Song> & \"More\"");
        assert_eq!(value["class"], "playing");
        assert_eq!(value["alt"], "playing");
        assert_eq!(value["icon"], "music");
        assert_eq!(value["percentage"], 25);
        assert_eq!(value["progress"], 0.25);
        assert_eq!(value["duration_label"], "3:20");
        assert_eq!(value["volume_percent"], 80);
        assert_eq!(
            value["up_next"],
            serde_json::json!(["Next Song — Next Artist"])
        );
        let tooltip = value["tooltip"].as_str().unwrap();
        assert!(tooltip.contains("An Album"));
        assert!(tooltip.contains("███░░░░░░░ 0:50/3:20"));
        assert!(tooltip.contains("Up next: Next Song — Next Artist"));
        assert!(tooltip.contains("Shuffle on"));
        let lines: Vec<&str> = tooltip.lines().collect();
        assert!(lines.len() <= 9);
    }

    #[test]
    fn progress_is_omitted_without_a_known_duration() {
        let mut status = status();
        status.duration = 0.0;
        let options = Options {
            format: Format::Plain,
            icons: Icons::Unicode,
            progress: true,
            always: false,
        };
        assert_eq!(
            render(&status, options).unwrap(),
            "▶ An Artist — A <Song> & \"More\""
        );
    }
}
