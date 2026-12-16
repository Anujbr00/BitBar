use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Track {
    pub video_id: String,
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: String,
    pub duration: Option<u64>,
    #[serde(default = "default_source")]
    pub source: String,
    #[serde(default)]
    pub quality: String,
    #[serde(default)]
    pub thumbnail: String,
    // Direct addon URLs may contain expiring credentials. Never serialize them to state/status.
    #[serde(skip)]
    pub playback_url: Option<String>,
}

fn default_source() -> String {
    "ytmusic".to_owned()
}

impl Track {
    pub fn ytm_url(&self) -> String {
        format!("https://music.youtube.com/watch?v={}", self.video_id)
    }

    pub fn playback_url(&self) -> String {
        self.playback_url.clone().unwrap_or_else(|| self.ytm_url())
    }

    pub fn label(&self) -> String {
        if self.artist.is_empty() {
            self.title.clone()
        } else {
            format!("{} — {}", self.title, self.artist)
        }
    }

    pub fn display_duration(&self) -> String {
        let Some(seconds) = self.duration else {
            return "--:--".to_owned();
        };
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::Track;

    #[test]
    fn direct_stream_url_is_never_serialized() {
        let track = Track {
            video_id: "track-1".into(),
            title: "A song".into(),
            artist: "An artist".into(),
            album: String::new(),
            duration: Some(128),
            source: "Sample Addon".into(),
            quality: "flac 16/44".into(),
            thumbnail: String::new(),
            playback_url: Some("https://audio.example/secret-token".into()),
        };
        let json = serde_json::to_string(&track).unwrap();
        assert!(!json.contains("secret-token"));
        assert_eq!(track.display_duration(), "2:08");
    }
}
