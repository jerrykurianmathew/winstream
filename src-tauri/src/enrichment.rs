use crate::commands::AppState;
use crate::diagnostics::{log_warn, redact_secrets};
use crate::models::{
    AspectRatio, EpisodeDetail, ExternalIds, MediaCategory, MediaItem, QualityBadge, SeasonDetail,
    StreamType, SubtitleTrack,
};
use crate::repo::{sanitize_headers, validate_http_url};
use crate::secrets::{SecretStore, TMDB_API_KEY_SECRET};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tauri::State;

const CINEMETA_BASE: &str = "https://v3-cinemeta.strem.io";
const TMDB_API_BASE: &str = "https://api.themoviedb.org/3";
const TMDB_IMG_POSTER: &str = "https://image.tmdb.org/t/p/w500";
const TMDB_IMG_BACKDROP: &str = "https://image.tmdb.org/t/p/w1280";
const TMDB_ENV_VAR: &str = "WINSTREAM_TMDB_API_KEY";
const ANISKIP_BASE: &str = "https://api.aniskip.com/v2/skip-times";
const THEINTRODB_V2_MEDIA: &str = "https://api.theintrodb.org/v2/media";
const JIKAN_ANIME_SEARCH: &str = "https://api.jikan.moe/v4/anime";
const OPENSUBTITLES_V3_BASE: &str = "https://opensubtitles-v3.strem.io/subtitles";
const METADATA_CACHE_TTL_MS: i64 = 7 * 24 * 60 * 60 * 1000;
const TMDB_CACHE_TTL_MS: i64 = 30 * 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TmdbConfigStatus {
    pub configured: bool,
    pub source: String,
    pub auth_kind: String,
    pub masked_key: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TmdbTestResult {
    pub ok: bool,
    pub latency_ms: u64,
    pub message: String,
}

#[derive(Debug, Clone, Default)]
pub struct TmdbFullDetail {
    pub enriched: EnrichedMetadata,
    pub poster_url: Option<String>,
    pub seasons: Vec<SeasonDetail>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnrichedMetadata {
    pub imdb_id: Option<String>,
    #[serde(default)]
    pub tmdb_id: Option<u64>,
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
    let tmdb_id = meta
        .get("moviedb_id")
        .or_else(|| meta.get("tmdb_id"))
        .and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_i64().filter(|&n| n > 0).map(|n| n as u64))
                .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
        })
        .filter(|&n| n > 0);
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
        tmdb_id,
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

fn value_ms_to_secs(val: Option<&Value>) -> Option<f64> {
    let v = val?;
    if v.is_null() {
        return None;
    }
    let ms = v
        .as_f64()
        .or_else(|| v.as_u64().map(|n| n as f64))
        .or_else(|| v.as_i64().filter(|&n| n >= 0).map(|n| n as f64))?;
    if ms.is_finite() && ms >= 0.0 {
        Some(ms / 1000.0)
    } else {
        None
    }
}

pub fn parse_theintrodb_response(body: &Value, duration_secs: Option<f64>) -> Vec<SkipInterval> {
    let mut out = Vec::new();
    let sections = [
        ("recap", "recap", "Skip Recap", false),
        ("intro", "op", "Skip Intro", false),
        ("credits", "ed", "Skip Credits", true),
        ("outro", "ed", "Skip Outro", true),
    ];

    let valid_dur = duration_secs.filter(|d| d.is_finite() && *d > 15.0);

    for (json_key, kind, label, allow_open_end) in sections {
        let Some(arr) = body.get(json_key).and_then(Value::as_array) else {
            continue;
        };
        for item in arr {
            let start_opt = value_ms_to_secs(item.get("start_ms"))
                .or_else(|| (!allow_open_end).then_some(0.0));
            let Some(start) = start_opt else {
                continue;
            };
            let end_opt = value_ms_to_secs(item.get("end_ms")).or_else(|| {
                if allow_open_end {
                    Some(valid_dur.filter(|&d| d > start + 3.0).unwrap_or(start + 180.0))
                } else {
                    None
                }
            });
            let Some(end) = end_opt else {
                continue;
            };
            if !(start.is_finite() && end.is_finite() && end > start + 2.5) {
                continue;
            }
            out.push(SkipInterval {
                kind: kind.to_string(),
                label: label.to_string(),
                start_secs: (start * 10.0).round() / 10.0,
                end_secs: (end * 10.0).round() / 10.0,
            });
        }
    }

    merge_skip_intervals(out)
}

pub fn merge_skip_intervals(mut intervals: Vec<SkipInterval>) -> Vec<SkipInterval> {
    intervals.sort_by(|a, b| a.start_secs.total_cmp(&b.start_secs));
    let mut deduped: Vec<SkipInterval> = Vec::with_capacity(intervals.len());
    for candidate in intervals {
        let overlaps_existing = deduped.iter().any(|existing| {
            let overlap_start = existing.start_secs.max(candidate.start_secs);
            let overlap_end = existing.end_secs.min(candidate.end_secs);
            overlap_end > overlap_start + 2.0
        });
        if !overlaps_existing {
            deduped.push(candidate);
        }
    }
    deduped
}

fn map_opensubtitles_lang(raw: &str) -> (&'static str, String) {
    let lower = raw.trim().to_ascii_lowercase();
    match lower.as_str() {
        "eng" | "en" => ("en", "English".to_string()),
        "hin" | "hi" => ("hi", "Hindi".to_string()),
        "tam" | "ta" => ("ta", "Tamil".to_string()),
        "tel" | "te" => ("te", "Telugu".to_string()),
        "mal" | "ml" => ("ml", "Malayalam".to_string()),
        "kan" | "kn" => ("kn", "Kannada".to_string()),
        "ben" | "bn" => ("bn", "Bengali".to_string()),
        "mar" | "mr" => ("mr", "Marathi".to_string()),
        "spa" | "spn" | "es" => ("es", "Spanish".to_string()),
        "fre" | "fra" | "fr" => ("fr", "French".to_string()),
        "ger" | "deu" | "de" => ("de", "German".to_string()),
        "ita" | "it" => ("it", "Italian".to_string()),
        "por" | "pob" | "pt" | "pt-br" => ("pt", "Portuguese".to_string()),
        "rus" | "ru" => ("ru", "Russian".to_string()),
        "jpn" | "ja" => ("ja", "Japanese".to_string()),
        "kor" | "ko" => ("ko", "Korean".to_string()),
        "chi" | "zho" | "zht" | "zh" => ("zh", "Chinese".to_string()),
        "ara" | "ar" => ("ar", "Arabic".to_string()),
        "tur" | "tr" => ("tr", "Turkish".to_string()),
        "ind" | "id" => ("id", "Indonesian".to_string()),
        "may" | "msa" | "ms" => ("ms", "Malay".to_string()),
        "vie" | "vi" => ("vi", "Vietnamese".to_string()),
        "tha" | "th" => ("th", "Thai".to_string()),
        "dut" | "nld" | "nl" => ("nl", "Dutch".to_string()),
        "pol" | "pl" => ("pl", "Polish".to_string()),
        _ => ("", raw.trim().to_uppercase()),
    }
}

pub fn parse_opensubtitles_response(
    body: &Value,
    preferred_lang: Option<&str>,
) -> Vec<SubtitleTrack> {
    let Some(arr) = body.get("subtitles").and_then(Value::as_array) else {
        return Vec::new();
    };
    let pref = preferred_lang
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            let (iso, _) = map_opensubtitles_lang(s);
            if iso.is_empty() {
                s.to_ascii_lowercase()
            } else {
                iso.to_string()
            }
        })
        .unwrap_or_else(|| "en".to_string());

    let mut per_lang_counts: HashMap<String, usize> = HashMap::new();
    let mut seen_urls: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut candidates: Vec<(i32, String, usize, SubtitleTrack)> = Vec::new();

    for entry in arr {
        let Some(raw_url) = entry.get("url").and_then(Value::as_str) else {
            continue;
        };
        let Ok(clean_url) = validate_http_url(raw_url, "subtitleUrl") else {
            continue;
        };
        if !seen_urls.insert(clean_url.clone()) {
            continue;
        }
        let raw_lang = entry
            .get("lang")
            .and_then(Value::as_str)
            .unwrap_or("eng")
            .trim();
        if raw_lang.is_empty() {
            continue;
        }
        let (iso, display_name) = map_opensubtitles_lang(raw_lang);
        let lang_code = if iso.is_empty() {
            raw_lang.to_ascii_lowercase()
        } else {
            iso.to_string()
        };
        let count = per_lang_counts.entry(lang_code.clone()).or_insert(0);
        if *count >= 3 {
            continue;
        }
        *count += 1;
        let variant_num = *count;
        let label = if variant_num == 1 {
            format!("{display_name} (Online)")
        } else {
            format!("{display_name} #{variant_num} (Online)")
        };
        let priority = if lang_code == pref {
            0
        } else if lang_code == "en" {
            1
        } else {
            2
        };
        candidates.push((
            priority,
            display_name,
            variant_num,
            SubtitleTrack {
                label,
                lang: Some(lang_code),
                url: clean_url,
            },
        ));
    }

    candidates.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.cmp(&b.2))
    });
    candidates
        .into_iter()
        .take(36)
        .map(|(_, _, _, track)| track)
        .collect()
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

pub fn normalize_cinemeta_type(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "tv" | "series" | "anime" | "show" => "series",
        _ => "movie",
    }
}

pub fn cache_tmdb_id(
    db: &crate::storage::Database,
    stremio_type: &str,
    imdb_id: &str,
    tmdb_id: u64,
) {
    let tt = imdb_id.trim();
    if !tt.starts_with("tt") || tmdb_id == 0 {
        return;
    }
    let key = format!("tmdb:{}:{tt}", normalize_cinemeta_type(stremio_type));
    let now_ms = chrono::Utc::now().timestamp_millis();
    let _ = db.set_external_cache(&key, &tmdb_id.to_string(), now_ms);
}

fn parse_tmdb_from_item_id(raw: &str) -> Option<u64> {
    let trimmed = raw.trim();
    if trimmed.len() <= 5 || !trimmed[..5].eq_ignore_ascii_case("tmdb:") {
        return None;
    }
    trimmed[5..]
        .split(':')
        .next()?
        .trim()
        .parse::<u64>()
        .ok()
        .filter(|&n| n > 0)
}

pub fn validate_tmdb_credential(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("TMDB API key cannot be empty".to_string());
    }
    if trimmed.len() < 16 || trimmed.len() > 1024 {
        return Err("TMDB credential length looks invalid (expected 16–1024 chars)".to_string());
    }
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("TMDB credential must not contain spaces or control characters".to_string());
    }
    Ok(trimmed.to_string())
}

pub fn detect_tmdb_auth_kind(cred: &str) -> &'static str {
    if cred.starts_with("eyJ") || cred.len() > 64 || cred.contains('.') {
        "v4_bearer"
    } else {
        "v3_key"
    }
}

pub fn mask_tmdb_credential(cred: &str) -> String {
    let chars: Vec<char> = cred.chars().collect();
    if chars.len() <= 8 {
        return "••••••••".to_string();
    }
    let head: String = chars[..4].iter().collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}••••{tail}")
}

pub fn load_tmdb_credential(secrets: &Arc<dyn SecretStore>) -> (Option<String>, &'static str) {
    if let Ok(Some(val)) = secrets.get_secret(TMDB_API_KEY_SECRET) {
        if let Ok(valid) = validate_tmdb_credential(&val) {
            return (Some(valid), "secretStore");
        }
    }
    if let Ok(env_val) = std::env::var(TMDB_ENV_VAR) {
        if let Ok(valid) = validate_tmdb_credential(&env_val) {
            return (Some(valid), "env");
        }
    }
    (None, "none")
}

async fn tmdb_get_json(
    client: &Client,
    cred: &str,
    path: &str,
    query_pairs: &[(&str, String)],
) -> Result<Value, String> {
    let mut url = url::Url::parse(&format!("{TMDB_API_BASE}{path}"))
        .map_err(|e| format!("Invalid TMDB request URL: {e}"))?;
    {
        let mut qp = url.query_pairs_mut();
        for (k, v) in query_pairs {
            qp.append_pair(k, v);
        }
        if detect_tmdb_auth_kind(cred) == "v3_key" {
            qp.append_pair("api_key", cred);
        }
    }
    let mut req = client.get(url).timeout(Duration::from_secs(6));
    if detect_tmdb_auth_kind(cred) == "v4_bearer" {
        req = req.bearer_auth(cred);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| redact_secrets(&format!("TMDB request failed: {e}")))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("TMDB returned HTTP {}", status.as_u16()));
    }
    resp.json::<Value>()
        .await
        .map_err(|e| redact_secrets(&format!("TMDB JSON decode failed: {e}")))
}

fn tmdb_image_url(base: &str, path: Option<&str>) -> Option<String> {
    let p = path?.trim();
    if p.is_empty() || !p.starts_with('/') {
        return None;
    }
    Some(format!("{base}{p}"))
}

pub fn parse_tmdb_detail_json(body: &Value, media_type: &str) -> TmdbFullDetail {
    let is_tv = matches!(
        media_type.trim().to_ascii_lowercase().as_str(),
        "tv" | "series" | "anime" | "show"
    );
    let tmdb_id = body.get("id").and_then(Value::as_u64).filter(|&n| n > 0);
    let imdb_id = body
        .get("external_ids")
        .and_then(|e| e.get("imdb_id"))
        .or_else(|| body.get("imdb_id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| s.starts_with("tt"))
        .map(ToString::to_string);
    let rating = body
        .get("vote_average")
        .and_then(Value::as_f64)
        .filter(|&v| v.is_finite() && v > 0.0)
        .map(|v| format!("{v:.1}"));
    let runtime_mins = body
        .get("runtime")
        .and_then(Value::as_u64)
        .filter(|&m| m > 0)
        .or_else(|| {
            body.get("episode_run_time")
                .and_then(Value::as_array)
                .and_then(|arr| arr.iter().find_map(Value::as_u64))
                .filter(|&m| m > 0)
        });
    let runtime = runtime_mins.map(|m| format!("{m} min"));
    let poster_url = tmdb_image_url(TMDB_IMG_POSTER, body.get("poster_path").and_then(Value::as_str));
    let backdrop_url = tmdb_image_url(
        TMDB_IMG_BACKDROP,
        body.get("backdrop_path").and_then(Value::as_str),
    );
    let description = body
        .get("overview")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let year = extract_year_from_release(
        body.get("release_date")
            .or_else(|| body.get("first_air_date"))
            .and_then(Value::as_str),
    );
    let genres: Vec<String> = body
        .get("genres")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|g| g.get("name").and_then(Value::as_str))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .take(6)
                .collect()
        })
        .unwrap_or_default();
    let country = body
        .get("origin_country")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first().and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|code| {
            if code.eq_ignore_ascii_case("JP") {
                "Japan".to_string()
            } else {
                code.to_string()
            }
        })
        .or_else(|| {
            body.get("production_countries")
                .and_then(Value::as_array)
                .and_then(|arr| arr.first())
                .and_then(|c| c.get("name").and_then(Value::as_str))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        });
    let is_anime = is_japanese_animation(&genres, country.as_deref());
    let cast: Vec<String> = body
        .get("credits")
        .and_then(|c| c.get("cast"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|p| p.get("name").and_then(Value::as_str))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .take(8)
                .collect()
        })
        .unwrap_or_default();
    let directors: Vec<String> = if is_tv {
        body.get("created_by")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|p| p.get("name").and_then(Value::as_str))
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .take(4)
                    .collect()
            })
            .unwrap_or_default()
    } else {
        body.get("credits")
            .and_then(|c| c.get("crew"))
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter(|p| {
                        p.get("job")
                            .and_then(Value::as_str)
                            .is_some_and(|j| j.eq_ignore_ascii_case("Director"))
                    })
                    .filter_map(|p| p.get("name").and_then(Value::as_str))
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .take(4)
                    .collect()
            })
            .unwrap_or_default()
    };

    let trailer_url = body
        .get("videos")
        .and_then(|v| v.get("results"))
        .and_then(Value::as_array)
        .and_then(|arr| {
            let pick = arr
                .iter()
                .find(|v| {
                    v.get("site").and_then(Value::as_str) == Some("YouTube")
                        && v.get("type").and_then(Value::as_str) == Some("Trailer")
                        && v.get("official").and_then(Value::as_bool) == Some(true)
                })
                .or_else(|| {
                    arr.iter().find(|v| {
                        v.get("site").and_then(Value::as_str) == Some("YouTube")
                            && matches!(
                                v.get("type").and_then(Value::as_str),
                                Some("Trailer" | "Teaser")
                            )
                    })
                })?;
            let key = pick.get("key").and_then(Value::as_str)?.trim();
            if !key.is_empty()
                && key
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            {
                Some(format!("https://www.youtube.com/watch?v={key}"))
            } else {
                None
            }
        });

    let mut seasons = Vec::new();
    if is_tv {
        let video_base = imdb_id
            .clone()
            .or_else(|| tmdb_id.map(|id| format!("tmdb:{id}")));
        if let (Some(base), Some(raw_seasons)) = (
            video_base,
            body.get("seasons").and_then(Value::as_array),
        ) {
            for s in raw_seasons {
                let s_num = s.get("season_number").and_then(Value::as_u64).unwrap_or(0) as u32;
                let ep_count = s
                    .get("episode_count")
                    .and_then(Value::as_u64)
                    .unwrap_or(0)
                    .min(200) as u32;
                if s_num == 0 || ep_count == 0 {
                    continue;
                }
                let s_title = s
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .map(ToString::to_string)
                    .or_else(|| Some(format!("Season {s_num}")));
                let episodes: Vec<EpisodeDetail> = (1..=ep_count)
                    .map(|ep| EpisodeDetail {
                        season_number: s_num,
                        episode_number: ep,
                        episode_key: format!("S{s_num:02}E{ep:02}"),
                        title: format!("Episode {ep}"),
                        duration_label: None,
                        sources: Vec::new(),
                        position_secs: 0.0,
                        duration_secs: 0.0,
                        completed: false,
                        stremio_video_id: Some(format!("{base}:{s_num}:{ep}")),
                    })
                    .collect();
                seasons.push(SeasonDetail {
                    season_number: s_num,
                    title: s_title,
                    episodes,
                });
            }
            seasons.sort_by_key(|s| s.season_number);
        }
    }

    TmdbFullDetail {
        enriched: EnrichedMetadata {
            imdb_id,
            tmdb_id,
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
        },
        poster_url,
        seasons,
    }
}

pub fn parse_tmdb_search_item(item: &Value, fallback_type: &str) -> Option<MediaItem> {
    let media_type = item
        .get("media_type")
        .and_then(Value::as_str)
        .unwrap_or(fallback_type)
        .trim()
        .to_ascii_lowercase();
    if media_type == "person" {
        return None;
    }
    let is_tv = matches!(media_type.as_str(), "tv" | "series");
    let id = item.get("id").and_then(Value::as_u64).filter(|&n| n > 0)?;
    let title = item
        .get("title")
        .or_else(|| item.get("name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let poster_url = tmdb_image_url(TMDB_IMG_POSTER, item.get("poster_path").and_then(Value::as_str));
    let backdrop_url = tmdb_image_url(
        TMDB_IMG_BACKDROP,
        item.get("backdrop_path").and_then(Value::as_str),
    );
    let year = extract_year_from_release(
        item.get("release_date")
            .or_else(|| item.get("first_air_date"))
            .and_then(Value::as_str),
    );
    let rating = item
        .get("vote_average")
        .and_then(Value::as_f64)
        .filter(|&v| v.is_finite() && v > 0.0)
        .map(|v| format!("{v:.1}"));
    let description = item
        .get("overview")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(1000).collect());

    let category = if is_tv {
        MediaCategory::Series
    } else {
        MediaCategory::Movies
    };
    let stremio_type = if is_tv { "series" } else { "movie" };

    Some(MediaItem {
        id: format!("tmdb:{id}"),
        title: title.to_string(),
        category,
        stream_url: None,
        stream_type: Some(StreamType::Hls),
        quality: QualityBadge::Hls,
        sources: None,
        seasons: None,
        poster_url,
        aspect_ratio: AspectRatio::Poster,
        description,
        year,
        duration_label: None,
        external_ids: Some(ExternalIds {
            tmdb_id: Some(id),
            ..Default::default()
        }),
        section: Some(crate::storage::SEARCH_CACHE_SECTION.to_string()),
        backdrop_url,
        rating,
        genres: Vec::new(),
        audio_languages: Vec::new(),
        stremio_type: Some(stremio_type.to_string()),
    })
}

async fn find_tmdb_id_via_api(
    client: &Client,
    cred: &str,
    imdb_id: Option<&str>,
    title: &str,
    year: Option<i32>,
    is_tv: bool,
) -> Option<u64> {
    if let Some(tt) = imdb_id.map(str::trim).filter(|s| s.starts_with("tt")) {
        let path = format!("/find/{tt}");
        if let Ok(body) = tmdb_get_json(
            client,
            cred,
            &path,
            &[("external_source", "imdb_id".to_string())],
        )
        .await
        {
            let first_key = if is_tv { "tv_results" } else { "movie_results" };
            let second_key = if is_tv { "movie_results" } else { "tv_results" };
            let found = body
                .get(first_key)
                .and_then(Value::as_array)
                .and_then(|arr| arr.first())
                .or_else(|| {
                    body.get(second_key)
                        .and_then(Value::as_array)
                        .and_then(|arr| arr.first())
                })
                .and_then(|v| v.get("id"))
                .and_then(Value::as_u64)
                .filter(|&n| n > 0);
            if found.is_some() {
                return found;
            }
        }
    }

    let norm_title = normalize_title_for_match(title);
    if norm_title.len() < 2 {
        return None;
    }
    let endpoint = if is_tv { "/search/tv" } else { "/search/movie" };
    let mut qp = vec![("query", title.trim().to_string())];
    if let Some(y) = year {
        qp.push((if is_tv { "first_air_date_year" } else { "year" }, y.to_string()));
    }
    let body = tmdb_get_json(client, cred, endpoint, &qp).await.ok()?;
    let results = body.get("results").and_then(Value::as_array)?;
    results
        .iter()
        .filter_map(|m| {
            let id = m.get("id").and_then(Value::as_u64).filter(|&n| n > 0)?;
            let name = m.get("title").or_else(|| m.get("name")).and_then(Value::as_str)?;
            let norm_name = normalize_title_for_match(name);
            let m_year = extract_year_from_release(
                m.get("release_date")
                    .or_else(|| m.get("first_air_date"))
                    .and_then(Value::as_str),
            );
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
            Some((score, id))
        })
        .max_by_key(|(s, _)| *s)
        .map(|(_, id)| id)
}

pub async fn fetch_tmdb_detail_for_item(
    db: &crate::storage::Database,
    secrets: &Arc<dyn SecretStore>,
    tmdb_id: Option<u64>,
    imdb_id: Option<&str>,
    title: &str,
    year: Option<i32>,
    category: MediaCategory,
) -> Option<TmdbFullDetail> {
    if category == MediaCategory::Live {
        return None;
    }
    let (Some(cred), _) = load_tmdb_credential(secrets) else {
        return None;
    };
    let client = shared_client().ok()?;
    let is_tv = matches!(category, MediaCategory::Series | MediaCategory::Anime);
    let resolved_id = match tmdb_id.filter(|&n| n > 0) {
        Some(id) => id,
        None => find_tmdb_id_via_api(client, &cred, imdb_id, title, year, is_tv).await?,
    };
    let path = if is_tv {
        format!("/tv/{resolved_id}")
    } else {
        format!("/movie/{resolved_id}")
    };
    let body = tmdb_get_json(
        client,
        &cred,
        &path,
        &[(
            "append_to_response",
            "credits,videos,external_ids".to_string(),
        )],
    )
    .await
    .ok()?;
    let detail = parse_tmdb_detail_json(&body, if is_tv { "tv" } else { "movie" });
    if let (Some(tid), Some(tt)) = (detail.enriched.tmdb_id, detail.enriched.imdb_id.as_deref().or(imdb_id)) {
        cache_tmdb_id(db, if is_tv { "series" } else { "movie" }, tt, tid);
    }
    Some(detail)
}

pub async fn search_tmdb_catalog(
    secrets: &Arc<dyn SecretStore>,
    query: &str,
    category: &str,
    limit: usize,
) -> Vec<MediaItem> {
    let trimmed = query.trim();
    if trimmed.len() < 2 || category.eq_ignore_ascii_case("live") {
        return Vec::new();
    }
    let (Some(cred), _) = load_tmdb_credential(secrets) else {
        return Vec::new();
    };
    let Ok(client) = shared_client() else {
        return Vec::new();
    };
    let (path, fallback_type) = match category.trim().to_ascii_lowercase().as_str() {
        "movies" => ("/search/movie", "movie"),
        "series" => ("/search/tv", "tv"),
        _ => ("/search/multi", "movie"),
    };
    let Ok(body) = tmdb_get_json(
        client,
        &cred,
        path,
        &[
            ("query", trimmed.to_string()),
            ("include_adult", "false".to_string()),
        ],
    )
    .await
    else {
        return Vec::new();
    };
    let Some(results) = body.get("results").and_then(Value::as_array) else {
        return Vec::new();
    };
    results
        .iter()
        .filter_map(|item| parse_tmdb_search_item(item, fallback_type))
        .take(limit.clamp(1, 30))
        .collect()
}

pub async fn resolve_metadata_for_title_with_tmdb(
    db: &crate::storage::Database,
    secrets: &Arc<dyn SecretStore>,
    title: &str,
    year: Option<i32>,
    media_type: &str,
) -> Option<EnrichedMetadata> {
    let norm_title = normalize_title_for_match(title);
    if norm_title.len() < 2 {
        return None;
    }
    let is_tv = matches!(
        media_type.trim().to_ascii_lowercase().as_str(),
        "tv" | "series" | "anime" | "show"
    );
    let kind_label = if is_tv { "tv" } else { "movie" };
    if let (Some(cred), _) = load_tmdb_credential(secrets) {
        let cache_key = format!("tmdb_meta:{kind_label}:{norm_title}:{}", year.unwrap_or(0));
        let now_ms = chrono::Utc::now().timestamp_millis();
        if let Ok(Some((cached_json, updated_at))) = db.get_external_cache(&cache_key) {
            if now_ms - updated_at < METADATA_CACHE_TTL_MS && cached_json != "null" {
                if let Ok(parsed) = serde_json::from_str::<EnrichedMetadata>(&cached_json) {
                    return Some(parsed);
                }
            }
        }
        if let Ok(client) = shared_client() {
            if let Some(tid) = find_tmdb_id_via_api(client, &cred, None, title, year, is_tv).await {
                let path = format!("/{kind_label}/{tid}");
                if let Ok(body) = tmdb_get_json(
                    client,
                    &cred,
                    &path,
                    &[(
                        "append_to_response",
                        "credits,videos,external_ids".to_string(),
                    )],
                )
                .await
                {
                    let full = parse_tmdb_detail_json(&body, kind_label);
                    if let Ok(raw) = serde_json::to_string(&full.enriched) {
                        let _ = db.set_external_cache(&cache_key, &raw, now_ms);
                    }
                    if let Some(ref tt) = full.enriched.imdb_id {
                        let _ = db.update_anime_flag_by_imdb(tt, full.enriched.is_anime);
                    }
                    return Some(full.enriched);
                }
            }
        }
    }
    resolve_metadata_for_title(db, title, year, media_type).await
}

#[allow(clippy::too_many_arguments)]
pub async fn resolve_tmdb_id(
    db: &crate::storage::Database,
    secrets: Option<&Arc<dyn SecretStore>>,
    existing_tmdb_id: Option<u64>,
    imdb_id: Option<&str>,
    item_id: &str,
    title: &str,
    year: Option<i32>,
    category: crate::models::MediaCategory,
) -> Option<u64> {
    if let Some(id) = existing_tmdb_id.filter(|&n| n > 0) {
        return Some(id);
    }
    if let Some(id) = parse_tmdb_from_item_id(item_id) {
        return Some(id);
    }

    let stremio_type = match category {
        crate::models::MediaCategory::Series | crate::models::MediaCategory::Anime => "series",
        _ => "movie",
    };

    let tt_id = imdb_id
        .map(str::trim)
        .filter(|s| s.starts_with("tt"))
        .map(|s| s.split(':').next().unwrap_or(s).to_string())
        .or_else(|| {
            let trimmed = item_id.trim();
            if trimmed.starts_with("tt") {
                Some(trimmed.split(':').next().unwrap_or(trimmed).to_string())
            } else {
                None
            }
        });

    if let Some(tt) = tt_id {
        let cache_key = format!("tmdb:{stremio_type}:{tt}");
        let now_ms = chrono::Utc::now().timestamp_millis();
        if let Ok(Some((cached, updated_at))) = db.get_external_cache(&cache_key) {
            if now_ms - updated_at < TMDB_CACHE_TTL_MS {
                if cached == "null" {
                    return None;
                }
                if let Ok(id) = cached.trim().parse::<u64>() {
                    if id > 0 {
                        return Some(id);
                    }
                }
            }
        }

        if let Ok(client) = shared_client() {
            let url = format!("{CINEMETA_BASE}/meta/{stremio_type}/{tt}.json");
            if let Ok(resp) = client
                .get(&url)
                .timeout(Duration::from_secs(5))
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(body) = resp.json::<Value>().await {
                        let parsed = body
                            .get("meta")
                            .and_then(|m| {
                                m.get("moviedb_id")
                                    .or_else(|| m.get("tmdb_id"))
                                    .and_then(|v| {
                                        v.as_u64()
                                            .or_else(|| v.as_i64().filter(|&n| n > 0).map(|n| n as u64))
                                            .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
                                    })
                            })
                            .filter(|&n| n > 0);
                        if let Some(id) = parsed {
                            let _ = db.set_external_cache(&cache_key, &id.to_string(), now_ms);
                            return Some(id);
                        }
                    }
                }
            }
        }
        let is_tv = matches!(category, MediaCategory::Series | MediaCategory::Anime);
        if let Some(sec) = secrets {
            if let (Some(cred), _) = load_tmdb_credential(sec) {
                if let Ok(client) = shared_client() {
                    if let Some(found) =
                        find_tmdb_id_via_api(client, &cred, Some(&tt), title, year, is_tv).await
                    {
                        let _ = db.set_external_cache(&cache_key, &found.to_string(), now_ms);
                        return Some(found);
                    }
                }
            }
        }
        let _ = db.set_external_cache(&cache_key, "null", now_ms);
        return None;
    }

    if let Some(sec) = secrets {
        if let Some(id) = resolve_metadata_for_title_with_tmdb(db, sec, title, year, stremio_type)
            .await
            .and_then(|m| m.tmdb_id)
        {
            return Some(id);
        }
    }

    resolve_metadata_for_title(db, title, year, stremio_type)
        .await
        .and_then(|m| m.tmdb_id)
}

#[tauri::command]
pub fn get_tmdb_config_status(state: State<'_, AppState>) -> Result<TmdbConfigStatus, String> {
    let (cred_opt, source) = load_tmdb_credential(&state.secrets);
    Ok(match cred_opt {
        Some(cred) => TmdbConfigStatus {
            configured: true,
            source: source.to_string(),
            auth_kind: detect_tmdb_auth_kind(&cred).to_string(),
            masked_key: Some(mask_tmdb_credential(&cred)),
        },
        None => TmdbConfigStatus {
            configured: false,
            source: "none".to_string(),
            auth_kind: "none".to_string(),
            masked_key: None,
        },
    })
}

#[tauri::command]
pub fn save_tmdb_api_key(
    state: State<'_, AppState>,
    api_key: String,
) -> Result<TmdbConfigStatus, String> {
    let valid = validate_tmdb_credential(&api_key)?;
    state
        .secrets
        .set_secret(TMDB_API_KEY_SECRET, &valid)
        .map_err(|e| format!("Failed saving TMDB key: {e}"))?;
    state.detail_cache.clear();
    Ok(TmdbConfigStatus {
        configured: true,
        source: "secretStore".to_string(),
        auth_kind: detect_tmdb_auth_kind(&valid).to_string(),
        masked_key: Some(mask_tmdb_credential(&valid)),
    })
}

#[tauri::command]
pub fn clear_tmdb_api_key(state: State<'_, AppState>) -> Result<TmdbConfigStatus, String> {
    state
        .secrets
        .delete_secret(TMDB_API_KEY_SECRET)
        .map_err(|e| format!("Failed clearing TMDB key: {e}"))?;
    state.detail_cache.clear();
    get_tmdb_config_status(state)
}

#[tauri::command]
pub async fn test_tmdb_api_key(
    state: State<'_, AppState>,
    api_key: Option<String>,
) -> Result<TmdbTestResult, String> {
    let cred = match api_key.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => validate_tmdb_credential(raw)?,
        None => match load_tmdb_credential(&state.secrets).0 {
            Some(existing) => existing,
            None => {
                return Ok(TmdbTestResult {
                    ok: false,
                    latency_ms: 0,
                    message: "No TMDB API key entered or saved".to_string(),
                });
            }
        },
    };
    let client = shared_client()?;
    let started = Instant::now();
    match tmdb_get_json(client, &cred, "/configuration", &[]).await {
        Ok(_) => Ok(TmdbTestResult {
            ok: true,
            latency_ms: started.elapsed().as_millis() as u64,
            message: format!(
                "TMDB connection successful ({})",
                if detect_tmdb_auth_kind(&cred) == "v4_bearer" {
                    "v4 Bearer Token"
                } else {
                    "v3 API Key"
                }
            ),
        }),
        Err(err) => Ok(TmdbTestResult {
            ok: false,
            latency_ms: started.elapsed().as_millis() as u64,
            message: err,
        }),
    }
}

#[tauri::command]
pub async fn enrich_title_metadata(
    state: State<'_, AppState>,
    title: String,
    year: Option<i32>,
    media_type: String,
) -> Result<Option<EnrichedMetadata>, String> {
    Ok(
        resolve_metadata_for_title_with_tmdb(&state.db, &state.secrets, &title, year, &media_type)
            .await,
    )
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolveSkipIntervalsInput {
    pub mal_id: Option<u64>,
    pub imdb_id: Option<String>,
    pub tmdb_id: Option<u64>,
    pub title: Option<String>,
    pub category: Option<MediaCategory>,
    pub season_number: Option<u32>,
    pub episode_number: Option<u32>,
    pub duration_secs: Option<f64>,
}

fn clean_tt_id(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    let head = trimmed.split(':').next()?.trim();
    if head.starts_with("tt") && head.len() >= 7 && head[2..].chars().all(|c| c.is_ascii_digit()) {
        Some(head.to_string())
    } else {
        None
    }
}

async fn resolve_mal_id_for_title(db: &crate::storage::Database, title: &str) -> Option<u64> {
    let norm = normalize_title_for_match(title);
    if norm.len() < 2 {
        return None;
    }
    let cache_key = format!("jikan_mal:{norm}");
    let now_ms = chrono::Utc::now().timestamp_millis();
    if let Ok(Some((cached, updated_at))) = db.get_external_cache(&cache_key) {
        if now_ms - updated_at < TMDB_CACHE_TTL_MS {
            if cached == "null" {
                return None;
            }
            if let Ok(id) = cached.trim().parse::<u64>() {
                if id > 0 {
                    return Some(id);
                }
            }
        }
    }

    let client = shared_client().ok()?;
    let resp = client
        .get(JIKAN_ANIME_SEARCH)
        .query(&[("q", norm.as_str()), ("limit", "5")])
        .timeout(Duration::from_secs(5))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body: Value = resp.json().await.ok()?;
    let arr = body.get("data").and_then(Value::as_array)?;

    let mut best_id: Option<u64> = None;
    for entry in arr {
        let mal_id = entry.get("mal_id").and_then(Value::as_u64).filter(|&n| n > 0);
        let Some(id) = mal_id else {
            continue;
        };
        if best_id.is_none() {
            best_id = Some(id);
        }
        let candidates = [
            entry.get("title").and_then(Value::as_str),
            entry.get("title_english").and_then(Value::as_str),
        ];
        if candidates
            .into_iter()
            .flatten()
            .any(|t| normalize_title_for_match(t) == norm)
        {
            best_id = Some(id);
            break;
        }
    }

    match best_id {
        Some(id) => {
            let _ = db.set_external_cache(&cache_key, &id.to_string(), now_ms);
            Some(id)
        }
        None => {
            let _ = db.set_external_cache(&cache_key, "null", now_ms);
            None
        }
    }
}

async fn fetch_theintrodb_intervals(
    db: &crate::storage::Database,
    imdb_id: Option<&str>,
    tmdb_id: Option<u64>,
    is_episodic: bool,
    season: Option<u32>,
    episode: Option<u32>,
    duration_secs: Option<f64>,
) -> Vec<SkipInterval> {
    let tt = clean_tt_id(imdb_id);
    let tid = tmdb_id.filter(|&n| n > 0);
    if tt.is_none() && tid.is_none() {
        return Vec::new();
    }
    if is_episodic && episode.unwrap_or(0) == 0 {
        return Vec::new();
    }
    let s = season.unwrap_or(1).max(1);
    let e = episode.unwrap_or(0);
    let id_tag = tt
        .as_deref()
        .map(|v| format!("imdb:{v}"))
        .unwrap_or_else(|| format!("tmdb:{}", tid.unwrap_or(0)));
    let cache_key = if is_episodic {
        format!("introdb:v2:{id_tag}:s{s}:e{e}")
    } else {
        format!("introdb:v2:{id_tag}:movie")
    };
    let now_ms = chrono::Utc::now().timestamp_millis();

    if let Ok(Some((cached, updated_at))) = db.get_external_cache(&cache_key) {
        if now_ms - updated_at < METADATA_CACHE_TTL_MS {
            if cached == "null" {
                return Vec::new();
            }
            if let Ok(val) = serde_json::from_str::<Value>(&cached) {
                return parse_theintrodb_response(&val, duration_secs);
            }
        }
    }

    let Ok(client) = shared_client() else {
        return Vec::new();
    };
    let mut query_params: Vec<(String, String)> = Vec::new();
    if let Some(ref imdb) = tt {
        query_params.push(("imdb_id".to_string(), imdb.clone()));
    } else if let Some(t) = tid {
        query_params.push(("tmdb_id".to_string(), t.to_string()));
    }
    if is_episodic {
        query_params.push(("season".to_string(), s.to_string()));
        query_params.push(("episode".to_string(), e.to_string()));
    }

    let Ok(resp) = client
        .get(THEINTRODB_V2_MEDIA)
        .query(&query_params)
        .timeout(Duration::from_secs(5))
        .send()
        .await
    else {
        return Vec::new();
    };

    if resp.status().as_u16() == 404 {
        let _ = db.set_external_cache(&cache_key, "null", now_ms);
        return Vec::new();
    }
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(body) = resp.json::<Value>().await else {
        return Vec::new();
    };
    if let Ok(serialized) = serde_json::to_string(&body) {
        let _ = db.set_external_cache(&cache_key, &serialized, now_ms);
    }
    parse_theintrodb_response(&body, duration_secs)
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
pub async fn resolve_skip_intervals(
    state: State<'_, AppState>,
    input: ResolveSkipIntervalsInput,
) -> Result<Vec<SkipInterval>, String> {
    let category = input.category.unwrap_or(MediaCategory::Movies);
    if category == MediaCategory::Live {
        return Ok(Vec::new());
    }
    let is_episodic = input.episode_number.unwrap_or(0) > 0
        || matches!(category, MediaCategory::Series | MediaCategory::Anime);

    let mut imdb_id = clean_tt_id(input.imdb_id.as_deref());
    let mut tmdb_id = input.tmdb_id.filter(|&n| n > 0);
    let title_trimmed = input
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if imdb_id.is_none() && tmdb_id.is_none() {
        if let Some(title) = title_trimmed {
            let stremio_type = if is_episodic { "series" } else { "movie" };
            if let Some(meta) = resolve_metadata_for_title_with_tmdb(
                &state.db,
                &state.secrets,
                title,
                None,
                stremio_type,
            )
            .await
            {
                imdb_id = clean_tt_id(meta.imdb_id.as_deref());
                tmdb_id = meta.tmdb_id.filter(|&n| n > 0);
            }
        }
    }

    let mut effective_mal = input.mal_id.filter(|&n| n > 0);
    if effective_mal.is_none() && category == MediaCategory::Anime {
        if let Some(title) = title_trimmed {
            effective_mal = resolve_mal_id_for_title(&state.db, title).await;
        }
    }

    let ep_num = input.episode_number.unwrap_or(0);
    let (introdb_intervals, aniskip_intervals) = tokio::join!(
        fetch_theintrodb_intervals(
            &state.db,
            imdb_id.as_deref(),
            tmdb_id,
            is_episodic,
            input.season_number,
            input.episode_number,
            input.duration_secs,
        ),
        async {
            if let Some(mal) = effective_mal {
                if ep_num > 0 {
                    return fetch_skip_times(mal, ep_num, input.duration_secs)
                        .await
                        .unwrap_or_default();
                }
            }
            Vec::new()
        }
    );

    let mut combined = Vec::with_capacity(aniskip_intervals.len() + introdb_intervals.len());
    // Prefer AniSkip first when both exist for anime (higher anime precision), then fill from TheIntroDB
    combined.extend(aniskip_intervals);
    combined.extend(introdb_intervals);
    Ok(merge_skip_intervals(combined))
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn fetch_online_subtitles(
    state: State<'_, AppState>,
    imdb_id: Option<String>,
    title: Option<String>,
    year: Option<i32>,
    category: Option<MediaCategory>,
    season_number: Option<u32>,
    episode_number: Option<u32>,
    preferred_lang: Option<String>,
) -> Result<Vec<SubtitleTrack>, String> {
    let cat = category.unwrap_or(MediaCategory::Movies);
    if cat == MediaCategory::Live {
        return Ok(Vec::new());
    }
    let is_episodic = episode_number.unwrap_or(0) > 0
        || matches!(cat, MediaCategory::Series | MediaCategory::Anime);

    let mut tt = clean_tt_id(imdb_id.as_deref());
    if tt.is_none() {
        if let Some(t) = title.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let stremio_type = if is_episodic { "series" } else { "movie" };
            if let Some(meta) = resolve_metadata_for_title_with_tmdb(
                &state.db,
                &state.secrets,
                t,
                year,
                stremio_type,
            )
            .await
            {
                tt = clean_tt_id(meta.imdb_id.as_deref());
            }
        }
    }

    let Some(tt_id) = tt else {
        return Ok(Vec::new());
    };

    let url = if is_episodic && episode_number.unwrap_or(0) > 0 {
        let s = season_number.unwrap_or(1).max(1);
        let e = episode_number.unwrap_or(1).max(1);
        format!("{OPENSUBTITLES_V3_BASE}/series/{tt_id}:{s}:{e}.json")
    } else {
        format!("{OPENSUBTITLES_V3_BASE}/movie/{tt_id}.json")
    };

    let client = shared_client()?;
    let resp = match client
        .get(&url)
        .timeout(Duration::from_secs(7))
        .send()
        .await
    {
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
    Ok(parse_opensubtitles_response(&body, preferred_lang.as_deref()))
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

    #[test]
    fn extracts_moviedb_id_from_cinemeta_detail() {
        let meta = serde_json::json!({
            "name": "Inception",
            "moviedb_id": 27205,
            "imdbRating": "8.8"
        });
        let detail = parse_cinemeta_detail(&meta, "tt1375666".to_string());
        assert_eq!(detail.tmdb_id, Some(27205));
        assert_eq!(detail.imdb_id.as_deref(), Some("tt1375666"));

        let meta_str = serde_json::json!({
            "name": "Breaking Bad",
            "moviedb_id": "1396"
        });
        assert_eq!(
            parse_cinemeta_detail(&meta_str, "tt0903747".to_string()).tmdb_id,
            Some(1396)
        );
    }

    #[test]
    fn validates_detects_and_masks_tmdb_credentials() {
        assert!(validate_tmdb_credential("").is_err());
        assert!(validate_tmdb_credential("short").is_err());
        assert!(validate_tmdb_credential("has spaces in key 123456").is_err());

        let v3 = "1234567890abcdef1234567890abcdef";
        assert_eq!(validate_tmdb_credential(v3).unwrap(), v3);
        assert_eq!(detect_tmdb_auth_kind(v3), "v3_key");
        assert_eq!(mask_tmdb_credential(v3), "1234••••cdef");

        let v4 = "eyJhbGciOiJIUzI1NiJ9.eyJhdWQiOiJhYmNkZWYxMjM0NTYifQ.sig1234567890";
        assert_eq!(detect_tmdb_auth_kind(v4), "v4_bearer");
        assert_eq!(mask_tmdb_credential(v4), "eyJh••••7890");
    }

    #[test]
    fn parses_tmdb_movie_and_tv_details_and_search_items() {
        let movie = serde_json::json!({
            "id": 27205,
            "vote_average": 8.43,
            "runtime": 148,
            "poster_path": "/p.jpg",
            "backdrop_path": "/b.jpg",
            "overview": "Dream heist.",
            "release_date": "2010-07-16",
            "genres": [{ "name": "Action" }, { "name": "Sci-Fi" }],
            "production_countries": [{ "name": "United States of America" }],
            "external_ids": { "imdb_id": "tt1375666" },
            "credits": {
                "cast": [{ "name": "Leonardo DiCaprio" }],
                "crew": [{ "job": "Director", "name": "Christopher Nolan" }]
            },
            "videos": {
                "results": [{ "site": "YouTube", "type": "Trailer", "official": true, "key": "YoHD9XEInc0" }]
            }
        });
        let md = parse_tmdb_detail_json(&movie, "movie");
        assert_eq!(md.enriched.tmdb_id, Some(27205));
        assert_eq!(md.enriched.imdb_id.as_deref(), Some("tt1375666"));
        assert_eq!(md.enriched.rating.as_deref(), Some("8.4"));
        assert_eq!(md.enriched.runtime.as_deref(), Some("148 min"));
        assert_eq!(md.poster_url.as_deref(), Some("https://image.tmdb.org/t/p/w500/p.jpg"));
        assert_eq!(md.enriched.backdrop_url.as_deref(), Some("https://image.tmdb.org/t/p/w1280/b.jpg"));
        assert_eq!(md.enriched.directors, vec!["Christopher Nolan"]);
        assert_eq!(md.enriched.trailer_url.as_deref(), Some("https://www.youtube.com/watch?v=YoHD9XEInc0"));
        assert!(md.seasons.is_empty());

        let tv = serde_json::json!({
            "id": 1396,
            "first_air_date": "2008-01-20",
            "external_ids": { "imdb_id": "tt0903747" },
            "seasons": [
                { "season_number": 0, "episode_count": 5, "name": "Specials" },
                { "season_number": 1, "episode_count": 2, "name": "Season 1" }
            ]
        });
        let td = parse_tmdb_detail_json(&tv, "tv");
        assert_eq!(td.seasons.len(), 1);
        assert_eq!(td.seasons[0].episodes.len(), 2);
        assert_eq!(
            td.seasons[0].episodes[1].stremio_video_id.as_deref(),
            Some("tt0903747:1:2")
        );

        let search_person = serde_json::json!({ "id": 9, "media_type": "person", "name": "Brad Pitt" });
        assert!(parse_tmdb_search_item(&search_person, "movie").is_none());

        let search_movie = serde_json::json!({
            "id": 297,
            "media_type": "movie",
            "title": "Meet Joe Black",
            "release_date": "1998-11-13",
            "vote_average": 7.3,
            "poster_path": "/mjb.jpg"
        });
        let item = parse_tmdb_search_item(&search_movie, "movie").expect("movie item");
        assert_eq!(item.id, "tmdb:297");
        assert_eq!(item.year, Some(1998));
        assert_eq!(item.external_ids.and_then(|e| e.tmdb_id), Some(297));
    }

    #[test]
    fn tmdb_secret_round_trips_in_secret_store() {
        let dir = std::env::temp_dir().join(format!("ws_tmdb_sec_{}", uuid::Uuid::new_v4()));
        let store: Arc<dyn SecretStore> =
            Arc::new(crate::secrets::AppPrivateFileSecretStore::new(&dir));
        store
            .set_secret(TMDB_API_KEY_SECRET, "abcdef1234567890abcdef1234567890")
            .expect("save");
        let (cred, src) = load_tmdb_credential(&store);
        assert_eq!(src, "secretStore");
        assert_eq!(cred.as_deref(), Some("abcdef1234567890abcdef1234567890"));
        store.delete_secret(TMDB_API_KEY_SECRET).expect("delete");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_theintrodb_v2_intervals_and_open_ended_credits() {
        let json = serde_json::json!({
            "tmdb_id": 1396,
            "type": "tv",
            "season": 1,
            "episode": 1,
            "recap": [{ "start_ms": 0, "end_ms": 42000 }],
            "intro": [{ "start_ms": 228643, "end_ms": 246648 }],
            "credits": [{ "start_ms": 3433060, "end_ms": null }]
        });
        let parsed = parse_theintrodb_response(&json, Some(3485.0));
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0].kind, "recap");
        assert_eq!(parsed[0].label, "Skip Recap");
        assert_eq!(parsed[0].start_secs, 0.0);
        assert_eq!(parsed[0].end_secs, 42.0);
        assert_eq!(parsed[1].kind, "op");
        assert_eq!(parsed[1].label, "Skip Intro");
        assert_eq!(parsed[1].start_secs, 228.6);
        assert_eq!(parsed[1].end_secs, 246.6);
        assert_eq!(parsed[2].kind, "ed");
        assert_eq!(parsed[2].label, "Skip Credits");
        assert_eq!(parsed[2].start_secs, 3433.1);
        assert_eq!(parsed[2].end_secs, 3485.0);
    }

    #[test]
    fn parses_and_ranks_opensubtitles_v3_tracks_by_preferred_language() {
        let json = serde_json::json!({
            "subtitles": [
                { "id": "1", "url": "https://subs5.strem.io/en/download/file/1.srt", "lang": "eng" },
                { "id": "2", "url": "https://subs5.strem.io/en/download/file/2.srt", "lang": "eng" },
                { "id": "3", "url": "https://subs5.strem.io/en/download/file/3.srt", "lang": "eng" },
                { "id": "4", "url": "https://subs5.strem.io/en/download/file/4.srt", "lang": "eng" },
                { "id": "5", "url": "https://subs5.strem.io/hi/download/file/5.srt", "lang": "hin" },
                { "id": "6", "url": "file:///etc/passwd", "lang": "hin" }
            ]
        });
        let tracks = parse_opensubtitles_response(&json, Some("hi"));
        // 1 Hindi + max 3 English variants; file:// URL rejected
        assert_eq!(tracks.len(), 4);
        assert_eq!(tracks[0].lang.as_deref(), Some("hi"));
        assert_eq!(tracks[0].label, "Hindi (Online)");
        assert_eq!(tracks[1].lang.as_deref(), Some("en"));
        assert_eq!(tracks[1].label, "English (Online)");
        assert_eq!(tracks[2].label, "English #2 (Online)");
        assert_eq!(tracks[3].label, "English #3 (Online)");
    }
}
