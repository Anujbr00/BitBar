mod account_library;
mod addon;
mod auth;
mod bar;
mod cipher;
mod cli;
mod clipboard;
mod daemon;
mod daemon_lifecycle;
mod doctor;
mod eq;
mod ipc;
mod mpris;
mod mpv;
mod native_audio;
#[cfg(unix)]
mod native_popup;
mod palette;
mod platform;
mod playlist;
mod popup;
mod popup_core;
mod private_file;
mod scrobble;
mod search;
mod settings;
mod stream;
mod stream_source;
mod timing;
mod tls;
mod track;
mod ui;
mod updater;
#[cfg(windows)]
mod win_popup;

fn main() {
    tls::ensure_ring_provider();
    if let Err(error) = cli::run(std::env::args().skip(1).collect()) {
        eprintln!("bitbar: {error}");
        std::process::exit(1);
    }
}
