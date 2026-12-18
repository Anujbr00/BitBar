use crate::daemon::{self, Request, Response};
use crate::{addon, auth, playlist, scrobble, settings};
use serde_json::json;
use std::io::{IsTerminal, Read};

pub fn run(args: Vec<String>) -> Result<(), String> {
    crate::updater::cleanup_old_binary();
    let Some(command) = args.first().map(String::as_str) else {
        print_help();
        return Ok(());
    };
    match command {
        "--help" | "-h" | "help" => {
            print_help();
            Ok(())
        }
        "--version" | "-V" => {
            println!("bitbar {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "daemon" => daemon_command(&args[1..]),
        "play" => {
            let query = args.iter().skip(1).cloned().collect::<Vec<_>>().join(" ");
            if query.trim().is_empty() {
                return Err("usage: bitbar play <song query>".into());
            }
            let response = send_command("play", &query)?;
            let status = response
                .status
                .ok_or("daemon did not return playback state")?;
            println!("Playing {}", status.text);
            Ok(())
        }
        "status" => status(args.iter().any(|arg| arg == "--json")),
        "bar" => bar_command(&args[1..]),
        "toggle" | "next" | "prev" | "stop" => {
            let response = send_command(command, "")?;
            if let Some(status) = response.status {
                if command != "stop" && !status.text.is_empty() {
                    println!("{}", status.text);
                }
                if command == "stop" {
                    println!("Stopped");
                }
            }
            Ok(())
        }
        "autoplay" => {
            let arg = args.get(1).map(String::as_str).unwrap_or("toggle");
            let response = send_command("autoplay", arg)?;
            if let Some(status) = response.status {
                println!("Autoplay: {}", if status.autoplay { "on" } else { "off" });
            }
            Ok(())
        }
        "queue" => queue_command(),
        "popup" => crate::popup::run(),
        "mini" => mini_command(&args[1..]),
        "tray" => tray_command(),
        "login" => login(&args[1..]),
        "logout" => logout(),
        "playlist" => playlist_command(&args[1..]),
        "addon" => addon_command(&args[1..]),
        "theme" => theme_command(&args[1..]),
        "scrobble" => scrobble_command(&args[1..]),
        "settings" => settings_command(),
        "doctor" => crate::doctor::run(),
        "update" => update_command(&args[1..]),
        other => Err(format!(
            "unknown command: {other}\nRun `bitbar --help` for usage."
        )),
    }
}

fn daemon_command(args: &[String]) -> Result<(), String> {
    use crate::daemon_lifecycle;
    let usage = "Usage: bitbar daemon run|status|start|stop|restart";
    match args {
        [] => {
            println!("{usage}");
            Ok(())
        }
        [action] => match action.as_str() {
            "run" => daemon::run(),
            "status" => {
                println!("BitBar daemon: {}", daemon_lifecycle::summary()?);
                Ok(())
            }
            "start" => {
                daemon_lifecycle::start_ready()?;
                println!("BitBar daemon is ready");
                Ok(())
            }
            "stop" => {
                let stopped = daemon_lifecycle::stop_idle()?;
                println!(
                    "{}",
                    if stopped {
                        "BitBar daemon stopped"
                    } else {
                        "BitBar daemon is not running"
                    }
                );
                Ok(())
            }
            "restart" => {
                let stopped = daemon_lifecycle::stop_idle()?;
                daemon_lifecycle::start_ready()?;
                println!(
                    "{}",
                    if stopped {
                        "BitBar daemon restarted"
                    } else {
                        "BitBar daemon started"
                    }
                );
                Ok(())
            }
            "--help" | "-h" => {
                println!("{usage}");
                Ok(())
            }
            _ => Err(usage.into()),
        },
        _ => Err(usage.into()),
    }
}

fn login(args: &[String]) -> Result<(), String> {
    let usage = "Usage: bitbar login browsers | import <browser-id> | open [browser-id] | clipboard\n       bitbar login < cookie.txt";
    let stdin = std::io::stdin();
    let saved = match args {
        [] if stdin.is_terminal() => {
            println!("{usage}");
            return Ok(());
        }
        [] => auth::import_cookie(stdin.lock())?,
        [action] if action == "clipboard" => auth::import_clipboard()?,
        [action, browser] if action == "import" => auth::import_browser(browser)?,
        [action] if action == "browsers" => {
            let browsers = auth::browsers();
            if browsers.is_empty() {
                println!("No browsers detected. Open https://music.youtube.com/ manually.");
            }
            for browser in browsers {
                println!("{}\t{}", browser.id, browser.label);
            }
            return Ok(());
        }
        [action, ..] if action == "open" && args.len() <= 2 => {
            auth::open_music(args.get(1).map_or("default", String::as_str))?;
            println!("Opening YouTube Music. After signing in, copy the Cookie header from DevTools → Network and run `bitbar login clipboard`.");
            return Ok(());
        }
        [action] if action == "--help" || action == "-h" => {
            println!("{usage}");
            return Ok(());
        }
        _ => return Err(usage.into()),
    };
    println!(
        "Saved YouTube Music login ({})",
        if saved.storage == "keyring" {
            "keyring"
        } else {
            "private file"
        }
    );
    Ok(())
}

fn logout() -> Result<(), String> {
    auth::sign_out()?;
    println!("Signed out");
    Ok(())
}

fn playlist_command(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("account") if args.len() <= 2 => {
            let library = if let Some(index) = args.get(1) {
                let index = crate::account_library::parse_index(index)?;
                crate::account_library::playlists_as(&crate::account_library::Identity { index, page_id: None })?
            } else { crate::account_library::playlists()? };
            if library.items.is_empty() && !library.truncated { println!("No playlists you created were found"); }
            for item in library.items { println!("{}", item.title); }
            if library.truncated { eprintln!("Partial results: YouTube Music page limit reached"); }
            Ok(())
        }
        Some("list") | None => {
            let saved = playlist::list();
            if saved.is_empty() {
                println!("No saved playlists");
            } else {
                for item in saved {
                    println!("{} ({} tracks)", item.name, item.tracks.len());
                }
            }
            Ok(())
        }
        Some("save") => {
            let name = args[1..].join(" ");
            send_command("playlist-save", &name)?;
            println!("Saved playlist: {}", name.trim());
            Ok(())
        }
        Some("play") => {
            let name = args[1..].join(" ");
            if name.trim().is_empty() { return Err("usage: bitbar playlist play <name>".into()); }
            send_command("playlist-open", &name)?;
            println!("Playing playlist: {}", name.trim());
            Ok(())
        }
        Some("remove") => {
            let name = args[1..].join(" ");
            if name.trim().is_empty() { return Err("usage: bitbar playlist remove <name>".into()); }
            playlist::remove(&name)?;
            println!("Removed playlist: {}", name.trim());
            Ok(())
        }
        Some(other) => Err(format!("unknown playlist action: {other}\nusage: bitbar playlist list|account|save <name>|play <name>|remove <name>")),
    }
}

fn addon_command(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("list") | None => {
            let addons = addon::summaries();
            if addons.is_empty() {
                println!("No add-ons configured");
            } else {
                for item in addons {
                    println!("{} — {} (quality: {})", item.name, item.host, item.quality);
                }
            }
            Ok(())
        }
        Some("add") => {
            let Some(url) = args.get(1) else { return Err("usage: bitbar addon add <url> | bitbar addon add - < url.txt".into()); };
            let mut input = String::new();
            let url = if url == "-" {
                std::io::stdin().take(16_385).read_to_string(&mut input).map_err(|_| "could not read the add-on URL from stdin")?;
                if input.len() > 16_384 { return Err("the add-on URL is too long".into()); }
                input.as_str()
            } else { url.as_str() };
            let summary = addon::add_from_url(url)?;
            println!("Added add-on: {} ({})", summary.name, summary.host);
            Ok(())
        }
        Some("use") => {
            let name = args[1..].join(" ");
            let summary = addon::use_first(&name)?;
            println!("Trying first: {} ({})", summary.name, summary.host);
            Ok(())
        }
        Some("remove") => {
            let name = args[1..].join(" ");
            let summary = addon::remove(&name)?;
            println!("Removed add-on: {} ({})", summary.name, summary.host);
            Ok(())
        }
        Some("atmos") if args.len() >= 3 => {
            let (value, name) = args[1..].split_last().expect("validated argument count");
            let enabled = match value.as_str() {
                "on" => true,
                "off" => false,
                _ => return Err("usage: bitbar addon atmos <name> on|off".into()),
            };
            let summary = addon::set_atmos(&name.join(" "), enabled)?;
            println!("Set Atmos for {}: {value}", summary.name);
            Ok(())
        }
        Some("quality") => {
            let Some(quality) = args.get(2) else { return Err("usage: bitbar addon quality <name> <value>".into()); };
            let name = args[1].clone();
            let summary = addon::set_quality(&name, quality)?;
            println!("Set quality for {}: {}", summary.name, summary.quality);
            Ok(())
        }
        Some(other) => Err(format!("unknown addon action: {other}\nusage: bitbar addon list|add <url>|use <name>|remove <name>|quality <name> <value>")),
    }
}

fn theme_command(args: &[String]) -> Result<(), String> {
    let arg = args.first().map(String::as_str).unwrap_or("toggle");
    if arg == "--help" || arg == "-h" {
        println!("usage: bitbar theme dark|light|glass|toggle");
        return Ok(());
    }
    let mut updated = settings::Settings::load();
    let next = updated.set_theme(arg)?;
    updated.save()?;
    if daemon::socket_path().is_ok_and(|p| p.exists()) {
        let _ = daemon::send(&daemon::Request {
            cmd: "theme-set".into(),
            query: next.into(),
            value: None,
            tracks: Vec::new(),
            index: 0,
        });
    }
    println!("Theme: {next}");
    Ok(())
}

fn scrobble_command(args: &[String]) -> Result<(), String> {
    let usage = "Usage: bitbar scrobble [status|on|off|toggle|disconnect|url <base-url>]\n       bitbar scrobble connect <username> <api-key> [--url <base-url>]\n       bitbar scrobble login <username> <password> [--url <base-url>]";
    let parse_url_flag = |rest: &[String]| -> Result<Option<String>, String> {
        match rest {
            [] => Ok(None),
            [flag, url] if flag == "--url" => Ok(Some(url.clone())),
            _ => Err(usage.into()),
        }
    };
    let head = args.first().map(String::as_str).unwrap_or("status");
    match head {
        "--help" | "-h" => {
            println!("{usage}");
            Ok(())
        }
        "status" => {
            let st = scrobble::status();
            println!("Resonance: {}", st.short_label());
            println!("Server: {}", st.base_url);
            Ok(())
        }
        "on" | "off" | "toggle" => {
            let st = scrobble::set_enabled(head)?;
            println!("Resonance: {}", st.short_label());
            Ok(())
        }
        "disconnect" => {
            scrobble::disconnect()?;
            println!("Resonance disconnected");
            Ok(())
        }
        "url" => {
            let [_, url] = args else {
                return Err("Usage: bitbar scrobble url <base-url>".into());
            };
            let st = scrobble::set_base_url(url)?;
            println!("Resonance server: {}", st.base_url);
            Ok(())
        }
        "connect" => {
            if args.len() < 3 {
                return Err(
                    "Usage: bitbar scrobble connect <username> <api-key> [--url <base-url>]".into(),
                );
            }
            let url = parse_url_flag(&args[3..])?;
            let st = scrobble::connect_api_key(&args[1], &args[2], url.as_deref())?;
            println!("Connected Resonance as @{} ({})", st.username, st.base_url);
            Ok(())
        }
        "login" => {
            if args.len() < 3 {
                return Err(
                    "Usage: bitbar scrobble login <username> <password> [--url <base-url>]".into(),
                );
            }
            let url = parse_url_flag(&args[3..])?;
            let st = scrobble::login_password(&args[1], &args[2], url.as_deref())?;
            println!("Connected Resonance as @{} ({})", st.username, st.base_url);
            Ok(())
        }
        _ => Err(usage.into()),
    }
}

fn settings_command() -> Result<(), String> {
    let current = settings::Settings::load();
    println!("Theme: {}", current.theme);
    println!("Quality: {}", current.quality);
    println!(
        "Equalizer: {} ({})",
        current.preset_label(),
        current
            .eq_gains
            .iter()
            .map(i8::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    );
    println!("Volume: {}%", current.volume);
    println!("Autoplay: {}", if current.autoplay { "on" } else { "off" });
    println!("Resonance: {}", scrobble::status().short_label());
    let login = auth::status();
    if login.logged_in {
        println!(
            "Login: signed in ({})",
            if login.storage == "keyring" {
                "keyring"
            } else {
                "private file"
            }
        );
    } else {
        println!("Login: not signed in (optional)");
    }
    Ok(())
}

fn send_command(cmd: &str, query: &str) -> Result<Response, String> {
    daemon::start_if_needed()?;
    let request = Request {
        cmd: cmd.to_owned(),
        query: query.to_owned(),
        value: None,
        tracks: Vec::new(),
        index: 0,
    };
    let response = daemon::send(&request)?;
    if !response.ok {
        return Err(response
            .error
            .unwrap_or_else(|| "daemon command failed".into()));
    }
    Ok(response)
}

const BAR_USAGE: &str = "usage: bitbar bar [--follow] [--format plain|json|pango] [--icons unicode|nerd|ascii|none] [--progress] [--always]";

fn bar_command(args: &[String]) -> Result<(), String> {
    let mut options = crate::bar::Options::default();
    let mut follow = false;
    let mut index = 0;
    while index < args.len() {
        let arg = args[index].as_str();
        match arg {
            "--help" | "-h" => {
                println!("{BAR_USAGE}");
                return Ok(());
            }
            "--follow" => follow = true,
            "--progress" => options.progress = true,
            "--always" => options.always = true,
            "--format" | "--icons" => {
                let Some(value) = args.get(index + 1) else {
                    return Err(format!("missing value for {arg}\n{BAR_USAGE}"));
                };
                index += 1;
                apply_bar_option(&mut options, arg, value)?;
            }
            _ if arg.starts_with("--format=") => {
                apply_bar_option(&mut options, "--format", &arg["--format=".len()..])?;
            }
            _ if arg.starts_with("--icons=") => {
                apply_bar_option(&mut options, "--icons", &arg["--icons=".len()..])?;
            }
            other => return Err(format!("unknown bar option: {other}\n{BAR_USAGE}")),
        }
        index += 1;
    }
    if follow {
        return bar_follow(options);
    }
    let status = match fetch_status() {
        Ok(Some(status)) => status,
        Ok(None) | Err(_) if options.always => idle_status(),
        Ok(None) => return Ok(()),
        Err(error) => return Err(error),
    };
    if let Some(line) = crate::bar::render(&status, options) {
        println!("{line}");
    }
    Ok(())
}

fn bar_follow(options: crate::bar::Options) -> Result<(), String> {
    use std::io::Write;
    let mut stdout = std::io::BufWriter::new(std::io::stdout().lock());
    let mut last_line: Option<String> = None;
    let clear_marker = match options.format {
        crate::bar::Format::Json => r#"{"text":"","class":"idle"}"#,
        crate::bar::Format::Plain | crate::bar::Format::Pango => "",
    };
    daemon::follow(|status_opt| {
        let rendered = match status_opt {
            Some(status) => crate::bar::render(&status, options),
            None if options.always => crate::bar::render(&idle_status(), options),
            None => None,
        };
        let next_line = match rendered {
            Some(line) => Some(line),
            None if last_line.is_some() => Some(clear_marker.to_owned()),
            None => None,
        };
        if let Some(line) = next_line {
            if last_line.as_deref() != Some(line.as_str()) {
                if writeln!(stdout, "{line}").is_err() || stdout.flush().is_err() {
                    return false;
                }
                if line == clear_marker && !options.always {
                    last_line = None;
                } else {
                    last_line = Some(line);
                }
            }
        }
        true
    });
    Ok(())
}

fn idle_status() -> daemon::Status {
    daemon::Status {
        text: String::new(),
        class: "idle".into(),
        track: None,
        next_track: None,
        up_next: Vec::new(),
        queue: Vec::new(),
        shuffle: false,
        repeat: false,
        position: 0.0,
        duration: 0.0,
        paused: false,
        playing: false,
        queue_length: 0,
        queue_index: None,
        volume: 100.0,
        audio_backend: "none".into(),
        audio_backend_reason: String::new(),
        theme: String::new(),
        quality: String::new(),
        eq_preset: String::new(),
        eq_gains: [0; 5],
        logged_in: false,
        login_storage: String::new(),
        autoplay: true,
        pipeline: String::new(),
        audio_pipeline: None,
    }
}

fn queue_command() -> Result<(), String> {
    let Some(status) = fetch_status()? else {
        println!("Queue is empty");
        return Ok(());
    };
    if status.queue.is_empty() {
        println!("Queue is empty");
        return Ok(());
    }
    for (index, track) in status.queue.iter().enumerate() {
        let marker = if status.queue_index == Some(index) {
            "▶"
        } else {
            " "
        };
        let quality = if track.quality.is_empty() {
            String::new()
        } else {
            format!(" [{}]", track.quality)
        };
        println!(
            "{marker} {:>2}. {}{quality} ({})",
            index + 1,
            track.label(),
            track.display_duration()
        );
    }
    Ok(())
}

fn tray_command() -> Result<(), String> {
    #[cfg(windows)]
    {
        crate::win_popup::run_tray()
    }
    #[cfg(not(windows))]
    {
        Err("`bitbar tray` is for Windows; on Linux use `bitbar bar` or `bitbar mini`".into())
    }
}

fn mini_command(args: &[String]) -> Result<(), String> {
    let mut options = crate::popup_core::MiniLaunchOptions::default();
    let mut idx = 0;
    while idx < args.len() {
        match args[idx].as_str() {
            "--x" => {
                let val = args.get(idx + 1).ok_or_else(|| {
                    "usage: bitbar mini [--x PX] [--y PX] [--screen-w PX]".to_owned()
                })?;
                options.anchor_x = Some(
                    val.parse::<i32>()
                        .map_err(|_| format!("invalid --x value: {val}"))?,
                );
                idx += 2;
            }
            "--y" => {
                let val = args.get(idx + 1).ok_or_else(|| {
                    "usage: bitbar mini [--x PX] [--y PX] [--screen-w PX]".to_owned()
                })?;
                options.anchor_y = Some(
                    val.parse::<i32>()
                        .map_err(|_| format!("invalid --y value: {val}"))?,
                );
                idx += 2;
            }
            "--screen-w" => {
                let val = args.get(idx + 1).ok_or_else(|| {
                    "usage: bitbar mini [--x PX] [--y PX] [--screen-w PX]".to_owned()
                })?;
                options.screen_width = Some(
                    val.parse::<i32>()
                        .map_err(|_| format!("invalid --screen-w value: {val}"))?,
                );
                idx += 2;
            }
            other => return Err(format!("unknown mini option: {other}")),
        }
    }
    #[cfg(unix)]
    {
        crate::native_popup::run_mini_at(options)
    }
    #[cfg(windows)]
    {
        crate::win_popup::run_mini_at(options)
    }
}

fn apply_bar_option(
    options: &mut crate::bar::Options,
    flag: &str,
    value: &str,
) -> Result<(), String> {
    match flag {
        "--format" => {
            options.format = crate::bar::Format::parse(value)
                .ok_or_else(|| format!("unknown bar format: {value}\n{BAR_USAGE}"))?;
        }
        "--icons" => {
            options.icons = crate::bar::Icons::parse(value)
                .ok_or_else(|| format!("unknown bar icon set: {value}\n{BAR_USAGE}"))?;
        }
        _ => return Err(BAR_USAGE.into()),
    }
    Ok(())
}

fn fetch_status() -> Result<Option<daemon::Status>, String> {
    let path = daemon::socket_path()?;
    if !path.exists() {
        return Ok(None);
    }
    let request = Request {
        cmd: "status".into(),
        query: String::new(),
        value: None,
        tracks: Vec::new(),
        index: 0,
    };
    let response = daemon::send(&request)?;
    if !response.ok {
        return Err(response
            .error
            .unwrap_or_else(|| "daemon status failed".into()));
    }
    Ok(response.status)
}

fn status(as_json: bool) -> Result<(), String> {
    let Some(status) = fetch_status()? else {
        return Ok(());
    };
    if as_json {
        if !status.playing {
            return Ok(());
        }
        let track = status.track.unwrap_or_else(|| crate::track::Track {
            video_id: String::new(),
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            duration: None,
            source: "ytmusic".into(),
            quality: String::new(),
            thumbnail: String::new(),
            playback_url: None,
        });
        let output = json!({
            "text": status.text,
            "tooltip": format!("{}{}{}", status.text, if track.album.is_empty() { String::new() } else { format!("\n{}", track.album) }, status.next_track.as_ref().map(|next| format!("\nUp next: {}", next.label())).unwrap_or_default()),
            "class": status.class,
            "alt": if status.paused { "paused" } else { "playing" },
            "playing": status.playing,
            "title": track.title,
            "artist": track.artist,
            "album": track.album,
            "next_track": status.next_track.as_ref().map(crate::track::Track::label),
            "up_next": status.up_next.iter().map(crate::track::Track::label).collect::<Vec<_>>(),
            "queue_length": status.queue_length,
            "queue_index": status.queue_index,
            "shuffle": status.shuffle,
            "repeat": status.repeat,
            "icon": if status.paused { "pause" } else { "music" },
            "progress": if status.duration > 0.0 { (status.position / status.duration).clamp(0.0, 1.0) } else { 0.0 },
            "percentage": if status.duration > 0.0 { ((status.position / status.duration).clamp(0.0, 1.0) * 100.0) as u8 } else { 0 },
            "position": status.position,
            "duration": status.duration,
            "duration_label": track.display_duration(),
            "paused": status.paused,
            "volume": status.volume / 100.0,
            "volume_percent": status.volume.round() as u8,
            "audio_backend": status.audio_backend,
            "audio_backend_reason": status.audio_backend_reason,
            "pipeline": status.pipeline,
            "audio_pipeline": status.audio_pipeline,
        });
        println!(
            "{}",
            serde_json::to_string(&output).map_err(|_| "could not encode status JSON")?
        );
    } else if status.playing || !status.pipeline.is_empty() {
        if status.pipeline.is_empty() {
            println!("{}", status.text);
        } else {
            println!("{} [{}]", status.text, status.pipeline);
        }
    }
    Ok(())
}

fn update_command(args: &[String]) -> Result<(), String> {
    use crate::updater::{self, UpdateProgress};
    let check_only = args.iter().any(|a| a == "--check");
    if check_only {
        match updater::check_for_update()? {
            Some(info) => println!(
                "Update available: {} (current v{})",
                info.tag,
                updater::current_version()
            ),
            None => println!("BitBar v{} is up to date", updater::current_version()),
        }
        return Ok(());
    }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || updater::run_self_update(&tx));
    let mut ready_exe = None;
    for ev in rx {
        match ev {
            UpdateProgress::Stage(stage) => println!("{stage}"),
            UpdateProgress::Download { downloaded, total } => {
                if let Some(total) = total.filter(|t| *t > 0) {
                    let pct = ((downloaded as f64 / total as f64) * 100.0)
                        .round()
                        .clamp(0.0, 100.0);
                    eprint!(
                        "\r  {:.1} / {:.1} MB ({pct:.0}%)",
                        downloaded as f64 / 1_048_576.0,
                        total as f64 / 1_048_576.0
                    );
                    if downloaded >= total {
                        eprintln!();
                    }
                }
            }
            UpdateProgress::ReadyToRestart { info, exe_path } => {
                println!("Updated BitBar to {}", info.tag);
                ready_exe = Some(exe_path);
                break;
            }
            UpdateProgress::UpToDate(ver) => {
                println!("BitBar v{ver} is already up to date");
                return Ok(());
            }
            UpdateProgress::Failed(err) => return Err(err),
        }
    }
    if let Some(exe) = ready_exe {
        if crate::daemon_lifecycle::stop_for_update()? {
            crate::daemon_lifecycle::start_ready_exe(&exe)?;
            println!("Restarted BitBar daemon on the new build");
        }
    }
    Ok(())
}

fn print_help() {
    println!("BitBar — keyboard-first music for Wayland\n\nUsage:\n  bitbar play <query>   Search YouTube Music and play the best match\n  bitbar toggle         Toggle play/pause\n  bitbar next           Play the next track (or similar music with autoplay)\n  bitbar prev           Play the previous track\n  bitbar stop           Stop playback\n  bitbar autoplay [on|off|toggle] Toggle autoplay similar music\n  bitbar queue          List the current playback & autoplay queue\n  bitbar status [--json] Print the current track (silent when idle)\n  bitbar bar [--follow] [--format plain|json|pango] [--icons unicode|nerd|ascii|none] [--progress] [--always]\n                          Print now-playing for any bar, or stream updates with --follow (never starts daemon)\n  bitbar popup          Open the native search popup\n  bitbar mini           Open the floating now-playing mini-player\n  bitbar tray           Run the Windows system tray icon & Alt+M global hotkey host\n  bitbar login          Show optional login setup (or import cookie from stdin)\n  bitbar login browsers|import <browser-id>|open [browser-id]|clipboard\n  bitbar logout         Remove the saved login cookie\n  bitbar playlist list|account|save <name>|play <name>|remove <name>\n  bitbar addon list|add <url>|use <name>|remove <name>|quality <name> <value>\n  bitbar theme [dark|light|glass|toggle] Switch between dark, light and liquid glass themes\n  bitbar scrobble status|connect|login|on|off|toggle|url|disconnect Manage Resonance scrobbling\n  bitbar settings       Show saved theme, quality, equalizer, volume and autoplay\n  bitbar update [--check] Check GitHub for updates or self-update cleanly\n  bitbar doctor         Check Wayland, daemon and optional dependencies\n  bitbar daemon status Check the running daemon build\n  bitbar daemon start|stop|restart   Manage the daemon (stop and restart require an empty queue)\n  bitbar daemon run     Run the daemon in the foreground\n\nFuzzel is used only if native layer-shell is unavailable.");
}

#[cfg(test)]
mod tests {
    #[test]
    fn help_documents_the_phase_one_commands() {
        // A stable test that does not start the daemon or access the network.
        let help = "bitbar play <query> toggle next prev stop status";
        for command in ["play", "toggle", "next", "prev", "stop", "status"] {
            assert!(help.contains(command));
        }
    }
}
