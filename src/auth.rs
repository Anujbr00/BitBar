//! Optional YouTube Music login storage.
//! The Secret Service keyring is tried first; if it is unavailable the cookie goes to a private
//! 0600 file under the user config directory. Secret values never appear in errors or status.

use std::fs;
use std::io::{Read, Write};
#[cfg(all(test, unix))]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const MUSIC_URL: &str = "https://music.youtube.com/";
#[cfg(unix)]
const SERVICE: &str = "bitchord";
#[cfg(unix)]
const ACCOUNT: &str = "youtube-music-cookie";
pub const MAX_COOKIE_LEN: usize = 8192;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoginStatus {
    pub logged_in: bool,
    pub storage: &'static str,
}

impl Default for LoginStatus {
    fn default() -> Self {
        Self {
            logged_in: false,
            storage: "none",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Browser {
    pub id: &'static str,
    pub label: &'static str,
    executables: &'static [&'static str],
}

const BROWSERS: &[Browser] = &[
    Browser {
        id: "default",
        label: "Default browser",
        #[cfg(unix)]
        executables: &["xdg-open"],
        #[cfg(windows)]
        executables: &["cmd"],
    },
    Browser {
        id: "firefox",
        label: "Firefox",
        executables: &["firefox"],
    },
    Browser {
        id: "chromium",
        label: "Chromium",
        executables: &["chromium", "chromium-browser"],
    },
    Browser {
        id: "chrome",
        label: "Google Chrome",
        executables: &["google-chrome-stable", "google-chrome", "chrome"],
    },
    Browser {
        id: "brave",
        label: "Brave",
        executables: &["brave-browser", "brave"],
    },
];

fn browser_executable(browser: Browser) -> Option<&'static str> {
    browser
        .executables
        .iter()
        .copied()
        .find(|name| crate::platform::on_path(name))
}

pub fn browsers() -> Vec<Browser> {
    BROWSERS
        .iter()
        .copied()
        .filter(|browser| browser_executable(*browser).is_some())
        .collect()
}

pub fn open_music(id: &str) -> Result<(), String> {
    let browser = BROWSERS
        .iter()
        .copied()
        .find(|browser| browser.id == id)
        .ok_or_else(|| "unknown browser; run `bitbar login browsers`".to_owned())?;
    let executable = browser_executable(browser)
        .ok_or_else(|| format!("{} is not available on PATH", browser.label))?;
    let mut cmd = Command::new(executable);
    #[cfg(windows)]
    if executable == "cmd" {
        cmd.args(["/C", "start", "", MUSIC_URL]);
    } else {
        cmd.arg(MUSIC_URL);
    }
    #[cfg(not(windows))]
    cmd.arg(MUSIC_URL);
    crate::platform::configure_no_window(&mut cmd);
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| format!("could not start {}", browser.label))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Only called in response to an explicit choice of a named browser.
pub fn import_browser(id: &str) -> Result<LoginStatus, String> {
    let browser = BROWSERS
        .iter()
        .find(|browser| browser.id == id && id != "default")
        .ok_or_else(|| "Choose a named browser to import, not the default launcher".to_owned())?;
    let mut child = Command::new("python3")
        .args([
            "-I",
            "-c",
            include_str!("../scripts/browser-login.py"),
            browser.id,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Browser import needs Python 3 and its yt-dlp module".to_owned())?;
    let stdout = child.stdout.take().expect("piped browser importer output");
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(read_cookie(stdout));
    });
    let deadline = Instant::now() + Duration::from_secs(20);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
            result => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(if result.is_ok() {
                    "Browser import timed out; try clipboard import"
                } else {
                    "Could not finish browser import"
                }
                .into());
            }
        }
    };
    match status.code() {
        Some(0) => {}
        Some(10) => return Err("Browser import needs the Python yt-dlp module".into()),
        Some(11) => return Err("No YouTube session in that profile; use clipboard import".into()),
        _ => return Err("Could not read the browser profile; use clipboard import".into()),
    }
    let cookie = rx
        .recv_timeout(Duration::from_secs(1))
        .map_err(|_| "Browser importer did not return a session".to_owned())??;
    if !has_session_cookie(&cookie) {
        return Err("No YouTube session in that profile; use clipboard import".into());
    }
    let saved = store_cookie(&cookie)?;
    sync_daemon();
    Ok(saved)
}

pub fn clipboard_available() -> bool {
    #[cfg(unix)]
    {
        crate::platform::on_path("wl-paste")
    }
    #[cfg(windows)]
    {
        true
    }
}

pub fn import_cookie(input: impl Read) -> Result<LoginStatus, String> {
    let raw = read_cookie(input)?;
    let status = store_cookie(&raw)?;
    sync_daemon();
    Ok(status)
}

fn read_cookie(input: impl Read) -> Result<String, String> {
    const LIMIT: usize = MAX_COOKIE_LEN + 16;
    let mut raw = String::new();
    input
        .take(LIMIT as u64)
        .read_to_string(&mut raw)
        .map_err(|_| "could not read the login cookie as text".to_owned())?;
    if raw.len() == LIMIT {
        return Err("the login cookie is too large".into());
    }
    let raw = raw.trim();
    let raw = if raw
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("cookie:"))
    {
        &raw[7..]
    } else {
        raw
    };
    validate_cookie(raw)
}

/// Read the current selection only after the user explicitly activates Import.
pub fn import_clipboard() -> Result<LoginStatus, String> {
    let text = crate::clipboard::read_text(MAX_COOKIE_LEN + 16)?;
    let cookie = read_cookie(text.as_bytes())?;
    if !has_session_cookie(&cookie) {
        return Err("clipboard has no recognizable YouTube session cookie".into());
    }
    let status = store_cookie(&cookie)?;
    sync_daemon();
    Ok(status)
}

fn has_session_cookie(cookie: &str) -> bool {
    cookie
        .split(';')
        .filter_map(|pair| pair.split_once('='))
        .any(|(name, value)| {
            !value.trim().is_empty()
                && matches!(
                    name.trim(),
                    "SID"
                        | "SAPISID"
                        | "__Secure-1PSID"
                        | "__Secure-3PSID"
                        | "__Secure-1PAPISID"
                        | "__Secure-3PAPISID"
                )
        })
}

pub fn sign_out() -> Result<(), String> {
    let result = clear_cookie();
    sync_daemon();
    result
}

fn sync_daemon() {
    // Refresh cached status without starting the daemon or waiting for playback to finish.
    let Ok(path) = crate::daemon::socket_path() else {
        return;
    };
    let Ok(mut stream) = crate::ipc::connect(&path) else {
        return;
    };
    if stream
        .set_write_timeout(Some(Duration::from_millis(300)))
        .is_ok()
    {
        let _ = stream.write_all(b"{\"cmd\":\"auth-refresh\"}\n");
    }
}

pub fn validate_cookie(raw: &str) -> Result<String, String> {
    let cookie = raw.trim();
    if cookie.is_empty() {
        return Err("the login cookie is empty".into());
    }
    if cookie.len() > MAX_COOKIE_LEN {
        return Err("the login cookie is too large".into());
    }
    if cookie.chars().any(|ch| ch.is_control()) {
        return Err("the login cookie contains invalid characters".into());
    }
    if !cookie.contains('=') {
        return Err("the login cookie must look like name=value pairs".into());
    }
    Ok(cookie.to_owned())
}

#[cfg(unix)]
fn keyring_enabled() -> bool {
    !std::env::var("BITCHORD_KEYRING").is_ok_and(|value| value.eq_ignore_ascii_case("off"))
}

#[cfg(unix)]
fn keyring_store(cookie: &str) -> bool {
    if !keyring_enabled() {
        return false;
    }
    let Ok(mut child) = Command::new("secret-tool")
        .args([
            "store",
            "--label=BitBar YouTube Music",
            "service",
            SERVICE,
            "key",
            ACCOUNT,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take() {
        if stdin.write_all(cookie.as_bytes()).is_err() {
            return false;
        }
        if stdin.write_all(b"\n").is_err() {
            return false;
        }
    }
    child.wait().is_ok_and(|status| status.success())
}

#[cfg(not(unix))]
fn keyring_store(_cookie: &str) -> bool {
    false
}

#[cfg(unix)]
fn keyring_lookup() -> Option<String> {
    if !keyring_enabled() {
        return None;
    }
    let output = Command::new("secret-tool")
        .args(["lookup", "service", SERVICE, "key", ACCOUNT])
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let value = String::from_utf8(output.stdout).ok()?;
    validate_cookie(&value).ok()
}

#[cfg(not(unix))]
fn keyring_lookup() -> Option<String> {
    None
}

#[cfg(unix)]
fn keyring_clear() -> Result<(), String> {
    if !keyring_enabled() {
        return Ok(());
    }
    let failure =
        || "could not remove the keyring login; unlock Secret Service and retry".to_owned();
    let clear = match Command::new("secret-tool")
        .args(["clear", "service", SERVICE, "key", ACCOUNT])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .output()
    {
        Ok(output) => output,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(_) => return Err(failure()),
    };
    // secret-tool returns 1 with no diagnostic when there is nothing to clear.
    if !clear.status.success() && !(clear.status.code() == Some(1) && clear.stderr.is_empty()) {
        return Err(failure());
    }
    let lookup = Command::new("secret-tool")
        .args(["lookup", "service", SERVICE, "key", ACCOUNT])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .output()
        .map_err(|_| failure())?;
    if lookup.status.code() == Some(1) && lookup.stderr.is_empty() {
        Ok(())
    } else {
        Err(failure())
    }
}

#[cfg(not(unix))]
fn keyring_clear() -> Result<(), String> {
    Ok(())
}

fn config_dir() -> PathBuf {
    crate::platform::config_base_dir().join("bitchord")
}

fn fallback_path() -> Result<PathBuf, String> {
    Ok(config_dir().join("session.json"))
}

fn identity_path() -> PathBuf {
    config_dir().join("youtube-account.json")
}

pub fn account_identity() -> crate::account_library::Identity {
    fs::read(identity_path())
        .ok()
        .and_then(|bytes| serde_json::from_slice::<crate::account_library::Identity>(&bytes).ok())
        .filter(|identity| identity.index < 10)
        .unwrap_or_default()
}

pub fn select_account(identity: &crate::account_library::Identity) -> Result<(), String> {
    let bytes = serde_json::to_vec(identity)
        .map_err(|_| "Could not encode account selection".to_owned())?;
    crate::private_file::replace(&identity_path(), &bytes)
        .map_err(|_| "Could not save account selection".to_owned())
}

fn reset_account_selection() -> Result<(), String> {
    match fs::remove_file(identity_path()) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err("Could not clear the prior YouTube Music account selection".into()),
    }
}

fn write_fallback(path: &Path, cookie: &str) -> Result<(), String> {
    let data = serde_json::json!({ "cookie": cookie });
    crate::private_file::replace(path, data.to_string().as_bytes())
        .map_err(|_| "could not save the private login file".to_owned())
}

fn read_fallback(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    validate_cookie(value.get("cookie")?.as_str()?).ok()
}

/// Store a cookie. The keyring is tried first; a private 0600 file is the fallback.
pub fn store_cookie(raw: &str) -> Result<LoginStatus, String> {
    let cookie = validate_cookie(raw)?;
    reset_account_selection()?;
    if keyring_store(&cookie) {
        if let Ok(path) = fallback_path() {
            let _ = fs::remove_file(path);
        }
        return Ok(LoginStatus {
            logged_in: true,
            storage: "keyring",
        });
    }
    let path = fallback_path()?;
    write_fallback(&path, &cookie)?;
    Ok(LoginStatus {
        logged_in: true,
        storage: "file",
    })
}

/// Find where a cookie is stored without exposing its value.
pub fn status() -> LoginStatus {
    if keyring_lookup().is_some() {
        return LoginStatus {
            logged_in: true,
            storage: "keyring",
        };
    }
    if let Ok(path) = fallback_path() {
        if read_fallback(&path).is_some() {
            return LoginStatus {
                logged_in: true,
                storage: "file",
            };
        }
    }
    LoginStatus::default()
}

pub fn load_cookie() -> Option<String> {
    keyring_lookup().or_else(|| fallback_path().ok().and_then(|path| read_fallback(&path)))
}

pub fn cookie_header() -> Option<reqwest::header::HeaderValue> {
    let mut value =
        reqwest::header::HeaderValue::from_str(&format!("SOCS=CAI; {}", load_cookie()?)).ok()?;
    value.set_sensitive(true);
    Some(value)
}

pub fn clear_cookie() -> Result<(), String> {
    let keyring = keyring_clear();
    let path = fallback_path()?;
    match fs::remove_file(&path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err("could not remove the private login file".into()),
    }
    let selection = reset_account_selection();
    keyring.and(selection)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("bitchord-auth-{name}-{}.json", std::process::id()))
    }

    #[test]
    fn cookie_validation_rejects_bad_input_without_echoing_it() {
        assert!(validate_cookie("").is_err());
        assert!(validate_cookie("no-pairs").is_err());
        assert!(validate_cookie("SID=secret\r\nInjected: 1").is_err());
        let long = format!("SID={}", "a".repeat(MAX_COOKIE_LEN));
        assert!(validate_cookie(&long).is_err());
        for error in [
            validate_cookie("secret-without-equals").unwrap_err(),
            validate_cookie("SID=private\nvalue").unwrap_err(),
        ] {
            assert!(!error.contains("secret"));
            assert!(!error.contains("private"));
        }
        assert_eq!(
            validate_cookie("  SID=ok; HSID=also  ").unwrap(),
            "SID=ok; HSID=also"
        );
    }

    #[test]
    fn fallback_file_is_private_and_round_trips() {
        let path = temp_path("roundtrip");
        let cookie = "SID=top-secret-cookie";
        write_fallback(&path, cookie).unwrap();
        #[cfg(unix)]
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(read_fallback(&path).as_deref(), Some(cookie));
        fs::remove_file(&path).unwrap();
        assert!(read_fallback(&path).is_none());
    }
}
