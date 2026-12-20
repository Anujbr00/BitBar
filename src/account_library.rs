//! Read-only access to the signed-in user's YouTube Music playlists.
use crate::track::Track;
use reqwest::{
    blocking::Client,
    header::{HeaderValue, AUTHORIZATION, COOKIE},
};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    io::Read,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const ORIGIN: &str = "https://music.youtube.com";
const BROWSE: &str = "https://music.youtube.com/youtubei/v1/browse?prettyPrint=false";
const EDIT_PLAYLIST: &str =
    "https://music.youtube.com/youtubei/v1/browse/edit_playlist?prettyPrint=false";
const ACCOUNTS: &str =
    "https://music.youtube.com/youtubei/v1/account/accounts_list?prettyPrint=false";
const MAX_ACCOUNTS: u8 = 10;

#[derive(Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Identity {
    pub index: u8,
    pub page_id: Option<String>,
}

pub struct Account {
    pub identity: Identity,
    pub name: String,
    pub handle: String,
}

pub fn parse_index(value: &str) -> Result<u8, String> {
    value
        .parse::<u8>()
        .ok()
        .filter(|index| *index < MAX_ACCOUNTS)
        .ok_or_else(|| "Account index must be from 0 to 9".to_owned())
}
const LIBRARY: &str = "FEmusic_liked_playlists";
const MAX_PAGES: usize = 10;
const MAX_RESPONSE_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Clone)]
pub struct Playlist {
    pub id: String,
    pub title: String,
}

pub struct Listing<T> {
    pub items: Vec<T>,
    pub truncated: bool,
}

fn sensitive(value: &str) -> Result<HeaderValue, String> {
    let mut header = HeaderValue::from_str(value)
        .map_err(|_| "Saved login is invalid; re-import it under /login".to_owned())?;
    header.set_sensitive(true);
    Ok(header)
}

fn authorization(cookie: &str, seconds: u64) -> Result<HeaderValue, String> {
    let value_for = |name| {
        cookie
            .split(';')
            .filter_map(|pair| pair.trim().split_once('='))
            .find_map(|(key, value)| {
                (key == name && !value.trim_matches('"').is_empty())
                    .then(|| value.trim_matches('"'))
            })
    };
    let sid = value_for("__Secure-3PAPISID")
        .or_else(|| value_for("SAPISID"))
        .or_else(|| value_for("__Secure-1PAPISID"))
        .ok_or_else(|| {
            "Saved login lacks a YouTube auth cookie; re-import it under /login".to_owned()
        })?;
    // YouTube's authentication protocol requires SHA-1 here, not for password storage.
    let digest = sha1_bytes(format!("{seconds} {sid} {ORIGIN}").as_bytes());
    let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    sensitive(&format!("SAPISIDHASH {seconds}_{hex}"))
}

fn sha1_bytes(input: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let bit_len = (input.len() as u64).wrapping_mul(8);
    let mut msg = input.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDCu32),
                _ => (b ^ c ^ d, 0xCA62C1D6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

struct Browse {
    client: Client,
    cookie: String,
    deadline: Instant,
}

impl Browse {
    fn connect() -> Result<Self, String> {
        let cookie = crate::auth::load_cookie()
            .ok_or_else(|| "Sign in with /login to see account playlists".to_owned())?;
        crate::tls::ensure_ring_provider();
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("bitbar/0.1 (Linux; Wayland)")
            .build()
            .map_err(|_| "Could not create YouTube Music client".to_owned())?;
        Ok(Self {
            client,
            cookie,
            deadline: Instant::now() + Duration::from_secs(25),
        })
    }

    fn page(
        &self,
        identity: &Identity,
        id: &str,
        cursor: Option<&Cursor>,
    ) -> Result<Value, String> {
        self.request(BROWSE, identity, json!({"browseId": id}), cursor)
    }

    fn request(
        &self,
        endpoint: &str,
        identity: &Identity,
        mut body: Value,
        cursor: Option<&Cursor>,
    ) -> Result<Value, String> {
        let seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "System clock is invalid")?
            .as_secs();
        let timeout = self.deadline.saturating_duration_since(Instant::now());
        if timeout.is_zero() {
            return Err("YouTube Music library request timed out".into());
        }
        body["context"] = json!({"client": {"clientName": "WEB_REMIX", "clientVersion": crate::search::CLIENT_CONTEXT, "hl": "en"}, "user": {}});
        let mut url = url::Url::parse(endpoint).expect("fixed HTTPS YouTube Music URL");
        if let Some(cursor) = cursor {
            if cursor.in_body {
                body["continuation"] = json!(&cursor.token);
                body.as_object_mut()
                    .expect("browse payload object")
                    .remove("browseId");
            } else {
                url.query_pairs_mut()
                    .append_pair("ctoken", &cursor.token)
                    .append_pair("continuation", &cursor.token);
            }
        }
        let mut request = self
            .client
            .post(url)
            .timeout(timeout)
            .header(COOKIE, sensitive(&self.cookie)?)
            .header(AUTHORIZATION, authorization(&self.cookie, seconds)?)
            .header("Origin", ORIGIN)
            .header("X-Origin", ORIGIN)
            .header("Referer", "https://music.youtube.com/")
            .header("X-YouTube-Client-Name", "67")
            .header("X-YouTube-Client-Version", crate::search::CLIENT_CONTEXT)
            .header("X-Goog-AuthUser", u16::from(identity.index));
        if let Some(page_id) = &identity.page_id {
            request = request.header("X-Goog-PageId", sensitive(page_id)?);
        }
        let response = request
            .json(&body)
            .send()
            .map_err(|_| "Could not reach YouTube Music for account playlists".to_owned())?;
        match response.status().as_u16() {
            200 => {}
            401 | 403 => {
                return Err(
                    "YouTube Music rejected the saved session; re-import it under /login".into(),
                )
            }
            code => return Err(format!("YouTube Music library returned HTTP {code}")),
        }
        let mut bytes = Vec::new();
        response
            .take(MAX_RESPONSE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| "Could not read YouTube Music library".to_owned())?;
        if bytes.len() as u64 > MAX_RESPONSE_BYTES {
            return Err("YouTube Music library response is too large".into());
        }
        let data: Value = serde_json::from_slice(&bytes)
            .map_err(|_| "YouTube Music sent an invalid library response".to_owned())?;
        if data
            .pointer("/responseContext/mainAppWebResponseContext/loggedOut")
            .and_then(Value::as_bool)
            == Some(true)
        {
            return Err(
                "YouTube Music sees a signed-out session; re-import it under /login".into(),
            );
        }
        Ok(data)
    }
}

#[derive(Clone)]
struct Cursor {
    token: String,
    in_body: bool,
}

fn visit(node: &Value, key: &str, f: &mut impl FnMut(&Value)) {
    match node {
        Value::Object(map) => {
            for (name, child) in map {
                if name == key {
                    f(child);
                } else {
                    visit(child, key, f);
                }
            }
        }
        Value::Array(values) => {
            for child in values {
                visit(child, key, f);
            }
        }
        _ => {}
    }
}

fn cursor(node: &Value) -> Option<Cursor> {
    if let Some(token) = node
        .pointer("/continuations/0/nextContinuationData/continuation")
        .and_then(Value::as_str)
    {
        return Some(Cursor {
            token: token.into(),
            in_body: false,
        });
    }
    let mut result = None;
    visit(node, "continuationItemRenderer", &mut |item| {
        visit(item, "continuationCommand", &mut |command| {
            if result.is_none() {
                result = command
                    .get("token")
                    .and_then(Value::as_str)
                    .map(|token| Cursor {
                        token: token.into(),
                        in_body: true,
                    });
            }
        })
    });
    result
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn parse_playlist(item: &Value) -> Option<Playlist> {
    let runs = item
        .pointer("/title/runs")
        .or_else(|| {
            item.pointer("/flexColumns/0/musicResponsiveListItemFlexColumnRenderer/text/runs")
        })?
        .as_array()?;
    let playlist_id = |node: &Value| {
        node.pointer("/navigationEndpoint/browseEndpoint/browseId")
            .and_then(Value::as_str)
            .and_then(|id| id.strip_prefix("VL"))
            .map(str::to_owned)
    };
    let id = runs
        .iter()
        .find_map(playlist_id)
        .or_else(|| playlist_id(item))?;
    if !valid_id(&id) {
        return None;
    }
    let mut owned = false;
    visit(
        item.get("menu")?,
        "playlistEditorEndpoint",
        &mut |endpoint| {
            owned |= endpoint.get("playlistId").and_then(Value::as_str) == Some(id.as_str());
        },
    );
    if !owned {
        return None;
    }
    let title: String = runs
        .iter()
        .filter_map(|run| run.get("text").and_then(Value::as_str))
        .collect();
    let title: String = title
        .trim()
        .chars()
        .filter(|ch| !ch.is_control())
        .take(180)
        .collect();
    if title.is_empty() {
        return None;
    }
    Some(Playlist { id, title })
}

fn parse_list_page(data: &Value, more: bool) -> Result<(Vec<Playlist>, Option<Cursor>), String> {
    let mut items = Vec::new();
    let mut next = None;
    let mut found = false;
    let mut grid = |node: &Value| {
        found = true;
        for renderer in ["musicTwoRowItemRenderer", "musicResponsiveListItemRenderer"] {
            visit(node, renderer, &mut |item| {
                items.extend(parse_playlist(item))
            });
        }
        if next.is_none() {
            next = cursor(node);
        }
    };
    if more {
        for path in [
            "/continuationContents/gridContinuation",
            "/continuationContents/musicShelfContinuation",
        ] {
            if let Some(node) = data.pointer(path) {
                grid(node);
            }
        }
        visit(data, "continuationItems", &mut grid);
    } else {
        let contents = data.get("contents").unwrap_or(&Value::Null);
        for renderer in [
            "gridRenderer",
            "musicLibraryShelfRenderer",
            "musicShelfRenderer",
        ] {
            visit(contents, renderer, &mut grid);
        }
    }
    if !found {
        return Err("YouTube Music returned an unsupported playlist layout".into());
    }
    Ok((items, next))
}

fn parse_tracks_page(data: &Value, more: bool) -> Result<(Vec<Track>, Option<Cursor>), String> {
    let mut items = Vec::new();
    let mut next = None;
    let mut found = false;
    let mut shelf = |node: &Value| {
        found = true;
        visit(node, "musicResponsiveListItemRenderer", &mut |item| {
            items.extend(crate::search::parse_item(item).filter(|track| valid_id(&track.video_id)));
        });
        if next.is_none() {
            next = cursor(node);
        }
    };
    if more {
        if let Some(node) = data.pointer("/continuationContents/musicPlaylistShelfContinuation") {
            shelf(node);
        }
        visit(data, "continuationItems", &mut shelf);
    } else {
        visit(
            data.get("contents").unwrap_or(&Value::Null),
            "musicPlaylistShelfRenderer",
            &mut shelf,
        );
    }
    if !found {
        return Err("YouTube Music did not return playable playlist contents".into());
    }
    Ok((items, next))
}

fn pages<T>(
    identity: &Identity,
    id: &str,
    parse: impl Fn(&Value, bool) -> Result<(Vec<T>, Option<Cursor>), String>,
) -> Result<Listing<T>, String> {
    let browse = Browse::connect()?;
    walk_pages(|cursor| browse.page(identity, id, cursor), parse)
}

fn walk_pages<T>(
    mut fetch: impl FnMut(Option<&Cursor>) -> Result<Value, String>,
    parse: impl Fn(&Value, bool) -> Result<(Vec<T>, Option<Cursor>), String>,
) -> Result<Listing<T>, String> {
    let mut token = None;
    let mut seen = HashSet::new();
    let mut items = Vec::new();
    for _ in 0..MAX_PAGES {
        let data = fetch(token.as_ref())?;
        let (batch, next) = parse(&data, token.is_some())?;
        items.extend(batch);
        let Some(next) = next else {
            return Ok(Listing {
                items,
                truncated: false,
            });
        };
        if !seen.insert(next.token.clone()) {
            break;
        }
        token = Some(next);
    }
    Ok(Listing {
        items,
        truncated: true,
    })
}

pub fn playlists() -> Result<Listing<Playlist>, String> {
    playlists_as(&crate::auth::account_identity())
}

pub fn playlists_as(identity: &Identity) -> Result<Listing<Playlist>, String> {
    let mut result = pages(identity, LIBRARY, parse_list_page)?;
    let mut ids = HashSet::new();
    result
        .items
        .retain(|playlist| ids.insert(playlist.id.clone()));
    Ok(result)
}

pub fn tracks(id: &str) -> Result<Listing<Track>, String> {
    if !valid_id(id) {
        return Err("Invalid YouTube Music playlist ID".into());
    }
    pages(
        &crate::auth::account_identity(),
        &format!("VL{id}"),
        parse_tracks_page,
    )
}

pub fn add_to_playlist(id: &str, video_id: &str) -> Result<(), String> {
    if !valid_id(id) {
        return Err("Invalid YouTube Music playlist ID".into());
    }
    if video_id.trim().is_empty()
        || !video_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("Invalid track ID".into());
    }
    if id == "LM" || id == "SE" {
        return Err("System YouTube Music playlists cannot be edited here".into());
    }
    let identity = crate::auth::account_identity();
    let playlist_id = id.strip_prefix("VL").unwrap_or(id);
    let data = Browse::connect()?.request(
        EDIT_PLAYLIST,
        &identity,
        json!({
            "playlistId": playlist_id,
            "actions": [{"action": "ACTION_ADD_VIDEO", "addedVideoId": video_id}],
        }),
        None,
    )?;
    if data.get("status").and_then(Value::as_str) == Some("STATUS_FAILED") {
        return Err("YouTube Music could not add to this playlist".into());
    }
    Ok(())
}

fn account_text(value: &Value) -> String {
    let raw = value
        .get("simpleText")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| {
            value
                .get("runs")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|run| run.get("text").and_then(Value::as_str))
                .collect()
        });
    raw.trim()
        .chars()
        .filter(|ch| !ch.is_control())
        .take(100)
        .collect()
}

fn parse_accounts(data: &Value, index: u8) -> (Vec<Account>, Option<String>) {
    let mut found = Vec::new();
    let mut google_id = None;
    visit(data, "accountItem", &mut |item| {
        if item.get("isDisabled").and_then(Value::as_bool) == Some(true) {
            return;
        }
        let name = account_text(&item["accountName"]);
        if name.is_empty() {
            return;
        }
        let tokens = item
            .pointer("/serviceEndpoint/selectActiveIdentityEndpoint/supportedTokens")
            .and_then(Value::as_array)
            .into_iter()
            .flatten();
        let page_id = tokens
            .clone()
            .find_map(|token| token.pointer("/pageIdToken/pageId").and_then(Value::as_str))
            .filter(|page| valid_id(page))
            .map(str::to_owned);
        if google_id.is_none() {
            google_id = tokens
                .clone()
                .find_map(|token| {
                    token
                        .pointer("/accountStateToken/obfuscatedGaiaId")
                        .and_then(Value::as_str)
                })
                .map(str::to_owned);
        }
        found.push(Account {
            identity: Identity { index, page_id },
            name,
            handle: account_text(&item["channelHandle"]),
        });
    });
    (found, google_id)
}

pub fn accounts() -> Result<Vec<Account>, String> {
    let browse = Browse::connect()?;
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    for index in 0..MAX_ACCOUNTS {
        let identity = Identity {
            index,
            page_id: None,
        };
        let page = match browse.request(ACCOUNTS, &identity, json!({}), None) {
            Ok(page) => page,
            Err(_) if !result.is_empty() => break,
            Err(error) => return Err(error),
        };
        let (found, google_id) = parse_accounts(&page, index);
        if found.is_empty() || google_id.is_some_and(|id| !seen.insert(id)) {
            break;
        }
        result.extend(found);
    }
    if result.is_empty() {
        return Err("No usable YouTube Music accounts found; check /login".into());
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tile(id: &str, title: &str, editor_id: &str) -> Value {
        json!({"musicTwoRowItemRenderer": {
            "title": {"runs": [{"text": title, "navigationEndpoint": {"browseEndpoint": {"browseId": format!("VL{id}")}}}]},
            "menu": {"menuRenderer": {"items": [{"menuNavigationItemRenderer": {"navigationEndpoint": {"playlistEditorEndpoint": {"playlistId": editor_id}}}}]}}
        }})
    }

    fn songs(title: &str, id: &str) -> Value {
        json!({"musicResponsiveListItemRenderer": {
            "playlistItemData": {"videoId": id},
            "flexColumns": [{"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": title}]}}}]
        }})
    }

    #[test]
    fn authorization_is_origin_bound_and_redacted() {
        let auth = authorization(
            "SID=not-used; SAPISID=wrong; __Secure-3PAPISID=fixture",
            1_700_000_000,
        )
        .unwrap();
        assert!(auth.is_sensitive());
        assert_eq!(
            auth.to_str().unwrap(),
            "SAPISIDHASH 1700000000_83f26dcd755d147b25abd95371c522c3adfd560a"
        );
        assert!(!format!("{auth:?}").contains("83f26dcd"));
        assert!(authorization("SID=fixture", 0).is_err());
    }

    #[test]
    fn library_includes_owned_private_titles_and_follows_grid_continuation() {
        let first = json!({"contents": {"gridRenderer": {"items": [
            tile("PLmine", "My private mix", "PLmine"),
            tile("PLsaved", "Saved from someone else", ""),
            tile("LM", "Liked music", "")
        ], "continuations": [{"nextContinuationData": {"continuation": "next/+=token"}}]}}});
        let second = json!({"continuationContents": {"gridContinuation": {"contents": [tile("PLother", "Second mix", "PLother")]}}});
        let result = walk_pages(
            |token| match token {
                None => Ok(first.clone()),
                Some(token) => {
                    assert!(!token.in_body);
                    assert_eq!(token.token, "next/+=token");
                    Ok(second.clone())
                }
            },
            parse_list_page,
        )
        .unwrap();
        assert!(!result.truncated);
        assert_eq!(
            result
                .items
                .iter()
                .map(|item| (item.id.as_str(), item.title.as_str()))
                .collect::<Vec<_>>(),
            [("PLmine", "My private mix"), ("PLother", "Second mix")]
        );
    }

    #[test]
    fn distinguishes_empty_library_from_an_unexpected_response() {
        assert!(
            parse_list_page(&json!({"contents": {"gridRenderer": {"items": []}}}), false)
                .unwrap()
                .0
                .is_empty()
        );
        assert!(parse_list_page(&json!({"contents": {"loginPrompt": {}}}), false).is_err());
    }

    #[test]
    fn accepts_metadata_only_terminal_continuation() {
        let terminal =
            json!({"continuationContents": {"gridContinuation": {"trackingParams": "fixture"}}});
        let (items, next) = parse_list_page(&terminal, true).unwrap();
        assert!(items.is_empty());
        assert!(next.is_none());
    }

    #[test]
    fn discovers_secondary_and_brand_identities_but_not_disabled_accounts() {
        let data = json!({"actions": [{"accountSectionListRenderer": {"contents": [
            {"accountItem": {"accountName": {"simpleText": "Second account"}, "channelHandle": {"runs": [{"text": "@second"}]},
                "serviceEndpoint": {"selectActiveIdentityEndpoint": {"supportedTokens": [{"accountStateToken": {"obfuscatedGaiaId": "fixture-id"}}]}}}},
            {"accountItem": {"accountName": {"simpleText": "Brand channel"},
                "serviceEndpoint": {"selectActiveIdentityEndpoint": {"supportedTokens": [{"pageIdToken": {"pageId": "12345"}}]}}}},
            {"accountItem": {"accountName": {"simpleText": "Disabled"}, "isDisabled": true}}
        ]}}]});
        let (accounts, google_id) = parse_accounts(&data, 1);
        assert_eq!(accounts.len(), 2);
        assert_eq!(accounts[0].identity.index, 1);
        assert_eq!(accounts[0].handle, "@second");
        assert_eq!(accounts[1].identity.page_id.as_deref(), Some("12345"));
        assert_eq!(google_id.as_deref(), Some("fixture-id"));
    }

    #[test]
    fn playlist_tracks_keep_order_and_skip_unplayable_rows() {
        let first = json!({"contents": {"twoColumnBrowseResultsRenderer": {"secondaryContents": {"musicPlaylistShelfRenderer": {
            "contents": [songs("First", "idOne"), songs("Unavailable", ""),
                {"continuationItemRenderer": {"continuationEndpoint": {"continuationCommand": {"token": "body-token"}}}}]
        }}}}});
        let more = json!({"onResponseReceivedActions": [{"appendContinuationItemsAction": {"continuationItems": [songs("Second", "idTwo")]}}]});
        let result = walk_pages(
            |token| match token {
                None => Ok(first.clone()),
                Some(token) => {
                    assert!(token.in_body);
                    assert_eq!(token.token, "body-token");
                    Ok(more.clone())
                }
            },
            parse_tracks_page,
        )
        .unwrap();
        assert_eq!(
            result
                .items
                .iter()
                .map(|track| track.video_id.as_str())
                .collect::<Vec<_>>(),
            ["idOne", "idTwo"]
        );
    }

    #[test]
    fn continuation_loops_are_bounded_and_marked_partial() {
        let result = walk_pages(
            |_| Ok(Value::Null),
            |_, _| {
                Ok((
                    vec![1],
                    Some(Cursor {
                        token: "same".into(),
                        in_body: false,
                    }),
                ))
            },
        )
        .unwrap();
        assert_eq!(result.items, [1, 1]);
        assert!(result.truncated);
    }
}
