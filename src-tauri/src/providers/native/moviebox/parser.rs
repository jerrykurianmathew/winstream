use crate::providers::configurable::{
    build_canonical_v2_payload, compute_signature_with_key_bytes,
};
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

pub fn generate_x_client_token(timestamp_ms: u64) -> String {
    let ts_str = timestamp_ms.to_string();
    let reversed: String = ts_str.chars().rev().collect();
    format!("{ts_str},{}", md5_hex(reversed.as_bytes()))
}

/// Builds the canonical v2 signing string by delegating directly to
/// `configurable::build_canonical_v2_payload` so both `json_rest` and native
/// `moviebox` providers share one exact signing implementation.
pub fn build_canonical_string(
    method: &str,
    accept: Option<&str>,
    content_type: Option<&str>,
    url: &str,
    body: Option<&str>,
    timestamp_ms: u64,
) -> String {
    let (path, query) = match Url::parse(url) {
        Ok(parsed) => (
            parsed.path().to_string(),
            parsed.query().unwrap_or("").to_string(),
        ),
        Err(_) => match url.split_once('?') {
            Some((p, q)) => (p.to_string(), q.to_string()),
            None => (url.to_string(), String::new()),
        },
    };
    build_canonical_v2_payload(
        method,
        accept.unwrap_or(""),
        content_type.unwrap_or(""),
        body.unwrap_or(""),
        &timestamp_ms.to_string(),
        SIGNATURE_BODY_MAX_BYTES,
        &path,
        &query,
    )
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
        || lower.contains("b164fbfb4347792950bdfbfb563d39d9")
        || lower.contains("/notice.mp4")
        || (lower.contains("macdn.aoneroom.com") && lower.contains("/other/"))
}

pub fn placeholder_stream_count(payload: &Value) -> usize {
    payload
        .get("data")
        .unwrap_or(payload)
        .get("streams")
        .and_then(Value::as_array)
        .map_or(0, |arr| {
            arr.iter()
                .filter_map(|s| s.get("url").and_then(Value::as_str))
                .filter(|u| is_deprecation_notice_url(u))
                .count()
        })
}

pub fn parse_search_json(payload: &Value) -> Vec<ProviderMediaItem> {
    let subjects = payload
        .get("data")
        .and_then(|d| d.get("results"))
        .or_else(|| payload.get("results"))
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|first| first.get("subjects"))
        .and_then(Value::as_array)
        .or_else(|| {
            payload
                .get("data")
                .and_then(|d| d.get("list"))
                .or_else(|| payload.get("list"))
                .and_then(Value::as_array)
        });

    let Some(slice) = subjects else {
        return Vec::new();
    };

    slice
        .iter()
        .filter_map(|s| {
            let id = s.get("subjectId").or_else(|| s.get("id")).and_then(value_id_str)?;
            let title = s
                .get("title")
                .or_else(|| s.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("Unknown")
                .to_string();
            let stype = s
                .get("subjectType")
                .or_else(|| s.get("stype"))
                .and_then(num_i64)
                .unwrap_or(1);
            let year = s
                .get("releaseDate")
                .or_else(|| s.get("year"))
                .or_else(|| s.get("releaseInfo"))
                .and_then(Value::as_str)
                .and_then(extract_4digit_year)
                .or_else(|| s.get("year").and_then(num_i64).map(|y| y as i32));
            let poster = s
                .get("cover")
                .and_then(|c| c.get("url"))
                .or_else(|| s.get("coverUrl"))
                .or_else(|| s.get("poster"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let genres = s
                .get("genre")
                .or_else(|| s.get("genres"))
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(ToString::to_string)
                        .collect()
                })
                .unwrap_or_default();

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
        })
        .collect()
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
    let poster = subject
        .get("cover")
        .and_then(|c| c.get("url"))
        .or_else(|| subject.get("coverUrl"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let description = subject
        .get("description")
        .or_else(|| subject.get("intro"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();

    let mut episodes = Vec::new();
    if let Some(seasons_arr) = subject
        .get("seasons")
        .and_then(|s| s.get("seasons").or(Some(s)))
        .and_then(Value::as_array)
    {
        for s in seasons_arr.iter().take(100) {
            let Some(se_num) = s
                .get("se")
                .and_then(num_i64)
                .and_then(|n| u32::try_from(n).ok())
            else {
                continue;
            };
            if let Some(eps) = s.get("episodeNumbers").and_then(Value::as_array) {
                let mut seen = HashSet::new();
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
    let Some(caps) = payload
        .get("extCaptions")
        .or_else(|| payload.get("data").and_then(|d| d.get("extCaptions")))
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

#[derive(Debug, Clone)]
pub struct ParsedStreamEntry {
    pub source: ProviderStreamSource,
    pub resource_id: Option<String>,
    pub resolution: u32,
    pub size_bytes: u64,
}

pub fn parse_play_info_json(
    payload: &Value,
    referer: &str,
    user_agent: Option<&str>,
    allow_private: bool,
) -> Vec<ParsedStreamEntry> {
    let data = payload.get("data").unwrap_or(payload);
    let Some(streams) = data.get("streams").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for stream in streams {
        let sign_cookie = stream
            .get("signCookie")
            .and_then(Value::as_str)
            .unwrap_or("");
        let raw_url = stream.get("url").and_then(Value::as_str).unwrap_or("");
        let playable_url = resolve_dash_manifest_from_cookie(sign_cookie, allow_private).or_else(
            || {
                if !is_deprecation_notice_url(raw_url)
                    && is_public_https_or_http_url(raw_url, false, allow_private)
                {
                    Some(raw_url.to_string())
                } else {
                    None
                }
            },
        );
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
        if !sign_cookie.trim().is_empty() {
            let clean_cookie = sign_cookie
                .trim_end_matches(';')
                .split(';')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("; ");
            if !clean_cookie.is_empty() {
                headers.insert("Cookie".to_string(), clean_cookie);
            }
        }

        out.push(ParsedStreamEntry {
            source: ProviderStreamSource {
                url,
                quality,
                referer: (!referer.trim().is_empty()).then(|| referer.to_string()),
                user_agent: user_agent.filter(|s| !s.trim().is_empty()).map(ToString::to_string),
                headers,
                subtitles: Vec::new(),
            },
            resource_id: stream.get("id").and_then(value_id_str),
            resolution,
            size_bytes,
        });
    }
    out
}

pub fn parse_resource_items_json(
    payload: &Value,
    target_season: u32,
    target_episode: u32,
    user_agent: Option<&str>,
    allow_private: bool,
) -> (Vec<ParsedStreamEntry>, Vec<(String, String)>) {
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
        let se = item.get("se").and_then(num_i64).and_then(|n| u32::try_from(n).ok());
        let ep = item.get("ep").and_then(num_i64).and_then(|n| u32::try_from(n).ok());
        if (target_season > 0 || target_episode > 0)
            && (se.is_some_and(|s| s != target_season) || ep.is_some_and(|e| e != target_episode))
        {
            continue;
        }
        let resource_id = item
            .get("resourceId")
            .or_else(|| item.get("id"))
            .and_then(value_id_str);
        let raw_url = item
            .get("resourceLink")
            .or_else(|| item.get("url"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if raw_url.is_empty() {
            continue;
        }
        if is_deprecation_notice_url(raw_url) {
            if let Some(rid) = resource_id {
                recoverable_notices.push((rid, raw_url.to_string()));
            }
            continue;
        }
        if !is_public_https_or_http_url(raw_url, false, allow_private) {
            continue;
        }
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
        parts.push(uploader.to_string());

        entries.push(ParsedStreamEntry {
            source: ProviderStreamSource {
                url: raw_url.to_string(),
                quality: parts.join(" · "),
                referer: None,
                user_agent: user_agent.filter(|s| !s.trim().is_empty()).map(ToString::to_string),
                headers: HashMap::new(),
                subtitles: Vec::new(),
            },
            resource_id,
            resolution,
            size_bytes,
        });
    }

    (entries, recoverable_notices)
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

        // Exact parity with configurable::build_canonical_v2_payload (including raw percent-encoded query)
        let url = "https://api.example.com/search?z=a%20b&a=1";
        let via_moviebox = build_canonical_string(
            "POST",
            Some("application/json"),
            Some("application/json"),
            url,
            Some(r#"{"q":"hi"}"#),
            1_700_000_000_000,
        );
        let via_configurable = build_canonical_v2_payload(
            "POST",
            "application/json",
            "application/json",
            r#"{"q":"hi"}"#,
            "1700000000000",
            SIGNATURE_BODY_MAX_BYTES,
            "/search",
            "z=a%20b&a=1",
        );
        assert_eq!(via_moviebox, via_configurable);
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
}
