mod account_library;
mod addon;
mod auth;
mod bar;
mod cli;
mod clipboard;
mod daemon;
mod daemon_lifecycle;
mod doctor;
mod eq;
mod playlist;
mod palette;
mod private_file;
mod settings;
mod mpv;
mod mpris;
mod popup;
mod native_audio;
mod native_popup;
mod scrobble;
mod search;
mod stream;
mod tls;
mod track;
mod ui;
mod updater;

fn main() {
    tls::ensure_ring_provider();
    if let Err(error) = cli::run(std::env::args().skip(1).collect()) {
        eprintln!("bitbar: {error}");
        std::process::exit(1);
    }
}
