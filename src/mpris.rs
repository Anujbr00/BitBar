#[cfg(unix)]
mod imp {
    use crate::daemon::{self, DaemonState, Request, Status};
    use std::collections::HashMap;
    use std::sync::{mpsc, Arc, Mutex};
    use std::{thread, time::Duration};
    use zbus::{connection, interface, Array, ObjectPath, OwnedObjectPath, OwnedVariant, Variant};

    const BUS_NAME: &str = "org.mpris.MediaPlayer2.bitbar";
    const OBJECT_PATH: &str = "/org/mpris/MediaPlayer2";

    pub fn start(state: Arc<Mutex<DaemonState>>) -> mpsc::SyncSender<()> {
        let (updates, changes) = mpsc::sync_channel(1);
        thread::spawn(move || {
            let _ = serve(state, changes);
        });
        updates
    }

    const PLAYER_INTERFACE: &str = "org.mpris.MediaPlayer2.Player";

    fn serve(state: Arc<Mutex<DaemonState>>, changes: mpsc::Receiver<()>) -> zbus::Result<()> {
        let connection = zbus::block_on(
            connection::Builder::session()
                .name(BUS_NAME)
                .serve_at(OBJECT_PATH, RootInterface)
                .serve_at(
                    OBJECT_PATH,
                    PlayerInterface {
                        state: Arc::clone(&state),
                    },
                )
                .build(),
        )?;
        let interface = zbus::block_on(
            connection
                .object_server()
                .interface::<_, PlayerInterface>(OBJECT_PATH),
        )?;
        // Prime the snapshot once so the first client-visible state change is not lost.
        let mut previous = PlayerSnapshot::read(&state);
        while changes.recv().is_ok() {
            // CPAL handles transport on a worker. Let that update settle, and coalesce rapid events.
            thread::sleep(Duration::from_millis(75));
            let _ = changes.try_recv();
            let Some(next) = PlayerSnapshot::read(&state) else {
                continue;
            };
            let properties = next.changes_since(previous.as_ref());
            if !properties.is_empty() {
                zbus::block_on(zbus::fdo::Properties::properties_changed(
                    interface.signal_emitter(),
                    PLAYER_INTERFACE
                        .try_into()
                        .expect("fixed MPRIS interface name"),
                    properties,
                    std::borrow::Cow::Borrowed(&[]),
                ))?;
            }
            previous = Some(next);
        }
        Ok(())
    }

    #[derive(PartialEq)]
    struct PlayerSnapshot {
        playback: &'static str,
        track: Option<crate::track::Track>,
        volume: f64,
        repeat: bool,
        shuffle: bool,
        can_play: bool,
        can_next: bool,
        can_previous: bool,
        can_pause: bool,
        can_seek: bool,
    }

    impl PlayerSnapshot {
        fn read(state: &Arc<Mutex<DaemonState>>) -> Option<Self> {
            let status = daemon::dispatch(
                Request {
                    cmd: "status".into(),
                    query: String::new(),
                    value: None,
                    tracks: Vec::new(),
                    index: 0,
                },
                state,
            )
            .status?;
            Some(Self {
                playback: playback_label(&status.class),
                can_play: status.queue_length > 0,
                can_pause: status.track.is_some(),
                can_seek: status.duration > 0.0,
                can_next: status
                    .queue_index
                    .is_some_and(|index| index + 1 < status.queue_length || status.repeat),
                can_previous: status
                    .queue_index
                    .is_some_and(|index| index > 0 || status.repeat),
                track: status.track,
                volume: status.volume / 100.0,
                repeat: status.repeat,
                shuffle: status.shuffle,
            })
        }

        fn changes_since(
            &self,
            previous: Option<&Self>,
        ) -> HashMap<&'static str, Variant<'static>> {
            let mut properties = HashMap::new();
            macro_rules! changed {
                ($key:literal, $field:ident, $value:expr) => {
                    if previous.is_none_or(|old| old.$field != self.$field) {
                        properties.insert($key, $value);
                    }
                };
            }
            changed!("PlaybackStatus", playback, Variant::from(self.playback));
            changed!(
                "Metadata",
                track,
                Variant::new(
                    self.track
                        .as_ref()
                        .map(metadata_for_track)
                        .unwrap_or_default()
                )
            );
            changed!(
                "LoopStatus",
                repeat,
                Variant::from(loop_status_label(self.repeat))
            );
            changed!("Shuffle", shuffle, Variant::from(self.shuffle));
            changed!("Volume", volume, Variant::from(self.volume));
            changed!("CanPlay", can_play, Variant::from(self.can_play));
            changed!("CanPause", can_pause, Variant::from(self.can_pause));
            changed!("CanSeek", can_seek, Variant::from(self.can_seek));
            changed!("CanGoNext", can_next, Variant::from(self.can_next));
            changed!(
                "CanGoPrevious",
                can_previous,
                Variant::from(self.can_previous)
            );
            properties
        }
    }

    fn playback_label(class: &str) -> &'static str {
        match class {
            "playing" => "Playing",
            "paused" => "Paused",
            _ => "Stopped",
        }
    }

    struct RootInterface;

    #[interface(name = "org.mpris.MediaPlayer2")]
    impl RootInterface {
        #[zbus(property)]
        fn can_quit(&self) -> bool {
            false
        }

        #[zbus(property)]
        fn can_raise(&self) -> bool {
            false
        }

        #[zbus(property)]
        fn has_track_list(&self) -> bool {
            false
        }

        #[zbus(property)]
        fn identity(&self) -> String {
            "BitBar".into()
        }

        #[zbus(property)]
        fn desktop_entry(&self) -> String {
            "bitbar".into()
        }

        #[zbus(property)]
        fn supported_uri_schemes(&self) -> Vec<String> {
            vec!["https".into()]
        }

        #[zbus(property)]
        fn supported_mime_types(&self) -> Vec<String> {
            vec![
                "audio/mpeg".into(),
                "audio/mp4".into(),
                "audio/flac".into(),
                "audio/ogg".into(),
            ]
        }
    }

    struct PlayerInterface {
        state: Arc<Mutex<DaemonState>>,
    }

    pub(crate) fn track_path(video_id: &str) -> String {
        let mut path = String::from("/org/mpris/MediaPlayer2/track/id_");
        for byte in video_id.bytes() {
            if byte.is_ascii_alphanumeric() {
                path.push(char::from(byte));
            } else {
                use std::fmt::Write;
                let _ = write!(path, "_{byte:02x}");
            }
        }
        path
    }

    fn metadata_for_track(track: &crate::track::Track) -> HashMap<String, OwnedVariant> {
        let mut metadata = HashMap::new();
        let path_text = track_path(&track.video_id);
        if let Ok(path) = ObjectPath::try_from(path_text.as_str()) {
            if let Ok(value) = OwnedVariant::try_from(Variant::from(path)) {
                metadata.insert("mpris:trackid".into(), value);
            }
        }
        if let Ok(value) = OwnedVariant::try_from(Variant::from(track.title.clone())) {
            metadata.insert("xesam:title".into(), value);
        }
        if !track.artist.is_empty() {
            if let Ok(value) = OwnedVariant::try_from(Array::from(vec![track.artist.clone()])) {
                metadata.insert("xesam:artist".into(), value);
            }
        }
        if !track.album.is_empty() {
            if let Ok(value) = OwnedVariant::try_from(Variant::from(track.album.clone())) {
                metadata.insert("xesam:album".into(), value);
            }
        }
        if let Some(seconds) = track.duration {
            let micros = (seconds as i64).saturating_mul(1_000_000);
            metadata.insert("mpris:length".into(), OwnedVariant::from(micros));
        }
        if !track.thumbnail.is_empty() {
            if let Ok(value) = OwnedVariant::try_from(Variant::from(track.thumbnail.clone())) {
                metadata.insert("mpris:artUrl".into(), value);
            }
        }
        // Always publish the public YouTube Music URL, never a signed addon stream URL.
        if let Ok(value) = OwnedVariant::try_from(Variant::from(track.ytm_url())) {
            metadata.insert("xesam:url".into(), value);
        }
        metadata
    }

    impl PlayerInterface {
        fn status(&self) -> Option<Status> {
            let response = daemon::dispatch(
                Request {
                    cmd: "status".into(),
                    query: String::new(),
                    value: None,
                    tracks: Vec::new(),
                    index: 0,
                },
                &self.state,
            );
            response.status
        }

        fn control(&self, command: &str, value: Option<f64>) {
            let response = daemon::dispatch(
                Request {
                    cmd: command.into(),
                    query: String::new(),
                    value,
                    tracks: Vec::new(),
                    index: 0,
                },
                &self.state,
            );
            let _ = response.ok;
        }
    }

    #[interface(name = "org.mpris.MediaPlayer2.Player")]
    impl PlayerInterface {
        #[zbus(property)]
        fn playback_status(&self) -> String {
            self.status()
                .map_or("Stopped", |state| playback_label(&state.class))
                .into()
        }

        #[zbus(property)]
        fn metadata(&self) -> HashMap<String, OwnedVariant> {
            self.status()
                .and_then(|status| status.track)
                .map(|track| metadata_for_track(&track))
                .unwrap_or_default()
        }

        #[zbus(property)]
        fn position(&self) -> i64 {
            self.status()
                .map(|state| (state.position.max(0.0) * 1_000_000.0) as i64)
                .unwrap_or(0)
        }

        #[zbus(property)]
        fn volume(&self) -> f64 {
            self.status()
                .map(|state| state.volume / 100.0)
                .unwrap_or(1.0)
        }

        #[zbus(property)]
        fn set_volume(&self, volume: f64) {
            self.control("mpris-volume", Some(volume.clamp(0.0, 1.3) * 100.0));
        }

        #[zbus(property)]
        fn rate(&self) -> f64 {
            1.0
        }

        #[zbus(property)]
        fn minimum_rate(&self) -> f64 {
            1.0
        }

        #[zbus(property)]
        fn maximum_rate(&self) -> f64 {
            1.0
        }

        #[zbus(property)]
        fn loop_status(&self) -> String {
            loop_status_label(self.status().is_some_and(|state| state.repeat)).into()
        }

        #[zbus(property)]
        fn set_loop_status(&self, status: String) {
            let repeat = loop_status_repeats(&status);
            let command = if repeat { "on" } else { "off" };
            let response = daemon::dispatch(
                Request {
                    cmd: "repeat-set".into(),
                    query: command.into(),
                    value: None,
                    tracks: Vec::new(),
                    index: 0,
                },
                &self.state,
            );
            let _ = response.ok;
        }

        #[zbus(property)]
        fn shuffle(&self) -> bool {
            self.status().is_some_and(|state| state.shuffle)
        }

        #[zbus(property)]
        fn set_shuffle(&self, shuffle: bool) {
            let response = daemon::dispatch(
                Request {
                    cmd: "shuffle-set".into(),
                    query: if shuffle { "on" } else { "off" }.into(),
                    value: None,
                    tracks: Vec::new(),
                    index: 0,
                },
                &self.state,
            );
            let _ = response.ok;
        }

        #[zbus(property)]
        fn can_go_next(&self) -> bool {
            self.status().is_some_and(|state| {
                state
                    .queue_index
                    .is_some_and(|index| index + 1 < state.queue_length || state.repeat)
            })
        }

        #[zbus(property)]
        fn can_go_previous(&self) -> bool {
            self.status().is_some_and(|state| {
                state
                    .queue_index
                    .is_some_and(|index| index > 0 || state.repeat)
            })
        }

        #[zbus(property)]
        fn can_play(&self) -> bool {
            self.status().is_some_and(|state| state.queue_length > 0)
        }

        #[zbus(property)]
        fn can_pause(&self) -> bool {
            self.status().is_some_and(|state| state.track.is_some())
        }

        #[zbus(property)]
        fn can_seek(&self) -> bool {
            self.status().is_some_and(|state| state.duration > 0.0)
        }

        #[zbus(property)]
        fn can_control(&self) -> bool {
            true
        }

        fn play(&self) {
            self.control("mpris-play", None);
        }

        fn pause(&self) {
            self.control("mpris-pause", None);
        }

        fn play_pause(&self) {
            self.control("toggle", None);
        }

        fn stop(&self) {
            self.control("stop", None);
        }

        fn next(&self) {
            self.control("next", None);
        }

        fn previous(&self) {
            self.control("prev", None);
        }

        fn seek(&self, offset: i64) {
            self.control("mpris-seek-relative", Some(offset as f64 / 1_000_000.0));
        }

        fn set_position(&self, track_id: OwnedObjectPath, position: i64) {
            if position < 0 {
                return;
            }
            let _ = daemon::dispatch(
                Request {
                    cmd: "mpris-set-position".into(),
                    query: track_id.as_str().into(),
                    value: Some(position as f64 / 1_000_000.0),
                    tracks: Vec::new(),
                    index: 0,
                },
                &self.state,
            );
        }

        fn open_uri(&self, _uri: String) {}
    }

    pub fn loop_status_label(repeat: bool) -> &'static str {
        if repeat {
            "Playlist"
        } else {
            "None"
        }
    }

    pub fn loop_status_repeats(status: &str) -> bool {
        matches!(
            status.trim().to_ascii_lowercase().as_str(),
            "playlist" | "track" | "on"
        )
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn mpris_track_paths_do_not_alias_dash_and_underscore_ids() {
            let dash = track_path("this-id");
            let underscore = track_path("this_id");
            assert_ne!(dash, underscore);
            assert!(ObjectPath::try_from(dash.as_str()).is_ok());
            assert!(ObjectPath::try_from(underscore.as_str()).is_ok());
        }

        #[test]
        fn loop_status_maps_between_mpris_and_daemon_repeat() {
            assert_eq!(loop_status_label(false), "None");
            assert_eq!(loop_status_label(true), "Playlist");
            assert!(loop_status_repeats("Playlist"));
            assert!(loop_status_repeats("track"));
            assert!(!loop_status_repeats("None"));
            assert!(!loop_status_repeats("bogus"));
        }

        #[test]
        fn mpris_reflects_and_controls_daemon_shuffle_and_repeat() {
            let track = |id: &str, title: &str| crate::track::Track {
                video_id: id.into(),
                title: title.into(),
                artist: "Artist".into(),
                album: String::new(),
                duration: Some(120),
                source: "ytmusic".into(),
                quality: String::new(),
                thumbnail: String::new(),
                playback_url: None,
            };
            let state = Arc::new(Mutex::new(DaemonState::test_queue(vec![
                track("one", "One"),
                track("two", "Two"),
            ])));
            let player = PlayerInterface {
                state: Arc::clone(&state),
            };
            assert_eq!(player.playback_status(), "Stopped");
            assert!(!player.shuffle());
            assert_eq!(player.loop_status(), "None");
            assert!(player.can_go_next());
            player.set_shuffle(true);
            assert!(player.shuffle());
            player.set_shuffle(false);
            assert!(!player.shuffle());
            player.set_loop_status("Playlist".into());
            assert_eq!(player.loop_status(), "Playlist");
            assert!(player.can_go_previous());
            player.set_loop_status("None".into());
            assert_eq!(player.loop_status(), "None");
            assert!(!player.can_go_previous());
        }

        #[test]
        fn mpris_metadata_contains_public_track_data_only() {
            let track = crate::track::Track {
                video_id: "song/with-private-stream".into(),
                title: "A Song".into(),
                artist: "An Artist".into(),
                album: "An Album".into(),
                duration: Some(200),
                source: "Private Addon".into(),
                quality: "flac 16/44".into(),
                thumbnail: "https://img.example/cover.jpg".into(),
                playback_url: Some("https://audio.example/signed-secret".into()),
            };
            let metadata = metadata_for_track(&track);
            assert!(metadata.contains_key("mpris:trackid"));
            assert!(metadata.contains_key("xesam:title"));
            assert!(metadata.contains_key("xesam:artist"));
            let debug = format!("{metadata:?}");
            assert!(debug.contains("music.youtube.com/watch?v=song/with-private-stream"));
            assert!(!debug.contains("signed-secret"));
        }
    }
}

#[cfg(unix)]
pub(crate) use imp::{start, track_path};

#[cfg(windows)]
pub fn start(
    _state: std::sync::Arc<std::sync::Mutex<crate::daemon::DaemonState>>,
) -> std::sync::mpsc::SyncSender<()> {
    let (tx, _rx) = std::sync::mpsc::sync_channel(1);
    tx
}

#[cfg(windows)]
pub(crate) fn track_path(video_id: &str) -> String {
    format!("/org/bitbar/track/{video_id}")
}
