use crate::providers::configurable::compute_signature_with_key_bytes;
use crate::providers::native::{
    extract_4digit_year, format_size_label, is_public_https_or_http_url,
};
use crate::providers::{
    ProviderDubVariant, ProviderEpisode, ProviderMediaDetails, ProviderMediaItem,
    ProviderStreamSource, ProviderSubtitleTrack,
};
use base64::Engine;
use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::Sha256;
use std::collections::{HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};
use url::Url;

const SIGNATURE_BODY_MAX_BYTES: usize = 102_400;
pub const PLACEHOLDER_ONLY_MESSAGE: &str =
    "MovieBox returned only placeholder clips instead of playable streams.";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MovieBoxSession {
    pub token: String,
    pub user_id: Option<String>,
    pub expires_at: Option<u64>,
    pub created_at: u64,
}

impl MovieBoxSession {
    pub fn from_token(token: String, explicit_uid: Option<String>) -> Self {
        let (jwt_uid, jwt_exp) = parse_jwt_claims(&token);
        let created_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        Self {
            token,
            user_id: explicit_uid.or(jwt_uid),
            expires_at: jwt_exp,
            created_at,
        }
    }

    pub fn is_valid(&self) -> bool {
        if self.token.trim().is_empty() {
            return false;
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        if let Some(exp) = self.expires_at {
            now.saturating_add(60) < exp
        } else {
            now < self.created_at.saturating_add(7 * 24 * 3600)
        }
    }
}

pub fn parse_jwt_claims(token: &str) -> (Option<String>, Option<u64>) {
    let parts: Vec<&str> = token.split('.').collect();
    let Some(&payload_b64) = parts.get(1) else {
        return (None, None);
    };
    let pad_len = (4 - (payload_b64.len() % 4)) % 4;
    let padded = format!("{payload_b64}{}", "=".repeat(pad_len));

    let decoded = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload_b64)
        .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(&padded))
        .or_else(|_| base64::engine::general_purpose::STANDARD.decode(&padded))
        .ok();
    let Some(bytes) = decoded else {
        return (None, None);
    };
    let Ok(val) = serde_json::from_slice::<Value>(&bytes) else {
        return (None, None);
    };

    let uid = val
        .get("userId")
        .or_else(|| val.get("uid"))
        .or_else(|| val.get("sub"))
        .and_then(value_id_str);
    let exp = val.get("exp").and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_i64().and_then(|n| u64::try_from(n).ok()))
            .or_else(|| v.as_str().and_then(|s| s.parse::<u64>().ok()))
    });
    (uid, exp)
}

pub fn md5_hex(bytes: &[u8]) -> String {
    hex::encode(Md5::digest(bytes))
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

pub fn generate_x_client_token(timestamp_ms: u64) -> String {
    let ts_str = timestamp_ms.to_string();
    let reversed: String = ts_str.chars().rev().collect();
    format!("{ts_str},{}", md5_hex(reversed.as_bytes()))
}

pub fn generate_x_client_build_with_salt(
    timestamp_ms: u64,
    cert_sha256: &str,
    build_tag_salt: &str,
) -> String {
    let stamp = format!("{timestamp_ms}000{:03}", timestamp_ms % 1000);
    let preimage = format!("{cert_sha256}{build_tag_salt}{stamp}");
    format!("{stamp}.{}", md5_hex(preimage.as_bytes()))
}

#[cfg(test)]
pub fn generate_x_client_build(timestamp_ms: u64) -> String {
    generate_x_client_build_with_salt(timestamp_ms, "", "")
}

pub fn generate_gslb_sign(package_name: &str, device_id: &str) -> String {
    let inner = sha256_hex(device_id.as_bytes());
    sha256_hex(format!("{package_name}{inner}").as_bytes())
}

/// Appends `host=<host[:port]>` to the URL query string if not already present,
/// matching the gateway interceptor used by MovieBox-compatible API hosts.
pub fn append_host_query_param(url: &str) -> String {
    let Ok(parsed) = Url::parse(url) else {
        return url.to_string();
    };
    let Some(host) = parsed.host_str() else {
        return url.to_string();
    };
    if parsed.query_pairs().any(|(k, _)| k == "host") {
        return url.to_string();
    }
    let netloc = if let Some(port) = parsed.port() {
        format!("{host}:{port}")
    } else {
        host.to_string()
    };
    let sep = if url.contains('?') { '&' } else { '?' };
    format!("{url}{sep}host={netloc}")
}

/// Builds the canonical v2 signing string with percent-decoded, key-sorted query
/// parameters matching the MovieBox gateway (`parse_qsl(..., keep_blank_values=True)`).
pub fn build_canonical_string(
    method: &str,
    accept: Option<&str>,
    content_type: Option<&str>,
    url: &str,
    body: Option<&str>,
    timestamp_ms: u64,
) -> String {
    let (path, mut pairs): (String, Vec<(String, String)>) = match Url::parse(url) {
        Ok(parsed) => (
            parsed.path().to_string(),
            parsed
                .query_pairs()
                .map(|(k, v)| (k.into_owned(), v.into_owned()))
                .collect(),
        ),
        Err(_) => match url.split_once('?') {
            Some((p, q)) => (
                p.to_string(),
                url::form_urlencoded::parse(q.as_bytes())
                    .map(|(k, v)| (k.into_owned(), v.into_owned()))
                    .collect(),
            ),
            None => (url.to_string(), Vec::new()),
        },
    };
    let resource = if pairs.is_empty() {
        path
    } else {
        pairs.sort_by(|a, b| a.0.cmp(&b.0));
        let query_string = pairs
            .into_iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("&");
        format!("{path}?{query_string}")
    };
    let body_bytes = body.unwrap_or("").as_bytes();
    let (body_len_str, body_md5_str) = if body_bytes.is_empty() {
        (String::new(), String::new())
    } else {
        let len_s = body_bytes.len().to_string();
        let slice_len = body_bytes.len().min(SIGNATURE_BODY_MAX_BYTES);
        let md5_s = md5_hex(&body_bytes[..slice_len]);
        (len_s, md5_s)
    };
    [
        method.to_ascii_uppercase(),
        accept.unwrap_or("").to_string(),
        content_type.unwrap_or("").to_string(),
        body_len_str,
        timestamp_ms.to_string(),
        body_md5_str,
        resource,
    ]
    .join("\n")
}

pub fn sign_canonical_v2(
    secret: &[u8],
    method: &str,
    accept: Option<&str>,
    content_type: Option<&str>,
    url: &str,
    body: Option<&str>,
    timestamp_ms: u64,
) -> Result<String, String> {
    let canonical = build_canonical_string(method, accept, content_type, url, body, timestamp_ms);
    let sig_b64 = compute_signature_with_key_bytes("hmac-md5", "base64", secret, &canonical)?;
    Ok(format!("{timestamp_ms}|2|{sig_b64}"))
}

pub fn clean_moviebox_title(raw_title: &str) -> String {
    let mut title = raw_title.trim();
    if title.is_empty() {
        return String::new();
    }
    while title.starts_with('[') {
        if let Some(close) = title.find(']') {
            let rest = title[close + 1..].trim();
            if !rest.is_empty() {
                title = rest;
                continue;
            }
        }
        break;
    }
    if let Some(pos) = title.find('[') {
        if pos > 0 {
            title = title[..pos].trim();
        }
    }
    if let Some(pos) = title.find('(') {
        if pos > 0 {
            let inside = title[pos + 1..].split(')').next().unwrap_or("").trim();
            let is_year = inside.len() == 4
                && inside.bytes().all(|b| b.is_ascii_digit())
                && inside
                    .parse::<u32>()
                    .is_ok_and(|y| (1900..=2099).contains(&y));
            if !is_year {
                title = title[..pos].trim();
            }
        }
    }
    for sep in ['_', ' ', '.', '-'] {
        if let Some(pos) = title.rfind(sep) {
            let suffix = &title[pos + 1..];
            let is_res = (suffix.ends_with('p') || suffix.ends_with('P'))
                && suffix.len() > 1
                && suffix[..suffix.len() - 1].bytes().all(|b| b.is_ascii_digit());
            if is_res {
                title = title[..pos].trim();
            }
        }
    }
    let cleaned = title.trim_end_matches(['-', ':', '_', '.', ' ']).trim();
    if cleaned.is_empty() {
        raw_title.trim().to_string()
    } else {
        cleaned.to_string()
    }
}

pub fn value_id_str(v: &Value) -> Option<String> {
    v.as_i64()
        .map(|n| n.to_string())
        .or_else(|| v.as_u64().map(|n| n.to_string()))
        .or_else(|| v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(ToString::to_string))
}

fn num_i64(v: &Value) -> Option<i64> {
    v.as_i64()
        .or_else(|| v.as_u64().and_then(|n| i64::try_from(n).ok()))
        .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
}

pub fn is_deprecation_notice_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.contains("1c7de0bd3393702d9191801f15f88f8d")
        || lower.contains("9a0461bc39da389663bf3dbb17091d3f")
        || lower.contains("80da52722ee7de7a4303290af6783424")
        || lower.contains("b164fbfb4347792950bdfbfb563d39d9")
        || lower.contains("/notice.mp4")
        || (lower.contains("macdn.aoneroom.com") && lower.contains("/other/"))
}

pub fn placeholder_stream_count(payload: &Value) -> usize {
    let data = payload.get("data").unwrap_or(payload);
    data.get("streams")
        .or_else(|| data.get("streamList"))
        .and_then(Value::as_array)
        .map_or(0, |arr| {
            arr.iter()
                .filter_map(|s| s.get("url").and_then(Value::as_str))
                .filter(|u| is_deprecation_notice_url(u))
                .count()
        })
}

fn normalize_image_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let normalized = if trimmed.starts_with("//") {
        format!("https:{trimmed}")
    } else {
        trimmed.to_string()
    };
    let lower = normalized.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        Some(normalized)
    } else {
        None
    }
}

fn value_image_url(val: &Value) -> Option<String> {
    if let Some(s) = val.as_str() {
        return normalize_image_url(s);
    }
    if let Some(u) = val.get("url").and_then(Value::as_str) {
        return normalize_image_url(u);
    }
    None
}

pub fn extract_poster_url(s: &Value) -> String {
    for key in [
        "poster",
        "cover",
        "coverUrl",
        "posterUrl",
        "thumb",
        "thumbnail",
        "image",
        "img",
        "horizontalPoster",
        "horizontalCover",
    ] {
        if let Some(val) = s.get(key) {
            if let Some(url) = value_image_url(val) {
                return url;
            }
        }
    }
    if let Some(banner) = s.get("banner") {
        if let Some(img) = banner.get("image") {
            if let Some(url) = value_image_url(img) {
                return url;
            }
        }
        if let Some(url) = value_image_url(banner) {
            return url;
        }
    }
    String::new()
}

fn extract_title_str(s: &Value) -> Option<String> {
    for key in [
        "title",
        "name",
        "subjectName",
        "subject_name",
        "showTitle",
        "titleName",
        "title_en",
    ] {
        if let Some(t) = s.get(key).and_then(Value::as_str).map(str::trim) {
            if !t.is_empty() {
                return Some(t.to_string());
            }
        }
    }
    None
}

fn parse_subject_item(s: &Value) -> Option<ProviderMediaItem> {
    let inner = s
        .get("subject")
        .filter(|v| v.is_object())
        .or_else(|| s.get("info").filter(|v| v.is_object()))
        .unwrap_or(s);
    let is_post = |obj: &Value| {
        obj.get("isPost")
            .and_then(|v| v.as_bool().or_else(|| v.as_i64().map(|n| n == 1)))
            == Some(true)
            || obj
                .get("actionType")
                .and_then(Value::as_str)
                .is_some_and(|t| t.trim().eq_ignore_ascii_case("post"))
    };
    if is_post(inner) || is_post(s) {
        return None;
    }
    let id = inner
        .get("subjectId")
        .or_else(|| inner.get("id"))
        .and_then(value_id_str)?;
    let title = extract_title_str(inner).or_else(|| extract_title_str(s))?;
    if title.eq_ignore_ascii_case("unknown") {
        return None;
    }
    let has_series_counts = inner
        .get("episodeCount")
        .or_else(|| inner.get("seasonCount"))
        .and_then(num_i64)
        .is_some_and(|n| n > 0);
    let stype = inner
        .get("subjectType")
        .or_else(|| inner.get("stype"))
        .or_else(|| inner.get("type"))
        .or_else(|| inner.get("subject_type"))
        .and_then(num_i64)
        .unwrap_or(if has_series_counts { 2 } else { 1 });
    if !matches!(stype, 1 | 2) {
        return None;
    }
    let year = inner
        .get("releaseDate")
        .or_else(|| inner.get("releaseTime"))
        .or_else(|| inner.get("year"))
        .or_else(|| inner.get("releaseInfo"))
        .and_then(Value::as_str)
        .and_then(extract_4digit_year)
        .or_else(|| inner.get("year").and_then(num_i64).map(|y| y as i32));
    let poster = {
        let primary = extract_poster_url(inner);
        if primary.is_empty() {
            extract_poster_url(s)
        } else {
            primary
        }
    };
    let genres = match inner.get("genre").or_else(|| inner.get("genres")) {
        Some(Value::Array(arr)) => arr
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|g| !g.is_empty())
            .map(ToString::to_string)
            .collect(),
        Some(Value::String(raw)) => raw
            .split([',', '/'])
            .map(str::trim)
            .filter(|g| !g.is_empty())
            .map(ToString::to_string)
            .collect(),
        _ => Vec::new(),
    };

    Some(ProviderMediaItem {
        id,
        title,
        poster,
        media_type: if stype == 2 { "tv" } else { "movie" }.to_string(),
        year,
        genres,
        section: None,
        language: None,
    })
}

fn collect_subject_items_with_section(
    val: &Value,
    depth: usize,
    current_section: Option<&str>,
    attach_section: bool,
    seen: &mut HashSet<String>,
    out: &mut Vec<ProviderMediaItem>,
) {
    const CONTAINER_KEYS: &[&str] = &[
        "data",
        "results",
        "operatingList",
        "subjects",
        "items",
        "list",
        "movieList",
        "customData",
        "banner",
        "banners",
    ];
    if depth > 6 {
        return;
    }
    match val {
        Value::Array(arr) => {
            for elem in arr {
                collect_subject_items_with_section(
                    elem,
                    depth + 1,
                    current_section,
                    attach_section,
                    seen,
                    out,
                );
            }
        }
        Value::Object(map) => {
            if let Some(row_type) = map
                .get("type")
                .or_else(|| map.get("dataType"))
                .or_else(|| map.get("moduleType"))
                .and_then(Value::as_str)
                .map(str::trim)
            {
                const SKIPPED_ROW_TYPES: &[&str] = &[
                    "SPORT_LIVE",
                    "SPORTS",
                    "MUSIC",
                    "GAME",
                    "MINI_GAME",
                    "AD",
                    "ADVERT",
                    "FILTER",
                    "CATEGORY",
                    "RANK_TAB",
                    "LINK",
                    "SHORT_TV",
                    "REELS",
                    "NOVEL",
                    "BOOK",
                    "AUDIO",
                ];
                if SKIPPED_ROW_TYPES
                    .iter()
                    .any(|skipped| row_type.eq_ignore_ascii_case(skipped))
                {
                    return;
                }
            }
            let mut descended = false;
            if let Some(sub) = map.get("subject").filter(|v| v.is_object()) {
                if let Some(mut item) = parse_subject_item(sub) {
                    if attach_section {
                        item.section = current_section.map(ToString::to_string);
                    }
                    if seen.insert(item.id.clone()) {
                        out.push(item);
                    }
                    descended = true;
                }
            }
            if let Some(info) = map.get("info").filter(|v| v.is_object()) {
                if let Some(mut item) = parse_subject_item(info) {
                    if attach_section {
                        item.section = current_section.map(ToString::to_string);
                    }
                    if seen.insert(item.id.clone()) {
                        out.push(item);
                    }
                    descended = true;
                }
            }
            let has_section_container = CONTAINER_KEYS.iter().any(|k| {
                !matches!(*k, "data" | "results")
                    && map
                        .get(*k)
                        .is_some_and(|child| child.is_array() || child.is_object())
            });
            let row_title = if has_section_container {
                map.get("title")
                    .or_else(|| map.get("name"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|t| {
                        !t.is_empty()
                            && !t.eq_ignore_ascii_case("section")
                            && !t.eq_ignore_ascii_case("content")
                    })
            } else {
                None
            };
            let next_section = row_title.or(current_section);
            for key in CONTAINER_KEYS {
                if let Some(child) = map.get(*key) {
                    if child.is_array() || child.is_object() {
                        descended = true;
                        collect_subject_items_with_section(
                            child,
                            depth + 1,
                            next_section,
                            attach_section,
                            seen,
                            out,
                        );
                    }
                }
            }
            if !descended {
                let has_id = map
                    .get("subjectId")
                    .or_else(|| map.get("id"))
                    .and_then(value_id_str)
                    .is_some();
                if has_id && extract_title_str(val).is_some() {
                    if let Some(mut item) = parse_subject_item(val) {
                        if attach_section {
                            item.section = current_section.map(ToString::to_string);
                        }
                        if seen.insert(item.id.clone()) {
                            out.push(item);
                        }
                    }
                }
            }
        }
        _ => {}
    }
}

pub fn parse_search_json(payload: &Value) -> Vec<ProviderMediaItem> {
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    collect_subject_items_with_section(payload, 0, None, false, &mut seen, &mut items);
    items
}

pub fn parse_home_feed_json(payload: &Value) -> Vec<ProviderMediaItem> {
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    collect_subject_items_with_section(payload, 0, None, true, &mut seen, &mut items);
    items
}

pub fn parse_details_json(payload: &Value) -> Result<ProviderMediaDetails, String> {
    let subject = payload
        .get("data")
        .and_then(|d| d.get("subject"))
        .or_else(|| payload.get("subject"))
        .unwrap_or(payload);

    let id = subject
        .get("subjectId")
        .or_else(|| subject.get("id"))
        .and_then(value_id_str)
        .ok_or_else(|| "MovieBox details missing subjectId".to_string())?;
    let title = subject
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("Unknown")
        .to_string();
    let stype = subject
        .get("subjectType")
        .or_else(|| subject.get("stype"))
        .and_then(num_i64)
        .unwrap_or(1);
    let poster = extract_poster_url(subject);
    let description = subject
        .get("description")
        .or_else(|| subject.get("intro"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();

    let mut episodes = Vec::new();
    let seasons_arr = subject
        .get("seasons")
        .and_then(|s| s.get("seasons").or_else(|| s.get("seasonList")).or(Some(s)))
        .or_else(|| subject.get("seasonList"))
        .and_then(Value::as_array);
    if let Some(seasons_arr) = seasons_arr {
        for s in seasons_arr.iter().take(100) {
            let Some(se_num) = s
                .get("se")
                .or_else(|| s.get("seasonNumber"))
                .and_then(num_i64)
                .and_then(|n| u32::try_from(n).ok())
            else {
                continue;
            };
            let mut seen = HashSet::new();
            if let Some(eps) = s.get("episodeNumbers").and_then(Value::as_array) {
                for ep in eps.iter().take(10_000) {
                    if let Some(ep_num) = num_i64(ep).and_then(|n| u32::try_from(n).ok()) {
                        if seen.insert(ep_num) {
                            episodes.push(ProviderEpisode {
                                id: format!("{se_num}:{ep_num}"),
                                season: se_num,
                                episode: ep_num,
                                title: format!("Episode {ep_num}"),
                            });
                        }
                    }
                }
            } else if let Some(max_ep) = s
                .get("maxEp")
                .and_then(num_i64)
                .and_then(|n| u32::try_from(n).ok())
                .filter(|&n| n <= 10_000)
            {
                for ep_num in 1..=max_ep {
                    episodes.push(ProviderEpisode {
                        id: format!("{se_num}:{ep_num}"),
                        season: se_num,
                        episode: ep_num,
                        title: format!("Episode {ep_num}"),
                    });
                }
            } else if let Some(all_ep) = s.get("allEp").and_then(Value::as_str) {
                for part in all_ep.split(',').take(10_000) {
                    if let Ok(ep_num) = part.trim().parse::<u32>() {
                        if ep_num > 0 && seen.insert(ep_num) {
                            episodes.push(ProviderEpisode {
                                id: format!("{se_num}:{ep_num}"),
                                season: se_num,
                                episode: ep_num,
                                title: format!("Episode {ep_num}"),
                            });
                        }
                    }
                }
            } else if let Some(ep_arr) = s
                .get("epList")
                .or_else(|| s.get("episodeList"))
                .or_else(|| s.get("episodes"))
                .and_then(Value::as_array)
            {
                for item in ep_arr.iter().take(10_000) {
                    let ep_num = item
                        .get("ep")
                        .or_else(|| item.get("episodeNumber"))
                        .or_else(|| item.get("episode"))
                        .and_then(num_i64)
                        .and_then(|n| u32::try_from(n).ok())
                        .or_else(|| num_i64(item).and_then(|n| u32::try_from(n).ok()));
                    if let Some(ep_num) = ep_num {
                        if ep_num > 0 && seen.insert(ep_num) {
                            let ep_title = item
                                .get("title")
                                .and_then(Value::as_str)
                                .map(str::trim)
                                .filter(|t| !t.is_empty())
                                .map(ToString::to_string)
                                .unwrap_or_else(|| format!("Episode {ep_num}"));
                            episodes.push(ProviderEpisode {
                                id: format!("{se_num}:{ep_num}"),
                                season: se_num,
                                episode: ep_num,
                                title: ep_title,
                            });
                        }
                    }
                }
            }
        }
    }
    episodes.sort_by_key(|e| (e.season, e.episode));

    let dubs = subject
        .get("dubs")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|d| {
                    let dub_id = d
                        .get("subjectId")
                        .or_else(|| d.get("id"))
                        .and_then(value_id_str)?;
                    let label = d
                        .get("title")
                        .or_else(|| d.get("name"))
                        .or_else(|| d.get("lanName"))
                        .or_else(|| d.get("language"))
                        .and_then(Value::as_str)
                        .unwrap_or("Audio")
                        .to_string();
                    Some(ProviderDubVariant { id: dub_id, label })
                })
                .collect()
        })
        .unwrap_or_default();

    Ok(ProviderMediaDetails {
        id,
        title,
        poster,
        description,
        media_type: if stype == 2 || !episodes.is_empty() {
            "tv"
        } else {
            "movie"
        }
        .to_string(),
        episodes,
        dubs,
    })
}

pub fn parse_captions_json(payload: &Value) -> Vec<ProviderSubtitleTrack> {
    let data = payload.get("data").unwrap_or(payload);
    let Some(caps) = data
        .get("extCaptions")
        .or_else(|| data.get("subTitleList"))
        .or_else(|| data.get("subtitles"))
        .or_else(|| data.get("list"))
        .or_else(|| payload.get("extCaptions"))
        .or_else(|| payload.get("subTitleList"))
        .or_else(|| payload.get("subtitles"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };

    let mut seen = HashSet::new();
    caps.iter()
        .filter_map(|cap| {
            let url = cap.get("url").and_then(Value::as_str)?.trim();
            if url.is_empty()
                || url.contains("aa348f2541d13ffe")
                || !is_public_https_or_http_url(url, false, false)
            {
                return None;
            }
            let size = cap
                .get("size")
                .and_then(|s| s.as_u64().or_else(|| s.as_str().and_then(|t| t.parse().ok())))
                .unwrap_or(0);
            if size > 0 && size <= 50 {
                return None;
            }
            let lang = cap
                .get("lanName")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .or_else(|| cap.get("language").and_then(Value::as_str).filter(|s| !s.trim().is_empty()))
                .or_else(|| cap.get("lan").and_then(Value::as_str))
                .unwrap_or("Subtitle");
            if lang.eq_ignore_ascii_case("in") && (size == 0 || size <= 100) {
                return None;
            }
            if !seen.insert(url.to_string()) {
                return None;
            }
            Some(ProviderSubtitleTrack {
                url: url.to_string(),
                lang: lang.to_string(),
            })
        })
        .collect()
}

fn decode_b64_padded(mut s: String) -> Option<Vec<u8>> {
    let padding = (4 - s.len() % 4) % 4;
    if padding > 0 {
        s.push_str(&"=".repeat(padding));
    }
    base64::engine::general_purpose::STANDARD
        .decode(s.as_bytes())
        .ok()
}

fn to_dash_mpd(url_str: &str, allow_private: bool) -> Option<String> {
    let base = url_str.trim().trim_end_matches('*').trim_end_matches('/');
    if base.is_empty() || !is_public_https_or_http_url(base, false, allow_private) {
        return None;
    }
    if base.split('/').any(|seg| seg == "hls") {
        return None;
    }
    if base.ends_with(".mpd") {
        return Some(base.to_string());
    }
    let last_segment = base.rsplit('/').next().unwrap_or("");
    if last_segment.contains('.') {
        return None;
    }
    Some(format!("{base}/index.mpd"))
}

pub fn resolve_dash_manifest_from_cookie(sign_cookie: &str, allow_private: bool) -> Option<String> {
    for part in sign_cookie.split(';') {
        let trimmed = part.trim();
        if let Some(idx) = trimmed.find("urlprefix=") {
            let b64_token = trimmed[idx + "urlprefix=".len()..]
                .split(':')
                .next()
                .unwrap_or("")
                .trim();
            let normalized: String = b64_token
                .chars()
                .map(|c| match c {
                    '-' => '+',
                    '_' => '/',
                    other => other,
                })
                .collect();
            if let Some(bytes) = decode_b64_padded(normalized) {
                if let Ok(decoded) = String::from_utf8(bytes) {
                    if let Some(mpd) = to_dash_mpd(&decoded, allow_private) {
                        return Some(mpd);
                    }
                }
            }
        }
        if let Some(policy_raw) = trimmed.strip_prefix("CloudFront-Policy=") {
            let normalized: String = policy_raw
                .trim()
                .chars()
                .map(|c| match c {
                    '-' => '+',
                    '_' => '=',
                    '~' => '/',
                    other => other,
                })
                .collect();
            let Some(bytes) = decode_b64_padded(normalized) else {
                continue;
            };
            let Ok(json) = serde_json::from_slice::<Value>(&bytes) else {
                continue;
            };
            if let Some(statements) = json.get("Statement").and_then(Value::as_array) {
                for st in statements {
                    if let Some(resource) = st.get("Resource").and_then(Value::as_str) {
                        if let Some(mpd) = to_dash_mpd(resource, allow_private) {
                            return Some(mpd);
                        }
                    }
                }
            }
        }
    }
    None
}

pub fn parse_duration_secs(obj: &Value) -> u64 {
    for key in ["duration", "durationSecs", "playDuration", "totalTime"] {
        let Some(val) = obj.get(key) else {
            continue;
        };
        let parsed = val
            .as_u64()
            .or_else(|| val.as_i64().and_then(|n| u64::try_from(n).ok()))
            .or_else(|| {
                val.as_f64()
                    .filter(|f| f.is_finite() && *f >= 0.0)
                    .map(|f| f as u64)
            })
            .or_else(|| {
                val.as_str().and_then(|s| {
                    let t = s.trim();
                    t.parse::<u64>().ok().or_else(|| {
                        t.parse::<f64>()
                            .ok()
                            .filter(|f| f.is_finite() && *f >= 0.0)
                            .map(|f| f as u64)
                    })
                })
            });
        if let Some(secs) = parsed.filter(|&n| n > 0) {
            return if secs > 86_400 { secs / 1000 } else { secs };
        }
    }
    0
}

pub fn format_duration_label(secs: u64) -> Option<String> {
    if secs == 0 {
        return None;
    }
    if secs < 60 {
        return Some(format!("{secs}s"));
    }
    if secs < 3600 {
        return Some(format!("{}m", secs / 60));
    }
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    if m == 0 {
        Some(format!("{h}h"))
    } else {
        Some(format!("{h}h {m}m"))
    }
}

#[derive(Debug, Clone)]
pub struct ParsedStreamEntry {
    pub source: ProviderStreamSource,
    pub resource_id: Option<String>,
    pub resolution: u32,
    pub size_bytes: u64,
    pub duration_secs: u64,
}

fn clean_sign_cookie_header(sign_cookie: &str) -> Option<String> {
    let clean = sign_cookie
        .trim_end_matches(';')
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("; ");
    (!clean.is_empty()).then_some(clean)
}

pub fn url_has_sign_param(url: &str) -> bool {
    const SIGN_KEYS: &[&str] = &[
        "sign",
        "signature",
        "token",
        "auth_key",
        "policy",
        "key-pair-id",
        "x-amz-signature",
        "hdnts",
    ];
    if let Ok(parsed) = Url::parse(url) {
        return parsed.query_pairs().any(|(k, _)| {
            let lower = k.to_ascii_lowercase();
            SIGN_KEYS.contains(&lower.as_str())
        });
    }
    let Some((_, query)) = url.split_once('?') else {
        return false;
    };
    query.split('&').any(|pair| {
        let key = pair.split('=').next().unwrap_or("").to_ascii_lowercase();
        SIGN_KEYS.contains(&key.as_str())
    })
}

pub fn format_stream_cookie(raw_cookie: &str, stream_url: &str) -> Option<String> {
    if url_has_sign_param(stream_url) {
        return None;
    }
    let clean = clean_sign_cookie_header(raw_cookie)?;
    if clean.contains('=') {
        Some(clean)
    } else {
        Some(format!("signCookie={clean}"))
    }
}

pub fn resolve_stream_referer(referer: &str, stream_url: &str) -> Option<String> {
    let trimmed = referer.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path_lower = Url::parse(stream_url)
        .ok()
        .map(|u| u.path().to_ascii_lowercase())
        .unwrap_or_else(|| {
            stream_url
                .split('?')
                .next()
                .unwrap_or(stream_url)
                .to_ascii_lowercase()
        });
    if path_lower.ends_with(".mpd") || path_lower.ends_with(".m3u8") {
        Some(trimmed.to_string())
    } else {
        None
    }
}

pub fn parse_play_info_with_notices(
    payload: &Value,
    referer: &str,
    user_agent: Option<&str>,
    fallback_cookie: Option<&str>,
    allow_private: bool,
) -> (Vec<ParsedStreamEntry>, Vec<(String, String)>) {
    let data = payload.get("data").unwrap_or(payload);
    let root_cookie = data
        .get("signCookie")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            payload
                .get("signCookie")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
        })
        .or_else(|| fallback_cookie.filter(|s| !s.trim().is_empty()))
        .unwrap_or("");
    let inline_subs = parse_captions_json(payload);
    let Some(streams) = data
        .get("streams")
        .or_else(|| data.get("streamList"))
        .and_then(Value::as_array)
    else {
        return (Vec::new(), Vec::new());
    };
    let mut out = Vec::new();
    let mut recoverable_notices = Vec::new();
    for stream in streams {
        let resource_id = stream
            .get("id")
            .or_else(|| stream.get("resourceId"))
            .and_then(value_id_str);
        let item_cookie = stream
            .get("signCookie")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(root_cookie);
        let raw_url = stream.get("url").and_then(Value::as_str).unwrap_or("");
        let playable_url = if !raw_url.is_empty()
            && !is_deprecation_notice_url(raw_url)
            && is_public_https_or_http_url(raw_url, false, allow_private)
        {
            Some(raw_url.to_string())
        } else if let Some(mpd) = resolve_dash_manifest_from_cookie(item_cookie, allow_private) {
            Some(mpd)
        } else if is_deprecation_notice_url(raw_url) {
            if let Some(ref rid) = resource_id {
                recoverable_notices.push((rid.clone(), raw_url.to_string()));
            }
            None
        } else {
            None
        };
        let Some(url) = playable_url else {
            continue;
        };

        let resolution = stream
            .get("resolutions")
            .or_else(|| data.get("displayResolutions"))
            .and_then(Value::as_str)
            .and_then(|s| s.split(',').filter_map(|p| p.trim().parse::<u32>().ok()).max())
            .unwrap_or(0);
        let codec = stream
            .get("codecName")
            .or_else(|| stream.get("codec"))
            .and_then(Value::as_str)
            .or_else(|| stream.get("format").and_then(Value::as_str))
            .unwrap_or("");
        let size_bytes = stream
            .get("size")
            .and_then(|s| s.as_u64().or_else(|| s.as_str().and_then(|t| t.parse().ok())))
            .unwrap_or(0);
        let duration_secs = parse_duration_secs(stream);

        let mut parts = Vec::new();
        if resolution > 0 {
            parts.push(format!("{resolution}p"));
        }
        if !codec.trim().is_empty() {
            parts.push(codec.trim().to_string());
        }
        if size_bytes > 0 {
            parts.push(format_size_label(size_bytes));
        }
        if let Some(dur_label) = format_duration_label(duration_secs) {
            parts.push(dur_label);
        }
        if url.to_ascii_lowercase().ends_with(".mpd") {
            parts.push("DASH".to_string());
        }
        let quality = if parts.is_empty() {
            let fallback = data
                .get("title")
                .and_then(Value::as_str)
                .map(clean_moviebox_title)
                .filter(|t| !t.is_empty());
            fallback.unwrap_or_else(|| "Stream".to_string())
        } else {
            parts.join(" · ")
        };

        let mut headers = HashMap::new();
        if let Some(clean_cookie) = format_stream_cookie(item_cookie, &url) {
            headers.insert("Cookie".to_string(), clean_cookie);
        }

        out.push(ParsedStreamEntry {
            source: ProviderStreamSource {
                referer: resolve_stream_referer(referer, &url),
                url,
                quality,
                user_agent: user_agent.filter(|s| !s.trim().is_empty()).map(ToString::to_string),
                headers,
                subtitles: inline_subs.clone(),
            },
            resource_id,
            resolution,
            size_bytes,
            duration_secs,
        });
    }
    (out, recoverable_notices)
}

#[cfg(test)]
pub fn parse_play_info_json(
    payload: &Value,
    referer: &str,
    user_agent: Option<&str>,
    allow_private: bool,
) -> Vec<ParsedStreamEntry> {
    parse_play_info_with_notices(payload, referer, user_agent, None, allow_private).0
}

pub fn parse_resource_items_with_referer(
    payload: &Value,
    target_season: u32,
    target_episode: u32,
    referer: &str,
    user_agent: Option<&str>,
    fallback_cookie: Option<&str>,
    allow_private: bool,
) -> (Vec<ParsedStreamEntry>, Vec<(String, String)>) {
    let data = payload.get("data").unwrap_or(payload);
    let root_cookie = data
        .get("signCookie")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            payload
                .get("signCookie")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
        })
        .or_else(|| fallback_cookie.filter(|s| !s.trim().is_empty()))
        .unwrap_or("");
    let items = payload
        .get("list")
        .or_else(|| payload.get("data").and_then(|d| d.get("list")))
        .and_then(Value::as_array);
    let Some(items) = items else {
        return (Vec::new(), Vec::new());
    };

    let mut entries = Vec::new();
    let mut recoverable_notices = Vec::new();

    for item in items {
        let se = item
            .get("se")
            .or_else(|| item.get("season"))
            .and_then(num_i64)
            .and_then(|n| u32::try_from(n).ok());
        let ep = item
            .get("ep")
            .or_else(|| item.get("episode"))
            .and_then(num_i64)
            .and_then(|n| u32::try_from(n).ok());
        if (target_season > 0 || target_episode > 0)
            && (se.is_some_and(|s| s != target_season) || ep.is_some_and(|e| e != target_episode))
        {
            continue;
        }
        let resource_id = item
            .get("resourceId")
            .or_else(|| item.get("id"))
            .and_then(value_id_str);
        let sign_cookie = item
            .get("signCookie")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(root_cookie);
        let raw_url = item
            .get("resourceLink")
            .or_else(|| item.get("downloadUrl"))
            .or_else(|| item.get("url"))
            .and_then(Value::as_str)
            .unwrap_or("");

        let playable_url = if !raw_url.is_empty()
            && !is_deprecation_notice_url(raw_url)
            && is_public_https_or_http_url(raw_url, false, allow_private)
        {
            Some(raw_url.to_string())
        } else if let Some(mpd) = resolve_dash_manifest_from_cookie(sign_cookie, allow_private) {
            Some(mpd)
        } else if !raw_url.is_empty() && is_deprecation_notice_url(raw_url) {
            if let Some(ref rid) = resource_id {
                recoverable_notices.push((rid.clone(), raw_url.to_string()));
            }
            None
        } else {
            None
        };
        let Some(url) = playable_url else {
            continue;
        };

        let resolution = item
            .get("resolution")
            .and_then(num_i64)
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(0);
        let codec = item
            .get("codecName")
            .or_else(|| item.get("codec"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let size_bytes = item
            .get("size")
            .and_then(|s| s.as_u64().or_else(|| s.as_str().and_then(|t| t.parse().ok())))
            .unwrap_or(0);
        let duration_secs = parse_duration_secs(item);
        let uploader = item
            .get("uploadBy")
            .or_else(|| item.get("source"))
            .and_then(Value::as_str)
            .unwrap_or("Direct");

        let mut parts = Vec::new();
        if resolution > 0 {
            parts.push(format!("{resolution}p"));
        }
        if !codec.trim().is_empty() {
            parts.push(codec.trim().to_string());
        }
        if size_bytes > 0 {
            parts.push(format_size_label(size_bytes));
        }
        if let Some(dur_label) = format_duration_label(duration_secs) {
            parts.push(dur_label);
        }
        if url.to_ascii_lowercase().ends_with(".mpd") {
            parts.push("DASH".to_string());
        }
        parts.push(uploader.to_string());

        let mut headers = HashMap::new();
        if let Some(clean_cookie) = format_stream_cookie(sign_cookie, &url) {
            headers.insert("Cookie".to_string(), clean_cookie);
        }

        entries.push(ParsedStreamEntry {
            source: ProviderStreamSource {
                referer: resolve_stream_referer(referer, &url),
                url,
                quality: parts.join(" · "),
                user_agent: user_agent.filter(|s| !s.trim().is_empty()).map(ToString::to_string),
                headers,
                subtitles: Vec::new(),
            },
            resource_id,
            resolution,
            size_bytes,
            duration_secs,
        });
    }

    (entries, recoverable_notices)
}

pub fn parse_resource_detectors_json(
    payload: &Value,
    target_season: u32,
    target_episode: u32,
    referer: &str,
    user_agent: Option<&str>,
    fallback_cookie: Option<&str>,
    allow_private: bool,
) -> Vec<ParsedStreamEntry> {
    let data = payload.get("data").unwrap_or(payload);
    let subject = data.get("subject").unwrap_or(data);
    let root_cookie = data
        .get("signCookie")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .or_else(|| fallback_cookie.filter(|s| !s.trim().is_empty()))
        .unwrap_or("");
    let detectors = subject
        .get("resourceDetectors")
        .or_else(|| data.get("resourceDetectors"))
        .and_then(Value::as_array);
    let Some(detectors) = detectors else {
        return Vec::new();
    };

    let mut entries = Vec::new();
    for det in detectors {
        let rid = det
            .get("resourceId")
            .or_else(|| det.get("id"))
            .and_then(value_id_str);
        let det_name = det
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Resource");

        let mut candidates: Vec<&Value> = Vec::new();
        if let Some(res_list) = det.get("resolutionList").and_then(Value::as_array) {
            for r in res_list {
                candidates.push(r);
            }
        }
        candidates.push(det);

        for cand in candidates {
            let se = cand
                .get("se")
                .or_else(|| cand.get("season"))
                .and_then(num_i64)
                .and_then(|n| u32::try_from(n).ok());
            let ep = cand
                .get("ep")
                .or_else(|| cand.get("episode"))
                .and_then(num_i64)
                .and_then(|n| u32::try_from(n).ok());
            if (target_season > 0 || target_episode > 0)
                && (se.is_some_and(|s| s != target_season)
                    || ep.is_some_and(|e| e != target_episode))
            {
                continue;
            }
            let raw_url = cand
                .get("resourceLink")
                .or_else(|| cand.get("downloadUrl"))
                .or_else(|| cand.get("url"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if raw_url.is_empty()
                || is_deprecation_notice_url(raw_url)
                || !is_public_https_or_http_url(raw_url, false, allow_private)
            {
                continue;
            }
            let resolution = cand
                .get("resolution")
                .and_then(num_i64)
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(0);
            let size_bytes = cand
                .get("size")
                .and_then(|s| s.as_u64().or_else(|| s.as_str().and_then(|t| t.parse().ok())))
                .unwrap_or(0);
            let duration_secs = {
                let d = parse_duration_secs(cand);
                if d > 0 { d } else { parse_duration_secs(det) }
            };
            let mut parts = Vec::new();
            if resolution > 0 {
                parts.push(format!("{resolution}p"));
            }
            if size_bytes > 0 {
                parts.push(format_size_label(size_bytes));
            }
            if let Some(dur_label) = format_duration_label(duration_secs) {
                parts.push(dur_label);
            }
            parts.push(det_name.to_string());

            let item_cookie = cand
                .get("signCookie")
                .or_else(|| det.get("signCookie"))
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(root_cookie);
            let mut headers = HashMap::new();
            if let Some(clean_cookie) = format_stream_cookie(item_cookie, raw_url) {
                headers.insert("Cookie".to_string(), clean_cookie);
            }

            entries.push(ParsedStreamEntry {
                source: ProviderStreamSource {
                    referer: resolve_stream_referer(referer, raw_url),
                    url: raw_url.to_string(),
                    quality: parts.join(" · "),
                    user_agent: user_agent
                        .filter(|s| !s.trim().is_empty())
                        .map(ToString::to_string),
                    headers,
                    subtitles: Vec::new(),
                },
                resource_id: rid.clone(),
                resolution,
                size_bytes,
                duration_secs,
            });
        }
    }

    entries
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn canonical_v2_signature_and_client_token_match_expected_format() {
        let token = generate_x_client_token(1_700_000_000_000);
        let (ts, hash) = token.split_once(',').expect("comma-delimited token");
        assert_eq!(ts, "1700000000000");
        assert_eq!(hash.len(), 32);

        let sig = sign_canonical_v2(
            b"unit-test-key",
            "GET",
            Some("application/json"),
            Some("application/json"),
            "https://api.example.com/path?b=2&a=1",
            None,
            1_700_000_000_000,
        )
        .expect("signature");
        let parts: Vec<&str> = sig.split('|').collect();
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0], "1700000000000");
        assert_eq!(parts[1], "2");
        assert!(!parts[2].is_empty());

        // MovieBox gateway decodes query values before sorting & signing.
        let url = "https://api.example.com/search?z=a%20b&failUrl=https%3A%2F%2Fcdn.example.com%2Fv.mp4%3Fa%3D1%26b%3D2&a=1";
        let via_moviebox = build_canonical_string(
            "POST",
            Some("application/json"),
            Some("application/json"),
            url,
            Some(r#"{"q":"hi"}"#),
            1_700_000_000_000,
        );
        let expected_body_md5 = md5_hex(r#"{"q":"hi"}"#.as_bytes());
        assert_eq!(
            via_moviebox,
            format!(
                "POST\napplication/json\napplication/json\n10\n1700000000000\n{expected_body_md5}\n/search?a=1&failUrl=https://cdn.example.com/v.mp4?a=1&b=2&z=a b"
            )
        );
        assert_eq!(
            append_host_query_param("https://api.example.com:8443/v1/search?a=1"),
            "https://api.example.com:8443/v1/search?a=1&host=api.example.com:8443"
        );
        assert_eq!(
            append_host_query_param("https://api.example.com/v1/search?host=keep.example"),
            "https://api.example.com/v1/search?host=keep.example"
        );
    }

    #[test]
    fn parses_search_details_dubs_and_seasons() {
        let search_json = json!({
            "data": {
                "results": [{
                    "subjects": [
                        {
                            "subjectId": "101",
                            "title": "Dune",
                            "subjectType": 1,
                            "releaseDate": "2021-10-22",
                            "cover": { "url": "https://img.example.com/dune.jpg" }
                        },
                        {
                            "subjectId": "202",
                            "title": "Severance",
                            "subjectType": 2,
                            "releaseDate": "2022"
                        }
                    ]
                }]
            }
        });
        let items = parse_search_json(&search_json);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].media_type, "movie");
        assert_eq!(items[0].year, Some(2021));
        assert_eq!(items[1].media_type, "tv");

        let details_json = json!({
            "data": {
                "subject": {
                    "subjectId": "202",
                    "title": "Severance",
                    "subjectType": 2,
                    "seasons": {
                        "seasons": [{ "se": 1, "maxEp": 2 }]
                    },
                    "dubs": [
                        { "subjectId": "202", "lanName": "English" },
                        { "subjectId": "203", "lanName": "Hindi" }
                    ]
                }
            }
        });
        let details = parse_details_json(&details_json).expect("details");
        assert_eq!(details.episodes.len(), 2);
        assert_eq!(details.episodes[0].id, "1:1");
        assert_eq!(details.dubs.len(), 2);
    }

    #[test]
    fn filters_placeholder_streams_and_extracts_cookie_headers() {
        let notice = "https://macdn.aoneroom.com/other/2026/10/10/upgrade.mp4";
        let payload = json!({
            "data": {
                "streams": [
                    { "id": "bad", "url": notice, "resolutions": "720" },
                    {
                        "id": "good",
                        "url": "https://cdn.example.com/video/master.mp4",
                        "resolutions": "1080",
                        "codecName": "HEVC",
                        "size": 1_500_000_000_u64,
                        "signCookie": "Edge-Cache-Cookie=abc; Foo=bar;"
                    }
                ]
            }
        });
        assert_eq!(placeholder_stream_count(&payload), 1);
        let parsed = parse_play_info_json(&payload, "https://ref.example.com", None, false);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].resolution, 1080);
        assert_eq!(
            parsed[0].source.headers.get("Cookie").map(String::as_str),
            Some("Edge-Cache-Cookie=abc; Foo=bar")
        );
    }

    #[test]
    fn parses_captions_and_skips_tiny_placeholder_subtitles() {
        let payload = json!({
            "extCaptions": [
                { "url": "https://cdn.example.com/tiny.srt", "lanName": "in", "size": 20 },
                { "url": "https://cdn.example.com/en.srt", "lanName": "English", "size": 45000 },
                { "url": "https://cdn.example.com/en.srt", "lanName": "English", "size": 45000 }
            ]
        });
        let subs = parse_captions_json(&payload);
        assert_eq!(subs.len(), 1);
        assert_eq!(subs[0].lang, "English");
    }

    #[test]
    fn parses_jwt_claims_and_checks_title_cleanup() {
        let payload = r#"{"userId":"42","exp":4102444800}"#;
        let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(payload.as_bytes());
        let token = format!("hdr.{b64}.sig");
        let session = MovieBoxSession::from_token(token, None);
        assert_eq!(session.user_id.as_deref(), Some("42"));
        assert!(session.is_valid());
        assert_eq!(clean_moviebox_title("[Dub] Dune (2021)_1080p"), "Dune (2021)");
    }

    #[test]
    fn detects_trap_hash_builds_client_tag_and_parses_notices_from_play_info_and_resources() {
        let trap_url = "https://cdn.example.com/80da52722ee7de7a4303290af6783424.mp4";
        assert!(is_deprecation_notice_url(trap_url));

        let build_tag = generate_x_client_build(1_700_000_000_123);
        let (stamp, md5) = build_tag.split_once('.').expect("stamp.md5");
        assert!(stamp.starts_with("1700000000123"));
        assert_eq!(md5.len(), 32);
        assert_eq!(md5, md5_hex(stamp.as_bytes()));

        let play_payload = json!({
            "data": {
                "streamList": [
                    { "id": "res-7", "url": trap_url, "resolutions": "1080" }
                ]
            }
        });
        assert_eq!(placeholder_stream_count(&play_payload), 1);
        let (entries, notices) =
            parse_play_info_with_notices(&play_payload, "https://ref.example/", None, None, false);
        assert!(entries.is_empty());
        assert_eq!(notices, vec![("res-7".to_string(), trap_url.to_string())]);

        let prefix_b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(b"https://dash.example.com/media/1/");
        let resource_payload = json!({
            "data": {
                "list": [
                    {
                        "resourceId": "r1",
                        "season": 1,
                        "episode": 2,
                        "downloadUrl": "https://cdn.example.com/ep2.mp4",
                        "resolution": 720,
                        "signCookie": "Token=xyz;"
                    },
                    {
                        "resourceId": "r2",
                        "season": 1,
                        "episode": 2,
                        "url": trap_url,
                        "signCookie": format!("urlprefix={prefix_b64}:sig")
                    }
                ]
            }
        });
        let (res_entries, res_notices) = parse_resource_items_with_referer(
            &resource_payload,
            1,
            2,
            "https://ref.example/",
            Some("TestUA/1.0"),
            None,
            false,
        );
        assert!(res_notices.is_empty());
        assert_eq!(res_entries.len(), 2);
        assert_eq!(res_entries[0].source.referer, None);
        assert_eq!(
            res_entries[0].source.headers.get("Cookie").map(String::as_str),
            Some("Token=xyz")
        );
        assert_eq!(
            res_entries[1].source.url,
            "https://dash.example.com/media/1/index.mpd"
        );
        assert_eq!(res_entries[1].source.referer.as_deref(), Some("https://ref.example/"));
    }

    #[test]
    fn parses_all_ep_string_resource_detectors_and_home_feed() {
        let details = parse_details_json(&json!({
            "data": {
                "subject": {
                    "subjectId": "500",
                    "title": "Show",
                    "subjectType": 2,
                    "seasonList": [{ "seasonNumber": 1, "allEp": "1, 2, 3, 2" }]
                }
            }
        }))
        .expect("details");
        assert_eq!(details.episodes.len(), 3);
        assert_eq!(details.episodes[2].id, "1:3");

        let detectors = parse_resource_detectors_json(
            &json!({
                "data": {
                    "subject": {
                        "resourceDetectors": [{
                            "resourceId": "d1",
                            "name": "MirrorA",
                            "resolutionList": [
                                { "resolution": 1080, "resourceLink": "https://cdn.example.com/m1080.mp4", "size": 900_000_000_u64 },
                                { "resolution": 720, "resourceLink": "https://macdn.aoneroom.com/other/trap.mp4" }
                            ]
                        }]
                    }
                }
            }),
            0,
            0,
            "https://ref.example/",
            Some("UA/1.0"),
            None,
            false,
        );
        assert_eq!(detectors.len(), 1);
        assert_eq!(detectors[0].source.url, "https://cdn.example.com/m1080.mp4");
        assert!(detectors[0].source.quality.contains("MirrorA"));

        let ep_detectors = parse_resource_detectors_json(
            &json!({
                "data": {
                    "subject": {
                        "resourceDetectors": [{
                            "resourceId": "d2",
                            "name": "SeriesMirror",
                            "resolutionList": [
                                { "se": 1, "ep": 1, "resolution": 720, "resourceLink": "https://cdn.example.com/s1e1.mp4" },
                                { "se": 1, "ep": 2, "resolution": 1080, "resourceLink": "https://cdn.example.com/s1e2.mp4" }
                            ]
                        }]
                    }
                }
            }),
            1,
            2,
            "https://ref.example/",
            Some("UA/1.0"),
            None,
            false,
        );
        assert_eq!(ep_detectors.len(), 1);
        assert_eq!(ep_detectors[0].source.url, "https://cdn.example.com/s1e2.mp4");

        let feed = parse_home_feed_json(&json!({
            "data": {
                "operatingList": [
                    {
                        "title": "Trending Movies",
                        "subjects": [
                            { "subjectId": "1", "title": "Movie A", "subjectType": 1, "genre": "Comedy,Romance" },
                            { "subjectId": "90", "title": "Mini Game", "subjectType": 10 },
                            { "subjectId": "91", "title": "Community Post", "isPost": true },
                            { "subjectId": "92", "title": "Action Post", "actionType": "post" }
                        ]
                    },
                    {
                        "title": "Featured",
                        "banner": {
                            "banners": [
                                { "subjectId": "3", "title": "Banner Hit", "subjectType": 1 }
                            ]
                        }
                    },
                    {
                        "title": "Top Series",
                        "customData": {
                            "items": [
                                { "subjectId": "1", "title": "Movie A Dup", "subjectType": 1 },
                                { "subjectId": "2", "title": "Series B", "subjectType": 2 }
                            ]
                        }
                    },
                    {
                        "title": "Section",
                        "list": [
                            { "subjectId": "4", "title": "Untitled Row Movie", "subjectType": 1 }
                        ]
                    }
                ]
            }
        }));
        assert_eq!(feed.len(), 4);
        assert_eq!(feed[0].media_type, "movie");
        assert_eq!(feed[0].section.as_deref(), Some("Trending Movies"));
        assert_eq!(feed[0].genres, vec!["Comedy".to_string(), "Romance".to_string()]);
        assert_eq!(feed[1].id, "3");
        assert_eq!(feed[1].section.as_deref(), Some("Featured"));
        assert_eq!(feed[2].id, "2");
        assert_eq!(feed[2].media_type, "tv");
        assert_eq!(feed[2].section.as_deref(), Some("Top Series"));
        assert_eq!(feed[3].id, "4");
        assert_eq!(feed[3].section, None);
    }

    #[test]
    fn filters_non_vod_subject_types_and_operating_rows() {
        let feed = parse_home_feed_json(&json!({
            "data": {
                "operatingList": [
                    {
                        "title": "Mixed Items",
                        "subjects": [
                            { "subjectId": "1", "title": "Valid Movie", "subjectType": 1 },
                            { "subjectId": "2", "title": "Valid Series", "subjectType": 2 },
                            { "subjectId": "3", "title": "Music Track", "subjectType": 3 },
                            { "subjectId": "6", "title": "Short Clip", "subjectType": 6 },
                            { "subjectId": "7", "title": "Other Item", "subjectType": 7 },
                            { "subjectId": "10", "title": "Mini Game", "subjectType": 10 },
                            { "subjectId": "11", "title": "Unknown", "subjectType": 1 },
                            { "subjectId": "12", "title": "   ", "subjectType": 1 }
                        ]
                    },
                    {
                        "title": "Live Sports",
                        "type": "SPORT_LIVE",
                        "subjects": [{ "subjectId": "20", "title": "Match", "subjectType": 1 }]
                    },
                    {
                        "title": "Music Row",
                        "dataType": "MUSIC",
                        "subjects": [{ "subjectId": "21", "title": "Album", "subjectType": 1 }]
                    },
                    {
                        "title": "Promo",
                        "moduleType": "AD",
                        "subjects": [{ "subjectId": "22", "title": "Sponsor", "subjectType": 1 }]
                    },
                    {
                        "title": "Short Drama",
                        "type": "SHORT_TV",
                        "subjects": [{ "subjectId": "23", "title": "Reel", "subjectType": 2 }]
                    }
                ]
            }
        }));
        let ids: Vec<&str> = feed.iter().map(|item| item.id.as_str()).collect();
        assert_eq!(ids, vec!["1", "2"]);
    }

    #[test]
    fn generates_salted_client_build_and_gslb_sign() {
        let ts = 1_700_000_000_456_u64;
        let cert = "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789";
        let salt = "sample-build-salt";

        let unsalted = generate_x_client_build_with_salt(ts, "", "");
        assert_eq!(unsalted, generate_x_client_build(ts));
        let (unsalted_stamp, unsalted_md5) = unsalted.split_once('.').expect("stamp.md5");
        assert_eq!(unsalted_md5, md5_hex(unsalted_stamp.as_bytes()));

        let salted = generate_x_client_build_with_salt(ts, cert, salt);
        let (stamp, md5) = salted.split_once('.').expect("stamp.md5");
        assert_eq!(stamp, "1700000000456000456");
        assert_eq!(
            md5,
            md5_hex(format!("{cert}{salt}{stamp}").as_bytes())
        );
        assert_ne!(md5, unsalted_md5);

        let pkg = "com.example.app";
        let dev = "0123456789abcdef0123456789abcdef";
        let expected_gslb = sha256_hex(format!("{pkg}{}", sha256_hex(dev.as_bytes())).as_bytes());
        assert_eq!(generate_gslb_sign(pkg, dev), expected_gslb);
        assert_eq!(expected_gslb.len(), 64);
    }

    #[test]
    fn collects_nested_search_groups_posters_and_applies_cookie_referer_rules() {
        let search_payload = json!({
            "data": {
                "results": [
                    { "subjects": [] },
                    {
                        "subjects": [
                            {
                                "subjectId": "11",
                                "title": "First Hit",
                                "poster": { "url": "//img.example.com/first.jpg" },
                                "episodeCount": 8
                            },
                            {
                                "subject": {
                                    "id": "22",
                                    "subjectName": "Wrapped Hit",
                                    "banner": { "image": { "url": "https://img.example.com/wrapped.jpg" } }
                                }
                            }
                        ]
                    }
                ]
            }
        });
        let found = parse_search_json(&search_payload);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].poster, "https://img.example.com/first.jpg");
        assert_eq!(found[0].media_type, "tv");
        assert_eq!(found[1].title, "Wrapped Hit");
        assert_eq!(found[1].poster, "https://img.example.com/wrapped.jpg");

        // Cookie formatting and signed URL suppression
        assert_eq!(
            format_stream_cookie("rawtok123", "https://cdn.example.com/v.mp4").as_deref(),
            Some("signCookie=rawtok123")
        );
        assert_eq!(
            format_stream_cookie("CloudFront-Policy=abc; Signature=xyz;", "https://cdn.example.com/v.mpd").as_deref(),
            Some("CloudFront-Policy=abc; Signature=xyz")
        );
        assert_eq!(
            format_stream_cookie("rawtok123", "https://cdn.example.com/v.mp4?sign=deadbeef"),
            None
        );

        // Referer sent only on .mpd (DASH) and .m3u8 (HLS) manifest URLs
        assert_eq!(
            resolve_stream_referer("https://ref.example/", "https://cdn.example.com/v.mp4?sign=deadbeef"),
            None
        );
        assert_eq!(
            resolve_stream_referer("https://ref.example/", "https://cdn.example.com/v.mp4"),
            None
        );
        assert_eq!(
            resolve_stream_referer("https://ref.example/", "https://cdn.example.com/v.m3u8?sign=deadbeef").as_deref(),
            Some("https://ref.example/")
        );
        assert_eq!(
            resolve_stream_referer("https://ref.example/", "https://cdn.example.com/v.mpd").as_deref(),
            Some("https://ref.example/")
        );

        // Top-level data.signCookie and inline subTitleList propagation
        let play_payload = json!({
            "data": {
                "signCookie": "opaque_token",
                "streams": [
                    { "id": "s1", "url": "https://cdn.example.com/movie.mp4", "resolutions": "1080" },
                    { "id": "s2", "url": "https://cdn.example.com/signed.mp4?sign=abc123", "resolutions": "720" }
                ],
                "subTitleList": [
                    { "url": "https://cdn.example.com/en.srt", "language": "English", "size": 10000 }
                ]
            }
        });
        let (streams, _) = parse_play_info_with_notices(
            &play_payload,
            "https://ref.example/",
            Some("ExoPlayerLib/2.19.1"),
            None,
            false,
        );
        assert_eq!(streams.len(), 2);
        assert_eq!(
            streams[0].source.headers.get("Cookie").map(String::as_str),
            Some("signCookie=opaque_token")
        );
        assert_eq!(streams[0].source.referer, None);
        assert_eq!(streams[0].source.subtitles.len(), 1);
        assert!(!streams[1].source.headers.contains_key("Cookie"));
        assert_eq!(streams[1].source.referer, None);

        // Query-signed detection covers common CDN signature/token parameter names.
        assert!(url_has_sign_param("https://cdn.example.com/v.mp4?Signature=abc"));
        assert!(url_has_sign_param("https://cdn.example.com/v.mp4?token=xyz"));
        assert!(url_has_sign_param("https://cdn.example.com/v.mp4?auth_key=123"));
        assert!(url_has_sign_param("https://cdn.example.com/v.mp4?sign=abc"));
        assert!(url_has_sign_param("https://cdn.example.com/v.mp4?hdnts=exp=1~hmac=abc"));
        assert!(!url_has_sign_param("https://cdn.example.com/v.mp4?resolution=1080"));

        // Valid non-notice raw_url must NOT be overwritten by urlprefix/CloudFront-Policy cookie.
        let prefix_b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(b"https://dash.example.com/media/9/");
        let prefer_raw = json!({
            "data": {
                "streams": [
                    {
                        "id": "raw1",
                        "url": "https://cdn.example.com/direct-1080.mp4",
                        "resolutions": "1080",
                        "signCookie": format!("urlprefix={prefix_b64}:sig")
                    },
                    {
                        "id": "trap1",
                        "url": "https://macdn.aoneroom.com/other/2026/10/10/notice.mp4",
                        "resolutions": "720",
                        "signCookie": format!("urlprefix={prefix_b64}:sig")
                    }
                ]
            }
        });
        let (pref_entries, _) =
            parse_play_info_with_notices(&prefer_raw, "https://ref.example/", None, None, false);
        assert_eq!(pref_entries.len(), 2);
        assert_eq!(
            pref_entries[0].source.url,
            "https://cdn.example.com/direct-1080.mp4"
        );
        assert_eq!(pref_entries[0].source.referer, None);
        assert_eq!(
            pref_entries[1].source.url,
            "https://dash.example.com/media/9/index.mpd"
        );
        assert_eq!(
            pref_entries[1].source.referer.as_deref(),
            Some("https://ref.example/")
        );
    }

    #[test]
    fn parses_duration_secs_and_includes_duration_labels() {
        assert_eq!(parse_duration_secs(&json!({ "duration": 900 })), 900);
        assert_eq!(parse_duration_secs(&json!({ "duration": "9300" })), 9300);
        assert_eq!(parse_duration_secs(&json!({ "totalTime": 9_300_000 })), 9300);
        assert_eq!(parse_duration_secs(&json!({ "duration": 0 })), 0);
        assert_eq!(parse_duration_secs(&json!({})), 0);

        assert_eq!(format_duration_label(0), None);
        assert_eq!(format_duration_label(45).as_deref(), Some("45s"));
        assert_eq!(format_duration_label(900).as_deref(), Some("15m"));
        assert_eq!(format_duration_label(7200).as_deref(), Some("2h"));
        assert_eq!(format_duration_label(9300).as_deref(), Some("2h 35m"));

        let (play_entries, _) = parse_play_info_with_notices(
            &json!({
                "data": {
                    "streams": [{
                        "id": "p1",
                        "url": "https://cdn.example.com/preview.mpd",
                        "resolutions": "480",
                        "codecName": "hevc",
                        "size": "53477376",
                        "duration": 900
                    }]
                }
            }),
            "https://ref.example/",
            None,
            None,
            false,
        );
        assert_eq!(play_entries.len(), 1);
        assert_eq!(play_entries[0].duration_secs, 900);
        assert!(play_entries[0].source.quality.contains("15m"));
        assert!(play_entries[0].source.quality.contains("DASH"));

        let (res_entries, _) = parse_resource_items_with_referer(
            &json!({
                "data": {
                    "list": [{
                        "resourceId": "r1",
                        "resourceLink": "https://cdn.example.com/full.mp4",
                        "resolution": 480,
                        "size": 1_288_490_188_u64,
                        "duration": 9300,
                        "uploadBy": "MirrorOne"
                    }]
                }
            }),
            0,
            0,
            "https://ref.example/",
            None,
            None,
            false,
        );
        assert_eq!(res_entries.len(), 1);
        assert_eq!(res_entries[0].duration_secs, 9300);
        assert!(res_entries[0].source.quality.contains("2h 35m"));
        assert!(res_entries[0].source.quality.contains("MirrorOne"));
    }
}
