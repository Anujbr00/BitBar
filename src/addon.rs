use reqwest::blocking::Client;
use serde::Deserialize;
use serde_json::{json, Value};
use std::fs;
#[cfg(all(test, unix))]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use url::Url;

use crate::track::Track;

#[derive(Clone, Debug, Deserialize)]
struct AddonFile {
    #[serde(default)]
    addons: Vec<Addon>,
}

#[derive(Clone, Debug, Deserialize)]
struct Addon {
    name: String,
    #[serde(default)]
    base: String,
    #[serde(default)]
    order: i64,
    #[serde(default)]
    settings: Value,
}

#[derive(Clone, Debug)]
pub struct Upgrade {
    pub track: Track,
}

fn addons_path() -> PathBuf {
    crate::platform::config_base_dir()
        .join("bitchord")
        .join("addons.json")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddonSummary {
    pub name: String,
    pub host: String,
    pub quality: String,
    pub order: i64,
}

fn raw_load_from(path: &Path) -> Vec<Value> {
    let Ok(bytes) = fs::read(path) else {
        return Vec::new();
    };
    let Ok(file) = serde_json::from_slice::<Value>(&bytes) else {
        return Vec::new();
    };
    let mut items: Vec<Value> = file
        .get("addons")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    items.retain(|item| {
        item.get("name")
            .and_then(Value::as_str)
            .is_some_and(|name| !name.is_empty())
            && item
                .get("base")
                .and_then(Value::as_str)
                .is_some_and(|base| !base.is_empty())
    });
    items.sort_by(|a, b| {
        let order = |item: &Value| item.get("order").and_then(Value::as_i64).unwrap_or(0);
        let name = |item: &Value| {
            item.get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        order(a).cmp(&order(b)).then_with(|| name(a).cmp(&name(b)))
    });
    items
}

fn raw_save_to(path: &Path, addons: &[Value]) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(&json!({ "version": 1, "addons": addons }))
        .map_err(|_| "could not encode the add-on file".to_owned())?;
    crate::private_file::replace(path, &bytes).map_err(|_| "could not save add-ons".to_owned())
}

fn summary_from(item: &Value) -> AddonSummary {
    let setting = |key: &str| item.get("settings").and_then(|settings| settings.get(key));
    AddonSummary {
        name: item
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        host: mask_addon_url(item.get("base").and_then(Value::as_str).unwrap_or_default()),
        quality: setting("quality")
            .and_then(Value::as_str)
            .unwrap_or("max")
            .to_owned(),
        order: item.get("order").and_then(Value::as_i64).unwrap_or(0),
    }
}

pub fn summaries() -> Vec<AddonSummary> {
    raw_load_from(&addons_path())
        .iter()
        .map(summary_from)
        .collect()
}

pub fn has_addons() -> bool {
    !load_addons(&addons_path()).is_empty()
}

fn addon_client() -> Result<&'static Client, String> {
    static CLIENT: std::sync::OnceLock<Result<Client, String>> = std::sync::OnceLock::new();
    CLIENT
        .get_or_init(|| {
            crate::tls::ensure_ring_provider();
            Client::builder()
                .timeout(Duration::from_secs(12))
                // A manifest URL can embed a private token. Do not forward it through a redirect.
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .map_err(|_| "could not initialize the add-on client".to_owned())
        })
        .as_ref()
        .map_err(Clone::clone)
}

pub fn add_from_url(url: &str) -> Result<AddonSummary, String> {
    let trimmed = url.trim();
    let mut parsed = Url::parse(trimmed).map_err(|_| "the add-on URL is invalid".to_owned())?;
    if !matches!(parsed.scheme(), "http" | "https")
        || parsed.host_str().is_none()
        || parsed.username() != ""
        || parsed.password().is_some()
    {
        return Err("the add-on URL must use HTTP or HTTPS without credentials".into());
    }
    let path = parsed
        .path()
        .trim_end_matches('/')
        .trim_end_matches("/manifest.json")
        .trim_end_matches('/')
        .to_owned();
    parsed.set_path(if path.is_empty() { "" } else { &path });
    parsed.set_fragment(None);
    let base = parsed.to_string();
    let client = addon_client()?;
    let manifest_url = addon_url(&base, "/manifest.json", &[])?;
    let manifest = get_json(client, manifest_url)
        .map_err(|_| "could not read the add-on manifest".to_owned())?;
    let path = addons_path();
    let mut addons = raw_load_from(&path);
    let order = addons
        .iter()
        .map(|item| item.get("order").and_then(Value::as_i64).unwrap_or(0))
        .max()
        .unwrap_or(-1)
        + 1;
    let entry = parse_manifest(&base, &manifest, order)?;
    let name = entry
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    if addons.iter().any(|item| {
        item.get("name")
            .and_then(Value::as_str)
            .is_some_and(|existing| existing.eq_ignore_ascii_case(&name))
    }) {
        return Err("an add-on with this name is already saved; remove it first".into());
    }
    addons.push(entry.clone());
    raw_save_to(&path, &addons)?;
    Ok(summary_from(&entry))
}

fn parse_manifest(base: &str, manifest: &Value, order: i64) -> Result<Value, String> {
    let name = manifest
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .ok_or_else(|| "the add-on manifest has no name".to_owned())?;
    let id = manifest
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .ok_or_else(|| "the add-on manifest has no id".to_owned())?;
    let mut spec = Vec::new();
    let mut settings = serde_json::Map::new();
    for item in manifest
        .get("settings")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(key) = item
            .get("id")
            .or_else(|| item.get("key"))
            .and_then(Value::as_str)
        else {
            continue;
        };
        let mut normalised = item.clone();
        if let Some(object) = normalised.as_object_mut() {
            object.insert("id".into(), json!(key));
        }
        spec.push(normalised);
        if let Some(default) = item.get("default").filter(|value| !value.is_null()) {
            settings.insert(key.to_owned(), default.clone());
        }
    }
    let strings = |key: &str| -> Vec<Value> {
        manifest
            .get(key)
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(|text| json!(text)))
                    .collect()
            })
            .unwrap_or_default()
    };
    let catalogs: Vec<Value> = manifest
        .get("catalogs")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter(|item| item.is_object())
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    Ok(json!({
        "name": name,
        "id": id,
        "base": base,
        "version": manifest.get("version").and_then(Value::as_str).unwrap_or(""),
        "types": strings("types"),
        "resources": strings("resources"),
        "catalogs": catalogs,
        "spec": spec,
        "settings": Value::Object(settings),
        "order": order,
    }))
}

fn find_index(addons: &[Value], wanted: &str) -> Option<usize> {
    let wanted = wanted.trim().to_ascii_lowercase();
    if wanted.is_empty() {
        return None;
    }
    let name = |item: &Value, key: &str| {
        item.get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_ascii_lowercase()
    };
    addons
        .iter()
        .position(|item| name(item, "name") == wanted || name(item, "id") == wanted)
        .or_else(|| {
            addons
                .iter()
                .position(|item| name(item, "name").contains(&wanted))
        })
}

pub fn use_first(name: &str) -> Result<AddonSummary, String> {
    let path = addons_path();
    let mut addons = raw_load_from(&path);
    let index =
        find_index(&addons, name).ok_or_else(|| "no saved add-on matches that name".to_owned())?;
    let selected = addons.remove(index);
    addons.insert(0, selected);
    for (position, item) in addons.iter_mut().enumerate() {
        if let Some(object) = item.as_object_mut() {
            object.insert("order".into(), json!(position as i64));
        }
    }
    raw_save_to(&path, &addons)?;
    Ok(summary_from(&addons[0]))
}

pub fn remove(name: &str) -> Result<AddonSummary, String> {
    let path = addons_path();
    let mut addons = raw_load_from(&path);
    let index =
        find_index(&addons, name).ok_or_else(|| "no saved add-on matches that name".to_owned())?;
    let removed = addons.remove(index);
    for (position, item) in addons.iter_mut().enumerate() {
        if let Some(object) = item.as_object_mut() {
            object.insert("order".into(), json!(position as i64));
        }
    }
    raw_save_to(&path, &addons)?;
    Ok(summary_from(&removed))
}

fn valid_setting(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 24
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

pub fn set_quality(name: &str, quality: &str) -> Result<AddonSummary, String> {
    let quality = quality.trim().to_ascii_lowercase();
    if !valid_setting(&quality) {
        return Err("add-on quality must be a short word such as max, hires, high or low".into());
    }
    let path = addons_path();
    let mut addons = raw_load_from(&path);
    let index =
        find_index(&addons, name).ok_or_else(|| "no saved add-on matches that name".to_owned())?;
    let item = addons[index]
        .as_object_mut()
        .ok_or_else(|| "saved add-on entry is invalid".to_owned())?;
    let settings = item.entry("settings").or_insert_with(|| json!({}));
    if !settings.is_object() {
        *settings = json!({});
    }
    if let Some(object) = settings.as_object_mut() {
        object.insert("quality".into(), json!(quality));
    }
    raw_save_to(&path, &addons)?;
    Ok(summary_from(&addons[index]))
}

pub fn set_atmos(name: &str, enabled: bool) -> Result<AddonSummary, String> {
    let path = addons_path();
    let mut addons = raw_load_from(&path);
    let index =
        find_index(&addons, name).ok_or_else(|| "no saved add-on matches that name".to_owned())?;
    let item = addons[index]
        .as_object_mut()
        .ok_or_else(|| "saved add-on entry is invalid".to_owned())?;
    let settings = item.entry("settings").or_insert_with(|| json!({}));
    if !settings.is_object() {
        *settings = json!({});
    }
    if let Some(object) = settings.as_object_mut() {
        object.insert("atmos".into(), json!(enabled));
    }
    raw_save_to(&path, &addons)?;
    Ok(summary_from(&addons[index]))
}

#[allow(dead_code)] // Used by the setup TUI when it is added.
pub fn mask_addon_url(raw: &str) -> String {
    Url::parse(raw)
        .map(|url| url.host_str().unwrap_or("invalid-addon").to_owned())
        .unwrap_or_else(|_| "invalid-addon".to_owned())
}

fn load_addons(path: &Path) -> Vec<Addon> {
    let Ok(bytes) = std::fs::read(path) else {
        return Vec::new();
    };
    let Ok(mut file) = serde_json::from_slice::<AddonFile>(&bytes) else {
        return Vec::new();
    };
    file.addons
        .sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.name.cmp(&b.name)));
    file.addons
        .into_iter()
        .filter(|a| !a.name.is_empty() && !a.base.is_empty())
        .collect()
}

fn addon_url(base: &str, endpoint: &str, params: &[(&str, String)]) -> Result<Url, String> {
    let mut url = Url::parse(base).map_err(|_| "saved add-on URL is invalid".to_owned())?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("saved add-on URL must use HTTP or HTTPS".into());
    }
    let prefix = url.path().trim_end_matches('/');
    url.set_path(&format!("{prefix}{endpoint}"));
    if !params.is_empty() {
        let mut pairs = url.query_pairs_mut();
        for (key, value) in params {
            pairs.append_pair(key, value);
        }
    }
    Ok(url)
}

fn settings_params(addon: &Addon) -> Vec<(&'static str, String)> {
    let mut values = Vec::new();
    if let Some(quality) = addon.settings.get("quality").and_then(Value::as_str) {
        values.push(("quality", quality.to_owned()));
    }
    if addon.settings.get("atmos").is_some_and(|value| {
        value.as_bool().unwrap_or_else(|| {
            value
                .as_str()
                .unwrap_or_default()
                .eq_ignore_ascii_case("true")
        })
    }) {
        values.push(("atmos", "true".into()));
    }
    values
}

fn get_json(client: &Client, url: Url) -> Result<Value, String> {
    // Never include the request URL in an error: the URL path may be an addon token.
    let response = client
        .get(url)
        .header("Accept", "application/json")
        .header(
            "User-Agent",
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/131.0 Safari/537.36",
        )
        .send()
        .map_err(|_| "could not reach a configured add-on".to_owned())?;
    if !response.status().is_success() {
        return Err(format!(
            "configured add-on returned HTTP {}",
            response.status().as_u16()
        ));
    }
    response
        .json()
        .map_err(|_| "configured add-on returned invalid JSON".to_owned())
}

fn search_addon(client: &Client, addon: &Addon, query: &str) -> Result<Vec<Track>, String> {
    let mut params = vec![("q", query.to_owned())];
    params.extend(settings_params(addon));
    let url = addon_url(&addon.base, "/search", &params)?;
    let data = get_json(client, url)?;
    let items = data
        .get("tracks")
        .and_then(Value::as_array)
        .ok_or("add-on search response has no tracks")?;
    Ok(items
        .iter()
        .filter_map(|item| {
            let id = item.get("id")?.as_str()?.to_owned();
            Some(Track {
                video_id: id,
                title: item
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or("Unknown")
                    .to_owned(),
                artist: item
                    .get("artist")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                album: item
                    .get("album")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                duration: item
                    .get("duration")
                    .and_then(|v| v.as_u64().or_else(|| v.as_str()?.parse().ok())),
                source: addon.name.clone(),
                quality: String::new(),
                thumbnail: String::new(),
                playback_url: None,
            })
        })
        .collect())
}

fn normalize(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .filter(char::is_ascii_alphanumeric)
        .collect()
}

fn has_unwanted_variant(wanted_lower: &str, found_lower: &str) -> bool {
    const VARIANTS: &[&str] = &[
        "slowed",
        "reverb",
        "sped up",
        "speed up",
        "nightcore",
        "instrumental",
        "karaoke",
        "acapella",
        "a capella",
        "cover",
        "live",
        "remix",
        "8d",
        "lofi",
    ];
    VARIANTS
        .iter()
        .any(|tag| found_lower.contains(tag) && !wanted_lower.contains(tag))
}

fn close_match(wanted: &Track, found: &Track) -> bool {
    let wanted_title = normalize(&wanted.title);
    let found_title = normalize(&found.title);
    let wanted_artist = normalize(&wanted.artist);
    let found_artist = normalize(&found.artist);
    if wanted_title.is_empty()
        || found_title.is_empty()
        || !(wanted_title == found_title
            || wanted_title.contains(&found_title)
            || found_title.contains(&wanted_title))
    {
        return false;
    }
    if has_unwanted_variant(
        &wanted.title.to_ascii_lowercase(),
        &found.title.to_ascii_lowercase(),
    ) {
        return false;
    }
    if !wanted_artist.is_empty()
        && !found_artist.is_empty()
        && !(wanted_artist.contains(&found_artist) || found_artist.contains(&wanted_artist))
    {
        return false;
    }
    match (wanted.duration, found.duration) {
        (Some(a), Some(b)) => a.abs_diff(b) <= 4,
        _ => true,
    }
}

fn is_lossless(info: &Value) -> bool {
    let codec = info
        .get("codec")
        .or_else(|| info.get("format"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_ascii_lowercase();
    if codec.contains("flac") || codec.contains("alac") {
        return true;
    }
    if ["streamQuality", "audioQuality", "quality"]
        .iter()
        .any(|key| {
            info.get(*key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_ascii_lowercase()
                .contains("lossless")
        })
    {
        return true;
    }
    let depth = info
        .get("bitDepth")
        .and_then(|v| v.as_u64().or_else(|| v.as_str()?.parse().ok()))
        .unwrap_or(0);
    depth >= 16
        && info
            .get("container")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_ascii_lowercase()
            .contains("flac")
}

fn quality_label(info: &Value) -> String {
    let codec = info
        .get("codec")
        .or_else(|| info.get("format"))
        .and_then(Value::as_str)
        .unwrap_or("flac");
    let depth = info
        .get("bitDepth")
        .and_then(|v| v.as_u64().or_else(|| v.as_str()?.parse().ok()))
        .unwrap_or(0);
    let rate = info
        .get("sampleRate")
        .and_then(|v| v.as_u64().or_else(|| v.as_str()?.parse().ok()))
        .unwrap_or(0);
    if depth > 0 && rate > 0 {
        let label = format!("{} {}/{}", codec, depth, (rate + 500) / 1000);
        if rate > 48_000 {
            return format!("HiRes {}/{}", depth, (rate + 500) / 1000);
        }
        return label;
    }
    info.get("streamQuality")
        .and_then(Value::as_str)
        .unwrap_or(codec)
        .replace('_', " ")
}

pub fn try_upgrade(track: &Track) -> Option<Upgrade> {
    try_upgrade_from(track, &addons_path())
}

fn try_upgrade_from(track: &Track, path: &Path) -> Option<Upgrade> {
    let addons = load_addons(path);
    if addons.is_empty() {
        return None;
    }
    let client = addon_client().ok()?;
    let query = format!("{} {}", track.title, track.artist)
        .trim()
        .to_owned();
    for addon in addons {
        let candidates = match search_addon(client, &addon, &query) {
            Ok(items) => items,
            Err(_) => continue,
        };
        let Some(candidate) = candidates
            .iter()
            .find(|candidate| close_match(track, candidate))
        else {
            continue;
        };
        let params = settings_params(&addon);
        let url = match addon_url(
            &addon.base,
            &format!(
                "/stream/{}",
                url::form_urlencoded::byte_serialize(candidate.video_id.as_bytes())
                    .collect::<String>()
            ),
            &params,
        ) {
            Ok(url) => url,
            Err(_) => continue,
        };
        let info = match get_json(client, url) {
            Ok(value) => value,
            Err(_) => continue,
        };
        let Some(stream_url) = info
            .get("url")
            .and_then(Value::as_str)
            .filter(|u| u.starts_with("https://") || u.starts_with("http://"))
        else {
            continue;
        };
        if !is_lossless(&info) {
            continue;
        }
        let mut upgraded = track.clone();
        upgraded.source = candidate.source.clone();
        upgraded.quality = quality_label(&info);
        upgraded.playback_url = Some(stream_url.to_owned());
        return Some(Upgrade { track: upgraded });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track::Track;

    fn track(title: &str, artist: &str, duration: Option<u64>) -> Track {
        Track {
            video_id: "1".into(),
            title: title.into(),
            artist: artist.into(),
            album: String::new(),
            duration,
            source: "ytmusic".into(),
            quality: String::new(),
            thumbnail: String::new(),
            playback_url: None,
        }
    }

    #[test]
    fn manifest_builder_keeps_unknown_fields_and_private_token_out_of_summary() {
        let manifest = serde_json::json!({
            "name": "Mock Addon", "id": "mock", "version": "2",
            "types": ["track"], "resources": ["search"], "catalogs": [{"id": "c", "unknown": true}],
            "settings": [{"id": "quality", "default": "max"}, {"key": "atmos", "default": false}, {"id": "ignored"}]
        });
        let entry =
            parse_manifest("https://addon.example/private-test-token", &manifest, 3).unwrap();
        assert_eq!(entry["name"], "Mock Addon");
        assert_eq!(entry["version"], "2");
        assert_eq!(entry["settings"]["quality"], "max");
        assert_eq!(entry["settings"]["atmos"], false);
        assert_eq!(entry["catalogs"][0]["unknown"], true);
        let summary = summary_from(&entry);
        assert_eq!(summary.host, "addon.example");
        assert!(!format!("{summary:?}").contains("private-test-token"));
        assert!(parse_manifest(
            "https://addon.example/token",
            &serde_json::json!({"name": "x"}),
            0
        )
        .is_err());
    }

    #[test]
    fn addon_management_preserves_entries_and_writes_private_file() {
        let path = std::env::temp_dir().join(format!(
            "bitchord-addons-manage-{}.json",
            std::process::id()
        ));
        let items = vec![
            serde_json::json!({"name":"Second","id":"b","base":"https://two.example/secret-two","order":1,"settings":{"quality":"max"},"extra":"keep-me"}),
            serde_json::json!({"name":"First","id":"a","base":"https://one.example/secret-one","order":0,"settings":{}}),
        ];
        raw_save_to(&path, &items).unwrap();
        #[cfg(unix)]
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let loaded = raw_load_from(&path);
        assert_eq!(loaded[0]["name"], "First");
        assert_eq!(loaded[1]["extra"], "keep-me");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("secret-two")); // stored for use, never shown in summaries
        assert_eq!(summary_from(&loaded[1]).host, "two.example");
        assert!(!format!("{:?}", summary_from(&loaded[1])).contains("secret-two"));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn display_mask_only_shows_addon_host() {
        assert_eq!(
            mask_addon_url("https://addon.example/very-secret-token?x=secret"),
            "addon.example"
        );
        assert_eq!(mask_addon_url("not a url"), "invalid-addon");
    }

    #[test]
    fn match_requires_title_artist_and_close_duration() {
        assert!(close_match(
            &track("Die With A Smile", "Lady Gaga", Some(200)),
            &track("Die With A Smile", "Lady Gaga", Some(202))
        ));
        assert!(!close_match(
            &track("Die With A Smile", "Lady Gaga", Some(200)),
            &track("Die With A Smile", "Other", Some(200))
        ));
        assert!(!close_match(
            &track("Die With A Smile", "Lady Gaga", Some(200)),
            &track("Die With A Smile", "Lady Gaga", Some(220))
        ));
    }

    #[test]
    fn configured_addon_can_supply_a_matching_lossless_stream() {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;
        use std::thread;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let responses = [
                r#"{"tracks":[{"id":"addon-track-1","title":"Die With A Smile","artist":"Lady Gaga","duration":225}]}"#,
                r#"{"url":"https://audio.example/temporary","codec":"flac","bitDepth":16,"sampleRate":44100}"#,
            ];
            let expected = [
                "/private-test-token/search?",
                "/private-test-token/stream/addon-track-1",
            ];
            for (body, prefix) in responses.into_iter().zip(expected) {
                let (stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(std::time::Duration::from_secs(2)))
                    .unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut request_line = String::new();
                reader.read_line(&mut request_line).unwrap();
                assert!(
                    request_line.starts_with(&format!("GET {prefix}")),
                    "unexpected mock request path"
                );
                loop {
                    let mut header = String::new();
                    if reader.read_line(&mut header).unwrap() == 0 || header == "\r\n" {
                        break;
                    }
                }
                let mut writer = stream;
                write!(writer, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}", body.len(), body).unwrap();
                writer.flush().unwrap();
            }
        });

        let root = std::env::temp_dir().join(format!("bitchord-addon-test-{}", std::process::id()));
        let config_dir = root.join("bitchord");
        std::fs::create_dir_all(&config_dir).unwrap();
        let config = serde_json::json!({"version":1,"addons":[{
            "name":"Mock Addon","id":"mock","base":format!("http://{address}/private-test-token"),"order":0,"settings":{}
        }]});
        let path = config_dir.join("addons.json");
        std::fs::write(&path, serde_json::to_vec(&config).unwrap()).unwrap();
        crate::platform::set_private_file_permissions(&path).unwrap();

        let wanted = track("Die With A Smile", "Lady Gaga", Some(225));
        let upgrade = try_upgrade_from(&wanted, &path).expect("mock addon should match the query");
        server.join().unwrap();
        std::fs::remove_dir_all(&root).unwrap();

        assert_eq!(upgrade.track.video_id, wanted.video_id);
        assert_eq!(upgrade.track.source, "Mock Addon");
        assert_eq!(upgrade.track.quality, "flac 16/44");
        assert_eq!(
            upgrade.track.playback_url.as_deref(),
            Some("https://audio.example/temporary")
        );
        assert_eq!(
            mask_addon_url(&format!("http://{address}/private-test-token")),
            "127.0.0.1"
        );
    }

    #[test]
    fn close_match_rejects_unrequested_remix_or_slowed_variants() {
        let wanted = track("Therefore I Am", "Billie Eilish", Some(175));
        let slowed = track(
            "Therefore I Am (Slowed + Reverb)",
            "Billie Eilish",
            Some(175),
        );
        let exact = track("Therefore I Am", "Billie Eilish", Some(175));
        assert!(!close_match(&wanted, &slowed));
        assert!(close_match(&wanted, &exact));
    }
}
