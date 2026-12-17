//! Saved playlists. Tracks are stored as public metadata only; `playback_url` is never serialized.

use crate::track::Track;
use serde::{Deserialize, Serialize};
use std::fs;
#[cfg(all(test, unix))]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Playlist {
    pub name: String,
    #[serde(default)]
    pub tracks: Vec<Track>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct PlaylistFile {
    #[serde(default)]
    playlists: Vec<Playlist>,
}

fn data_dir() -> PathBuf {
    crate::platform::data_base_dir().join("bitchord")
}

pub fn playlists_path() -> Result<PathBuf, String> {
    Ok(data_dir().join("playlists.json"))
}

fn validate_name(raw: &str) -> Result<String, String> {
    let name = raw.trim();
    if name.is_empty() {
        return Err("playlist name is empty".into());
    }
    if name.chars().count() > 64 {
        return Err("playlist name is too long".into());
    }
    if name.chars().any(char::is_control) {
        return Err("playlist name contains invalid characters".into());
    }
    Ok(name.to_owned())
}

fn load_from(path: &PathBuf) -> Vec<Playlist> {
    let Ok(bytes) = fs::read(path) else {
        return Vec::new();
    };
    let Ok(file) = serde_json::from_slice::<PlaylistFile>(&bytes) else {
        return Vec::new();
    };
    file.playlists
        .into_iter()
        .filter(|playlist| validate_name(&playlist.name).is_ok())
        .map(|mut playlist| {
            playlist.name = playlist.name.trim().to_owned();
            playlist
        })
        .collect()
}

fn save_to(path: &Path, playlists: &[Playlist]) -> Result<(), String> {
    let file = PlaylistFile {
        playlists: playlists.to_vec(),
    };
    let bytes = serde_json::to_vec_pretty(&file)
        .map_err(|_| "could not encode saved playlists".to_owned())?;
    crate::private_file::replace(path, &bytes).map_err(|_| "could not save playlists".to_owned())
}

pub fn list() -> Vec<Playlist> {
    playlists_path()
        .map(|path| load_from(&path))
        .unwrap_or_default()
}

fn clean_track(mut track: Track) -> Track {
    if track.playback_url.take().is_some() {
        track.source = "ytmusic".into();
        track.quality.clear();
    }
    track
}

pub fn save(name: &str, tracks: &[Track]) -> Result<Playlist, String> {
    let name = validate_name(name)?;
    if tracks.is_empty() {
        return Err("the queue is empty; play or queue a song before saving a playlist".into());
    }
    let path = playlists_path()?;
    let mut playlists = load_from(&path);
    let tracks = tracks.iter().cloned().map(clean_track).collect();
    let playlist = Playlist {
        name: name.clone(),
        tracks,
    };
    if let Some(existing) = playlists
        .iter_mut()
        .find(|item| item.name.eq_ignore_ascii_case(&name))
    {
        *existing = playlist.clone();
    } else {
        playlists.push(playlist.clone());
    }
    save_to(&path, &playlists)?;
    Ok(playlist)
}

/// Add a single track to a saved local playlist (creating it if it does not exist).
/// Returns `(updated_playlist, added_new)` where `added_new` is false if the track is already in the playlist.
pub fn add_track(name: &str, track: &Track) -> Result<(Playlist, bool), String> {
    let name = validate_name(name)?;
    let path = playlists_path()?;
    let mut playlists = load_from(&path);
    let cleaned = clean_track(track.clone());
    let updated = add_track_in_list(&mut playlists, &name, cleaned)?;
    if updated.1 {
        save_to(&path, &playlists)?;
    }
    Ok(updated)
}

fn add_track_in_list(
    playlists: &mut Vec<Playlist>,
    name: &str,
    cleaned: Track,
) -> Result<(Playlist, bool), String> {
    if let Some(existing) = playlists
        .iter_mut()
        .find(|item| item.name.eq_ignore_ascii_case(name))
    {
        if existing
            .tracks
            .iter()
            .any(|t| t.video_id == cleaned.video_id)
        {
            return Ok((existing.clone(), false));
        }
        existing.tracks.push(cleaned);
        return Ok((existing.clone(), true));
    }
    let created = Playlist {
        name: name.to_owned(),
        tracks: vec![cleaned],
    };
    playlists.push(created.clone());
    Ok((created, true))
}

pub fn load(name: &str) -> Result<Playlist, String> {
    let name = validate_name(name)?;
    list()
        .into_iter()
        .find(|playlist| playlist.name.eq_ignore_ascii_case(&name))
        .ok_or_else(|| format!("no saved playlist named: {name}"))
}

pub fn remove(name: &str) -> Result<(), String> {
    let name = validate_name(name)?;
    let path = playlists_path()?;
    let mut playlists = load_from(&path);
    let before = playlists.len();
    playlists.retain(|playlist| !playlist.name.eq_ignore_ascii_case(&name));
    if playlists.len() == before {
        return Err(format!("no saved playlist named: {name}"));
    }
    save_to(&path, &playlists)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "bitchord-playlists-{name}-{}.json",
            std::process::id()
        ))
    }

    fn track(id: &str) -> Track {
        Track {
            video_id: id.into(),
            title: "Song".into(),
            artist: "Artist".into(),
            album: "Album".into(),
            duration: Some(180),
            source: "Sample Addon".into(),
            quality: "flac 16/44".into(),
            thumbnail: "https://img.example/cover.jpg".into(),
            playback_url: Some("https://audio.example/private-token".into()),
        }
    }

    #[test]
    fn playlist_round_trip_never_writes_stream_secrets() {
        let path = temp_path("roundtrip");
        let tracks = vec![track("one"), track("two")];
        save_to(
            &path,
            &[Playlist {
                name: "Favorites".into(),
                tracks: tracks.clone(),
            }],
        )
        .unwrap();
        #[cfg(unix)]
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let text = fs::read_to_string(&path).unwrap();
        assert!(!text.contains("private-token"));
        let loaded = load_from(&path);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].name, "Favorites");
        assert_eq!(loaded[0].tracks[1].video_id, "two");
        assert!(loaded[0].tracks[0].playback_url.is_none());
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn playlist_names_are_validated() {
        assert!(validate_name("  ").is_err());
        assert!(validate_name("bad\nname").is_err());
        assert!(validate_name(&"a".repeat(65)).is_err());
        assert_eq!(validate_name("  Road trip  ").unwrap(), "Road trip");
    }

    #[test]
    fn malformed_playlist_file_is_ignored() {
        let path = temp_path("malformed");
        fs::write(&path, b"not-json").unwrap();
        assert!(load_from(&path).is_empty());
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn add_track_appends_creates_and_deduplicates() {
        let mut playlists = Vec::new();
        let (p1, added1) =
            add_track_in_list(&mut playlists, "Late night", clean_track(track("v1"))).unwrap();
        assert!(added1);
        assert_eq!(p1.tracks.len(), 1);
        assert!(p1.tracks[0].playback_url.is_none());
        let (p2, added2) =
            add_track_in_list(&mut playlists, "late night", clean_track(track("v1"))).unwrap();
        assert!(!added2);
        assert_eq!(p2.tracks.len(), 1);
        let (p3, added3) =
            add_track_in_list(&mut playlists, "late night", clean_track(track("v2"))).unwrap();
        assert!(added3);
        assert_eq!(p3.tracks.len(), 2);
    }
}
