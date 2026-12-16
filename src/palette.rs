#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Commands,
    Settings,
    Theme,
    Quality,
    Eq,
    Playlists,
    PlaylistDetail,
    Queue,
    AccountPlaylists,
    AccountTracks,
    Accounts,
    Addons,
    AddonDetail,
    Login,
    Scrobble,
    Update,
    Confirm,
}

impl Page {
    pub fn title(self) -> Option<&'static str> {
        Some(match self {
            Self::Commands | Self::Eq => return None,
            Self::Settings => "/settings · Settings",
            Self::Theme => "/theme · Appearance",
            Self::Quality => "/quality · Audio quality",
            Self::Playlists => "/playlist · Saved playlists",
            Self::PlaylistDetail => "/playlist · Actions",
            Self::Queue => "/queue · Up next & autoplay",
            Self::AccountPlaylists => "/account · Your playlists",
            Self::AccountTracks => "/account · Playlist tracks",
            Self::Accounts => "/accounts · Choose account",
            Self::Addons => "/addon · Add-ons",
            Self::AddonDetail => "/addon · Actions",
            Self::Login => "/login · YouTube Music",
            Self::Scrobble => "/scrobble · Resonance",
            Self::Update => "/update · BitBar Update",
            Self::Confirm => "Confirm removal",
        })
    }
}

#[derive(Clone)]
pub enum Action {
    Page(Page),
    Theme(&'static str),
    Quality(&'static str),
    ToggleAutoplay,
    ToggleScrobble,
    ScrobbleDisconnect,
    Playlist(String),
    QueueSelect(usize),
    Play(String),
    AccountLibrary,
    ChooseAccount,
    SelectAccount(crate::account_library::Identity),
    AccountPlaylist(String),
    AccountPlay(std::sync::Arc<[crate::track::Track]>, usize),
    Addon(String),
    PreferAddon(String),
    ConfirmRemove(Remove),
    Remove(Remove),
    Prompt(Field),
    OpenBrowser(&'static str),
    ImportBrowser(&'static str),
    ImportCookie,
    SignOut,
}

#[derive(Clone)]
pub enum Remove {
    Addon(String),
    Playlist(String),
}

pub struct Row {
    pub label: String,
    pub detail: String,
    pub action: Action,
}

impl Row {
    pub fn new(label: impl Into<String>, detail: impl Into<String>, action: Action) -> Self {
        Self {
            label: label.into(),
            detail: detail.into(),
            action,
        }
    }
}

pub fn matching_rows(rows: &[Row], filter: Option<&str>) -> Vec<usize> {
    let needle = filter
        .unwrap_or_default()
        .trim()
        .trim_start_matches('/')
        .to_ascii_lowercase();
    // A named action (e.g. /import) wins over a descriptive row that contains the word.
    if let Some(exact) = rows.iter().position(|row| {
        row.label
            .strip_prefix('/')
            .and_then(|label| label.split_whitespace().next())
            .is_some_and(|command| command.eq_ignore_ascii_case(&needle))
    }) {
        return vec![exact];
    }
    rows.iter()
        .enumerate()
        .filter_map(|(index, row)| {
            let label = row.label.trim_start_matches('/').to_ascii_lowercase();
            (needle.is_empty() || label.contains(&needle)).then_some(index)
        })
        .collect()
}

#[derive(Clone)]
pub enum Field {
    AddonUrl,
    PlaylistName,
    Volume,
    AddonQuality(String),
    ResonanceConnect,
    ResonanceUrl,
}

impl Field {
    pub fn title(&self) -> &'static str {
        match self {
            Self::AddonUrl => "/add · Add-on URL",
            Self::PlaylistName => "/save · Playlist name",
            Self::Volume => "/volume · 0–130%",
            Self::AddonQuality(_) => "/quality · Add-on quality",
            Self::ResonanceConnect => "/connect · Resonance API key",
            Self::ResonanceUrl => "/server · Resonance URL",
        }
    }

    pub fn placeholder(&self) -> &'static str {
        match self {
            Self::AddonUrl => "Paste or type the URL (hidden)",
            Self::PlaylistName => "Name this queue",
            Self::Volume => "Enter a percentage from 0 to 130",
            Self::AddonQuality(_) => "For example: max, hires, high, low",
            Self::ResonanceConnect => "Paste username:api_key (key hidden)",
            Self::ResonanceUrl => "https://resonance.env.pm",
        }
    }
}

pub struct Input {
    pub field: Field,
    pub value: String,
}

impl Input {
    pub fn display(&self) -> String {
        if self.value.is_empty() {
            return self.field.placeholder().into();
        }
        if matches!(self.field, Field::AddonUrl) {
            return "URL entered (hidden)".into();
        }
        if matches!(self.field, Field::ResonanceConnect) {
            if let Some((user, _)) = self.value.split_once(':') {
                return format!("{} [token hidden]", user.trim());
            }
            return "Credentials entered (hidden)".into();
        }
        self.value.clone()
    }

    pub fn append(&mut self, text: &str) -> Result<(), String> {
        let text = text.trim_end_matches(['\r', '\n']);
        if text.chars().any(char::is_control) {
            return Err("Enter a single line of text".into());
        }
        if self.value.len() + text.len() > 16_384 {
            return Err("Input is too long".into());
        }
        self.value.push_str(text);
        Ok(())
    }
}

pub struct Frame {
    pub page: Page,
    pub rows: Vec<Row>,
    pub selected: usize,
    pub filter: Option<String>,
}

pub fn volume(text: &str) -> Result<f64, String> {
    text.trim()
        .trim_end_matches('%')
        .trim()
        .parse::<u8>()
        .ok()
        .filter(|volume| *volume <= 130)
        .map(f64::from)
        .ok_or_else(|| "Enter a whole-number volume from 0 to 130".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slash_filter_selects_a_nested_action() {
        let rows = vec![
            Row::new("/add", "Add an add-on", Action::Prompt(Field::AddonUrl)),
            Row::new(
                "Existing service",
                "example.test",
                Action::Addon("Existing service".into()),
            ),
        ];
        assert_eq!(matching_rows(&rows, Some("/add")), [0]);
        assert_eq!(matching_rows(&rows, Some("/existing")), [1]);
        assert!(matching_rows(&rows, Some("/missing")).is_empty());
    }

    #[test]
    fn manual_import_command_wins_over_similarly_named_browser_rows() {
        let rows = [
            Row::new(
                "Import from Firefox",
                "Use existing session",
                Action::ImportBrowser("firefox"),
            ),
            Row::new(
                "/import · Clipboard cookie",
                "Manual import",
                Action::ImportCookie,
            ),
        ];
        assert_eq!(matching_rows(&rows, Some("/import")), [1]);
        assert_eq!(matching_rows(&rows, Some("/firefox")), [0]);
    }

    #[test]
    fn addon_prompt_never_displays_the_link_or_its_token() {
        let mut input = Input {
            field: Field::AddonUrl,
            value: String::new(),
        };
        input
            .append("https://example.test/private-token\r\n")
            .unwrap();
        assert_eq!(input.value, "https://example.test/private-token");
        assert_eq!(input.display(), "URL entered (hidden)");
        assert!(input.append("\nextra").is_err());
    }

    #[test]
    fn volume_prompt_checks_range() {
        assert_eq!(volume(" 75% ").unwrap(), 75.0);
        assert!(volume("131").is_err());
        assert!(volume("NaN").is_err());
    }
}
