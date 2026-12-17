//! GitHub release checker and verified self-updater for BitBar.

use crate::private_file;
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{mpsc::Sender, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const DEFAULT_REPO: &str = "Anujbr00/BitBar";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub tag: String,
    pub version: String,
}

#[derive(Clone, Debug)]
pub enum UpdateProgress {
    Stage(String),
    Download {
        downloaded: u64,
        total: Option<u64>,
    },
    ReadyToRestart {
        info: ReleaseInfo,
        exe_path: PathBuf,
    },
    UpToDate(String),
    Failed(String),
}

#[derive(Serialize, Deserialize)]
struct CachedCheck {
    tag: String,
    checked_at: u64,
}

#[derive(Deserialize)]
struct TagResponse {
    tag_name: String,
}

pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

pub fn repo() -> String {
    std::env::var("BITBAR_REPO")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_REPO.to_owned())
}

pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    if trimmed.is_empty() || trimmed.contains('-') {
        return None;
    }
    let mut parts = trimmed.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    match (parse_semver(candidate), parse_semver(current)) {
        (Some(cand), Some(cur)) => cand > cur,
        _ => false,
    }
}

fn format_release(tag: &str) -> Option<ReleaseInfo> {
    let (maj, min, pat) = parse_semver(tag)?;
    let clean_ver = format!("{maj}.{min}.{pat}");
    let norm_tag = format!("v{clean_ver}");
    Some(ReleaseInfo {
        tag: norm_tag,
        version: clean_ver,
    })
}

fn cache_path() -> Option<PathBuf> {
    crate::platform::cache_base_dir()
        .map(|base| base.join("bitchord-spotlight").join("update-check.json"))
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Returns a previously discovered newer release if one was cached recently.
pub fn cached_update() -> Option<ReleaseInfo> {
    let path = cache_path()?;
    let text = fs::read_to_string(path).ok()?;
    let cached: CachedCheck = serde_json::from_str(&text).ok()?;
    if !is_newer(&cached.tag, current_version()) {
        return None;
    }
    format_release(&cached.tag)
}

fn write_cache(tag: &str) {
    let Some(path) = cache_path() else {
        return;
    };
    if let Ok(payload) = serde_json::to_string(&CachedCheck {
        tag: tag.to_owned(),
        checked_at: now_secs(),
    }) {
        let _ = private_file::replace(&path, payload.as_bytes());
    }
}

fn check_client() -> Result<&'static Client, String> {
    static CLIENT: OnceLock<Result<Client, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            crate::tls::ensure_ring_provider();
            Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(Duration::from_millis(1800))
                .timeout(Duration::from_secs(3))
                .user_agent(concat!("bitbar/", env!("CARGO_PKG_VERSION")))
                .build()
                .map_err(|_| "Could not initialize update HTTP client".to_owned())
        })
        .as_ref()
        .map_err(Clone::clone)
}

fn download_client() -> Result<&'static Client, String> {
    static CLIENT: OnceLock<Result<Client, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            crate::tls::ensure_ring_provider();
            Client::builder()
                .connect_timeout(Duration::from_secs(4))
                .timeout(Duration::from_secs(120))
                .user_agent(concat!("bitbar/", env!("CARGO_PKG_VERSION")))
                .build()
                .map_err(|_| "Could not initialize release download client".to_owned())
        })
        .as_ref()
        .map_err(Clone::clone)
}

pub fn extract_tag_from_location(location: &str) -> Option<String> {
    let marker = "/releases/tag/";
    let idx = location.find(marker)?;
    let tail = &location[idx + marker.len()..];
    let tag = tail.split(['/', '?', '#']).next()?.trim();
    parse_semver(tag).map(|_| tag.to_owned())
}

fn fetch_latest_tag() -> Result<String, String> {
    if let Ok(override_base) = std::env::var("BITBAR_RELEASE_URL") {
        let base = override_base.trim().trim_end_matches('/');
        if !base.is_empty() {
            let client = check_client()?;
            let url = format!("{base}/latest.json");
            let resp = client
                .get(&url)
                .send()
                .map_err(|e| format!("Could not check updates: {e}"))?;
            if let Some(loc) = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
            {
                if let Some(tag) = extract_tag_from_location(loc) {
                    return Ok(tag);
                }
            }
            if !resp.status().is_success() {
                return Err(format!(
                    "Update check returned HTTP {}",
                    resp.status().as_u16()
                ));
            }
            let parsed: TagResponse = resp
                .json()
                .map_err(|_| "Could not parse update metadata".to_owned())?;
            return Ok(parsed.tag_name);
        }
    }

    let url = format!("https://github.com/{}/releases/latest", repo());
    let resp = check_client()?
        .head(&url)
        .send()
        .map_err(|_| "Could not reach GitHub releases".to_owned())?;

    if let Some(loc) = resp
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|v| v.to_str().ok())
    {
        if let Some(tag) = extract_tag_from_location(loc) {
            return Ok(tag);
        }
    }
    if resp.status().is_success() {
        let api_url = format!("https://api.github.com/repos/{}/releases/latest", repo());
        let api_resp = check_client()?
            .get(&api_url)
            .send()
            .map_err(|_| "Could not reach GitHub API".to_owned())?;
        if api_resp.status().is_success() {
            let parsed: TagResponse = api_resp
                .json()
                .map_err(|_| "Could not parse GitHub release metadata".to_owned())?;
            return Ok(parsed.tag_name);
        }
    }
    Err(format!("GitHub returned HTTP {}", resp.status().as_u16()))
}

pub fn check_for_update() -> Result<Option<ReleaseInfo>, String> {
    let tag = fetch_latest_tag()?;
    write_cache(&tag);
    if is_newer(&tag, current_version()) {
        Ok(format_release(&tag))
    } else {
        Ok(None)
    }
}

pub fn parse_sha256sums(body: &str, asset: &str) -> Option<String> {
    for line in body.lines() {
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(name) = parts.next() else {
            continue;
        };
        let clean_name = name.trim_start_matches('*');
        if clean_name == asset && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn asset_name() -> Result<&'static str, String> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Ok("bitbar-linux-x86_64"),
        ("windows", "x86_64") => Ok("bitbar-windows-x86_64.exe"),
        (os, arch) => Err(format!(
            "No prebuilt release binary for {os}/{arch}; run install script"
        )),
    }
}

/// Resolves the clean current executable path before replacing it (Linux appends ` (deleted)`
/// to `/proc/self/exe`; Windows canonicalize adds `\\?\`).
pub fn current_exe_clean() -> Result<PathBuf, String> {
    let path = std::env::current_exe()
        .map_err(|_| "Could not locate the BitBar executable path".to_owned())?;
    let canonical = fs::canonicalize(&path).unwrap_or(path);
    let raw = canonical.to_string_lossy();
    let trimmed = raw.strip_suffix(" (deleted)").unwrap_or(&raw);
    #[cfg(windows)]
    let trimmed = trimmed.strip_prefix("\\\\?\\").unwrap_or(trimmed);
    Ok(PathBuf::from(trimmed))
}

/// Clean up leftover `.exe.old` backup created during Windows self-update replacement.
pub fn cleanup_old_binary() {
    #[cfg(windows)]
    if let Ok(exe) = current_exe_clean() {
        let old = exe.with_extension("exe.old");
        let _ = fs::remove_file(old);
    }
}

fn release_asset_base(tag: &str) -> String {
    if let Ok(override_base) = std::env::var("BITBAR_RELEASE_URL") {
        let trimmed = override_base.trim().trim_end_matches('/');
        if !trimmed.is_empty() {
            return trimmed.to_owned();
        }
    }
    format!("https://github.com/{}/releases/download/{tag}", repo())
}

fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0xf) as usize] as char);
    }
    out
}

pub fn run_self_update(tx: &Sender<UpdateProgress>) {
    let exe_path = match current_exe_clean() {
        Ok(path) => path,
        Err(err) => {
            let _ = tx.send(UpdateProgress::Failed(err));
            return;
        }
    };
    let result = perform_self_update(&exe_path, tx);
    if let Err(err) = result {
        let _ = tx.send(UpdateProgress::Failed(err));
    }
}

fn perform_self_update(exe_path: &Path, tx: &Sender<UpdateProgress>) -> Result<(), String> {
    let asset = asset_name()?;
    let parent = exe_path
        .parent()
        .ok_or_else(|| "BitBar executable has no parent directory".to_owned())?;

    let _ = tx.send(UpdateProgress::Stage("Checking GitHub for updates…".into()));
    let tag = fetch_latest_tag()?;
    write_cache(&tag);
    if !is_newer(&tag, current_version()) {
        let _ = tx.send(UpdateProgress::UpToDate(current_version().to_owned()));
        return Ok(());
    }
    let info = format_release(&tag).ok_or_else(|| format!("Invalid release tag: {tag}"))?;

    // Probe staging permissions before downloading the binary archive.
    let staged = parent.join(format!(".bitbar-update.{}.tmp", std::process::id()));
    struct RemoveOnDrop<'a>(&'a Path, bool);
    impl Drop for RemoveOnDrop<'_> {
        fn drop(&mut self) {
            if !self.1 {
                let _ = fs::remove_file(self.0);
            }
        }
    }
    let mut file = File::create(&staged)
        .map_err(|e| format!("Cannot write update in {}: {e}", parent.display()))?;
    let mut guard = RemoveOnDrop(&staged, false);

    let base = release_asset_base(&info.tag);
    let _ = tx.send(UpdateProgress::Stage(format!(
        "Fetching SHA256SUMS ({})…",
        info.tag
    )));
    let sums_url = format!("{base}/SHA256SUMS");
    let sums_resp = download_client()?
        .get(&sums_url)
        .send()
        .map_err(|e| format!("Could not download checksums: {e}"))?;
    if !sums_resp.status().is_success() {
        return Err(format!(
            "Checksum download failed (HTTP {})",
            sums_resp.status().as_u16()
        ));
    }
    let sums_body = sums_resp
        .text()
        .map_err(|_| "Could not read release SHA256SUMS".to_owned())?;
    let expected_hash = parse_sha256sums(&sums_body, asset)
        .ok_or_else(|| format!("SHA256SUMS is missing an entry for {asset}"))?;

    let _ = tx.send(UpdateProgress::Stage(format!(
        "Downloading bitbar {}…",
        info.tag
    )));
    let bin_url = format!("{base}/{asset}");
    let mut bin_resp = download_client()?
        .get(&bin_url)
        .send()
        .map_err(|e| format!("Could not download {asset}: {e}"))?;
    if !bin_resp.status().is_success() {
        return Err(format!(
            "Binary download failed (HTTP {})",
            bin_resp.status().as_u16()
        ));
    }
    let total = bin_resp.content_length();
    let _ = tx.send(UpdateProgress::Download {
        downloaded: 0,
        total,
    });

    let mut hasher = Sha256::new();
    let mut buf = [0u8; 32 * 1024];
    let mut downloaded = 0u64;
    let mut last_notify = Instant::now();
    loop {
        let read = bin_resp
            .read(&mut buf)
            .map_err(|e| format!("Download interrupted: {e}"))?;
        if read == 0 {
            break;
        }
        file.write_all(&buf[..read])
            .map_err(|e| format!("Failed writing staged binary: {e}"))?;
        hasher.update(&buf[..read]);
        downloaded += read as u64;
        if last_notify.elapsed() >= Duration::from_millis(60) {
            let _ = tx.send(UpdateProgress::Download { downloaded, total });
            last_notify = Instant::now();
        }
    }
    file.flush()
        .and_then(|()| file.sync_all())
        .map_err(|e| format!("Failed syncing staged binary: {e}"))?;
    drop(file);
    let _ = tx.send(UpdateProgress::Download {
        downloaded,
        total: total.or(Some(downloaded)),
    });

    let _ = tx.send(UpdateProgress::Stage("Verifying SHA-256 checksum…".into()));
    let actual_hash = hex_lower(&hasher.finalize());
    if actual_hash != expected_hash {
        return Err("SHA-256 checksum mismatch; aborted update".into());
    }

    crate::platform::set_executable_permissions(&staged)
        .map_err(|e| format!("Could not mark updated binary executable: {e}"))?;
    #[cfg(windows)]
    if exe_path.exists() {
        let backup = exe_path.with_extension("exe.old");
        let _ = fs::remove_file(&backup);
        let _ = fs::rename(exe_path, &backup);
    }
    fs::rename(&staged, exe_path)
        .map_err(|e| format!("Could not replace {}: {e}", exe_path.display()))?;
    guard.1 = true;

    let _ = tx.send(UpdateProgress::ReadyToRestart {
        info,
        exe_path: exe_path.to_path_buf(),
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::{mpsc, Mutex};

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn semver_parsing_and_comparison_ignore_v_prefix_and_bad_tags() {
        assert_eq!(parse_semver("v0.1.4"), Some((0, 1, 4)));
        assert_eq!(parse_semver("0.2.0"), Some((0, 2, 0)));
        assert_eq!(parse_semver("v1.0.0-rc1"), None);
        assert!(is_newer("v0.1.4", "0.1.3"));
        assert!(is_newer("0.2.0", "0.1.9"));
        assert!(!is_newer("v0.1.3", "0.1.3"));
        assert!(!is_newer("v0.1.2", "0.1.3"));
    }

    #[test]
    fn extracts_tag_from_redirect_and_sha256_entries() {
        assert_eq!(
            extract_tag_from_location("https://github.com/Anujbr00/BitBar/releases/tag/v0.1.4"),
            Some("v0.1.4".into())
        );
        assert_eq!(
            extract_tag_from_location("https://github.com/Anujbr00/BitBar/releases/tag/latest"),
            None
        );
        let sums = "deadbeef  other\n0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef  *bitbar-linux-x86_64\n";
        assert_eq!(
            parse_sha256sums(sums, "bitbar-linux-x86_64"),
            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".into())
        );
    }

    #[test]
    fn local_http_self_update_verifies_sha256_and_replaces_target() {
        let _guard = ENV_LOCK.lock().unwrap();
        let payload = b"#!/bin/sh\necho bitbar-new-build\n".to_vec();
        let expected_asset = asset_name().unwrap();
        let digest = hex_lower(&Sha256::digest(&payload));
        let sums = format!("{digest}  {expected_asset}\n");
        let latest_json = r#"{"tag_name":"v9.9.9"}"#.to_owned();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let srv_payload = payload.clone();
        let srv_sums = sums.clone();
        let srv_asset_path = format!("/{expected_asset}");
        let server = std::thread::spawn(move || {
            for _ in 0..4 {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut req_buf = [0u8; 2048];
                let n = stream.read(&mut req_buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&req_buf[..n]);
                let path = req.split_whitespace().nth(1).unwrap_or("/");
                let (status, content_type, body): (&str, &str, &[u8]) = if path == "/latest.json" {
                    ("200 OK", "application/json", latest_json.as_bytes())
                } else if path == "/SHA256SUMS" {
                    ("200 OK", "text/plain", srv_sums.as_bytes())
                } else if path == srv_asset_path {
                    ("200 OK", "application/octet-stream", &srv_payload)
                } else {
                    ("404 Not Found", "text/plain", b"not found")
                };
                let header = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(body);
            }
        });

        let temp_dir =
            std::env::temp_dir().join(format!("bitbar-updater-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();
        let target_exe = temp_dir.join("bitbar");
        fs::write(&target_exe, b"old-build").unwrap();

        let prev_release = std::env::var_os("BITBAR_RELEASE_URL");
        let prev_cache = std::env::var_os("XDG_CACHE_HOME");
        std::env::set_var("BITBAR_RELEASE_URL", format!("http://{addr}"));
        std::env::set_var("XDG_CACHE_HOME", temp_dir.join("cache"));

        let found = check_for_update().unwrap().expect("should detect v9.9.9");
        assert_eq!(found.tag, "v9.9.9");
        assert_eq!(cached_update(), Some(found.clone()));

        let (tx, rx) = mpsc::channel();
        perform_self_update(&target_exe, &tx).unwrap();
        let events: Vec<_> = rx.try_iter().collect();
        assert!(events.iter().any(|ev| matches!(ev, UpdateProgress::Download { downloaded, .. } if *downloaded == payload.len() as u64)));
        assert!(events.iter().any(
            |ev| matches!(ev, UpdateProgress::ReadyToRestart { info, .. } if info.tag == "v9.9.9")
        ));
        assert_eq!(fs::read(&target_exe).unwrap(), payload);

        match prev_release {
            Some(v) => std::env::set_var("BITBAR_RELEASE_URL", v),
            None => std::env::remove_var("BITBAR_RELEASE_URL"),
        }
        match prev_cache {
            Some(v) => std::env::set_var("XDG_CACHE_HOME", v),
            None => std::env::remove_var("XDG_CACHE_HOME"),
        }
        let _ = fs::remove_dir_all(&temp_dir);
        let _ = server.join();
    }
}
