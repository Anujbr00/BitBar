#![cfg(unix)]
use serde_json::{json, Value};
use std::fs::{self, DirBuilder};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::{
    fs::{DirBuilderExt, PermissionsExt},
    net::UnixStream,
};
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let path = std::env::temp_dir().join(format!(
                "bc-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("could not create test fixture: {error}"),
            }
        }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_bitbar"));
        command
            .args(args)
            .env("XDG_CONFIG_HOME", self.0.join("config"))
            .env("XDG_DATA_HOME", self.0.join("data"))
            .env("XDG_RUNTIME_DIR", &self.0)
            .env("BITCHORD_KEYRING", "off")
            .env(
                "DBUS_SESSION_BUS_ADDRESS",
                format!("unix:path={}/disabled", self.0.display()),
            )
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("WAYLAND_SOCKET");
        command
    }

    fn output(&self, args: &[&str]) -> Output {
        let output = self.command(args).output().unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
    }

    fn start_daemon(&self) -> Daemon {
        let child = self
            .command(&["daemon", "run"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let daemon = Daemon(child);
        let deadline = Instant::now() + Duration::from_secs(3);
        while self.connect().is_err() {
            assert!(
                Instant::now() < deadline,
                "daemon did not open the isolated socket"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        daemon
    }

    fn connect(&self) -> std::io::Result<UnixStream> {
        UnixStream::connect(self.0.join("bitchord/daemon.sock"))
    }

    fn call(&self, request: Value) -> Value {
        let mut stream = self.connect().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        writeln!(stream, "{request}").unwrap();
        let mut response = String::new();
        BufReader::new(stream).read_line(&mut response).unwrap();
        let response: Value = serde_json::from_str(&response).unwrap();
        assert_eq!(response["ok"], true, "{response}");
        response
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
struct Daemon(Child);
impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn doctor_does_not_start_a_daemon_or_require_desktop_features() {
    let fixture = Fixture::new();
    let output = String::from_utf8(fixture.output(&["doctor"]).stdout).unwrap();
    assert!(output.contains("Runtime directory: ready"));
    assert!(output.contains("BitBar daemon: not running"));
    assert!(output.contains("Native Wayland surfaces: display unavailable"));
    assert!(!fixture.0.join("bitchord").exists());
    let broken = fixture
        .command(&["doctor"])
        .env_remove("XDG_RUNTIME_DIR")
        .output()
        .unwrap();
    assert!(!broken.status.success());
}

#[test]
fn daemon_restart_checks_the_build_and_never_discards_a_queue() {
    let fixture = Fixture::new();
    let original = fixture.start_daemon();
    let old_pid = original.0.id();
    let status = || String::from_utf8(fixture.output(&["daemon", "status"]).stdout).unwrap();
    assert!(status().contains(&format!("running this build (PID {old_pid})")));
    let refused = fixture.command(&["daemon", "run"]).output().unwrap();
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("already running"));
    fixture.call(json!({"cmd":"enqueue-selection", "tracks":[{"video_id":"fixture", "title":"Do not discard"}]}));
    let refused = fixture.command(&["daemon", "restart"]).output().unwrap();
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("queued track"));
    assert!(status().contains(&format!("PID {old_pid}")));
    assert_eq!(
        fixture.call(json!({"cmd":"status"}))["status"]["queue_length"],
        1
    );
    fixture.output(&["stop"]);

    // A successful restart creates a detached process, so clean it up even if an assertion fails.
    struct Cleanup<'a>(&'a Fixture);
    impl Drop for Cleanup<'_> {
        fn drop(&mut self) {
            let _ = self.0.command(&["daemon", "stop"]).output();
        }
    }
    let cleanup = Cleanup(&fixture);
    fixture.output(&["daemon", "restart"]);
    assert!(status().contains("running this build"));
    assert!(!status().contains(&format!("PID {old_pid})")));
    drop(cleanup);
    assert_eq!(status().trim(), "BitBar daemon: not running");
    assert!(!fixture.0.join("bitchord/daemon.sock").exists());
}

#[test]
fn daemon_status_identifies_an_unrelated_old_binary_and_restart_does_not_signal_it() {
    let fixture = Fixture::new();
    let path = fixture.0.join("bitchord");
    fs::create_dir(&path).unwrap();
    let listener = std::os::unix::net::UnixListener::bind(path.join("daemon.sock")).unwrap();
    let status = fixture.output(&["daemon", "status"]);
    assert!(String::from_utf8_lossy(&status.stdout).contains("running a different build"));
    drop(listener.accept().unwrap());
    let old = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut line = String::new();
        BufReader::new(stream.try_clone().unwrap())
            .read_line(&mut line)
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&line).unwrap()["cmd"],
            "shutdown-idle"
        );
        writeln!(
            stream,
            "{}",
            json!({"ok":false,"error":"unknown command: shutdown-idle"})
        )
        .unwrap();
    });
    let refused = fixture.command(&["daemon", "restart"]).output().unwrap();
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("too old for a safe restart"));
    old.join().unwrap();
}

#[test]
fn login_fallback_is_private_redacted_and_removed_on_logout() {
    let fixture = Fixture::new();
    let mut login = fixture
        .command(&["login"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    login
        .stdin
        .take()
        .unwrap()
        .write_all(b"SID=fixture-private-cookie\n")
        .unwrap();
    let output = login.wait_with_output().unwrap();
    assert!(output.status.success());
    for bytes in [&output.stdout, &output.stderr] {
        assert!(!String::from_utf8_lossy(bytes).contains("fixture-private-cookie"));
    }
    let path = fixture.0.join("config/bitchord/session.json");
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    fixture.output(&["logout"]);
    assert!(!path.exists());
}

#[test]
fn logout_reports_keyring_failure_without_printing_diagnostics() {
    let fixture = Fixture::new();
    let tool = fixture.0.join("secret-tool");
    fs::write(
        &tool,
        "#!/bin/sh\nprintf '%s\\n' 'locked fixture-private-diagnostic' >&2\nexit 1\n",
    )
    .unwrap();
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o700)).unwrap();
    let logout = fixture
        .command(&["logout"])
        .env("PATH", &fixture.0)
        .env("BITCHORD_KEYRING", "on")
        .output()
        .unwrap();
    assert!(!logout.status.success());
    let error = String::from_utf8_lossy(&logout.stderr);
    assert!(error.contains("unlock Secret Service and retry"));
    assert!(!error.contains("fixture-private-diagnostic"));
    assert!(logout.stdout.is_empty());
}

#[test]
fn logout_finishes_without_waiting_for_the_daemon_reply() {
    let fixture = Fixture::new();
    let path = fixture.0.join("bitchord");
    fs::create_dir(&path).unwrap();
    let listener = std::os::unix::net::UnixListener::bind(path.join("daemon.sock")).unwrap();
    let mut logout = fixture
        .command(&["logout"])
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    let status = loop {
        if let Some(status) = logout.try_wait().unwrap() {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = logout.kill();
            let _ = logout.wait();
            panic!("sign-out waited for an idle daemon reply");
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(status.success());
    listener.set_nonblocking(true).unwrap();
    let (stream, _) = listener.accept().unwrap();
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&line).unwrap()["cmd"],
        "auth-refresh"
    );
}

#[test]
fn login_detects_browsers_without_running_them_and_opens_only_when_selected() {
    let fixture = Fixture::new();
    let browser = fixture.0.join("xdg-open");
    fs::write(
        &browser,
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$XDG_RUNTIME_DIR/opened\"\n",
    )
    .unwrap();
    fs::set_permissions(&browser, fs::Permissions::from_mode(0o700)).unwrap();
    let list = fixture
        .command(&["login", "browsers"])
        .env("PATH", &fixture.0)
        .output()
        .unwrap();
    assert!(list.status.success());
    assert_eq!(list.stdout, b"default\tDefault browser\n");
    let opened = fixture.0.join("opened");
    assert!(!opened.exists());
    let launch = fixture
        .command(&["login", "open", "default"])
        .env("PATH", &fixture.0)
        .output()
        .unwrap();
    assert!(launch.status.success());
    let deadline = Instant::now() + Duration::from_secs(2);
    while fs::read(&opened).ok().as_deref() != Some(b"https://music.youtube.com/\n") {
        assert!(
            Instant::now() < deadline,
            "browser did not receive the public sign-in URL"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn explicit_clipboard_import_rejects_unrelated_text_and_saves_cookie_without_echoing_it() {
    let fixture = Fixture::new();
    let paste = fixture.0.join("wl-paste");
    fs::write(&paste, "#!/bin/sh\nprintf '%s\\n' \"$CLIPBOARD_FIXTURE\"\n").unwrap();
    fs::set_permissions(&paste, fs::Permissions::from_mode(0o700)).unwrap();
    let import = |text: &str| {
        fixture
            .command(&["login", "clipboard"])
            .env("PATH", &fixture.0)
            .env("CLIPBOARD_FIXTURE", text)
            .output()
            .unwrap()
    };
    let invalid = import("other=unrelated-private-text");
    assert!(!invalid.status.success());
    assert!(!String::from_utf8_lossy(&invalid.stderr).contains("unrelated-private-text"));
    let path = fixture.0.join("config/bitchord/session.json");
    assert!(!path.exists());
    let valid = import("Cookie: SID=fixture-clipboard-cookie");
    assert!(valid.status.success());
    assert!(!String::from_utf8_lossy(&valid.stdout).contains("fixture-clipboard-cookie"));
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    fixture.output(&["logout"]);
    assert!(!path.exists());
}

#[test]
fn browser_import_is_explicit_private_and_keeps_prior_login_on_failure() {
    let fixture = Fixture::new();
    let python = fixture.0.join("python3");
    fs::write(&python, "#!/bin/sh\n[ \"$1\" = -I ] && [ \"$2\" = -c ] && [ \"$4\" = firefox ] || exit 12\nif [ \"$TEST_NO_SESSION\" = yes ]; then exit 11; fi\nprintf '%s' 'SID=fixture-browser-cookie'\n").unwrap();
    fs::set_permissions(&python, fs::Permissions::from_mode(0o700)).unwrap();
    let import = |no_session: &str| {
        fixture
            .command(&["login", "import", "firefox"])
            .env("PATH", &fixture.0)
            .env("TEST_NO_SESSION", no_session)
            .output()
            .unwrap()
    };
    let success = import("no");
    assert!(success.status.success());
    assert!(!String::from_utf8_lossy(&success.stdout).contains("fixture-browser-cookie"));
    assert!(!String::from_utf8_lossy(&success.stderr).contains("fixture-browser-cookie"));
    let saved = fixture.0.join("config/bitchord/session.json");
    assert_eq!(
        fs::metadata(&saved).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let before = fs::read(&saved).unwrap();
    let failure = import("yes");
    assert!(!failure.status.success());
    assert!(String::from_utf8_lossy(&failure.stderr).contains("use clipboard import"));
    assert_eq!(fs::read(&saved).unwrap(), before);
}

#[test]
fn account_playlists_require_a_signing_cookie_and_leave_local_playlists_available() {
    let fixture = Fixture::new();
    let account = || fixture.command(&["playlist", "account"]).output().unwrap();
    let signed_out = account();
    assert!(!signed_out.status.success());
    assert!(String::from_utf8_lossy(&signed_out.stderr).contains("Sign in with /login"));
    let config = fixture.0.join("config/bitchord");
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("session.json"),
        br#"{"cookie":"SID=fixture-private-cookie"}"#,
    )
    .unwrap();
    let missing_auth = account();
    assert!(!missing_auth.status.success());
    let error = String::from_utf8_lossy(&missing_auth.stderr);
    assert!(error.contains("re-import it under /login"));
    assert!(!error.contains("fixture-private-cookie"));
    assert_eq!(
        fixture.output(&["playlist", "list"]).stdout,
        b"No saved playlists\n"
    );
}

#[test]
fn daemon_saves_settings_and_an_idle_queue_without_starting_playback() {
    let fixture = Fixture::new();
    let daemon = fixture.start_daemon();
    for (cmd, query) in [
        ("theme-set", "light"),
        ("quality-set", "low"),
        ("eq-set", "bass"),
    ] {
        fixture.call(json!({"cmd": cmd, "query": query}));
    }
    fixture.call(json!({"cmd": "eq-band", "index": 0, "value": 8}));
    for title in ["One", "Two"] {
        let result = fixture.call(
            json!({"cmd": "enqueue-selection", "tracks": [{"title": title, "video_id": title}]}),
        );
        assert_eq!(result["status"]["audio_backend"], "none");
    }
    let output = fixture.output(&["status", "--json"]);
    assert!(output.stdout.is_empty());
    fixture.output(&["playlist", "save", "Fixture"]);
    drop(daemon);
    let _restarted = fixture.start_daemon();
    let settings = fixture.call(json!({"cmd": "status"}));
    assert_eq!(settings["status"]["theme"], "light");
    assert_eq!(settings["status"]["quality"], "low");
    assert_eq!(settings["status"]["eq_gains"], json!([8, 4, 1, -1, -2]));
    assert_eq!(
        fixture.output(&["playlist", "list"]).stdout,
        b"Fixture (2 tracks)\n"
    );
}

#[test]
fn bar_is_silent_when_idle_and_does_not_start_a_daemon() {
    let fixture = Fixture::new();
    assert!(fixture.output(&["bar"]).stdout.is_empty());
    assert!(fixture
        .output(&["bar", "--format", "json"])
        .stdout
        .is_empty());
    assert_eq!(
        String::from_utf8(fixture.output(&["bar", "--always"]).stdout).unwrap(),
        "♪ BitBar\n"
    );
    let always_json: Value = serde_json::from_slice(
        &fixture
            .output(&["bar", "--format", "json", "--always"])
            .stdout,
    )
    .unwrap();
    assert_eq!(always_json["class"], "idle");
    assert_eq!(always_json["playing"], false);
    assert!(!fixture.0.join("bitchord").exists());
    let invalid = fixture
        .command(&["bar", "--format", "bogus"])
        .output()
        .unwrap();
    assert!(!invalid.status.success());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("unknown bar format"));
}

#[test]
fn bar_renders_plain_pango_and_json_for_any_bar() {
    use std::os::unix::net::UnixListener;
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;

    let fixture = Fixture::new();
    let dir = fixture.0.join("bitchord");
    fs::create_dir(&dir).unwrap();
    let listener = UnixListener::bind(dir.join("daemon.sock")).unwrap();
    listener.set_nonblocking(true).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let serving = stop.clone();
    let reply = json!({
        "ok": true,
        "status": {
            "text": "Artist — <Title>",
            "class": "playing",
            "track": {"video_id": "v1", "title": "<Title>", "artist": "Artist", "album": "Album", "duration": 200},
            "next_track": {"video_id": "v2", "title": "Next", "artist": "Someone"},
            "up_next": [{"video_id": "v2", "title": "Next", "artist": "Someone"}],
            "position": 50,
            "duration": 200,
            "paused": false,
            "playing": true,
            "queue_length": 2,
            "queue_index": 0,
            "shuffle": false,
            "repeat": false,
            "volume": 80,
            "audio_backend": "mpv",
            "audio_backend_reason": ""
        }
    })
    .to_string();
    let server = std::thread::spawn(move || {
        while !serving.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let mut line = String::new();
                    BufReader::new(stream.try_clone().unwrap())
                        .read_line(&mut line)
                        .unwrap();
                    let request: Value = serde_json::from_str(&line).unwrap();
                    assert_eq!(request["cmd"], "status");
                    writeln!(stream, "{reply}").unwrap();
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(error) => panic!("fake daemon failed: {error}"),
            }
        }
    });

    assert_eq!(
        String::from_utf8(fixture.output(&["bar"]).stdout).unwrap(),
        "▶ Artist — <Title>\n"
    );
    assert_eq!(
        String::from_utf8(
            fixture
                .output(&["bar", "--icons", "ascii", "--progress"])
                .stdout
        )
        .unwrap(),
        "> Artist — <Title> ███░░░░░░░ 0:50/3:20\n"
    );
    assert_eq!(
        String::from_utf8(fixture.output(&["bar", "--format=pango"]).stdout).unwrap(),
        "▶ <b>Artist — &lt;Title&gt;</b>\n"
    );
    let json_output = fixture.output(&["bar", "--format", "json"]);
    let value: Value = serde_json::from_slice(&json_output.stdout).unwrap();
    assert_eq!(value["text"], "▶ Artist — <Title>");
    assert_eq!(value["class"], "playing");
    assert_eq!(value["alt"], "playing");
    assert_eq!(value["icon"], "music");
    assert_eq!(value["percentage"], 25);
    assert_eq!(value["up_next"], json!(["Next — Someone"]));
    let tooltip = value["tooltip"].as_str().unwrap();
    assert!(tooltip.contains("Album"));
    assert!(tooltip.contains("███░░░░░░░ 0:50/3:20"));
    assert!(tooltip.contains("Up next: Next — Someone"));

    stop.store(true, Ordering::Relaxed);
    server.join().unwrap();
}

#[test]
fn bar_follow_streams_json_updates_and_does_not_start_daemon() {
    use std::os::unix::net::UnixListener;
    use std::process::Stdio;

    let help = fixture_help_check();
    assert!(help.contains("--follow"));

    let fixture = Fixture::new();
    let dir = fixture.0.join("bitchord");
    fs::create_dir(&dir).unwrap();
    let listener = UnixListener::bind(dir.join("daemon.sock")).unwrap();

    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut req_line = String::new();
        BufReader::new(stream.try_clone().unwrap())
            .read_line(&mut req_line)
            .unwrap();
        let request: Value = serde_json::from_str(&req_line).unwrap();
        assert_eq!(request["cmd"], "follow");
        let first = json!({
            "ok": true,
            "status": {
                "text": "Artist — Track 1",
                "class": "playing",
                "track": {"video_id": "v1", "title": "Track 1", "artist": "Artist", "album": "", "duration": 100},
                "position": 10,
                "duration": 100,
                "paused": false,
                "playing": true,
                "queue_length": 1,
                "queue_index": 0,
                "shuffle": false,
                "repeat": false,
                "volume": 80,
                "audio_backend": "native",
                "audio_backend_reason": ""
            }
        });
        let second = json!({
            "ok": true,
            "status": {
                "text": "Artist — Track 1",
                "class": "paused",
                "track": {"video_id": "v1", "title": "Track 1", "artist": "Artist", "album": "", "duration": 100},
                "position": 10,
                "duration": 100,
                "paused": true,
                "playing": true,
                "queue_length": 1,
                "queue_index": 0,
                "shuffle": false,
                "repeat": false,
                "volume": 80,
                "audio_backend": "native",
                "audio_backend_reason": ""
            }
        });
        let idle = json!({
            "ok": true,
            "status": {
                "text": "",
                "class": "idle",
                "position": 0,
                "duration": 0,
                "paused": false,
                "playing": false,
                "queue_length": 0,
                "queue_index": null,
                "shuffle": false,
                "repeat": false,
                "volume": 80,
                "audio_backend": "none",
                "audio_backend_reason": ""
            }
        });
        writeln!(stream, "{first}").unwrap();
        writeln!(stream, "{second}").unwrap();
        writeln!(stream, "{idle}").unwrap();
        stream.flush().unwrap();
    });

    let mut child = fixture
        .command(&["bar", "--follow", "--format", "json"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    let mut l1 = String::new();
    let mut l2 = String::new();
    let mut l3 = String::new();
    reader.read_line(&mut l1).unwrap();
    reader.read_line(&mut l2).unwrap();
    reader.read_line(&mut l3).unwrap();

    let v1: Value = serde_json::from_str(&l1).unwrap();
    let v2: Value = serde_json::from_str(&l2).unwrap();
    let v3: Value = serde_json::from_str(&l3).unwrap();
    assert_eq!(v1["text"], "▶ Artist — Track 1");
    assert_eq!(v2["text"], "⏸ Artist — Track 1");
    assert_eq!(v3["text"], "");
    assert_eq!(v3["class"], "idle");

    let _ = child.kill();
    let _ = child.wait();
    server.join().unwrap();
}

fn fixture_help_check() -> String {
    let fixture = Fixture::new();
    String::from_utf8(fixture.output(&["bar", "--help"]).stdout).unwrap()
}

#[test]
fn all_settings_and_queue_features_persist_and_round_trip() {
    let fixture = Fixture::new();
    let _daemon = fixture.start_daemon();

    // Theme, quality, EQ presets & bands, volume, autoplay, shuffle, repeat
    for (cmd, query, value) in [
        ("theme-set", "light", None),
        ("quality-set", "high", None),
        ("eq-set", "vocal", None),
        ("autoplay-set", "off", None),
        ("mpris-volume", "", Some(75.0)),
        ("shuffle-set", "on", None),
        ("repeat-set", "on", None),
    ] {
        fixture.call(json!({"cmd": cmd, "query": query, "value": value}));
    }
    fixture.call(json!({"cmd": "eq-band", "index": 2, "value": -5}));

    let st = fixture.call(json!({"cmd": "status"}))["status"].clone();
    assert_eq!(st["theme"], "light");
    assert_eq!(st["quality"], "high");
    assert_eq!(st["eq_preset"], "custom");
    assert_eq!(st["eq_gains"][2], -5);
    assert_eq!(st["autoplay"], false);
    assert_eq!(st["volume"], 75.0);
    assert_eq!(st["shuffle"], true);
    assert_eq!(st["repeat"], true);

    // Toggle back via CLI + socket
    fixture.output(&["autoplay", "on"]);
    fixture.call(json!({"cmd": "shuffle"}));
    fixture.call(json!({"cmd": "repeat"}));
    let st2 = fixture.call(json!({"cmd": "status"}))["status"].clone();
    assert_eq!(st2["autoplay"], true);
    assert_eq!(st2["shuffle"], false);
    assert_eq!(st2["repeat"], false);

    // Settings CLI output reflects persisted values
    let settings_out = String::from_utf8(fixture.output(&["settings"]).stdout).unwrap();
    assert!(settings_out.contains("Theme: light"));
    assert!(settings_out.contains("Quality: high"));
    assert!(settings_out.contains("Volume: 75%"));
    assert!(settings_out.contains("Autoplay: on"));

    // Queue enqueue, queue CLI list, playlist save/list/remove, and stop
    fixture.call(json!({"cmd": "enqueue-selection", "tracks": [{"video_id": "v1", "title": "Track One", "artist": "Artist A", "duration": 180}]}));
    fixture.call(json!({"cmd": "enqueue-selection", "tracks": [{"video_id": "v2", "title": "Track Two", "artist": "Artist B", "duration": 210}]}));
    let queue_out = String::from_utf8(fixture.output(&["queue"]).stdout).unwrap();
    assert!(queue_out.contains("Track One — Artist A"));
    assert!(queue_out.contains("Track Two — Artist B"));

    fixture.output(&["playlist", "save", "TestMix"]);
    let pls_out = String::from_utf8(fixture.output(&["playlist", "list"]).stdout).unwrap();
    assert!(pls_out.contains("TestMix (2 tracks)"));
    fixture.output(&["playlist", "remove", "TestMix"]);
    assert_eq!(
        String::from_utf8(fixture.output(&["playlist", "list"]).stdout).unwrap(),
        "No saved playlists\n"
    );

    // Addon list when empty and bar --always
    assert_eq!(
        String::from_utf8(fixture.output(&["addon", "list"]).stdout).unwrap(),
        "No add-ons configured\n"
    );
    assert_eq!(
        String::from_utf8(fixture.output(&["bar", "--always"]).stdout).unwrap(),
        "♪ BitBar\n"
    );

    fixture.output(&["stop"]);
    assert_eq!(
        String::from_utf8(fixture.output(&["queue"]).stdout).unwrap(),
        "Queue is empty\n"
    );
}
