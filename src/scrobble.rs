//! Resonance scrobbling & now-playing client (`/api/v1/users/{name}/nowplaying`, `/listens`).
//! Stores credentials privately (`0600`) and never surfaces API keys or passwords in status/errors.

use crate::private_file;
use crate::track::Track;
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::thread;
use std::time::Duration;
use url::Url;

pub const DEFAULT_BASE_URL: &str = "https://resonance.env.pm";

#[derive(Clone, Debug, Serialize, Deserialize)]
struct ResonanceConfig {
    enabled: bool,
    base_url: String,
    username: String,
    token: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScrobbleStatus {
    pub configured: bool,
    pub enabled: bool,
    pub base_url: String,
    pub username: String,
}

impl Default for ScrobbleStatus {
    fn default() -> Self {
        Self {
            configured: false,
            enabled: false,
            base_url: DEFAULT_BASE_URL.into(),
            username: String::new(),
        }
    }
}

impl ScrobbleStatus {
    pub fn short_label(&self) -> String {
        if !self.configured {
            "off".into()
        } else if self.enabled {
            format!("on (@{})", self.username)
        } else {
            format!("paused (@{})", self.username)
        }
    }
}

fn http_client() -> &'static Client {
    static CLIENT: OnceLock<Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        Client::builder()
            .timeout(Duration::from_secs(6))
            .user_agent(concat!("BitBar/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("HTTP client initialization")
    })
}

pub fn config_path() -> PathBuf {
    crate::platform::config_base_dir()
        .join("bitchord")
        .join("resonance.json")
}

fn load_config_from(path: &Path) -> Option<ResonanceConfig> {
    let bytes = fs::read(path).ok()?;
    let mut cfg: ResonanceConfig = serde_json::from_slice(&bytes).ok()?;
    if cfg.username.trim().is_empty() || cfg.token.trim().is_empty() {
        return None;
    }
    if cfg.base_url.trim().is_empty() {
        cfg.base_url = DEFAULT_BASE_URL.into();
    }
    Some(cfg)
}

fn save_config_to(path: &Path, cfg: &ResonanceConfig) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(cfg)
        .map_err(|_| "could not serialize Resonance configuration".to_owned())?;
    private_file::replace(path, &bytes)
        .map_err(|error| format!("could not save Resonance configuration: {error}"))
}

fn clear_config_at(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!("could not remove Resonance configuration: {err}")),
    }
}

pub fn validate_base_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(DEFAULT_BASE_URL.into());
    }
    let parsed = Url::parse(trimmed).map_err(|_| {
        "Enter a valid Resonance server URL (e.g. https://resonance.env.pm)".to_owned()
    })?;
    if !matches!(parsed.scheme(), "https" | "http") {
        return Err("Resonance server URL must use https:// or http://".into());
    }
    if parsed.host_str().is_none() {
        return Err("Resonance server URL must include a hostname".into());
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err("Resonance server URL must not include a query string or fragment".into());
    }
    let formatted = format!(
        "{}://{}{}{}",
        parsed.scheme(),
        parsed.host_str().unwrap_or_default(),
        parsed.port().map(|p| format!(":{p}")).unwrap_or_default(),
        parsed.path().trim_end_matches('/')
    );
    Ok(formatted)
}

pub fn validate_username(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_start_matches('@');
    if trimmed.is_empty() || trimmed.len() > 128 {
        return Err("Enter a valid Resonance username".into());
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '/' | '?' | '#'))
    {
        return Err("Resonance username contains invalid characters".into());
    }
    Ok(trimmed.to_owned())
}

fn validate_secret(raw: &str, label: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 || trimmed.chars().any(char::is_control) {
        return Err(format!("Enter a valid Resonance {label}"));
    }
    Ok(trimmed.to_owned())
}

pub fn parse_connect_input(raw: &str) -> Result<(String, String), String> {
    let trimmed = raw.trim();
    if let Some((user, token)) = trimmed.split_once(':') {
        return Ok((validate_username(user)?, validate_secret(token, "API key")?));
    }
    let mut parts = trimmed.split_whitespace();
    if let (Some(user), Some(token), None) = (parts.next(), parts.next(), parts.next()) {
        return Ok((validate_username(user)?, validate_secret(token, "API key")?));
    }
    Err("Format: username:api_key (from Resonance Settings -> API Keys)".into())
}

pub fn status() -> ScrobbleStatus {
    status_from(&config_path())
}

fn status_from(path: &Path) -> ScrobbleStatus {
    match load_config_from(path) {
        Some(cfg) => ScrobbleStatus {
            configured: true,
            enabled: cfg.enabled,
            base_url: cfg.base_url,
            username: cfg.username,
        },
        None => ScrobbleStatus::default(),
    }
}

fn problem_detail(body: &str, fallback: &str) -> String {
    if let Ok(json) = serde_json::from_str::<Value>(body) {
        let title = json.get("title").and_then(Value::as_str);
        let detail = json.get("detail").and_then(Value::as_str);
        match (title, detail) {
            (Some(t), Some(d)) if !d.is_empty() && !t.eq_ignore_ascii_case(d) => {
                return format!("{t}: {d}")
            }
            (_, Some(d)) if !d.is_empty() => return d.to_owned(),
            (Some(t), _) if !t.is_empty() => return t.to_owned(),
            _ => {}
        }
    }
    fallback.to_owned()
}

pub fn connect_api_key(
    username: &str,
    api_key: &str,
    base_url_override: Option<&str>,
) -> Result<ScrobbleStatus, String> {
    let path = config_path();
    let base_url = match base_url_override {
        Some(url) => validate_base_url(url)?,
        None => load_config_from(&path)
            .map(|c| c.base_url)
            .unwrap_or_else(|| DEFAULT_BASE_URL.into()),
    };
    let username = validate_username(username)?;
    let token = validate_secret(api_key, "API key")?;
    let username = verify_api_key_at(http_client(), &base_url, &username, &token)?;
    let cfg = ResonanceConfig {
        enabled: true,
        base_url: base_url.clone(),
        username: username.clone(),
        token,
    };
    save_config_to(&path, &cfg)?;
    Ok(ScrobbleStatus {
        configured: true,
        enabled: true,
        base_url,
        username,
    })
}

fn verify_api_key_at(
    client: &Client,
    base_url: &str,
    username: &str,
    token: &str,
) -> Result<String, String> {
    // Check `/profile` rather than `/nowplaying` because Resonance returns 404 on `/nowplaying` when idle.
    let user_check = client
        .get(format!("{base_url}/api/v1/users/{username}/profile"))
        .send()
        .map_err(|_| format!("Could not reach Resonance server at {base_url}"))?;
    let user_status = user_check.status().as_u16();
    let user_body = user_check.text().unwrap_or_default();
    if user_status == 404 {
        return Err(format!("Resonance user '@{username}' was not found"));
    }
    if !(200..=299).contains(&user_status) {
        return Err(problem_detail(
            &user_body,
            &format!("Resonance profile check failed (HTTP {user_status})"),
        ));
    }
    let canonical_username = serde_json::from_str::<Value>(&user_body)
        .ok()
        .and_then(|v| v.get("username").and_then(Value::as_str).map(str::to_owned))
        .and_then(|u| validate_username(&u).ok())
        .unwrap_or_else(|| username.to_owned());

    let auth_check = client
        .get(format!(
            "{base_url}/api/v1/users/{canonical_username}/sessions"
        ))
        .bearer_auth(token)
        .send()
        .map_err(|_| format!("Could not verify Resonance token with {base_url}"))?;
    let status = auth_check.status().as_u16();
    let body = auth_check.text().unwrap_or_default();
    match status {
        200..=299 => Ok(canonical_username),
        401 => Err("Resonance rejected this API key or session token (401 Unauthorized)".into()),
        403 => {
            if body.to_ascii_lowercase().contains("account") {
                Err(format!(
                    "This key does not belong to '@{canonical_username}'"
                ))
            } else {
                // Scrobble-only scoped API keys may receive 403 on `/sessions` while still valid for `/nowplaying` and `/listens`.
                Ok(canonical_username)
            }
        }
        404 => Err(format!(
            "Resonance user '@{canonical_username}' was not found"
        )),
        code => Err(problem_detail(
            &body,
            &format!("Resonance check failed (HTTP {code})"),
        )),
    }
}

pub fn login_password(
    username: &str,
    password: &str,
    base_url_override: Option<&str>,
) -> Result<ScrobbleStatus, String> {
    let path = config_path();
    let base_url = match base_url_override {
        Some(url) => validate_base_url(url)?,
        None => load_config_from(&path)
            .map(|c| c.base_url)
            .unwrap_or_else(|| DEFAULT_BASE_URL.into()),
    };
    let username = validate_username(username)?;
    let password = validate_secret(password, "password")?;
    let cfg = login_password_at(http_client(), &base_url, &username, &password)?;
    save_config_to(&path, &cfg)?;
    Ok(ScrobbleStatus {
        configured: true,
        enabled: cfg.enabled,
        base_url: cfg.base_url,
        username: cfg.username,
    })
}

fn login_password_at(
    client: &Client,
    base_url: &str,
    username: &str,
    password: &str,
) -> Result<ResonanceConfig, String> {
    let resp = client
        .post(format!("{base_url}/api/v1/session/login"))
        .json(&serde_json::json!({
            "username": username,
            "password": password,
        }))
        .send()
        .map_err(|_| format!("Could not reach Resonance server at {base_url}"))?;
    let status = resp.status();
    let text = resp.text().unwrap_or_default();
    if !status.is_success() {
        return Err(problem_detail(
            &text,
            &format!("Resonance login failed (HTTP {})", status.as_u16()),
        ));
    }
    let json: Value = serde_json::from_str(&text)
        .map_err(|_| "Resonance login returned an unexpected response".to_owned())?;
    let token = json
        .get("session_key")
        .or_else(|| json.get("key"))
        .or_else(|| json.get("token"))
        .or_else(|| json.get("api_key"))
        .or_else(|| {
            json.get("session")
                .and_then(|s| s.get("key").or_else(|| s.get("token")))
        })
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "Resonance login did not include a session key".to_owned())?;
    let resolved_user = json
        .get("user")
        .and_then(|u| u.get("username"))
        .or_else(|| json.get("username"))
        .and_then(Value::as_str)
        .and_then(|u| validate_username(u).ok())
        .unwrap_or_else(|| username.to_owned());
    Ok(ResonanceConfig {
        enabled: true,
        base_url: base_url.to_owned(),
        username: resolved_user,
        token: token.to_owned(),
    })
}

pub fn set_base_url(base_url: &str) -> Result<ScrobbleStatus, String> {
    let validated = validate_base_url(base_url)?;
    let path = config_path();
    let Some(mut cfg) = load_config_from(&path) else {
        return Err(
            "Connect your Resonance account first (`bitbar scrobble connect <user> <key>`)".into(),
        );
    };
    cfg.base_url = validated.clone();
    save_config_to(&path, &cfg)?;
    Ok(ScrobbleStatus {
        configured: true,
        enabled: cfg.enabled,
        base_url: validated,
        username: cfg.username,
    })
}

pub fn set_enabled(mode: &str) -> Result<ScrobbleStatus, String> {
    let path = config_path();
    let Some(mut cfg) = load_config_from(&path) else {
        return Err("Resonance is not connected yet".into());
    };
    let next = match mode.trim().to_ascii_lowercase().as_str() {
        "on" | "true" | "1" => true,
        "off" | "false" | "0" => false,
        "toggle" | "" => !cfg.enabled,
        _ => return Err("Use on, off, or toggle".into()),
    };
    cfg.enabled = next;
    save_config_to(&path, &cfg)?;
    Ok(ScrobbleStatus {
        configured: true,
        enabled: cfg.enabled,
        base_url: cfg.base_url,
        username: cfg.username,
    })
}

pub fn disconnect() -> Result<(), String> {
    clear_config_at(&config_path())
}

pub fn scrobble_threshold_secs(duration_secs: f64) -> Option<f64> {
    if duration_secs > 0.0 && duration_secs < 15.0 {
        return None;
    }
    if duration_secs >= 30.0 {
        Some((duration_secs * 0.5).clamp(15.0, 240.0))
    } else if duration_secs >= 15.0 {
        Some(duration_secs * 0.5)
    } else {
        Some(60.0)
    }
}

pub fn now_playing_payload(track: &Track, duration_secs: f64) -> Value {
    let artist = if track.artist.trim().is_empty() {
        "Unknown Artist"
    } else {
        track.artist.trim()
    };
    let mut map = Map::new();
    map.insert("artist".into(), Value::String(artist.to_owned()));
    map.insert("track".into(), Value::String(track.title.trim().to_owned()));
    if !track.album.trim().is_empty() {
        map.insert("album".into(), Value::String(track.album.trim().to_owned()));
    }
    let expires_in = if duration_secs >= 60.0 {
        (duration_secs.round() as i64).clamp(60, 3600)
    } else {
        180
    };
    map.insert("expires_in".into(), Value::Number(expires_in.into()));
    Value::Object(map)
}

pub fn listen_payload(track: &Track, duration_secs: f64) -> Value {
    let artist = if track.artist.trim().is_empty() {
        "Unknown Artist"
    } else {
        track.artist.trim()
    };
    let mut map = Map::new();
    map.insert("artist".into(), Value::String(artist.to_owned()));
    map.insert("track".into(), Value::String(track.title.trim().to_owned()));
    if !track.album.trim().is_empty() {
        map.insert("album".into(), Value::String(track.album.trim().to_owned()));
    }
    let effective_dur = if duration_secs > 0.0 {
        duration_secs
    } else {
        track.duration.unwrap_or(0) as f64
    };
    if effective_dur >= 1.0 {
        let ms = (effective_dur * 1000.0).round() as i64;
        map.insert("duration_ms".into(), Value::Number(ms.into()));
    }
    Value::Object(map)
}

fn post_now_playing_with_config(
    client: &Client,
    cfg: &ResonanceConfig,
    track: &Track,
    duration_secs: f64,
) -> Result<(), String> {
    if !cfg.enabled || track.title.trim().is_empty() {
        return Ok(());
    }
    let payload = now_playing_payload(track, duration_secs);
    let url = format!("{}/api/v1/users/{}/nowplaying", cfg.base_url, cfg.username);
    let resp = client
        .post(url)
        .bearer_auth(&cfg.token)
        .json(&payload)
        .send()
        .map_err(|_| "Resonance now-playing request failed".to_owned())?;
    if resp.status().is_success() {
        Ok(())
    } else {
        Err(format!(
            "Resonance now-playing HTTP {}",
            resp.status().as_u16()
        ))
    }
}

fn post_listen_with_config(
    client: &Client,
    cfg: &ResonanceConfig,
    track: &Track,
    duration_secs: f64,
) -> Result<(), String> {
    if !cfg.enabled || track.title.trim().is_empty() {
        return Ok(());
    }
    let payload = listen_payload(track, duration_secs);
    let url = format!("{}/api/v1/users/{}/listens", cfg.base_url, cfg.username);
    let resp = client
        .post(url)
        .bearer_auth(&cfg.token)
        .json(&payload)
        .send()
        .map_err(|_| "Resonance listen request failed".to_owned())?;
    if resp.status().is_success() {
        Ok(())
    } else {
        Err(format!("Resonance listen HTTP {}", resp.status().as_u16()))
    }
}

pub fn notify_now_playing_async(track: Track, duration_secs: f64) {
    if cfg!(test) || track.title.trim().is_empty() {
        return;
    }
    let Some(cfg) = load_config_from(&config_path()).filter(|c| c.enabled) else {
        return;
    };
    thread::spawn(move || {
        let _ = post_now_playing_with_config(http_client(), &cfg, &track, duration_secs);
    });
}

pub fn submit_listen_async(track: Track, duration_secs: f64) {
    if cfg!(test) || track.title.trim().is_empty() {
        return;
    }
    let Some(cfg) = load_config_from(&config_path()).filter(|c| c.enabled) else {
        return;
    };
    thread::spawn(move || {
        let _ = post_listen_with_config(http_client(), &cfg, &track, duration_secs);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    fn sample_track() -> Track {
        Track {
            video_id: "vid123".into(),
            title: "Night Drive".into(),
            artist: "Aster".into(),
            album: "Midnight EP".into(),
            duration: Some(210),
            source: "ytmusic".into(),
            quality: String::new(),
            thumbnail: String::new(),
            playback_url: None,
        }
    }

    #[test]
    fn resonance_payloads_and_thresholds_follow_spec() {
        let track = sample_track();
        let np = now_playing_payload(&track, 210.0);
        assert_eq!(np["artist"], "Aster");
        assert_eq!(np["track"], "Night Drive");
        assert_eq!(np["album"], "Midnight EP");
        assert_eq!(np["expires_in"], 210);

        let listen = listen_payload(&track, 210.0);
        assert_eq!(listen["artist"], "Aster");
        assert_eq!(listen["track"], "Night Drive");
        assert_eq!(listen["album"], "Midnight EP");
        assert_eq!(listen["duration_ms"], 210_000);

        assert_eq!(scrobble_threshold_secs(10.0), None);
        assert_eq!(scrobble_threshold_secs(24.0), Some(12.0));
        assert_eq!(scrobble_threshold_secs(200.0), Some(100.0));
        assert_eq!(scrobble_threshold_secs(900.0), Some(240.0));
        assert_eq!(scrobble_threshold_secs(0.0), Some(60.0));
    }

    #[test]
    fn url_username_and_connect_input_are_validated() {
        assert_eq!(
            validate_base_url("https://resonance.env.pm/").unwrap(),
            "https://resonance.env.pm"
        );
        assert_eq!(validate_base_url("").unwrap(), "https://resonance.env.pm");
        assert!(validate_base_url("ftp://resonance.env.pm").is_err());
        assert_eq!(validate_username("@anuj").unwrap(), "anuj");
        assert!(validate_username("bad/user").is_err());
        assert_eq!(
            parse_connect_input("anuj:rsk_secret_token").unwrap(),
            ("anuj".into(), "rsk_secret_token".into())
        );
    }

    #[test]
    fn private_config_redacts_secret_and_posts_to_local_mock_resonance() {
        let temp_dir =
            std::env::temp_dir().join(format!("bitbar-resonance-test-{}", std::process::id()));
        let _ = fs::create_dir_all(&temp_dir);
        let cfg_path = temp_dir.join("resonance.json");

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = thread::spawn(move || {
            let mut requests = Vec::new();
            for code in [200, 201] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap();
                requests.push(String::from_utf8_lossy(&buf[..n]).into_owned());
                let resp = format!("HTTP/1.1 {code} OK\r\nContent-Length: 2\r\n\r\n{{}}");
                stream.write_all(resp.as_bytes()).unwrap();
            }
            requests
        });

        let cfg = ResonanceConfig {
            enabled: true,
            base_url: format!("http://{addr}"),
            username: "anuj".into(),
            token: "secret-api-key-999".into(),
        };
        save_config_to(&cfg_path, &cfg).unwrap();
        #[cfg(unix)]
        {
            let mode = fs::metadata(&cfg_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        let st = status_from(&cfg_path);
        assert!(st.configured);
        assert!(st.enabled);
        assert_eq!(st.username, "anuj");
        assert_eq!(st.short_label(), "on (@anuj)");

        let track = sample_track();
        let client = http_client();
        post_now_playing_with_config(client, &cfg, &track, 210.0).unwrap();
        post_listen_with_config(client, &cfg, &track, 210.0).unwrap();

        let recorded = handle.join().unwrap();
        assert!(recorded[0].contains("POST /api/v1/users/anuj/nowplaying HTTP/1.1"));
        assert!(recorded[0]
            .to_ascii_lowercase()
            .contains("authorization: bearer secret-api-key-999"));
        assert!(recorded[1].contains("POST /api/v1/users/anuj/listens HTTP/1.1"));
        assert!(recorded[1].contains("\"duration_ms\":210000"));

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn verify_api_key_uses_profile_and_handles_auth_outcomes() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = thread::spawn(move || {
            for _ in 0..7 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap();
                let req = String::from_utf8_lossy(&buf[..n]).into_owned();
                let first_line = req.lines().next().unwrap_or("");
                let path = first_line.split_whitespace().nth(1).unwrap_or("");
                let lower = req.to_ascii_lowercase();
                let (status, body) = match path {
                    "/api/v1/users/aizen07/profile" | "/api/v1/users/Aizen07/profile" => (
                        "200 OK",
                        r#"{"username":"Aizen07","display_name":"Aizen"}"#.to_owned(),
                    ),
                    "/api/v1/users/missing/profile" => (
                        "404 Not Found",
                        r#"{"detail":"not found","status":404}"#.to_owned(),
                    ),
                    "/api/v1/users/Aizen07/sessions" => {
                        if lower.contains("authorization: bearer rk_good") {
                            ("200 OK", "[]".to_owned())
                        } else if lower.contains("authorization: bearer rk_scoped") {
                            ("403 Forbidden", r#"{"detail":"missing scope"}"#.to_owned())
                        } else {
                            (
                                "401 Unauthorized",
                                r#"{"detail":"invalid token"}"#.to_owned(),
                            )
                        }
                    }
                    _ => ("404 Not Found", r#"{"detail":"not found"}"#.to_owned()),
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(resp.as_bytes()).unwrap();
            }
        });

        let client = http_client();
        let base_url = format!("http://{addr}");

        // Canonicalizes username casing from /profile even when /nowplaying would have been 404.
        assert_eq!(
            verify_api_key_at(client, &base_url, "aizen07", "rk_good").unwrap(),
            "Aizen07"
        );
        // Scoped API keys that get 403 (non-account mismatch) on /sessions still verify.
        assert_eq!(
            verify_api_key_at(client, &base_url, "Aizen07", "rk_scoped").unwrap(),
            "Aizen07"
        );
        // Invalid keys fail cleanly.
        assert!(verify_api_key_at(client, &base_url, "Aizen07", "rk_bad").is_err());
        // Truly missing users fail on /profile.
        let missing_err = verify_api_key_at(client, &base_url, "missing", "rk_good").unwrap_err();
        assert!(missing_err.contains("was not found"), "{missing_err}");

        handle.join().unwrap();
    }
}
