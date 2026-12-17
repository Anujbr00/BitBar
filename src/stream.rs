//! Resolve a YouTube Music song: native InnerTube player clients first,
//! then yt-dlp with JavaScript runtimes. Native URLs are downloaded to a private runtime file so
//! Symphonia/CPAL can decode them without relying on MPV's optional ytdl hook.

use reqwest::blocking::Client;
use serde_json::{json, Value};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use url::Url;

use crate::timing::{self, PlayTiming, SOURCE_YTDLP};
use crate::track::Track;

const YOUTUBE_PLAYER: &str = "https://www.youtube.com/youtubei/v1/player?prettyPrint=false";
const YOUTUBE_VISITOR_EP: &str = "https://www.youtube.com/youtubei/v1/visitor_id?prettyPrint=false";
const USER_AGENT_VISIONOS: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15";
const USER_AGENT_ANDROID_VR: &str =
    "com.google.android.apps.youtube.vr.pico/1.73.21 (Linux; U; Android 10; A8110 Build/QKQ1) gzip";

static VISITOR_DATA: std::sync::OnceLock<std::sync::Mutex<Option<String>>> =
    std::sync::OnceLock::new();

pub fn remember_visitor_data(visitor: &str) {
    let trimmed = visitor.trim();
    if trimmed.is_empty() || trimmed.len() > 512 || trimmed.bytes().any(|b| b.is_ascii_control()) {
        return;
    }
    let cache = VISITOR_DATA.get_or_init(|| std::sync::Mutex::new(None));
    if let Ok(mut guard) = cache.lock() {
        *guard = Some(trimmed.to_owned());
    }
}

fn cached_visitor_data() -> Option<String> {
    let cache = VISITOR_DATA.get_or_init(|| std::sync::Mutex::new(None));
    cache.lock().ok().and_then(|guard| guard.clone())
}

fn fetch_visitor_data(client: &Client) -> Option<String> {
    if let Some(cached) = cached_visitor_data() {
        return Some(cached);
    }
    let body = json!({
        "context": {
            "client": {
                "clientName": "WEB",
                "clientVersion": "2.20250101.00.00"
            }
        }
    });
    let response = client
        .post(YOUTUBE_VISITOR_EP)
        .header("Content-Type", "application/json")
        .json(&body)
        .send()
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let json: Value = response.json().ok()?;
    let visitor = json
        .pointer("/responseContext/visitorData")
        .and_then(Value::as_str)?;
    remember_visitor_data(visitor);
    Some(visitor.to_owned())
}

#[derive(Clone, Copy)]
struct PlayerProfile {
    name: &'static str,
    version: &'static str,
    client_id: &'static str,
    user_agent: &'static str,
    os_name: &'static str,
    os_version: &'static str,
    make: &'static str,
    model: &'static str,
    sdk: u32,
}

const NATIVE_PROFILES: &[PlayerProfile] = &[
    PlayerProfile {
        name: "VISIONOS",
        version: "1.02",
        client_id: "101",
        user_agent: USER_AGENT_VISIONOS,
        os_name: "visionOS",
        os_version: "26.5.23O471",
        make: "Apple",
        model: "RealityDevice17,1",
        sdk: 0,
    },
    PlayerProfile {
        name: "ANDROID_VR",
        version: "1.73.21",
        client_id: "28",
        user_agent: USER_AGENT_ANDROID_VR,
        os_name: "Android",
        os_version: "10",
        make: "Pico",
        model: "A8110",
        sdk: 29,
    },
];

#[derive(Clone, Debug)]
struct ResolvedStream {
    profile_name: &'static str,
    url: String,
    user_agent: String,
    origin: String,
    referer: String,
    visitor: Option<String>,
}

fn stream_client() -> Result<&'static Client, String> {
    static CLIENT: std::sync::OnceLock<Result<Client, String>> = std::sync::OnceLock::new();
    CLIENT
        .get_or_init(|| {
            crate::tls::ensure_ring_provider();
            Client::builder()
                .timeout(Duration::from_secs(120))
                .build()
                .map_err(|_| "could not initialize the stream client".to_owned())
        })
        .as_ref()
        .map_err(Clone::clone)
}

fn resolver_client() -> Result<&'static Client, String> {
    static CLIENT: std::sync::OnceLock<Result<Client, String>> = std::sync::OnceLock::new();
    CLIENT
        .get_or_init(|| {
            crate::tls::ensure_ring_provider();
            Client::builder()
                .timeout(Duration::from_secs(20))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .map_err(|_| "could not initialize the YouTube player client".to_owned())
        })
        .as_ref()
        .map_err(Clone::clone)
}

fn resolve_stream_native(
    resolver: &Client,
    video_id: &str,
    quality: &str,
) -> Option<ResolvedStream> {
    let visitor = fetch_visitor_data(resolver);
    // Try unauthenticated with visitor data first (VISIONOS -> ANDROID_VR).
    for profile in NATIVE_PROFILES {
        if let Ok(Some(stream)) = resolve_native_at(
            resolver,
            YOUTUBE_PLAYER,
            video_id,
            profile,
            quality,
            visitor.as_deref(),
            None,
        ) {
            return Some(stream);
        }
    }
    // Optional cookie fallback only when unauthenticated native resolution fails.
    if let Some(cookie) = crate::auth::cookie_header() {
        for profile in NATIVE_PROFILES {
            if let Ok(Some(stream)) = resolve_native_at(
                resolver,
                YOUTUBE_PLAYER,
                video_id,
                profile,
                quality,
                visitor.as_deref(),
                Some(&cookie),
            ) {
                return Some(stream);
            }
        }
    }
    None
}

pub fn download_track(track: &Track, directory: &Path) -> Result<PathBuf, String> {
    download_track_timed(track, directory, None)
}

pub fn download_track_timed(
    track: &Track,
    directory: &Path,
    timing: Option<&std::sync::Arc<PlayTiming>>,
) -> Result<PathBuf, String> {
    validate_video_id(&track.video_id)?;
    prepare_directory(directory)?;
    let client = stream_client()?;
    let resolver = resolver_client()?;
    let watch = format!("https://music.youtube.com/watch?v={}", track.video_id);
    let quality = crate::settings::Settings::load().quality;
    if let Some(stream) = resolve_stream_native(resolver, &track.video_id, &quality) {
        if let Some(t) = timing {
            t.mark_resolved(timing::source_from_profile(stream.profile_name));
        }
        if let Ok(path) = download_native(
            client,
            &stream,
            directory,
            &track.video_id,
            timing.map(|t| t.as_ref()),
        ) {
            return Ok(path);
        }
    }
    let path = download_ytdlp(&watch, directory, &track.video_id, &quality)?;
    if let Some(t) = timing {
        t.mark_resolved(SOURCE_YTDLP);
        t.mark_first_byte();
    }
    Ok(path)
}

pub fn download_addon_url(
    raw_url: &str,
    directory: &Path,
    identity: &str,
) -> Result<PathBuf, String> {
    download_addon_url_timed(raw_url, directory, identity, None)
}

pub fn download_addon_url_timed(
    raw_url: &str,
    directory: &Path,
    identity: &str,
    timing: Option<&std::sync::Arc<PlayTiming>>,
) -> Result<PathBuf, String> {
    let url =
        Url::parse(raw_url).map_err(|_| "add-on returned an invalid stream URL".to_owned())?;
    if !matches!(url.scheme(), "http" | "https") || url.username() != "" || url.password().is_some()
    {
        return Err("add-on returned an unsupported stream URL".into());
    }
    let path = url.path().to_ascii_lowercase();
    if path.ends_with(".mpd") || path.ends_with(".m3u8") {
        return Err("manifest streams are handed directly to the MPV fallback".into());
    }
    prepare_directory(directory)?;
    let client = stream_client()?;
    let mut response = client
        .get(url)
        .header("Accept", "*/*")
        .header(
            "User-Agent",
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/131.0 Safari/537.36",
        )
        .send()
        .map_err(|_| "could not download the configured add-on stream".to_owned())?;
    if !response.status().is_success() {
        return Err(format!(
            "add-on stream returned HTTP {}",
            response.status().as_u16()
        ));
    }
    const MAX_STREAM_BYTES: u64 = 256 * 1024 * 1024;
    if response
        .content_length()
        .is_some_and(|size| size > MAX_STREAM_BYTES)
    {
        return Err("add-on stream is larger than the native playback limit".into());
    }
    let output = unique_output_path(directory, identity, "addon");
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&output)
        .map_err(|_| "could not create the temporary add-on audio file".to_owned())?;
    crate::platform::set_private_file_permissions(&output)
        .map_err(|_| "could not secure the temporary add-on audio file".to_owned())?;
    let mut total = 0_u64;
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let count = response
            .read(&mut buffer)
            .map_err(|_| "could not read the add-on stream".to_owned())?;
        if count == 0 {
            break;
        }
        if total == 0 {
            if let Some(t) = timing {
                t.mark_first_byte();
            }
        }
        total += count as u64;
        if total > MAX_STREAM_BYTES {
            drop(file);
            let _ = fs::remove_file(&output);
            return Err("add-on stream is larger than the native playback limit".into());
        }
        file.write_all(&buffer[..count])
            .map_err(|_| "could not save the add-on stream".to_owned())?;
    }
    file.flush()
        .map_err(|_| "could not finish the add-on stream file".to_owned())?;
    Ok(output)
}

fn prepare_directory(directory: &Path) -> Result<(), String> {
    crate::platform::create_private_dir(directory)
        .map_err(|_| "could not secure the private audio directory".to_owned())
}

fn validate_video_id(id: &str) -> Result<(), String> {
    if id.is_empty()
        || id.len() > 128
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err("YouTube Music returned an invalid video identity".into());
    }
    Ok(())
}

fn resolve_native_at(
    client: &Client,
    endpoint: &str,
    video: &str,
    profile: &PlayerProfile,
    quality: &str,
    visitor_in: Option<&str>,
    cookie: Option<&reqwest::header::HeaderValue>,
) -> Result<Option<ResolvedStream>, String> {
    let mut client_context = json!({
        "clientName": profile.name,
        "clientVersion": profile.version,
        "userAgent": profile.user_agent,
        "hl": "en",
        "gl": "US",
        "osName": profile.os_name,
        "osVersion": profile.os_version,
        "deviceMake": profile.make,
        "deviceModel": profile.model,
        "androidSdkVersion": if profile.sdk == 0 { Value::Null } else { json!(profile.sdk) }
    });
    if let Some(v) = visitor_in {
        client_context["visitorData"] = Value::String(v.to_owned());
    }
    let body = json!({
        "context": { "client": client_context, "user": {} },
        "videoId": video,
        "contentCheckOk": true,
        "racyCheckOk": true
    });
    let mut req = client
        .post(endpoint)
        .header("Content-Type", "application/json")
        .header("User-Agent", profile.user_agent)
        .header("Origin", "https://www.youtube.com")
        .header("Referer", "https://www.youtube.com/")
        .header("X-YouTube-Client-Name", profile.client_id)
        .header("X-YouTube-Client-Version", profile.version);
    if let Some(v) = visitor_in {
        req = req.header("X-Goog-Visitor-Id", v);
    }
    if let Some(cookie) = cookie {
        req = req.header("Cookie", cookie.clone());
    }
    let response = req
        .json(&body)
        .send()
        .map_err(|_| format!("{} InnerTube request failed", profile.name))?;
    if !response.status().is_success() {
        return Ok(None);
    }
    let json: Value = response
        .json()
        .map_err(|_| "YouTube Player response was invalid JSON".to_owned())?;
    let visitor_out = json
        .pointer("/responseContext/visitorData")
        .and_then(Value::as_str)
        .map(str::to_owned);
    if let Some(ref v) = visitor_out {
        remember_visitor_data(v);
    }
    if json
        .pointer("/playabilityStatus/status")
        .and_then(Value::as_str)
        != Some("OK")
    {
        return Ok(None);
    }
    let Some(url) = choose_audio_url(&json, quality) else {
        return Ok(None);
    };
    let parsed =
        Url::parse(&url).map_err(|_| "YouTube Player returned an invalid stream URL".to_owned())?;
    if parsed.scheme() != "https"
        || parsed.host_str().is_none()
        || parsed.username() != ""
        || parsed.password().is_some()
    {
        return Ok(None);
    }
    Ok(Some(ResolvedStream {
        profile_name: profile.name,
        url,
        user_agent: profile.user_agent.to_owned(),
        origin: "https://www.youtube.com".into(),
        referer: "https://www.youtube.com/".into(),
        visitor: visitor_out.or_else(|| visitor_in.map(str::to_owned)),
    }))
}

fn choose_audio_url(response: &Value, quality: &str) -> Option<String> {
    let streaming = response.get("streamingData")?;
    let rank = |format: &Value| -> u64 {
        let itag = format.get("itag").and_then(Value::as_u64).unwrap_or(0);
        // Prefer AAC/MP4 formats that Symphonia can decode natively; Opus remains a fallback.
        match itag {
            140 => 4,
            139 => 3,
            774 => 2,
            251 => 1,
            _ => 0,
        }
    };
    let bitrate = |format: &Value| -> u64 {
        format
            .get("averageBitrate")
            .or_else(|| format.get("bitrate"))
            .and_then(Value::as_u64)
            .unwrap_or(0)
    };
    let mut formats: Vec<&Value> = streaming
        .get("adaptiveFormats")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .chain(
            streaming
                .get("formats")
                .and_then(Value::as_array)
                .into_iter()
                .flatten(),
        )
        .filter(|format| {
            format
                .get("mimeType")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .starts_with("audio/")
        })
        .filter(|format| format.get("url").and_then(Value::as_str).is_some())
        .collect();
    match quality {
        "high" => formats.sort_by(|a, b| bitrate(a).cmp(&bitrate(b)).then(rank(a).cmp(&rank(b)))),
        "low" => formats.sort_by(|a, b| bitrate(b).cmp(&bitrate(a)).then(rank(a).cmp(&rank(b)))),
        _ => formats.sort_by(|a, b| rank(a).cmp(&rank(b)).then(bitrate(a).cmp(&bitrate(b)))),
    }
    formats
        .last()
        .and_then(|format| format.get("url").and_then(Value::as_str).map(str::to_owned))
}

fn download_native(
    client: &Client,
    stream: &ResolvedStream,
    directory: &Path,
    video: &str,
    timing: Option<&PlayTiming>,
) -> Result<PathBuf, String> {
    let mut request = client
        .get(&stream.url)
        .header("User-Agent", &stream.user_agent)
        .header("Origin", &stream.origin)
        .header("Referer", &stream.referer);
    if let Some(visitor) = &stream.visitor {
        request = request.header("X-Goog-Visitor-Id", visitor);
    }
    let mut response = request
        .send()
        .map_err(|_| "could not fetch the resolved audio stream".to_owned())?;
    if !response.status().is_success() {
        return Err(format!(
            "resolved audio stream returned HTTP {}",
            response.status().as_u16()
        ));
    }
    let expected_len = response.content_length();
    let path = unique_output_path(directory, video, "native");
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|_| "could not create the temporary audio file".to_owned())?;
    let mut written = 0_u64;
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let count = match response.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => n,
            Err(_) => {
                drop(file);
                let _ = fs::remove_file(&path);
                return Err("could not save the resolved audio stream".into());
            }
        };
        if written == 0 {
            if let Some(t) = timing {
                t.mark_first_byte();
            }
        }
        written += count as u64;
        if file.write_all(&buffer[..count]).is_err() {
            drop(file);
            let _ = fs::remove_file(&path);
            return Err("could not save the resolved audio stream".into());
        }
    }
    if expected_len.is_some_and(|len| written < len) {
        let _ = fs::remove_file(&path);
        return Err("resolved audio stream was truncated".into());
    }
    file.flush()
        .map_err(|_| "could not finish the temporary audio file".to_owned())?;
    crate::platform::set_private_file_permissions(&path)
        .map_err(|_| "could not secure the temporary audio file".to_owned())?;
    Ok(path)
}

fn download_ytdlp(
    watch_url: &str,
    directory: &Path,
    video: &str,
    quality: &str,
) -> Result<PathBuf, String> {
    let format = match quality {
        "high" => "bestaudio/best",
        "low" => "worstaudio/worst",
        _ => "bestaudio[ext=m4a]/bestaudio[acodec^=mp4a]/bestaudio/best",
    };
    let prefix = file_key(video, "ytdlp");
    let template = directory.join(format!("{prefix}.%(ext)s"));
    let cache_dir = directory.join(".ytdlp-cache");
    let _ = crate::platform::create_private_dir(&cache_dir);
    let mut cmd = Command::new("yt-dlp");
    crate::platform::configure_no_window(&mut cmd);
    let output = cmd
        .args([
            "--no-config",
            "--no-playlist",
            "--no-warnings",
            "--quiet",
            "--no-progress",
            "--socket-timeout",
            "20",
            "--retries",
            "1",
            "--fragment-retries",
            "1",
            "--concurrent-fragments",
            "8",
            "--extractor-args",
            "youtube:player_client=visionos,default",
            "--js-runtimes",
            "deno,quickjs,node",
            "--cache-dir",
        ])
        .arg(&cache_dir)
        .args(["-f", format, "--output"])
        .arg(template)
        .args(["--print", "after_move:filepath"])
        .arg(watch_url)
        .output()
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                "yt-dlp is not installed; install it to play YouTube Music tracks".to_owned()
            } else {
                "could not start yt-dlp".to_owned()
            }
        })?;
    if !output.status.success() {
        cleanup_prefix(directory, &prefix);
        return Err(format!(
            "yt-dlp could not download the audio (exit {})",
            output.status.code().unwrap_or(1)
        ));
    }
    let reported = String::from_utf8_lossy(&output.stdout);
    if let Some(path) = reported
        .lines()
        .map(str::trim)
        .map(PathBuf::from)
        .find(|path| path.is_file())
    {
        crate::platform::set_private_file_permissions(&path)
            .map_err(|_| "could not secure the temporary audio file".to_owned())?;
        return Ok(path);
    }
    let found = fs::read_dir(directory).ok().and_then(|entries| {
        entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .find(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with(&prefix))
            })
    });
    found.ok_or_else(|| {
        cleanup_prefix(directory, &prefix);
        "yt-dlp completed but created no audio file".into()
    })
}

fn unique_output_path(directory: &Path, video: &str, source: &str) -> PathBuf {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    directory.join(format!("{}-{nonce}.audio", file_key(video, source)))
}

fn file_key(video: &str, source: &str) -> String {
    let safe: String = video
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
                ch
            } else {
                '_'
            }
        })
        .collect();
    format!(
        "stream-{source}-{}",
        if safe.is_empty() { "track" } else { &safe }
    )
}

fn cleanup_prefix(directory: &Path, prefix: &str) {
    if let Ok(entries) = fs::read_dir(directory) {
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy().starts_with(prefix) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_ranked_direct_audio_url_and_ignores_cipher_without_decoder() {
        let response = json!({"streamingData":{"adaptiveFormats":[
            {"itag":140,"mimeType":"audio/mp4","url":"https://media.example/aac"},
            {"itag":251,"mimeType":"audio/webm; codecs=\"opus\"","url":"https://media.example/opus"},
            {"itag":251,"mimeType":"audio/webm; codecs=\"opus\"","signatureCipher":"s=secret"}
        ]}});
        assert_eq!(
            choose_audio_url(&response, "auto").as_deref(),
            Some("https://media.example/aac")
        );
        assert_eq!(
            choose_audio_url(&response, "high").as_deref(),
            Some("https://media.example/aac")
        );
    }

    #[test]
    fn quality_mode_selects_high_or_low_bitrate() {
        let response = json!({"streamingData":{"adaptiveFormats":[
            {"itag":140,"mimeType":"audio/mp4","url":"https://media.example/aac-128","bitrate":128000},
            {"itag":251,"mimeType":"audio/webm; codecs=\"opus\"","url":"https://media.example/opus-160","bitrate":160000},
            {"itag":139,"mimeType":"audio/mp4","url":"https://media.example/aac-48","bitrate":48000}
        ]}});
        assert_eq!(
            choose_audio_url(&response, "high").as_deref(),
            Some("https://media.example/opus-160")
        );
        assert_eq!(
            choose_audio_url(&response, "low").as_deref(),
            Some("https://media.example/aac-48")
        );
        assert_eq!(
            choose_audio_url(&response, "auto").as_deref(),
            Some("https://media.example/aac-128")
        );
    }

    #[test]
    fn stream_filenames_do_not_include_paths_or_query_text() {
        assert_eq!(file_key("a/b?secret", "test"), "stream-test-a_b_secret");
    }

    #[test]
    fn unauthenticated_native_resolver_uses_visitor_data_without_cookie() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0_u8; 4096];
            let n = stream.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).into_owned();
            let resp_body = serde_json::json!({
                "playabilityStatus": { "status": "OK" },
                "responseContext": { "visitorData": "vis-out-123" },
                "streamingData": {
                    "adaptiveFormats": [
                        { "itag": 140, "mimeType": "audio/mp4", "url": "https://media.example/audio.m4a" }
                    ]
                }
            })
            .to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{resp_body}",
                resp_body.len()
            );
            stream.write_all(resp.as_bytes()).unwrap();
            req
        });

        let client = Client::builder()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap();
        let endpoint = format!("http://{addr}/youtubei/v1/player");
        let resolved = resolve_native_at(
            &client,
            &endpoint,
            "LfgNorryffc",
            &NATIVE_PROFILES[0],
            "auto",
            Some("vis-in-999"),
            None,
        )
        .unwrap()
        .unwrap();

        let captured = handle.join().unwrap();
        let lower = captured.to_ascii_lowercase();
        assert!(lower.contains("x-goog-visitor-id: vis-in-999"));
        assert!(!lower.contains("\ncookie:") && !lower.contains("\r\ncookie:"));
        assert!(captured.contains("\"visitorData\":\"vis-in-999\""));
        assert_eq!(resolved.profile_name, "VISIONOS");
        assert_eq!(resolved.visitor.as_deref(), Some("vis-out-123"));
    }

    #[test]
    #[ignore = "hits live YouTube Music search and player endpoints"]
    fn live_search_resolves_audio_url() {
        let tracks = crate::search::search_songs("Kavinsky Nightcall", 5).expect("live search");
        assert!(!tracks.is_empty(), "search returned no tracks");
        let resolver = resolver_client().expect("resolver client");
        let resolved = resolve_stream_native(resolver, &tracks[0].video_id, "auto")
            .expect("native resolver returned no stream");
        assert!(resolved.url.starts_with("https://"));
    }
}
