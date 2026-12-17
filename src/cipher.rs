//! Pure-Rust fallback deciphering for YouTube `signatureCipher` / `cipher` formats.
//!
//! Used ONLY when ready-URL InnerTube clients cannot return a direct URL:
//! `native ready-URL -> native with deciphering -> yt-dlp -> mpv`.
//! Player script metadata is fetched lazily and cached in memory without ever
//! persisting scripts, signed URLs, or secrets to disk or logs.

use reqwest::blocking::Client;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use url::Url;

const IFRAME_API_URL: &str = "https://www.youtube.com/iframe_api";
const PLAYER_CACHE_TTL: Duration = Duration::from_secs(6 * 3600);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CipherOp {
    Reverse,
    Splice(usize),
    Swap(usize),
}

#[derive(Clone, Debug)]
pub struct PlayerCipherProgram {
    pub player_id: String,
    pub sts: Option<u32>,
    pub ops: Vec<CipherOp>,
}

#[derive(Clone, Debug)]
pub struct CipherInput {
    pub url: String,
    pub s: String,
    pub sp: String,
}

struct CachedPlayer {
    program: PlayerCipherProgram,
    fetched_at: Instant,
}

fn player_cache() -> &'static Mutex<Option<CachedPlayer>> {
    static CACHE: OnceLock<Mutex<Option<CachedPlayer>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

/// Parse query-encoded `signatureCipher` / `cipher` strings into `(url, s, sp)`.
pub fn parse_cipher_query(raw: &str) -> Result<CipherInput, String> {
    let mut url = None;
    let mut s = None;
    let mut sp = None;
    for (k, v) in url::form_urlencoded::parse(raw.as_bytes()) {
        match k.as_ref() {
            "url" if !v.is_empty() => url = Some(v.into_owned()),
            "s" if !v.is_empty() => s = Some(v.into_owned()),
            "sp" if !v.is_empty() => sp = Some(v.into_owned()),
            _ => {}
        }
    }
    let url = url.ok_or_else(|| "cipher entry has no target URL".to_owned())?;
    let s = s.ok_or_else(|| "cipher entry has no signature parameter".to_owned())?;
    let parsed = Url::parse(&url).map_err(|_| "cipher target URL is invalid".to_owned())?;
    if parsed.scheme() != "https"
        || parsed.host_str().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return Err("cipher target URL has an unsafe scheme or host".into());
    }
    Ok(CipherInput {
        url,
        s,
        sp: sp.unwrap_or_else(|| "signature".to_owned()),
    })
}

/// Apply extracted signature operations deterministically to an obfuscated signature.
pub fn apply_cipher(signature: &str, ops: &[CipherOp]) -> String {
    let mut chars: Vec<char> = signature.chars().collect();
    if chars.is_empty() {
        return String::new();
    }
    for op in ops {
        match *op {
            CipherOp::Reverse => chars.reverse(),
            CipherOp::Splice(count) => {
                let end = count.min(chars.len());
                chars.drain(0..end);
            }
            CipherOp::Swap(index) => {
                if !chars.is_empty() {
                    let target = index % chars.len();
                    chars.swap(0, target);
                }
            }
        }
    }
    chars.into_iter().collect()
}

fn extract_sts(js: &str) -> Option<u32> {
    let needle = "signatureTimestamp:";
    let pos = js.find(needle)?;
    let rest = &js[pos + needle.len()..];
    let digits: String = rest
        .chars()
        .skip_while(|c| c.is_ascii_whitespace())
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse::<u32>().ok()
}

fn parse_string_table(js: &str) -> Option<(String, Vec<String>)> {
    // Look for YouTube player lookup table headers: `var X="...split("K")`
    let scan = &js[..js.len().min(96 * 1024)];
    let split_pos = scan.find("\".split(\"")?;
    let before = &scan[..split_pos];
    let quote_start = before.rfind("=\"")?;
    let var_head = before[..quote_start].trim_end();
    let var_name = var_head
        .rsplit(|c: char| !is_ident_char(c))
        .next()
        .filter(|s| !s.is_empty())?
        .to_owned();
    let raw_table = &before[quote_start + 2..];
    let sep_start = split_pos + "\".split(\"".len();
    let sep_end = scan[sep_start..].find("\")")?;
    let sep = &scan[sep_start..sep_start + sep_end];
    if sep.is_empty() || raw_table.len() < 16 {
        return None;
    }
    let items = raw_table.split(sep).map(str::to_owned).collect();
    Some((var_name, items))
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '$'
}

fn strip_js_quotes(token: &str) -> Option<&str> {
    let t = token.trim();
    if (t.starts_with('"') && t.ends_with('"') && t.len() >= 2)
        || (t.starts_with('\'') && t.ends_with('\'') && t.len() >= 2)
    {
        Some(&t[1..t.len() - 1])
    } else {
        None
    }
}

fn parse_helper_methods(
    body: &str,
    table: Option<&(String, Vec<String>)>,
) -> HashMap<String, HelperKind> {
    let mut map = HashMap::new();
    // Helper object contains short entries like `ab:function(a){a.reverse()},cd:function(a,b){a.splice(0,b)},...`
    for entry in split_top_level_commas(body) {
        let Some((raw_name, func_expr)) = entry.split_once(':') else {
            continue;
        };
        let key = raw_name
            .trim()
            .trim_matches('"')
            .trim_matches('\'')
            .to_owned();
        if key.is_empty() {
            continue;
        }
        let kind = classify_helper_fn(func_expr, table);
        if let Some(k) = kind {
            map.insert(key, k);
        }
    }
    map
}

#[derive(Clone, Copy)]
enum HelperKind {
    Reverse,
    Splice,
    Swap,
}

fn resolve_table_index<'a>(
    expr: &str,
    table: Option<&'a (String, Vec<String>)>,
) -> Option<&'a str> {
    let (arr_name, items) = table?;
    let trimmed = expr.trim();
    let prefix = format!("{arr_name}[");
    let rest = trimmed.strip_prefix(&prefix)?;
    let idx_str = rest.strip_suffix(']')?.trim();
    let idx: usize = idx_str.parse().ok()?;
    items.get(idx).map(String::as_str)
}

fn classify_helper_fn(
    func_expr: &str,
    table: Option<&(String, Vec<String>)>,
) -> Option<HelperKind> {
    if func_expr.contains(".reverse()") {
        return Some(HelperKind::Reverse);
    }
    if func_expr.contains(".splice(") {
        return Some(HelperKind::Splice);
    }
    if let Some((_, items)) = table {
        if let Some((arr_name, _)) = table {
            let prefix = format!("{arr_name}[");
            let mut rest = func_expr;
            while let Some(pos) = rest.find(&prefix) {
                let after = &rest[pos + prefix.len()..];
                if let Some(end) = after.find(']') {
                    if let Ok(idx) = after[..end].trim().parse::<usize>() {
                        match items.get(idx).map(String::as_str) {
                            Some("reverse") => return Some(HelperKind::Reverse),
                            Some("splice") => return Some(HelperKind::Splice),
                            _ => {}
                        }
                    }
                }
                rest = &rest[pos + prefix.len()..];
            }
        }
    }
    if func_expr.contains("%") && func_expr.contains(".length") {
        return Some(HelperKind::Swap);
    }
    None
}

fn split_top_level_commas(input: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut brace_depth = 0_usize;
    let mut paren_depth = 0_usize;
    let mut start = 0;
    for (idx, ch) in input.char_indices() {
        match ch {
            '{' => brace_depth += 1,
            '}' => brace_depth = brace_depth.saturating_sub(1),
            '(' => paren_depth += 1,
            ')' => paren_depth = paren_depth.saturating_sub(1),
            ',' if brace_depth == 0 && paren_depth == 0 => {
                parts.push(&input[start..idx]);
                start = idx + 1;
            }
            _ => {}
        }
    }
    if start < input.len() {
        parts.push(&input[start..]);
    }
    parts
}

fn find_helper_object_body<'a>(js: &'a str, helper_name: &str) -> Option<&'a str> {
    for prefix in [
        format!("var {helper_name}={{"),
        format!("let {helper_name}={{"),
        format!("const {helper_name}={{"),
        format!("{helper_name}={{"),
    ] {
        let mut search_from = 0;
        while let Some(rel) = js[search_from..].find(&prefix) {
            let abs = search_from + rel;
            // Ensure boundary before identifier.
            if abs > 0 {
                let prev = js.as_bytes()[abs - 1] as char;
                if is_ident_char(prev)
                    && !prefix.starts_with("var ")
                    && !prefix.starts_with("let ")
                    && !prefix.starts_with("const ")
                {
                    search_from = abs + prefix.len();
                    continue;
                }
            }
            let body_start = abs + prefix.len();
            if let Some(close_rel) = find_matching_brace(&js[body_start..], 2048) {
                return Some(&js[body_start..body_start + close_rel]);
            }
            break;
        }
    }
    None
}

fn find_matching_brace(s: &str, max_scan: usize) -> Option<usize> {
    let mut depth = 1_usize;
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for (idx, ch) in s.char_indices() {
        if idx > max_scan {
            return None;
        }
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_single || in_double => escaped = true,
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            '{' if !in_single && !in_double => depth += 1,
            '}' if !in_single && !in_double => {
                depth -= 1;
                if depth == 0 {
                    return Some(idx);
                }
            }
            _ => {}
        }
    }
    None
}

fn find_method_call_arg<'a>(
    snippet: &'a str,
    receiver: &str,
    method: &str,
    table: Option<&(String, Vec<String>)>,
) -> Option<&'a str> {
    let dot_pat = format!("{receiver}.{method}(");
    if let Some(pos) = snippet.find(&dot_pat) {
        let rest = &snippet[pos + dot_pat.len()..];
        return rest.split(')').next();
    }
    let bracket_pat = format!("{receiver}[");
    let mut scan = 0;
    while let Some(rel) = snippet[scan..].find(&bracket_pat) {
        let start = scan + rel + bracket_pat.len();
        scan = start;
        let rest = &snippet[start..];
        let Some(call_sep) = rest.find("](") else {
            continue;
        };
        let key_expr = rest[..call_sep].trim();
        let resolved = strip_js_quotes(key_expr).or_else(|| resolve_table_index(key_expr, table));
        if resolved == Some(method) {
            let after_call = &rest[call_sep + 2..];
            return after_call.split(')').next();
        }
    }
    None
}

/// Extract signature decipher operations and `sts` from a YouTube `base.js` script.
pub fn extract_player_program(player_id: &str, js: &str) -> Result<PlayerCipherProgram, String> {
    let sts = extract_sts(js);
    let table = parse_string_table(js);

    // Search for decipher bodies ending with `join("")` or `join(arr[idx])` after `.split(...)`.
    let mut search_from = 0;
    while let Some(rel) = js[search_from..].find("function(") {
        let abs = search_from + rel;
        search_from = abs + "function(".len();
        let rest = &js[search_from..];
        let Some(paren_end) = rest.find(')') else {
            continue;
        };
        if paren_end == 0 || paren_end > 16 {
            continue;
        }
        let arg = rest[..paren_end].trim();
        if !arg.chars().all(is_ident_char) {
            continue;
        }
        let after_paren = rest[paren_end + 1..].trim_start();
        let Some(body_raw) = after_paren.strip_prefix('{') else {
            continue;
        };
        let Some(body_end) = find_matching_brace(body_raw, 1024) else {
            continue;
        };
        let body = &body_raw[..body_end];
        let split_arg = find_method_call_arg(body, arg, "split", table.as_ref());
        let Some(split_arg) = split_arg else {
            continue;
        };
        let is_empty_split = strip_js_quotes(split_arg) == Some("")
            || resolve_table_index(split_arg, table.as_ref()) == Some("");
        if !is_empty_split {
            continue;
        }
        if find_method_call_arg(body, arg, "join", table.as_ref()).is_none() {
            continue;
        }

        let mut ops = Vec::new();
        let mut helpers_cache: HashMap<String, HashMap<String, HelperKind>> = HashMap::new();
        let mut parse_failed = false;

        for stmt in body.split(';') {
            let s = stmt.trim();
            if s.is_empty()
                || find_method_call_arg(s, arg, "split", table.as_ref()).is_some()
                || s.starts_with("return ")
                || find_method_call_arg(s, arg, "join", table.as_ref()).is_some()
            {
                continue;
            }
            // Expect `HelperObj.Method(a, arg)` or `HelperObj[arr[i]](a, arg)`.
            let Some((callee, args_part)) = s.split_once('(') else {
                parse_failed = true;
                break;
            };
            let Some(args_str) = args_part.strip_suffix(')') else {
                parse_failed = true;
                break;
            };
            let mut args = args_str.split(',').map(str::trim);
            if args.next() != Some(arg) {
                parse_failed = true;
                break;
            }
            let numeric_arg: usize = match args.next() {
                None => 0,
                Some(n) => match n.parse::<usize>() {
                    Ok(v) => v,
                    Err(_) => {
                        parse_failed = true;
                        break;
                    }
                },
            };

            let (obj_name, method_name) = if let Some((obj, meth)) = callee.split_once('.') {
                (obj.trim(), meth.trim())
            } else if let Some(b_start) = callee.find('[') {
                let obj = callee[..b_start].trim();
                let inside = callee[b_start + 1..].strip_suffix(']').unwrap_or("").trim();
                let meth = strip_js_quotes(inside)
                    .or_else(|| resolve_table_index(inside, table.as_ref()))
                    .unwrap_or("");
                (obj, meth)
            } else {
                parse_failed = true;
                break;
            };

            if obj_name.is_empty() || method_name.is_empty() {
                parse_failed = true;
                break;
            }

            if !helpers_cache.contains_key(obj_name) {
                if let Some(hbody) = find_helper_object_body(js, obj_name) {
                    helpers_cache.insert(
                        obj_name.to_owned(),
                        parse_helper_methods(hbody, table.as_ref()),
                    );
                }
            }
            let Some(kind) = helpers_cache
                .get(obj_name)
                .and_then(|methods| methods.get(method_name))
                .copied()
            else {
                parse_failed = true;
                break;
            };

            match kind {
                HelperKind::Reverse => ops.push(CipherOp::Reverse),
                HelperKind::Splice => ops.push(CipherOp::Splice(numeric_arg)),
                HelperKind::Swap => ops.push(CipherOp::Swap(numeric_arg)),
            }
        }

        if !parse_failed && !ops.is_empty() {
            return Ok(PlayerCipherProgram {
                player_id: player_id.to_owned(),
                sts,
                ops,
            });
        }
    }

    Err("YouTube player script uses an unsupported signature VM; falling back".into())
}

fn fetch_player_id_and_script(client: &Client) -> Result<(String, String), String> {
    let api_text = client
        .get(IFRAME_API_URL)
        .send()
        .and_then(|r| r.error_for_status())
        .and_then(|r| r.text())
        .map_err(|_| "could not fetch YouTube iframe API metadata".to_owned())?;
    let marker = "/s/player/";
    let alt_marker = "\\/s\\/player\\/";
    let id = if let Some(pos) = api_text.find(marker) {
        api_text[pos + marker.len()..]
            .split('/')
            .next()
            .unwrap_or("")
            .to_owned()
    } else if let Some(pos) = api_text.find(alt_marker) {
        api_text[pos + alt_marker.len()..]
            .split('\\')
            .next()
            .unwrap_or("")
            .to_owned()
    } else {
        return Err("could not locate YouTube player revision".into());
    };
    if id.is_empty()
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err("invalid YouTube player revision".into());
    }
    let script_url =
        format!("https://www.youtube.com/s/player/{id}/player_ias.vflset/en_US/base.js");
    let script = client
        .get(script_url)
        .send()
        .and_then(|r| r.error_for_status())
        .and_then(|r| r.text())
        .map_err(|_| "could not fetch YouTube player script".to_owned())?;
    Ok((id, script))
}

pub fn load_player_program(client: &Client) -> Result<PlayerCipherProgram, String> {
    if let Ok(guard) = player_cache().lock() {
        if let Some(cached) = guard.as_ref() {
            if cached.fetched_at.elapsed() < PLAYER_CACHE_TTL {
                return Ok(cached.program.clone());
            }
        }
    }
    let (player_id, script) = fetch_player_id_and_script(client)?;
    let program = extract_player_program(&player_id, &script)?;
    crate::timing::log_debug(&format!(
        "cipher player={} sts={:?} ops={}",
        program.player_id,
        program.sts,
        program.ops.len()
    ));
    if let Ok(mut guard) = player_cache().lock() {
        *guard = Some(CachedPlayer {
            program: program.clone(),
            fetched_at: Instant::now(),
        });
    }
    Ok(program)
}

/// Decipher a `signatureCipher` / `cipher` format JSON entry using a lazy player loader.
pub fn decipher_format_url<F>(format: &Value, load_program: F) -> Result<String, String>
where
    F: FnOnce() -> Result<PlayerCipherProgram, String>,
{
    if let Some(url) = format.get("url").and_then(Value::as_str) {
        return Ok(url.to_owned());
    }
    let raw_cipher = format
        .get("signatureCipher")
        .or_else(|| format.get("cipher"))
        .and_then(Value::as_str)
        .ok_or_else(|| "format has neither url nor signatureCipher".to_owned())?;
    let input = parse_cipher_query(raw_cipher)?;
    let program = load_program()?;
    let deciphered_sig = apply_cipher(&input.s, &program.ops);
    let mut parsed =
        Url::parse(&input.url).map_err(|_| "cipher target URL is invalid".to_owned())?;
    {
        let existing: Vec<(String, String)> = parsed
            .query_pairs()
            .filter(|(k, _)| k.as_ref() != input.sp)
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        let mut pairs = parsed.query_pairs_mut();
        pairs.clear();
        for (k, v) in existing {
            pairs.append_pair(&k, &v);
        }
        pairs.append_pair(&input.sp, &deciphered_sig);
    }
    Ok(parsed.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn extracts_classic_cipher_ops_and_deciphers_format_url() {
        let mock_js = r#"
            var c = {signatureTimestamp:20455};
            var Ab={cD:function(a){a.reverse()},eF:function(a,b){a.splice(0,b)},gH:function(a,b){var c=a[0];a[0]=a[b%a.length];a[b%a.length]=c}};
            var deSig=function(a){a=a.split("");Ab.gH(a,2);Ab.eF(a,1);Ab.cD(a);return a.join("")};
        "#;
        let program = extract_player_program("testrev", mock_js).expect("extract cipher ops");
        assert_eq!(program.sts, Some(20455));
        assert_eq!(
            program.ops,
            vec![CipherOp::Swap(2), CipherOp::Splice(1), CipherOp::Reverse]
        );

        // Input: "ABCDE"
        // Swap(2) -> "CBADE" -> Splice(1) -> "BADE" -> Reverse -> "EDAB"
        let fmt = json!({
            "itag": 140,
            "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"",
            "signatureCipher": "s=ABCDE&sp=sig&url=https%3A%2F%2Fmedia.example%2Fvideoplayback%3Fitag%3D140%26n%3Dxyz"
        });
        let url = decipher_format_url(&fmt, || Ok(program.clone())).expect("decipher URL");
        assert_eq!(
            url,
            "https://media.example/videoplayback?itag=140&n=xyz&sig=EDAB"
        );
    }

    #[test]
    fn extracts_string_table_cipher_ops_without_c_engine() {
        let mock_js = r##"
            var T="split#reverse#splice##join".split("#");
            var H={"op0":function(a){a[T[1]]()},"op1":function(a,b){a[T[2]](0,b)},"op2":function(a,b){var c=a[0];a[0]=a[b%a.length];a[b%a.length]=c}};
            var fn=function(a){a=a[T[0]](T[3]);H["op2"](a,3);H.op1(a,1);H.op0(a);return a.join("")};
        "##;
        let program = extract_player_program("tblrev", mock_js).expect("extract string table ops");
        assert_eq!(
            program.ops,
            vec![CipherOp::Swap(3), CipherOp::Splice(1), CipherOp::Reverse]
        );
        // "12345" -> Swap(3): "42315" -> Splice(1): "2315" -> Reverse: "5132"
        assert_eq!(apply_cipher("12345", &program.ops), "5132");
    }

    #[test]
    fn unsupported_player_vm_fails_cleanly_for_ytdlp_fallback() {
        let opaque_js = "var vm = function(x){ return x + 1; };";
        assert!(extract_player_program("opaque", opaque_js).is_err());
    }
}
