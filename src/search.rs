use reqwest::blocking::Client;
use serde_json::{json, Value};
use std::time::Duration;

use crate::track::Track;

const SEARCH_URL: &str = "https://music.youtube.com/youtubei/v1/search?prettyPrint=false";
const NEXT_URL: &str = "https://music.youtube.com/youtubei/v1/next?prettyPrint=false";
const SONGS_FILTER: &str = "EgWKAQIIAWoKEAkQBRAKEAMQBA%3D%3D";
pub(crate) const CLIENT_CONTEXT: &str = "1.20241201.01.00";

#[derive(Debug)]
pub struct SearchError(pub String);

impl std::fmt::Display for SearchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SearchError {}

fn innertube_client() -> Result<&'static Client, SearchError> {
    static CLIENT: std::sync::OnceLock<Result<Client, String>> = std::sync::OnceLock::new();
    let result = CLIENT.get_or_init(|| {
        crate::tls::ensure_ring_provider();
        Client::builder()
            .timeout(Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("bitbar/0.1 (Linux; Wayland)")
            .build()
            .map_err(|_| "could not initialize HTTP client".to_owned())
    });
    result.as_ref().map_err(|msg| SearchError(msg.clone()))
}

fn post_innertube(url: &str, body: &Value, label: &str) -> Result<Value, SearchError> {
    let client = innertube_client()?;
    let mut request = client
        .post(url)
        .header("Content-Type", "application/json")
        .header("Origin", "https://music.youtube.com")
        .json(body);
    if let Some(cookie) = crate::auth::cookie_header() {
        request = request.header("Cookie", cookie);
    }
    let response = request
        .send()
        .map_err(|_| SearchError(format!("YouTube Music {label} request failed")))?;
    if !response.status().is_success() {
        return Err(SearchError(format!(
            "YouTube Music {label} returned HTTP {}",
            response.status().as_u16()
        )));
    }
    let value: Value = response
        .json()
        .map_err(|_| SearchError(format!("YouTube Music returned invalid {label} data")))?;
    if let Some(visitor) = value
        .pointer("/responseContext/visitorData")
        .and_then(Value::as_str)
    {
        crate::stream::remember_visitor_data(visitor);
    }
    Ok(value)
}

pub fn search_songs(query: &str, limit: usize) -> Result<Vec<Track>, SearchError> {
    let query = query.trim();
    if query.is_empty() {
        return Err(SearchError("search query is empty".into()));
    }
    let body = json!({
        "context": { "client": {
            "clientName": "WEB_REMIX",
            "clientVersion": CLIENT_CONTEXT,
            "hl": "en",
            "gl": "US"
        }},
        "query": query,
        "params": SONGS_FILTER
    });
    let data = post_innertube(SEARCH_URL, &body, "search")?;
    let mut items = Vec::new();
    collect_items(&data, &mut items);
    let mut tracks = Vec::new();
    for item in items {
        if let Some(track) = parse_item(item) {
            if !tracks
                .iter()
                .any(|existing: &Track| existing.video_id == track.video_id)
            {
                tracks.push(track);
                if tracks.len() >= limit.max(1) {
                    break;
                }
            }
        }
    }
    Ok(tracks)
}

pub fn similar_songs(video_id: &str, limit: usize) -> Result<Vec<Track>, SearchError> {
    let seed = video_id.trim();
    if seed.is_empty() {
        return Err(SearchError("video id is empty".into()));
    }
    let body = json!({
        "context": { "client": {
            "clientName": "WEB_REMIX",
            "clientVersion": CLIENT_CONTEXT,
            "hl": "en",
            "gl": "US"
        }},
        "videoId": seed,
        "playlistId": format!("RDAMVM{seed}"),
        "isAudioOnly": true,
        "enablePersistentPlaylistPanel": true
    });
    let data = post_innertube(NEXT_URL, &body, "radio")?;
    let mut items = Vec::new();
    collect_keyed_items(&data, "playlistPanelVideoRenderer", &mut items);
    let mut tracks = Vec::new();
    for item in items {
        let Some(track) = parse_panel_item(item) else {
            continue;
        };
        if track.video_id == seed
            || tracks
                .iter()
                .any(|existing: &Track| existing.video_id == track.video_id)
        {
            continue;
        }
        tracks.push(track);
        if tracks.len() >= limit.max(1) {
            break;
        }
    }
    Ok(tracks)
}

fn collect_keyed_items<'a>(node: &'a Value, key: &str, found: &mut Vec<&'a Value>) {
    match node {
        Value::Object(map) => {
            if let Some(item) = map.get(key) {
                found.push(item);
                return;
            }
            for value in map.values() {
                collect_keyed_items(value, key, found);
            }
        }
        Value::Array(items) => {
            for value in items {
                collect_keyed_items(value, key, found);
            }
        }
        _ => {}
    }
}

fn collect_items<'a>(node: &'a Value, found: &mut Vec<&'a Value>) {
    collect_keyed_items(node, "musicResponsiveListItemRenderer", found);
}

fn runs_text(value: Option<&Value>) -> String {
    value
        .and_then(|v| v.get("runs"))
        .and_then(Value::as_array)
        .map(|runs| {
            runs.iter()
                .filter_map(|run| run.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("")
        })
        .unwrap_or_default()
}

pub(crate) fn parse_panel_item(item: &Value) -> Option<Track> {
    let video_id = item
        .get("videoId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_owned();
    let title = runs_text(item.get("title")).trim().to_owned();
    if title.is_empty() {
        return None;
    }
    let byline = {
        let long = runs_text(item.get("longBylineText"));
        if long.trim().is_empty() {
            runs_text(item.get("shortBylineText"))
        } else {
            long
        }
    };
    let mut names = Vec::new();
    for part in byline.split('•').map(str::trim).filter(|s| !s.is_empty()) {
        if !is_noise(part) && !is_type_label(part) && parse_duration(part).is_none() {
            names.push(part.to_owned());
        }
    }
    let duration = parse_duration(&runs_text(item.get("lengthText")));
    let thumbnail = item
        .pointer("/thumbnail/thumbnails")
        .and_then(Value::as_array)
        .and_then(|list| list.last())
        .and_then(|value| value.get("url"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    Some(Track {
        video_id,
        title,
        artist: names.first().cloned().unwrap_or_default(),
        album: names.get(1).cloned().unwrap_or_default(),
        duration,
        source: "ytmusic".into(),
        quality: String::new(),
        thumbnail,
        playback_url: None,
    })
}

pub(crate) fn parse_item(item: &Value) -> Option<Track> {
    let columns = item.get("flexColumns")?.as_array()?;
    let title = column_text(columns.first()?).first()?.trim().to_owned();
    if title.is_empty() {
        return None;
    }
    let video_id = find_video_id(item)?;
    let mut names = Vec::new();
    let mut duration = None;
    for column in columns.iter().skip(1) {
        let text = column_text(column).join("");
        for part in text.split('•').map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(seconds) = parse_duration(part) {
                duration = Some(seconds);
            } else if !is_noise(part) && !is_type_label(part) {
                names.push(part.to_owned());
            }
        }
    }
    let thumbnail = item
        .pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails")
        .and_then(Value::as_array)
        .and_then(|list| list.last())
        .and_then(|value| value.get("url"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    Some(Track {
        video_id,
        title,
        artist: names.first().cloned().unwrap_or_default(),
        album: names.get(1).cloned().unwrap_or_default(),
        duration,
        source: "ytmusic".into(),
        quality: String::new(),
        thumbnail,
        playback_url: None,
    })
}

fn column_text(column: &Value) -> Vec<String> {
    column
        .pointer("/musicResponsiveListItemFlexColumnRenderer/text/runs")
        .and_then(Value::as_array)
        .map(|runs| {
            runs.iter()
                .filter_map(|run| run.get("text").and_then(Value::as_str))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn find_video_id(item: &Value) -> Option<String> {
    let paths = [
        "/playlistItemData/videoId",
        "/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint/videoId",
    ];
    for path in paths {
        if let Some(id) = item.pointer(path).and_then(Value::as_str) {
            return Some(id.to_owned());
        }
    }
    let mut result = None;
    find_watch_endpoint(item, &mut result);
    result
}

fn find_watch_endpoint(node: &Value, result: &mut Option<String>) {
    if result.is_some() {
        return;
    }
    match node {
        Value::Object(map) => {
            if let Some(id) = map
                .get("watchEndpoint")
                .and_then(|endpoint| endpoint.get("videoId"))
                .and_then(Value::as_str)
            {
                *result = Some(id.to_owned());
                return;
            }
            for value in map.values() {
                find_watch_endpoint(value, result);
            }
        }
        Value::Array(items) => {
            for value in items {
                find_watch_endpoint(value, result);
            }
        }
        _ => {}
    }
}

fn parse_duration(text: &str) -> Option<u64> {
    let parts: Vec<u64> = text
        .trim()
        .split(':')
        .map(str::parse::<u64>)
        .collect::<Result<_, _>>()
        .ok()?;
    match parts.as_slice() {
        [minutes, seconds] if *seconds < 60 => Some(minutes * 60 + seconds),
        [hours, minutes, seconds] if *minutes < 60 && *seconds < 60 => {
            Some(hours * 3600 + minutes * 60 + seconds)
        }
        _ => None,
    }
}

fn is_noise(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.ends_with(" plays")
        || lower.ends_with(" views")
        || lower.ends_with(" likes")
        || (text.len() == 4 && text.chars().all(|c| c.is_ascii_digit()))
}

fn is_type_label(text: &str) -> bool {
    matches!(
        text.to_ascii_lowercase().as_str(),
        "song" | "video" | "album" | "single" | "ep" | "playlist" | "artist"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item() -> Value {
        json!({
            "flexColumns": [
                {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Die With A Smile"}]}}},
                {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Lady Gaga"}, {"text": " • "}, {"text": "Bruno Mars"}, {"text": " • "}, {"text": "3:45"}]}}}
            ],
            "overlay": {"musicItemThumbnailOverlayRenderer": {"content": {"musicPlayButtonRenderer": {"playNavigationEndpoint": {"watchEndpoint": {"videoId": "song123"}}}}}},
            "thumbnail": {"musicThumbnailRenderer": {"thumbnail": {"thumbnails": [{"url":"https://img.example/cover.jpg"}]}}}
        })
    }

    #[test]
    fn parses_song_metadata_and_thumbnail() {
        let track = parse_item(&item()).unwrap();
        assert_eq!(track.video_id, "song123");
        assert_eq!(track.title, "Die With A Smile");
        assert_eq!(track.artist, "Lady Gaga");
        assert_eq!(track.album, "Bruno Mars");
        assert_eq!(track.duration, Some(225));
        assert_eq!(track.thumbnail, "https://img.example/cover.jpg");
    }

    #[test]
    fn parses_duration() {
        assert_eq!(parse_duration("3:45"), Some(225));
        assert_eq!(parse_duration("1:02:03"), Some(3723));
        assert_eq!(parse_duration("bad"), None);
    }

    #[test]
    fn rejects_empty_query_before_network() {
        assert!(search_songs("  ", 8).is_err());
        assert!(similar_songs("  ", 8).is_err());
    }

    #[test]
    fn parses_radio_panel_track_and_strips_noise() {
        let panel = json!({
            "videoId": "next456",
            "title": {"runs": [{"text": "Just the Way You Are"}]},
            "longBylineText": {"runs": [{"text": "Bruno Mars"}, {"text": " • "}, {"text": "2.2B views"}, {"text": " • "}, {"text": "9.4M likes"}]},
            "lengthText": {"runs": [{"text": "3:57"}]},
            "thumbnail": {"thumbnails": [{"url": "https://img.example/small.jpg"}, {"url": "https://img.example/large.jpg"}]}
        });
        let track = parse_panel_item(&panel).unwrap();
        assert_eq!(track.video_id, "next456");
        assert_eq!(track.title, "Just the Way You Are");
        assert_eq!(track.artist, "Bruno Mars");
        assert_eq!(track.album, "");
        assert_eq!(track.duration, Some(237));
        assert_eq!(track.thumbnail, "https://img.example/large.jpg");
    }
}
