//! Two-stage search popup using fuzzel's dmenu mode.

#[cfg(unix)]
use crate::daemon::{self, Request};
#[cfg(unix)]
use crate::search;
#[cfg(any(unix, test))]
use crate::track::Track;
#[cfg(unix)]
use std::io::Write;
#[cfg(unix)]
use std::process::{Command, Stdio};

#[cfg(unix)]
const FUZZEL_STYLE_ARGS: &[&str] = &[
    "--font=JetBrains Mono:size=11",
    "--background-color=1e2024ff",
    "--text-color=e8e6e3ff",
    "--prompt-color=c9c4b8ff",
    "--placeholder-color=8b8e94ff",
    "--message-color=8b8e94ff",
    "--input-color=e8e6e3ff",
    "--match-color=c9c4b8ff",
    "--selection-color=26292fff",
    "--selection-text-color=e8e6e3ff",
    "--selection-match-color=c9c4b8ff",
    "--border-color=3b3f47ff",
    "--border-width=1",
    "--border-radius=8",
    "--selection-radius=8",
    "--no-icons",
];

pub fn run() -> Result<(), String> {
    #[cfg(unix)]
    {
        match crate::native_popup::run() {
            Ok(Some(message)) => {
                println!("{message}");
                Ok(())
            }
            Ok(None) => Ok(()),
            Err(error) => {
                eprintln!("Native Wayland popup unavailable ({error}); opening Fuzzel fallback.");
                run_fuzzel()
            }
        }
    }
    #[cfg(windows)]
    {
        match crate::win_popup::run()? {
            Some(message) => {
                println!("{message}");
                Ok(())
            }
            None => Ok(()),
        }
    }
}

#[cfg(unix)]
fn run_fuzzel() -> Result<(), String> {
    let query = prompt_query()?;
    if query.is_empty() {
        return Ok(());
    }
    let tracks = search::search_songs(&query, 8).map_err(|error| error.to_string())?;
    if tracks.is_empty() {
        eprintln!("No songs found for: {query}");
        return Ok(());
    }
    let Some(index) = choose_track(&tracks)? else {
        return Ok(());
    };
    daemon::start_if_needed()?;
    let selected = tracks[index].clone();
    let response = daemon::send(&Request {
        cmd: "play-selection".into(),
        query: query.clone(),
        value: None,
        tracks,
        index,
    })?;
    if !response.ok {
        return Err(response
            .error
            .unwrap_or_else(|| "daemon could not play the selected song".into()));
    }
    if let Some(status) = response.status {
        println!("Playing {}", status.text);
    } else {
        println!("Playing {}", selected.label());
    }
    Ok(())
}

#[cfg(unix)]
fn prompt_query() -> Result<String, String> {
    let output = Command::new("fuzzel")
        .args([
            "--dmenu",
            "--prompt-only=Search YouTube Music: ",
            "--placeholder=Type a song name",
            "--width=58",
            "--anchor=center",
            "--layer=overlay",
        ])
        .args(FUZZEL_STYLE_ARGS)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                "fuzzel is not installed; install fuzzel or use `bitbar play <query>`".to_owned()
            } else {
                "could not open the fuzzel search prompt".to_owned()
            }
        })?;
    if !output.status.success() {
        return Ok(String::new());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

#[cfg(unix)]
fn choose_track(tracks: &[Track]) -> Result<Option<usize>, String> {
    let mut child = Command::new("fuzzel")
        .args([
            "--dmenu",
            "--prompt=Play: ",
            "--lines=8",
            "--width=58",
            "--anchor=center",
            "--layer=overlay",
            "--with-nth=1",
            "--accept-nth=2",
            "--no-sort",
            "--no-run-if-empty",
        ])
        .args(FUZZEL_STYLE_ARGS)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                "fuzzel is not installed; install fuzzel or use `bitbar play <query>`".to_owned()
            } else {
                "could not open fuzzel search results".to_owned()
            }
        })?;
    {
        let input = child
            .stdin
            .as_mut()
            .ok_or("could not send results to fuzzel")?;
        for (index, track) in tracks.iter().enumerate() {
            writeln!(input, "{}\t{}", format_track(track), index)
                .map_err(|_| "could not send results to fuzzel")?;
        }
    }
    let output = child
        .wait_with_output()
        .map_err(|_| "fuzzel did not return a selection")?;
    if !output.status.success() {
        return Ok(None);
    }
    let selected = String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse::<usize>()
        .ok();
    Ok(selected.filter(|index| *index < tracks.len()))
}

#[cfg(any(unix, test))]
fn format_track(track: &Track) -> String {
    let clean = |value: &str| value.replace(['\n', '\r', '\t'], " ").trim().to_owned();
    let title = clean(&track.title);
    let artist = clean(&track.artist);
    let album = clean(&track.album);
    let title_artist = if artist.is_empty() {
        title
    } else {
        format!("{title} — {artist}")
    };
    let metadata = if album.is_empty() {
        title_artist
    } else {
        format!("{title_artist} ({album})")
    };
    format!("{metadata}  {}", track.display_duration())
}

#[cfg(test)]
mod tests {
    use super::format_track;
    use crate::track::Track;

    #[test]
    fn popup_formats_track_with_album_and_sanitizes_controls() {
        let track = Track {
            video_id: "id".into(),
            title: "Song\nTitle".into(),
            artist: "Singer\tName".into(),
            album: "Album".into(),
            duration: Some(120),
            source: "ytmusic".into(),
            quality: String::new(),
            thumbnail: String::new(),
            playback_url: None,
        };
        assert_eq!(
            format_track(&track),
            "Song Title — Singer Name (Album)  2:00"
        );
    }

    #[test]
    fn popup_fallback_includes_duration_for_a_single() {
        let track = Track {
            video_id: "single-id".into(),
            title: "Paisa".into(),
            artist: "Duryodhan Rana & Hiten".into(),
            album: String::new(),
            duration: Some(183),
            source: "ytmusic".into(),
            quality: String::new(),
            thumbnail: String::new(),
            playback_url: None,
        };
        assert_eq!(format_track(&track), "Paisa — Duryodhan Rana & Hiten  3:03");
    }
}
