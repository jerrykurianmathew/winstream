use crate::commands::AppState;
use crate::diagnostics::log_warn;
use crate::repo::{sanitize_headers, validate_http_url};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use tauri::State;

const CINEMETA_BASE: &str = "https://v3-cinemeta.strem.io";
const ANISKIP_BASE: &str = "https://api.aniskip.com/v2/skip-times";
const METADATA_CACHE_TTL_MS: i64 = 7 * 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnrichedMetadata {
    pub imdb_id: Option<String>,
    pub rating: Option<String>,
    pub runtime: Option<String>,
    pub backdrop_url: Option<String>,
    pub description: Option<String>,
    pub year: Option<i32>,
    #[serde(default)]
    pub genres: Vec<String>,
    #[serde(default)]
    pub country: Option<String>,
    #[serde(default)]
    pub is_anime: bool,
    #[serde(default)]
    pub cast: Vec<String>,
    #[serde(default)]
    pub directors: Vec<String>,
    pub trailer_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SkipInterval {
    pub kind: String,
    pub label: String,
    pub start_secs: f64,
    pub end_secs: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamHealthProbeInput {
    pub url: String,
    #[serde(default)]
    pub headers: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamHealthProbeResult {
    pub url: String,
    pub alive: bool,
    pub status_code: Option<u16>,
    pub latency_ms: u64,
    pub error: Option<String>,
}

fn shared_client() -> Result<&'static Client, String> {
    static CLIENT: OnceLock<Result<Client, String>> = OnceLock::new();
    match CLIENT.get_or_init(|| {
        let redirect_policy = reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 {
                return attempt.error("Too many redirects");
            }
            if let Err(msg) =
                crate::repo::validate_public_http_url(attempt.url().as_str(), "redirect url")
            {
                return attempt.error(msg);
            }
            attempt.follow()
        });
        Client::builder()
            .timeout(Duration::from_secs(8))
            .redirect(redirect_policy)
            .dns_resolver(crate::providers::native::SsrfSafeDnsResolver::public_only())
            .user_agent(concat!("WinStream/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| format!("Failed to initialize enrichment HTTP client: {e}"))
    }) {
        Ok(c) => Ok(c),
        Err(e) => Err(e.clone()),
    }
}

fn probe_client() -> Result<&'static Client, String> {
    static CLIENT: OnceLock<Result<Client, String>> = OnceLock::new();
    match CLIENT.get_or_init(|| {
        let redirect_policy = reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 {
                return attempt.error("Too many redirects");
            }
            if let Err(msg) =
                crate::repo::validate_public_http_url(attempt.url().as_str(), "redirect url")
            {
                return attempt.error(msg);
            }
            attempt.follow()
        });
        Client::builder()
            .timeout(Duration::from_secs(5))
            .redirect(redirect_policy)
            .dns_resolver(crate::providers::native::SsrfSafeDnsResolver::public_only())
            .build()
            .map_err(|e| format!("Failed to initialize probe HTTP client: {e}"))
    }) {
        Ok(c) => Ok(c),
        Err(e) => Err(e.clone()),
    }
}

fn normalize_title_for_match(raw: &str) -> String {
    let mut cleaned = raw.trim().to_ascii_lowercase();
    for marker in ['[', '('] {
        if let Some(idx) = cleaned.find(marker) {
            if idx >= 3 {
                cleaned = cleaned[..idx].trim().to_string();
            }
        }
    }
    cleaned
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || c.is_whitespace())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn extract_year_from_release(raw: Option<&str>) -> Option<i32> {
    let s = raw?;
    let mut digits = String::new();
    for ch in s.chars() {
        if ch.is_ascii_digit() {
            digits.push(ch);
            if digits.len() == 4 {
                if let Ok(y) = digits.parse::<i32>() {
                    if (1900..=2100).contains(&y) {
                        return Some(y);
                    }
                }
                digits.remove(0);
            }
        } else {
            digits.clear();
        }
    }
    None
}

fn extract_string_vec(val: Option<&Value>, limit: usize) -> Vec<String> {
    val.and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .take(limit)
                .collect()
        })
        .unwrap_or_default()
}

fn parse_cinemeta_detail(meta: &Value, imdb_id: String) -> EnrichedMetadata {
    let rating = meta
        .get("imdbRating")
        .and_then(|v| match v {
            Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        });
    let runtime = meta
        .get("runtime")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let backdrop_url = meta
        .get("background")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_string())
        .filter(|s| s.starts_with("http://") || s.starts_with("https://"));
    let description = meta
        .get("description")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let year = meta
        .get("year")
        .and_then(|v| match v {
            Value::Number(n) => n.as_i64().map(|y| y as i32),
            Value::String(s) => extract_year_from_release(Some(s)),
            _ => None,
        })
        .or_else(|| extract_year_from_release(meta.get("releaseInfo").and_then(Value::as_str)));
    let genres = extract_string_vec(meta.get("genres").or_else(|| meta.get("genre")), 6);
    let country = meta
        .get("country")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let is_anime = is_japanese_animation(&genres, country.as_deref());
    let cast = extract_string_vec(meta.get("cast"), 8);
    let directors = extract_string_vec(meta.get("director"), 4);

    let trailer_url = meta
        .get("trailers")
        .and_then(Value::as_array)
        .and_then(|arr| {
            arr.iter().find_map(|item| {
                let source = item.get("source").and_then(Value::as_str)?.trim();
                if !source.is_empty()
                    && source
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
                {
                    Some(format!("https://www.youtube.com/watch?v={source}"))
                } else {
                    None
                }
            })
        });

    EnrichedMetadata {
        imdb_id: Some(imdb_id),
        rating,
        runtime,
        backdrop_url,
        description,
        year,
        genres,
        country,
        is_anime,
        cast,
        directors,
        trailer_url,
    }
}

pub fn is_japanese_animation(genres: &[String], country: Option<&str>) -> bool {
    let has_anime_tag = genres
        .iter()
        .any(|g| g.to_ascii_lowercase().contains("anime"));
    if has_anime_tag {
        return true;
    }
    let has_animation = genres
        .iter()
        .any(|g| g.to_ascii_lowercase().contains("animation"));
    let from_japan = country.is_some_and(|c| c.to_ascii_lowercase().contains("japan"));
    has_animation && from_japan
}

pub fn parse_aniskip_response(body: &Value) -> Vec<SkipInterval> {
    let Some(results) = body.get("results").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut intervals = Vec::new();
    for entry in results {
        let Some(skip_type) = entry.get("skipType").and_then(Value::as_str) else {
            continue;
        };
        let Some(interval) = entry.get("interval") else {
            continue;
        };
        let Some(start) = interval.get("startTime").and_then(Value::as_f64) else {
            continue;
        };
        let Some(end) = interval.get("endTime").and_then(Value::as_f64) else {
            continue;
        };
        if !(start.is_finite() && end.is_finite() && end > start + 2.0) {
            continue;
        }
        let label = match skip_type {
            "op" => "Skip Intro",
            "ed" => "Skip Outro",
            "recap" => "Skip Recap",
            "mixed-op" => "Skip Intro",
            "mixed-ed" => "Skip Outro",
            _ => continue,
        };
        intervals.push(SkipInterval {
            kind: skip_type.to_string(),
            label: label.to_string(),
            start_secs: start,
            end_secs: end,
        });
    }
    intervals.sort_by(|a, b| a.start_secs.total_cmp(&b.start_secs));
    intervals
}

pub async fn resolve_metadata_for_title(
    db: &crate::storage::Database,
    title: &str,
    year: Option<i32>,
    media_type: &str,
) -> Option<EnrichedMetadata> {
    let norm_title = normalize_title_for_match(title);
    if norm_title.len() < 2 {
        return None;
    }
    let stremio_type = match media_type.to_ascii_lowercase().as_str() {
        "tv" | "series" | "anime" => "series",
        _ => "movie",
    };
    let cache_key = format!("meta:{stremio_type}:{norm_title}:{}", year.unwrap_or(0));
    let now_ms = chrono::Utc::now().timestamp_millis();

    if let Ok(Some((cached_json, updated_at))) = db.get_external_cache(&cache_key) {
        if now_ms - updated_at < METADATA_CACHE_TTL_MS {
            if cached_json == "null" {
                return None;
            }
            if let Ok(parsed) = serde_json::from_str::<EnrichedMetadata>(&cached_json) {
                return Some(parsed);
            }
        }
    }

    // Also match any cached entry for the same title+type when year wasn't provided
    if year.is_none() {
        let prefix = format!("meta:{stremio_type}:{norm_title}:");
        if let Ok(Some(cached_json)) = db.find_external_cache_by_prefix(&prefix) {
            if cached_json != "null" {
                if let Ok(parsed) = serde_json::from_str::<EnrichedMetadata>(&cached_json) {
                    return Some(parsed);
                }
            }
        }
    }

    let client = shared_client().ok()?;
    let encoded: String = url::form_urlencoded::byte_serialize(norm_title.as_bytes()).collect();
    let search_url = format!("{CINEMETA_BASE}/catalog/{stremio_type}/top/search={encoded}.json");

    let search_json = match client.get(&search_url).send().await {
        Ok(resp) if resp.status().is_success() => resp.json::<Value>().await.ok(),
        Ok(_) => None,
        Err(err) => {
            log_warn("enrichment", format!("Cinemeta search failed for '{title}': {err}"));
            return None;
        }
    };

    let Some(metas) = search_json
        .as_ref()
        .and_then(|v| v.get("metas"))
        .and_then(Value::as_array)
    else {
        let _ = db.set_external_cache(&cache_key, "null", now_ms);
        return None;
    };

    let chosen = metas
        .iter()
        .filter_map(|m| {
            let id = m.get("id").and_then(Value::as_str)?;
            if !id.starts_with("tt") {
                return None;
            }
            let name = m.get("name").and_then(Value::as_str).unwrap_or("");
            let norm_name = normalize_title_for_match(name);
            let m_year = m
                .get("year")
                .and_then(|v| v.as_i64().map(|y| y as i32))
                .or_else(|| extract_year_from_release(m.get("releaseInfo").and_then(Value::as_str)));

            let mut score = 0i32;
            if norm_name == norm_title {
                score += 100;
            } else if norm_name.starts_with(&norm_title) || norm_title.starts_with(&norm_name) {
                score += 60;
            } else if norm_name.contains(&norm_title) {
                score += 30;
            } else {
                return None;
            }
            if let (Some(want), Some(got)) = (year, m_year) {
                if want == got {
                    score += 40;
                } else if (want - got).abs() == 1 {
                    score += 15;
                }
            }
            Some((score, id.to_string(), m))
        })
        .max_by_key(|(score, _, _)| *score);

    let Some((_, imdb_id, fallback_meta)) = chosen else {
        let _ = db.set_external_cache(&cache_key, "null", now_ms);
        return None;
    };

    let detail_url = format!("{CINEMETA_BASE}/meta/{stremio_type}/{imdb_id}.json");
    let detail = match client.get(&detail_url).send().await {
        Ok(resp) if resp.status().is_success() => resp
            .json::<Value>()
            .await
            .ok()
            .and_then(|v| v.get("meta").cloned())
            .map(|m| parse_cinemeta_detail(&m, imdb_id.clone()))
            .unwrap_or_else(|| parse_cinemeta_detail(fallback_meta, imdb_id.clone())),
        _ => parse_cinemeta_detail(fallback_meta, imdb_id),
    };

    if detail.country.is_some() || detail.is_anime {
        if let Some(ref tt) = detail.imdb_id {
            let _ = db.update_anime_flag_by_imdb(tt, detail.is_anime);
        }
    }
    if let Ok(raw) = serde_json::to_string(&detail) {
        let _ = db.set_external_cache(&cache_key, &raw, now_ms);
    }
    Some(detail)
}

#[tauri::command]
pub async fn enrich_title_metadata(
    state: State<'_, AppState>,
    title: String,
    year: Option<i32>,
    media_type: String,
) -> Result<Option<EnrichedMetadata>, String> {
    Ok(resolve_metadata_for_title(&state.db, &title, year, &media_type).await)
}

#[tauri::command]
pub async fn fetch_skip_times(
    mal_id: u64,
    episode_number: u32,
    duration_secs: Option<f64>,
) -> Result<Vec<SkipInterval>, String> {
    if mal_id == 0 || episode_number == 0 {
        return Ok(Vec::new());
    }
    let client = shared_client()?;
    let mut url = format!(
        "{ANISKIP_BASE}/{mal_id}/{episode_number}?types=op&types=ed&types=recap&types=mixed-op&types=mixed-ed"
    );
    if let Some(dur) = duration_secs.filter(|d| d.is_finite() && *d > 10.0) {
        url.push_str(&format!("&episodeLength={dur:.1}"));
    }
    let resp = match client.get(&url).send().await {
        Ok(r) => r,
        Err(_) => return Ok(Vec::new()),
    };
    if !resp.status().is_success() {
        return Ok(Vec::new());
    }
    let body: Value = match resp.json().await {
        Ok(v) => v,
        Err(_) => return Ok(Vec::new()),
    };
    Ok(parse_aniskip_response(&body))
}

#[tauri::command]
pub async fn probe_stream_health(
    items: Vec<StreamHealthProbeInput>,
) -> Result<Vec<StreamHealthProbeResult>, String> {
    let client = probe_client()?;
    let limited = items.into_iter().take(12).collect::<Vec<_>>();
    let mut handles = Vec::with_capacity(limited.len());

    for item in limited {
        let client_clone = client.clone();
        handles.push(tokio::spawn(async move {
            let valid_url = match validate_http_url(&item.url, "probeUrl") {
                Ok(u) => u,
                Err(reason) => {
                    return StreamHealthProbeResult {
                        url: item.url,
                        alive: false,
                        status_code: None,
                        latency_ms: 0,
                        error: Some(reason),
                    };
                }
            };

            let mut header_map = HeaderMap::new();
            if let Ok(clean) = sanitize_headers(&item.headers) {
                for (k, v) in clean {
                    if let (Ok(name), Ok(val)) = (
                        HeaderName::from_bytes(k.as_bytes()),
                        HeaderValue::from_str(&v),
                    ) {
                        header_map.insert(name, val);
                    }
                }
            }

            let started = Instant::now();
            let head_res = client_clone
                .head(&valid_url)
                .headers(header_map.clone())
                .send()
                .await;

            let resp_res = match head_res {
                Ok(resp)
                    if matches!(resp.status().as_u16(), 403 | 405 | 501) =>
                {
                    client_clone
                        .get(&valid_url)
                        .headers(header_map)
                        .header("Range", "bytes=0-0")
                        .send()
                        .await
                }
                other => other,
            };

            let latency_ms = started.elapsed().as_millis() as u64;
            match resp_res {
                Ok(resp) => {
                    let code = resp.status().as_u16();
                    let alive = (200..400).contains(&code);
                    StreamHealthProbeResult {
                        url: item.url,
                        alive,
                        status_code: Some(code),
                        latency_ms,
                        error: if alive {
                            None
                        } else {
                            Some(format!("HTTP {code}"))
                        },
                    }
                }
                Err(err) => StreamHealthProbeResult {
                    url: item.url,
                    alive: false,
                    status_code: None,
                    latency_ms,
                    error: Some(err.to_string()),
                },
            }
        }));
    }

    let mut out = Vec::with_capacity(handles.len());
    for h in handles {
        if let Ok(res) = h.await {
            out.push(res);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_aniskip_intervals_sorted() {
        let json = serde_json::json!({
            "found": true,
            "results": [
                { "skipType": "ed", "interval": { "startTime": 1300.0, "endTime": 1390.0 } },
                { "skipType": "op", "interval": { "startTime": 85.5, "endTime": 175.5 } },
                { "skipType": "op", "interval": { "startTime": 50.0, "endTime": 50.5 } }
            ]
        });
        let parsed = parse_aniskip_response(&json);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].kind, "op");
        assert_eq!(parsed[0].label, "Skip Intro");
        assert_eq!(parsed[1].kind, "ed");
        assert_eq!(parsed[1].label, "Skip Outro");
    }

    #[test]
    fn normalizes_titles_for_cinemeta_matching() {
        assert_eq!(
            normalize_title_for_match("One Piece [Hindi]"),
            "one piece"
        );
        assert_eq!(
            normalize_title_for_match("Interstellar (2014)"),
            "interstellar"
        );
    }

    #[test]
    fn distinguishes_japanese_animation_from_western_animation() {
        assert!(is_japanese_animation(
            &["Animation".to_string(), "Action".to_string()],
            Some("Japan")
        ));
        assert!(is_japanese_animation(&["Anime".to_string()], None));
        assert!(!is_japanese_animation(
            &["Animation".to_string(), "Comedy".to_string()],
            Some("United States")
        ));
        assert!(!is_japanese_animation(&["Drama".to_string()], Some("Japan")));
    }
}
