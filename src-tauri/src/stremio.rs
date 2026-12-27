use crate::diagnostics;
use crate::error::AppError;
use crate::m3u::slugify;
use crate::models::{
    AspectRatio, CatalogItem, EpisodeDetail, ExternalIds, MediaCategory, MediaItem,
    PluginRepository, QualityBadge, SeasonDetail, StreamSource, StreamType, SubtitleTrack,
};
use crate::repo::{canonicalize_playback_header, validate_http_url};
use chrono::Utc;
use reqwest::Client;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

pub struct StremioFetchOutcome {
    pub repo: PluginRepository,
    pub total_targets: usize,
    pub succeeded_targets: usize,
}

#[derive(Debug, Clone)]
pub struct StremioMetaResolved {
    pub meta_type: Option<String>,
    pub resolved_type: Option<String>,
    pub imdb_id: Option<String>,
    pub tmdb_id: Option<u64>,
    pub single_video_id: Option<String>,
    pub description: Option<String>,
    pub poster_url: Option<String>,
    pub year: Option<i32>,
    pub audio_languages: Vec<String>,
    pub is_anime: Option<bool>,
    pub seasons: Vec<SeasonDetail>,
}

pub fn encode_path_segment(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.as_bytes() {
        let ch = *byte as char;
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | '~' | ':') {
            out.push(ch);
        } else {
            out.push('%');
            out.push_str(&format!("{byte:02X}"));
        }
    }
    out
}

pub fn normalize_stremio_url(raw: &str) -> String {
    let trimmed = raw.trim();
    let mut normalized = if trimmed.len() >= 10 && trimmed[..10].eq_ignore_ascii_case("stremio://") {
        format!("https://{}", &trimmed[10..])
    } else {
        trimmed.to_string()
    };
    let (base, suffix) = match normalized.find(['?', '#']) {
        Some(idx) => (&normalized[..idx], &normalized[idx..]),
        None => (normalized.as_str(), ""),
    };
    let clean_base = base.trim_end_matches('/');
    if !clean_base.is_empty()
        && !clean_base.ends_with("/manifest.json")
        && (clean_base.starts_with("https://") || clean_base.starts_with("http://"))
        && !clean_base.ends_with(".m3u")
        && !clean_base.ends_with(".m3u8")
        && !clean_base.ends_with(".json")
    {
        normalized = format!("{clean_base}/manifest.json{suffix}");
    }
    normalized
}

pub fn is_stremio_unconfigured(val: &Value) -> bool {
    val.get("behaviorHints")
        .and_then(|h| h.get("configurationRequired"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

pub fn is_cloudstream_repo(val: &Value) -> bool {
    let Some(obj) = val.as_object() else {
        return false;
    };
    obj.contains_key("pluginLists")
        || (obj.contains_key("manifestVersion") && !obj.contains_key("repoVersion"))
}

pub fn is_stremio_manifest(val: &Value) -> bool {
    let Some(obj) = val.as_object() else {
        return false;
    };
    obj.get("id").and_then(Value::as_str).is_some()
        && obj.get("name").and_then(Value::as_str).is_some()
        && obj.get("version").and_then(Value::as_str).is_some()
        && (obj.get("resources").is_some() || obj.get("catalogs").is_some())
        && !obj.contains_key("repoVersion")
}

pub fn strip_manifest_base(manifest_url: &str) -> String {
    let no_query = manifest_url.split('?').next().unwrap_or(manifest_url);
    let trimmed = no_query.trim_end_matches('/');
    if let Some(stripped) = trimmed.strip_suffix("/manifest.json") {
        stripped.to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn map_category_to_stremio_type(category: MediaCategory) -> &'static str {
    match category {
        MediaCategory::Movies => "movie",
        MediaCategory::Series | MediaCategory::Anime => "series",
        MediaCategory::Live => "tv",
    }
}

fn map_stremio_type_to_category(stremio_type: &str) -> MediaCategory {
    match stremio_type.to_ascii_lowercase().as_str() {
        "series" => MediaCategory::Series,
        "anime" => MediaCategory::Anime,
        "tv" | "channel" => MediaCategory::Live,
        _ => MediaCategory::Movies,
    }
}

fn redacted_addon_host(raw_url: &str) -> String {
    url::Url::parse(raw_url)
        .ok()
        .and_then(|u| u.host_str().map(ToString::to_string))
        .unwrap_or_else(|| "unknown-host".to_string())
}

fn summarize_reqwest_err(err: reqwest::Error) -> String {
    if err.is_timeout() {
        "timeout".to_string()
    } else {
        err.without_url().to_string()
    }
}

static SHARED_HTTP_CLIENT: OnceLock<Client> = OnceLock::new();

fn build_http_client(_timeout_secs: u64) -> Client {
    SHARED_HTTP_CLIENT
        .get_or_init(|| {
            Client::builder()
                .pool_max_idle_per_host(8)
                .tcp_nodelay(true)
                .connect_timeout(Duration::from_secs(8))
                .timeout(Duration::from_secs(25))
                .redirect(crate::providers::native::public_redirect_policy(5))
                .dns_resolver(crate::providers::native::SsrfSafeDnsResolver::public_only())
                .user_agent(concat!("WinStream/", env!("CARGO_PKG_VERSION")))
                .build()
                .unwrap_or_else(|_| Client::new())
        })
        .clone()
}

pub async fn fetch_stremio_addon(
    manifest_url: &str,
    raw_manifest: &str,
) -> Result<PluginRepository, AppError> {
    Ok(fetch_stremio_addon_with_stats(manifest_url, raw_manifest)
        .await?
        .repo)
}

pub async fn fetch_stremio_addon_with_stats(
    manifest_url: &str,
    raw_manifest: &str,
) -> Result<StremioFetchOutcome, AppError> {
    let val: Value = serde_json::from_str(raw_manifest)?;
    if !is_stremio_manifest(&val) {
        return Err(AppError::RepoValidationFailed {
            message: "JSON is not a valid Stremio addon manifest.json".to_string(),
        });
    }

    let addon_id = val.get("id").and_then(Value::as_str).unwrap_or("stremio-addon");
    let addon_name = val.get("name").and_then(Value::as_str).unwrap_or("Stremio Addon");
    let addon_desc = val
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let repo_id = format!("stremio-{}", slugify(addon_id, 52));
    let base_url = strip_manifest_base(manifest_url);

    struct CatalogFetchTarget {
        idx: usize,
        c_type: String,
        section_name: String,
        url: String,
        forced_genre: Option<String>,
    }

    let mut base_targets: Vec<CatalogFetchTarget> = Vec::new();
    let mut genre_pools: Vec<(String, String, String, Vec<String>)> = Vec::new();

    if let Some(catalogs) = val.get("catalogs").and_then(Value::as_array) {
        for cat in catalogs {
            let Some(c_type) = cat.get("type").and_then(Value::as_str) else {
                continue;
            };
            let Some(c_id) = cat.get("id").and_then(Value::as_str) else {
                continue;
            };
            let mut requires_non_genre_extra = false;
            let mut requires_genre_extra = false;
            if let Some(extra_arr) = cat.get("extra").and_then(Value::as_array) {
                for e in extra_arr {
                    if e.get("isRequired").and_then(Value::as_bool) == Some(true) {
                        let e_name = e.get("name").and_then(Value::as_str).unwrap_or("");
                        if e_name.eq_ignore_ascii_case("genre") {
                            requires_genre_extra = true;
                        } else {
                            requires_non_genre_extra = true;
                        }
                    }
                }
            }
            if requires_non_genre_extra {
                continue;
            }
            let section_name = format_catalog_section_name(
                cat.get("name").and_then(Value::as_str),
                c_id,
                c_type,
            );

            if !requires_genre_extra && base_targets.len() < 12 {
                let idx = base_targets.len();
                let url = format!(
                    "{base_url}/catalog/{}/{}.json",
                    encode_path_segment(c_type),
                    encode_path_segment(c_id)
                );
                base_targets.push(CatalogFetchTarget {
                    idx,
                    c_type: c_type.to_string(),
                    section_name: section_name.clone(),
                    url,
                    forced_genre: None,
                });
            }

            let genre_opts = extract_catalog_genre_options(cat);
            if !genre_opts.is_empty() && genre_pools.len() < 12 {
                genre_pools.push((
                    c_type.to_string(),
                    c_id.to_string(),
                    section_name,
                    genre_opts,
                ));
            }
        }
    }

    let mut targets = base_targets;
    let mut genre_targets_added = 0usize;
    let max_genre_targets = 28usize;
    let max_depth = genre_pools.iter().map(|(_, _, _, opts)| opts.len()).max().unwrap_or(0);
    'round_robin: for depth in 0..max_depth {
        for (c_type, c_id, section_name, opts) in &genre_pools {
            if genre_targets_added >= max_genre_targets || targets.len() >= 40 {
                break 'round_robin;
            }
            let Some(genre_opt) = opts.get(depth) else {
                continue;
            };
            let idx = targets.len();
            let url = format!(
                "{base_url}/catalog/{}/{}/genre={}.json",
                encode_path_segment(c_type),
                encode_path_segment(c_id),
                encode_path_segment(genre_opt)
            );
            targets.push(CatalogFetchTarget {
                idx,
                c_type: c_type.clone(),
                section_name: genre_opt.clone(),
                url,
                forced_genre: Some(genre_opt.clone()),
            });
            let _ = section_name;
            genre_targets_added += 1;
        }
    }

    let mut seen_target_urls: HashSet<String> = HashSet::new();
    targets.retain(|t| seen_target_urls.insert(t.url.clone()));
    let total_targets = targets.len();

    let http = build_http_client(18);
    let sem = Arc::new(Semaphore::new(4));
    let mut join_set = JoinSet::new();
    for target in targets {
        let client = http.clone();
        let sem_clone = sem.clone();
        join_set.spawn(async move {
            for attempt in 0..2 {
                let Ok(permit) = sem_clone.clone().acquire_owned().await else {
                    return None;
                };
                let resp_res = client.get(&target.url).send().await;
                let mut retry_delay_ms = 800u64;
                let mut should_retry = false;

                match resp_res {
                    Ok(resp) => {
                        let status = resp.status();
                        if status.is_success() {
                            match resp.json::<Value>().await {
                                Ok(body) => {
                                    drop(permit);
                                    return Some((
                                        target.idx,
                                        target.c_type,
                                        target.section_name,
                                        target.forced_genre,
                                        body,
                                    ));
                                }
                                Err(err) => {
                                    diagnostics::log_warn(
                                        "stremio",
                                        format!(
                                            "catalog {}/{} ({}) JSON decode failed: {}",
                                            target.c_type,
                                            target.section_name,
                                            redacted_addon_host(&target.url),
                                            summarize_reqwest_err(err)
                                        ),
                                    );
                                    should_retry = attempt == 0;
                                }
                            }
                        } else {
                            diagnostics::log_warn(
                                "stremio",
                                format!(
                                    "catalog {}/{} ({}) returned HTTP {}",
                                    target.c_type,
                                    target.section_name,
                                    redacted_addon_host(&target.url),
                                    status.as_u16()
                                ),
                            );
                            if status.as_u16() == 429 || status.is_server_error() {
                                if status.as_u16() == 429 {
                                    if let Some(secs) = resp
                                        .headers()
                                        .get("retry-after")
                                        .and_then(|v| v.to_str().ok())
                                        .and_then(|s| s.trim().parse::<u64>().ok())
                                    {
                                        retry_delay_ms = secs.clamp(1, 4) * 1000;
                                    }
                                }
                                should_retry = attempt == 0;
                            }
                        }
                    }
                    Err(err) => {
                        diagnostics::log_warn(
                            "stremio",
                            format!(
                                "catalog {}/{} ({}) request failed: {}",
                                target.c_type,
                                target.section_name,
                                redacted_addon_host(&target.url),
                                summarize_reqwest_err(err)
                            ),
                        );
                        should_retry = attempt == 0;
                    }
                }

                drop(permit);
                if !should_retry {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(retry_delay_ms)).await;
            }
            None
        });
    }

    let mut collected_catalogs: Vec<(usize, String, String, Option<String>, Value)> = Vec::new();
    while let Some(res) = join_set.join_next().await {
        if let Ok(Some(entry)) = res {
            collected_catalogs.push(entry);
        }
    }
    let succeeded_targets = collected_catalogs.len();
    collected_catalogs.sort_by_key(|(idx, _, _, _, _)| *idx);

    let mut items: Vec<MediaItem> = Vec::new();
    let mut id_to_idx: HashMap<String, usize> = HashMap::new();

    for (_idx, fallback_type, section_name, forced_genre, body) in collected_catalogs {
        let Some(metas) = body
            .get("metas")
            .or_else(|| body.get("items"))
            .or_else(|| body.get("results"))
            .and_then(Value::as_array)
            .or_else(|| body.as_array())
        else {
            continue;
        };
        for meta in metas {
            let Some(item_id) = meta.get("id").and_then(Value::as_str) else {
                continue;
            };
            let title_str = meta
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    meta.get("title")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                });
            let title = match title_str {
                Some(t) => t.to_string(),
                None => {
                    let clean_id = item_id.split(':').next_back().unwrap_or(item_id).trim();
                    let is_opaque_id = clean_id.is_empty()
                        || (clean_id.starts_with("tt")
                            && clean_id[2..].chars().all(|c| c.is_ascii_digit()))
                        || clean_id.chars().all(|c| c.is_ascii_digit());
                    if is_opaque_id || !clean_id.chars().any(|c| c.is_ascii_alphabetic()) {
                        continue;
                    }
                    format_catalog_section_name(None, clean_id, &fallback_type)
                }
            };
            let m_type = meta
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or(&fallback_type);
            let mut category = map_stremio_type_to_category(m_type);
            let poster_url = meta
                .get("poster")
                .and_then(Value::as_str)
                .and_then(|u| validate_http_url(u, "poster").ok());
            let backdrop_url = meta
                .get("background")
                .and_then(Value::as_str)
                .and_then(|u| validate_http_url(u, "background").ok());
            let rating = extract_meta_rating(meta.get("imdbRating"));
            let mut genres = extract_meta_genres(meta);
            if let Some(ref fg) = forced_genre {
                let trimmed = fg.trim();
                if !trimmed.is_empty()
                    && !genres.iter().any(|existing| existing.eq_ignore_ascii_case(trimmed))
                {
                    genres.insert(0, trimmed.chars().take(40).collect());
                }
            }

            let sec_lower = section_name.trim().to_ascii_lowercase();
            let section_is_anime = sec_lower == "anime"
                || sec_lower.starts_with("anime ")
                || (sec_lower.contains("anime")
                    && !sec_lower.contains("movie")
                    && !sec_lower.contains("series")
                    && !sec_lower.contains("all"));
            let country = meta
                .get("country")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let is_anime_flagged = m_type.eq_ignore_ascii_case("anime")
                || section_is_anime
                || genres.iter().any(|g| g.eq_ignore_ascii_case("anime"))
                || crate::enrichment::is_japanese_animation(&genres, country);
            if is_anime_flagged {
                if category != MediaCategory::Live {
                    category = MediaCategory::Anime;
                }
                if !genres.iter().any(|g| g.eq_ignore_ascii_case("anime")) {
                    genres.insert(0, "Anime".to_string());
                }
            }
            let description = meta
                .get("description")
                .and_then(Value::as_str)
                .map(|s| s.chars().take(1000).collect());
            let year = meta
                .get("releaseInfo")
                .and_then(Value::as_str)
                .and_then(parse_year_prefix);
            let mut audio_languages = extract_meta_audio_languages(meta, &title);
            for inferred in infer_languages_from_genres_and_section(&genres, Some(&section_name)) {
                push_unique_audio_lang(&mut audio_languages, inferred);
            }

            if let Some(&existing_idx) = id_to_idx.get(item_id) {
                let existing = &mut items[existing_idx];
                for g in genres {
                    if existing.genres.len() >= 8 {
                        break;
                    }
                    if !existing.genres.iter().any(|eg| eg.eq_ignore_ascii_case(&g)) {
                        existing.genres.push(g);
                    }
                }
                for lang in audio_languages {
                    if existing.audio_languages.len() >= 8 {
                        break;
                    }
                    if !existing
                        .audio_languages
                        .iter()
                        .any(|el| el.eq_ignore_ascii_case(&lang))
                    {
                        existing.audio_languages.push(lang);
                    }
                }
                if is_anime_flagged && existing.category != MediaCategory::Live {
                    existing.category = MediaCategory::Anime;
                }
                if existing.poster_url.is_none() {
                    existing.poster_url = poster_url;
                }
                if existing.backdrop_url.is_none() {
                    existing.backdrop_url = backdrop_url;
                }
                if existing.rating.is_none() {
                    existing.rating = rating;
                }
                if existing.description.is_none() {
                    existing.description = description;
                }
                if existing.year.is_none() {
                    existing.year = year;
                }
                if existing.stremio_type.is_none() {
                    existing.stremio_type = Some(m_type.to_string());
                }
                continue;
            }

            let tmdb_id = meta
                .get("moviedb_id")
                .or_else(|| meta.get("tmdb_id"))
                .or_else(|| meta.get("tmdbId"))
                .and_then(json_u64)
                .or_else(|| parse_tmdb_prefix_id(item_id));
            let external_ids = if item_id.starts_with("tt") || tmdb_id.is_some() {
                Some(ExternalIds {
                    imdb_id: item_id.starts_with("tt").then(|| item_id.to_string()),
                    tmdb_id,
                    ..Default::default()
                })
            } else {
                None
            };

            audio_languages.truncate(8);
            id_to_idx.insert(item_id.to_string(), items.len());
            items.push(MediaItem {
                id: item_id.to_string(),
                title,
                category,
                stream_url: None,
                stream_type: Some(StreamType::Hls),
                quality: QualityBadge::Hls,
                sources: None,
                seasons: None,
                poster_url,
                aspect_ratio: if category == MediaCategory::Live {
                    AspectRatio::Landscape
                } else {
                    AspectRatio::Poster
                },
                description,
                year,
                duration_label: None,
                external_ids,
                section: Some(section_name.clone()),
                backdrop_url,
                rating,
                genres,
                audio_languages,
                stremio_type: Some(m_type.to_string()),
            });
        }
    }

    let repo = PluginRepository {
        repo_version: 1,
        id: repo_id,
        name: addon_name.to_string(),
        description: if addon_desc.is_empty() {
            format!("Stremio addon ({} catalog items)", items.len())
        } else {
            addon_desc
        },
        author: Some("Stremio Addon".to_string()),
        updated_at: Some(Utc::now().format("%Y-%m-%d").to_string()),
        items,
    };

    Ok(StremioFetchOutcome {
        repo,
        total_targets,
        succeeded_targets,
    })
}

fn manifest_supports_resource(
    manifest: &Value,
    resource_name: &str,
    stremio_type: &str,
    item_id: &str,
) -> bool {
    let Some(resources) = manifest.get("resources").and_then(Value::as_array) else {
        return false;
    };

    let global_types_ok = manifest
        .get("types")
        .and_then(Value::as_array)
        .is_none_or(|arr| arr.iter().any(|t| t.as_str() == Some(stremio_type)));

    let global_prefix_ok = manifest
        .get("idPrefixes")
        .and_then(Value::as_array)
        .is_none_or(|arr| {
            arr.is_empty()
                || arr
                    .iter()
                    .filter_map(Value::as_str)
                    .any(|p| item_id.starts_with(p))
        });

    for res in resources {
        if let Some(name) = res.as_str() {
            if name == resource_name && global_types_ok && global_prefix_ok {
                return true;
            }
        } else if let Some(obj) = res.as_object() {
            if obj.get("name").and_then(Value::as_str) != Some(resource_name) {
                continue;
            }
            let types_ok = obj
                .get("types")
                .and_then(Value::as_array)
                .map_or(global_types_ok, |arr| {
                    arr.iter().any(|t| t.as_str() == Some(stremio_type))
                });
            let prefix_ok = obj
                .get("idPrefixes")
                .and_then(Value::as_array)
                .map_or(global_prefix_ok, |arr| {
                    arr.is_empty()
                        || arr
                            .iter()
                            .filter_map(Value::as_str)
                            .any(|p| item_id.starts_with(p))
                });
            if types_ok && prefix_ok {
                return true;
            }
        }
    }
    false
}

fn collect_manifest_resource_types(
    manifest: &Value,
    resource_name: &str,
    item_id: &str,
) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let Some(resources) = manifest.get("resources").and_then(Value::as_array) else {
        return out;
    };

    let global_prefix_ok = manifest
        .get("idPrefixes")
        .and_then(Value::as_array)
        .is_none_or(|arr| {
            arr.is_empty()
                || arr
                    .iter()
                    .filter_map(Value::as_str)
                    .any(|p| item_id.starts_with(p))
        });

    let push_type = |dest: &mut Vec<String>, raw: &str| {
        let trimmed = raw.trim();
        if !trimmed.is_empty()
            && !dest
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(trimmed))
        {
            dest.push(trimmed.to_string());
        }
    };

    let collect_global_types = |dest: &mut Vec<String>| {
        let mut had_manifest_types = false;
        if let Some(arr) = manifest.get("types").and_then(Value::as_array) {
            for t in arr.iter().filter_map(Value::as_str) {
                had_manifest_types = true;
                push_type(dest, t);
            }
        }
        if !had_manifest_types {
            if let Some(cats) = manifest.get("catalogs").and_then(Value::as_array) {
                for c in cats {
                    if let Some(t) = c.get("type").and_then(Value::as_str) {
                        push_type(dest, t);
                    }
                }
            }
        }
    };

    for res in resources {
        if let Some(name) = res.as_str() {
            if name == resource_name && global_prefix_ok {
                collect_global_types(&mut out);
            }
        } else if let Some(obj) = res.as_object() {
            if obj.get("name").and_then(Value::as_str) != Some(resource_name) {
                continue;
            }
            let prefix_ok = obj
                .get("idPrefixes")
                .and_then(Value::as_array)
                .map_or(global_prefix_ok, |arr| {
                    arr.is_empty()
                        || arr
                            .iter()
                            .filter_map(Value::as_str)
                            .any(|p| item_id.starts_with(p))
                });
            if !prefix_ok {
                continue;
            }
            if let Some(arr) = obj.get("types").and_then(Value::as_array) {
                for t in arr.iter().filter_map(Value::as_str) {
                    push_type(&mut out, t);
                }
            } else {
                collect_global_types(&mut out);
            }
        }
    }

    out
}

fn build_candidate_stremio_types(
    preferred: &str,
    manifest: &Value,
    resource_name: &str,
    item_id: &str,
) -> Vec<String> {
    let mut candidates: Vec<String> = Vec::new();
    let mut push_cand = |raw: &str| {
        let trimmed = raw.trim();
        if !trimmed.is_empty()
            && manifest_supports_resource(manifest, resource_name, trimmed, item_id)
            && !candidates
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(trimmed))
        {
            candidates.push(trimmed.to_string());
        }
    };

    if !preferred.trim().is_empty() {
        push_cand(preferred);
    }
    for t in collect_manifest_resource_types(manifest, resource_name, item_id) {
        push_cand(&t);
    }
    for fallback in ["movie", "series", "other", "anime", "tv", "channel"] {
        push_cand(fallback);
    }

    candidates
}

fn is_meaningful_stremio_meta(meta: &Value) -> bool {
    let has_videos = meta
        .get("videos")
        .and_then(Value::as_array)
        .is_some_and(|arr| !arr.is_empty());
    if has_videos {
        return true;
    }
    let has_desc = meta
        .get("description")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.trim().is_empty());
    let has_art = meta
        .get("poster")
        .or_else(|| meta.get("background"))
        .and_then(Value::as_str)
        .is_some_and(|s| !s.trim().is_empty());
    has_desc || has_art
}

fn parse_tmdb_prefix_id(raw: &str) -> Option<u64> {
    let trimmed = raw.trim();
    if trimmed.len() <= 5 || !trimmed[..5].eq_ignore_ascii_case("tmdb:") {
        return None;
    }
    let rest = &trimmed[5..];
    let first = rest.split(':').next()?.trim();
    first.parse::<u64>().ok().filter(|&n| n > 0)
}

fn json_u64(val: &Value) -> Option<u64> {
    val.as_u64()
        .or_else(|| val.as_i64().filter(|&n| n >= 0).map(|n| n as u64))
        .or_else(|| val.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
}

pub async fn resolve_stremio_meta(
    addons: &[(String, String, String)],
    owner_plugin_id: &str,
    stremio_type: &str,
    item_id: &str,
) -> Option<StremioMetaResolved> {
    let http = build_http_client(6);

    // Prioritize the addon that owns this catalog item before racing fallbacks in parallel
    let mut ordered: Vec<&(String, String, String)> = addons.iter().collect();
    ordered.sort_by_key(|(repo_id, _, _)| if repo_id == owner_plugin_id { 0 } else { 1 });

    let mut fallback_meta: Option<StremioMetaResolved> = None;
    let mut rest_urls: Vec<(String, String)> = Vec::new();
    let mut primary_url: Option<(String, String)> = None;

    for (idx, (_repo_id, source_url, raw_manifest)) in ordered.iter().enumerate() {
        let Ok(manifest) = serde_json::from_str::<Value>(raw_manifest) else {
            continue;
        };
        let base_url = strip_manifest_base(source_url);
        let candidate_types = build_candidate_stremio_types(stremio_type, &manifest, "meta", item_id);

        for cand_type in candidate_types {
            let url = format!(
                "{base_url}/meta/{}/{}.json",
                encode_path_segment(&cand_type),
                encode_path_segment(item_id)
            );
            if idx == 0 && primary_url.is_none() && cand_type.eq_ignore_ascii_case(stremio_type) {
                primary_url = Some((cand_type, url));
            } else {
                rest_urls.push((cand_type, url));
            }
        }
    }

    if let Some((cand_type, url)) = primary_url {
        let host = redacted_addon_host(&url);
        match http.get(&url).timeout(Duration::from_secs(18)).send().await {
            Ok(resp) => {
                let status = resp.status();
                if status.is_success() {
                    match resp.json::<Value>().await {
                        Ok(body) => {
                            if let Some(meta) = body
                                .get("meta")
                                .filter(|m| m.as_object().is_some_and(|obj| !obj.is_empty()))
                            {
                                let mut resolved = parse_stremio_meta_value(meta);
                                resolved.resolved_type = Some(cand_type);
                                if is_meaningful_stremio_meta(meta) {
                                    return Some(resolved);
                                }
                                fallback_meta = Some(resolved);
                            }
                        }
                        Err(err) => {
                            diagnostics::log_warn(
                                "stremio",
                                format!(
                                    "meta {cand_type} ({host}) JSON decode failed: {}",
                                    summarize_reqwest_err(err)
                                ),
                            );
                        }
                    }
                } else {
                    diagnostics::log_warn(
                        "stremio",
                        format!("meta {cand_type} ({host}) returned HTTP {}", status.as_u16()),
                    );
                }
            }
            Err(err) => {
                diagnostics::log_warn(
                    "stremio",
                    format!(
                        "meta {cand_type} ({host}) request failed: {}",
                        summarize_reqwest_err(err)
                    ),
                );
            }
        }
    }

    let mut join = JoinSet::new();
    for (cand_type, url) in rest_urls.into_iter().take(6) {
        let client = http.clone();
        join.spawn(async move {
            let host = redacted_addon_host(&url);
            let resp = match client.get(&url).timeout(Duration::from_secs(18)).send().await {
                Ok(r) => r,
                Err(err) => {
                    diagnostics::log_warn(
                        "stremio",
                        format!(
                            "meta {cand_type} ({host}) request failed: {}",
                            summarize_reqwest_err(err)
                        ),
                    );
                    return None;
                }
            };
            let status = resp.status();
            if !status.is_success() {
                diagnostics::log_warn(
                    "stremio",
                    format!("meta {cand_type} ({host}) returned HTTP {}", status.as_u16()),
                );
                return None;
            }
            let body = match resp.json::<Value>().await {
                Ok(b) => b,
                Err(err) => {
                    diagnostics::log_warn(
                        "stremio",
                        format!(
                            "meta {cand_type} ({host}) JSON decode failed: {}",
                            summarize_reqwest_err(err)
                        ),
                    );
                    return None;
                }
            };
            let meta = body
                .get("meta")
                .filter(|m| m.as_object().is_some_and(|obj| !obj.is_empty()))?;
            let meaningful = is_meaningful_stremio_meta(meta);
            let mut resolved = parse_stremio_meta_value(meta);
            resolved.resolved_type = Some(cand_type);
            Some((meaningful, resolved))
        });
    }

    while let Some(res) = join.join_next().await {
        if let Ok(Some((meaningful, resolved))) = res {
            if meaningful {
                join.abort_all();
                return Some(resolved);
            }
            if fallback_meta.is_none() {
                fallback_meta = Some(resolved);
            }
        }
    }

    fallback_meta
}

fn parse_stremio_meta_value(meta: &Value) -> StremioMetaResolved {
    let meta_type = meta
        .get("type")
        .and_then(Value::as_str)
        .map(ToString::to_string);
    let imdb_id = meta
        .get("imdb_id")
        .or_else(|| meta.get("id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| s.starts_with("tt"))
        .map(ToString::to_string);
    let tmdb_id = meta
        .get("moviedb_id")
        .or_else(|| meta.get("tmdb_id"))
        .or_else(|| meta.get("tmdbId"))
        .and_then(json_u64)
        .filter(|&n| n > 0)
        .or_else(|| {
            meta.get("id")
                .and_then(Value::as_str)
                .and_then(parse_tmdb_prefix_id)
        });
    let description = meta
        .get("description")
        .and_then(Value::as_str)
        .map(ToString::to_string);
    let poster_url = meta
        .get("background")
        .or_else(|| meta.get("poster"))
        .and_then(Value::as_str)
        .and_then(|u| validate_http_url(u, "meta.poster").ok());
    let year = meta
        .get("releaseInfo")
        .and_then(Value::as_str)
        .and_then(parse_year_prefix);
    let meta_title = meta
        .get("name")
        .or_else(|| meta.get("title"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let audio_languages = extract_meta_audio_languages(meta, meta_title);
    let genres = extract_meta_genres(meta);
    let country = meta
        .get("country")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let is_anime = if genres
        .iter()
        .any(|g| g.to_ascii_lowercase().contains("anime"))
        || meta_type
            .as_deref()
            .is_some_and(|t| t.eq_ignore_ascii_case("anime"))
    {
        Some(true)
    } else if !genres.is_empty() && country.is_some() {
        Some(crate::enrichment::is_japanese_animation(&genres, country))
    } else {
        None
    };

    let mut seasons_map: std::collections::BTreeMap<u32, Vec<EpisodeDetail>> =
        std::collections::BTreeMap::new();
    let mut single_video_id: Option<String> = None;

    if let Some(videos) = meta.get("videos").and_then(Value::as_array) {
        if videos.len() == 1 {
            let only_ep = videos[0].get("episode").and_then(json_u64).unwrap_or(0);
            if only_ep == 0 {
                single_video_id = videos[0]
                    .get("id")
                    .and_then(Value::as_str)
                    .map(ToString::to_string);
            }
        }

        if single_video_id.is_none() {
            for (idx, vid) in videos.iter().enumerate() {
                let Some(vid_id) = vid.get("id").and_then(Value::as_str) else {
                    continue;
                };
                let season_num = vid.get("season").and_then(json_u64).unwrap_or(1) as u32;
                let raw_ep = vid.get("episode").and_then(json_u64).unwrap_or(0) as u32;
                let ep_num = if raw_ep > 0 {
                    raw_ep
                } else {
                    (idx + 1) as u32
                };
                let ep_title = vid
                    .get("title")
                    .or_else(|| vid.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or("Episode")
                    .to_string();

                seasons_map.entry(season_num).or_default().push(EpisodeDetail {
                    season_number: season_num,
                    episode_number: ep_num,
                    episode_key: format!("S{season_num:02}E{ep_num:02}"),
                    title: ep_title,
                    duration_label: None,
                    sources: Vec::new(),
                    position_secs: 0.0,
                    duration_secs: 0.0,
                    completed: false,
                    stremio_video_id: Some(vid_id.to_string()),
                });
            }
        }
    }

    let mut seasons: Vec<SeasonDetail> = seasons_map
        .into_iter()
        .map(|(season_number, mut episodes)| {
            episodes.sort_by_key(|e| e.episode_number);
            let title = if season_number == 0 {
                "Specials".to_string()
            } else {
                format!("Season {season_number}")
            };
            SeasonDetail {
                season_number,
                title: Some(title),
                episodes,
            }
        })
        .collect();
    seasons.sort_by_key(|s| (s.season_number == 0, s.season_number));

    StremioMetaResolved {
        meta_type,
        resolved_type: None,
        imdb_id,
        tmdb_id,
        single_video_id,
        description,
        poster_url,
        year,
        audio_languages,
        is_anime,
        seasons,
    }
}

pub async fn resolve_stremio_streams_and_subs(
    addons: &[(String, String, String)],
    stremio_type: &str,
    video_id: &str,
) -> (Vec<StreamSource>, usize) {
    resolve_stremio_streams_and_subs_with_timeout(addons, stremio_type, video_id, 12).await
}

pub fn any_addon_declares_stream_resource(addons: &[(String, String, String)]) -> bool {
    addons.iter().any(|(_, _, raw_manifest)| {
        serde_json::from_str::<Value>(raw_manifest)
            .ok()
            .and_then(|manifest| {
                manifest
                    .get("resources")
                    .and_then(Value::as_array)
                    .map(|resources| {
                        resources.iter().any(|res| {
                            res.as_str() == Some("stream")
                                || res
                                    .as_object()
                                    .and_then(|obj| obj.get("name"))
                                    .and_then(Value::as_str)
                                    == Some("stream")
                        })
                    })
            })
            .unwrap_or(false)
    })
}

fn any_addon_supports_stream(
    addons: &[(String, String, String)],
    stremio_type: &str,
    video_id: &str,
) -> bool {
    addons.iter().any(|(_, _, raw_manifest)| {
        serde_json::from_str::<Value>(raw_manifest)
            .ok()
            .is_some_and(|manifest| {
                manifest_supports_resource(&manifest, "stream", stremio_type, video_id)
            })
    })
}

pub async fn resolve_stremio_streams_with_fallback(
    addons: &[(String, String, String)],
    primary_type: &str,
    video_id: &str,
) -> (Vec<StreamSource>, usize) {
    let (sources, skipped) = resolve_stremio_streams_and_subs(addons, primary_type, video_id).await;
    if !sources.is_empty() {
        return (sources, skipped);
    }

    let mut total_skipped = skipped;
    let mut fallback_types: Vec<String> = Vec::new();
    let mut push_fallback = |cand: &str| {
        let trimmed = cand.trim();
        if !trimmed.is_empty()
            && !trimmed.eq_ignore_ascii_case(primary_type)
            && !fallback_types
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(trimmed))
            && any_addon_supports_stream(addons, trimmed, video_id)
        {
            fallback_types.push(trimmed.to_string());
        }
    };

    for (_, _, raw_manifest) in addons {
        if let Ok(manifest) = serde_json::from_str::<Value>(raw_manifest) {
            for t in collect_manifest_resource_types(&manifest, "stream", video_id) {
                push_fallback(&t);
            }
        }
    }
    for std_type in ["series", "movie", "other", "anime"] {
        push_fallback(std_type);
    }
    fallback_types.truncate(2);

    if fallback_types.is_empty() {
        return (Vec::new(), total_skipped);
    }

    let mut join = JoinSet::new();
    for alt_type in fallback_types {
        let addons_owned = addons.to_vec();
        let vid = video_id.to_string();
        join.spawn(async move {
            resolve_stremio_streams_and_subs_with_timeout(&addons_owned, &alt_type, &vid, 8).await
        });
    }

    while let Some(res) = join.join_next().await {
        if let Ok((alt_sources, alt_skipped)) = res {
            if !alt_sources.is_empty() {
                join.abort_all();
                return (alt_sources, alt_skipped);
            }
            total_skipped += alt_skipped;
        }
    }

    (Vec::new(), total_skipped)
}

pub async fn resolve_stremio_streams_and_subs_with_timeout(
    addons: &[(String, String, String)],
    stremio_type: &str,
    video_id: &str,
    stream_timeout_secs: u64,
) -> (Vec<StreamSource>, usize) {
    let stream_http = build_http_client(stream_timeout_secs);
    let sub_http = build_http_client(5);
    let mut stream_join = JoinSet::new();
    let mut sub_join = JoinSet::new();

    for (_repo_id, source_url, raw_manifest) in addons {
        let Ok(manifest) = serde_json::from_str::<Value>(raw_manifest) else {
            continue;
        };
        let addon_name = manifest
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("Addon")
            .to_string();
        let base_url = strip_manifest_base(source_url);

        if manifest_supports_resource(&manifest, "stream", stremio_type, video_id) {
            let client = stream_http.clone();
            let url = format!(
                "{base_url}/stream/{}/{}.json",
                encode_path_segment(stremio_type),
                encode_path_segment(video_id)
            );
            let name = addon_name.clone();
            let req_type = stremio_type.to_string();
            stream_join.spawn(async move {
                let host = redacted_addon_host(&url);
                let resp = match client
                    .get(&url)
                    .timeout(Duration::from_secs(stream_timeout_secs))
                    .send()
                    .await
                {
                    Ok(r) => r,
                    Err(err) => {
                        diagnostics::log_warn(
                            "stremio",
                            format!(
                                "stream {req_type} ({name} @ {host}) request failed: {}",
                                summarize_reqwest_err(err)
                            ),
                        );
                        return None;
                    }
                };
                let status = resp.status();
                if !status.is_success() {
                    diagnostics::log_warn(
                        "stremio",
                        format!(
                            "stream {req_type} ({name} @ {host}) returned HTTP {}",
                            status.as_u16()
                        ),
                    );
                    return None;
                }
                let body = match resp.json::<Value>().await {
                    Ok(b) => b,
                    Err(err) => {
                        diagnostics::log_warn(
                            "stremio",
                            format!(
                                "stream {req_type} ({name} @ {host}) JSON decode failed: {}",
                                summarize_reqwest_err(err)
                            ),
                        );
                        return None;
                    }
                };
                let count = body
                    .get("streams")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len);
                if count == 0 {
                    diagnostics::log_info(
                        "stremio",
                        format!("stream {req_type} ({name} @ {host}) returned 0 stream(s)"),
                    );
                }
                Some((name, body))
            });
        }

        if manifest_supports_resource(&manifest, "subtitles", stremio_type, video_id) {
            let client = sub_http.clone();
            let url = format!(
                "{base_url}/subtitles/{}/{}.json",
                encode_path_segment(stremio_type),
                encode_path_segment(video_id)
            );
            sub_join.spawn(async move {
                let resp = client
                    .get(&url)
                    .timeout(Duration::from_secs(5))
                    .send()
                    .await
                    .ok()?;
                if !resp.status().is_success() {
                    return None;
                }
                resp.json::<Value>().await.ok()
            });
        }
    }

    let mut raw_stream_responses: Vec<(String, Value)> = Vec::new();
    while let Some(res) = stream_join.join_next().await {
        if let Ok(Some(entry)) = res {
            raw_stream_responses.push(entry);
        }
    }

    let has_stream_entries = raw_stream_responses.iter().any(|(_, body)| {
        body.get("streams")
            .and_then(Value::as_array)
            .is_some_and(|arr| !arr.is_empty())
    });
    if !has_stream_entries {
        sub_join.abort_all();
        return (Vec::new(), 0);
    }

    let mut addon_subtitles: Vec<SubtitleTrack> = Vec::new();
    let sub_deadline = tokio::time::Instant::now() + Duration::from_millis(1500);
    while !sub_join.is_empty() {
        let remaining = sub_deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            sub_join.abort_all();
            break;
        }
        match tokio::time::timeout(remaining, sub_join.join_next()).await {
            Ok(Some(Ok(Some(body)))) => {
                if let Some(subs) = body.get("subtitles").and_then(Value::as_array) {
                    for s in subs.iter().take(15) {
                        let Some(url) = s
                            .get("url")
                            .and_then(Value::as_str)
                            .and_then(|u| validate_http_url(u, "subtitles.url").ok())
                        else {
                            continue;
                        };
                        let (label, lang) = extract_stremio_subtitle_label_and_lang(
                            s,
                            addon_subtitles.len() + 1,
                        );
                        addon_subtitles.push(SubtitleTrack { label, lang, url });
                    }
                }
            }
            Ok(Some(_)) => {}
            Ok(None) => break,
            Err(_) => {
                sub_join.abort_all();
                break;
            }
        }
    }

    let mut sources: Vec<StreamSource> = Vec::new();
    let mut seen_stream_urls: HashSet<String> = HashSet::new();
    let mut skipped_p2p_count = 0usize;

    for (addon_name, body) in raw_stream_responses {
        let Some(streams) = body.get("streams").and_then(Value::as_array) else {
            continue;
        };

        for s in streams {
            let Some(raw_url) = s.get("url").and_then(Value::as_str) else {
                if s.get("infoHash").is_some() {
                    skipped_p2p_count += 1;
                }
                continue;
            };
            let Ok(valid_url) = validate_http_url(raw_url, "stremio.stream.url") else {
                continue;
            };
            if !seen_stream_urls.insert(valid_url.clone()) {
                continue;
            }

            let stream_name = s
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or(&addon_name);
            let stream_title = s
                .get("title")
                .or_else(|| s.get("description"))
                .and_then(Value::as_str)
                .unwrap_or("Stream");
            let label = format_stremio_stream_label(stream_name, stream_title);

            let stream_type = infer_stremio_stream_type(&valid_url);
            let quality = infer_stremio_quality(&label, &valid_url, stream_type);

            let headers = extract_safe_proxy_headers(s);
            let mut combined_subs: Vec<SubtitleTrack> = Vec::new();
            let mut seen_sub_urls: HashSet<String> = HashSet::new();

            if let Some(inline_subs) = s.get("subtitles").and_then(Value::as_array) {
                for sub in inline_subs {
                    if combined_subs.len() >= 15 {
                        break;
                    }
                    if let Some(url) = sub
                        .get("url")
                        .and_then(Value::as_str)
                        .and_then(|u| validate_http_url(u, "stream.sub.url").ok())
                    {
                        if !seen_sub_urls.insert(url.clone()) {
                            continue;
                        }
                        let (label, lang) = extract_stremio_subtitle_label_and_lang(
                            sub,
                            combined_subs.len() + 1,
                        );
                        combined_subs.push(SubtitleTrack {
                            label,
                            lang,
                            url,
                        });
                    }
                }
            }

            for sub in &addon_subtitles {
                if combined_subs.len() >= 15 {
                    break;
                }
                if seen_sub_urls.insert(sub.url.clone()) {
                    combined_subs.push(sub.clone());
                }
            }

            sources.push(StreamSource {
                label,
                url: valid_url,
                stream_type,
                quality,
                headers,
                subtitles: if combined_subs.is_empty() {
                    None
                } else {
                    Some(combined_subs)
                },
            });
        }
    }

    (sources, skipped_p2p_count)
}

fn extract_stremio_subtitle_label_and_lang(
    sub: &Value,
    fallback_idx: usize,
) -> (String, Option<String>) {
    let lang = sub
        .get("lang")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && !crate::player::embedded::is_opaque_track_title(s))
        .map(ToString::to_string);

    let clean_explicit_label = sub
        .get("label")
        .or_else(|| sub.get("name"))
        .or_else(|| sub.get("title"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && !crate::player::embedded::is_opaque_track_title(s))
        .map(ToString::to_string);

    let label = clean_explicit_label
        .or_else(|| lang.clone())
        .unwrap_or_else(|| format!("Subtitle {fallback_idx}"));

    (label, lang)
}

fn extract_safe_proxy_headers(stream_obj: &Value) -> Option<HashMap<String, String>> {
    let mut out = HashMap::new();

    let header_sources = [
        stream_obj.get("headers").and_then(Value::as_object),
        stream_obj
            .get("behaviorHints")
            .and_then(|b| b.get("headers"))
            .and_then(Value::as_object),
        stream_obj
            .get("behaviorHints")
            .and_then(|b| b.get("proxyHeaders"))
            .and_then(|p| p.get("request").or(Some(p)))
            .and_then(Value::as_object),
    ];

    for source_opt in header_sources.into_iter().flatten() {
        for (k, v) in source_opt {
            let Some(val_str) = v.as_str() else {
                continue;
            };
            if let Ok((canonical, clean_val)) = canonicalize_playback_header(k, val_str) {
                out.insert(canonical, clean_val);
            }
        }
    }

    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

fn parse_year_prefix(raw: &str) -> Option<i32> {
    let digits: String = raw.trim().chars().take(4).collect();
    if digits.len() == 4 && digits.chars().all(|c| c.is_ascii_digit()) {
        digits.parse::<i32>().ok().filter(|&y| (1900..=2100).contains(&y))
    } else {
        None
    }
}

pub fn infer_stremio_stream_type(url: &str) -> StreamType {
    let url_lower = url.to_ascii_lowercase();
    let path_part = url_lower.split('?').next().unwrap_or(&url_lower);
    let path_no_frag = path_part.split('#').next().unwrap_or(path_part);
    if path_no_frag.ends_with(".m3u8")
        || path_no_frag.ends_with(".m3u")
        || url_lower.contains(".m3u8")
    {
        StreamType::Hls
    } else if path_no_frag.ends_with(".mp4")
        || path_no_frag.ends_with(".m4v")
        || path_no_frag.ends_with(".webm")
        || path_no_frag.ends_with(".mkv")
        || path_no_frag.ends_with(".mov")
        || path_no_frag.ends_with(".avi")
    {
        StreamType::Mp4
    } else {
        StreamType::Hls
    }
}

pub fn format_catalog_section_name(
    explicit_name: Option<&str>,
    catalog_id: &str,
    catalog_type: &str,
) -> String {
    if let Some(name) = explicit_name.map(str::trim).filter(|s| !s.is_empty()) {
        return name.chars().take(80).collect();
    }
    let fallback_raw = if catalog_id.trim().is_empty() {
        catalog_type
    } else {
        catalog_id
    };
    let words: Vec<String> = fallback_raw
        .split(['-', '_', '.'])
        .filter(|w| !w.trim().is_empty())
        .map(|w| {
            let mut chars = w.trim().chars();
            match chars.next() {
                Some(first) => {
                    format!("{}{}", first.to_uppercase(), chars.as_str().to_lowercase())
                }
                None => String::new(),
            }
        })
        .collect();
    if words.is_empty() {
        "Featured".to_string()
    } else {
        words.join(" ").chars().take(80).collect()
    }
}

pub fn extract_meta_rating(val: Option<&Value>) -> Option<String> {
    let raw = match val? {
        Value::String(s) => s.trim().to_string(),
        Value::Number(n) => n.as_f64().map(|f| format!("{f:.1}"))?,
        _ => return None,
    };
    let clean = raw.trim();
    if clean.is_empty()
        || clean.eq_ignore_ascii_case("n/a")
        || clean == "0"
        || clean == "0.0"
    {
        None
    } else {
        Some(clean.chars().take(16).collect())
    }
}

fn extract_meta_genres(meta: &Value) -> Vec<String> {
    let Some(arr) = meta
        .get("genres")
        .or_else(|| meta.get("genre"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let mut out: Vec<String> = Vec::new();
    for raw in arr.iter().filter_map(Value::as_str) {
        for part in raw.split('&') {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            let normalized = if trimmed.eq_ignore_ascii_case("science fiction") {
                "Sci-Fi".to_string()
            } else {
                trimmed.chars().take(40).collect()
            };
            if !out.iter().any(|existing| existing.eq_ignore_ascii_case(&normalized)) {
                out.push(normalized);
            }
            if out.len() >= 8 {
                return out;
            }
        }
    }
    out
}

pub fn normalize_audio_language_token(raw: &str) -> Option<String> {
    let mut cleaned = raw.trim();
    if cleaned.is_empty() {
        return None;
    }

    let lower_orig = cleaned.to_ascii_lowercase();
    if lower_orig == "sub"
        || lower_orig == "subs"
        || lower_orig == "subbed"
        || lower_orig == "subtitle"
        || lower_orig == "subtitles"
        || lower_orig.ends_with(" sub")
        || lower_orig.ends_with(" subs")
        || lower_orig.ends_with("-sub")
        || lower_orig.ends_with("-subs")
        || lower_orig.ends_with(" subbed")
    {
        return None;
    }

    match lower_orig.as_str() {
        "dual audio" | "dual-audio" | "dual" => return Some("Dual Audio".to_string()),
        "multi audio" | "multi-audio" => return Some("Multi Audio".to_string()),
        _ => {}
    }

    for suffix in [" dubbed", " dub", " audio", " org"] {
        if lower_orig.ends_with(suffix) && cleaned.len() > suffix.len() {
            cleaned = cleaned[..cleaned.len() - suffix.len()].trim();
            break;
        }
    }

    match cleaned.to_ascii_lowercase().as_str() {
        "en" | "eng" | "english" => Some("English".to_string()),
        "hi" | "hin" | "hindi" => Some("Hindi".to_string()),
        "ko" | "kor" | "korean" => Some("Korean".to_string()),
        "ja" | "jp" | "jpn" | "japanese" => Some("Japanese".to_string()),
        "ta" | "tam" | "tamil" => Some("Tamil".to_string()),
        "te" | "tel" | "telugu" => Some("Telugu".to_string()),
        "ml" | "mal" | "malayalam" => Some("Malayalam".to_string()),
        "kn" | "kan" | "kannada" => Some("Kannada".to_string()),
        "bn" | "ben" | "bengali" | "bangla" => Some("Bengali".to_string()),
        "pa" | "pan" | "punjabi" => Some("Punjabi".to_string()),
        "mr" | "mar" | "marathi" => Some("Marathi".to_string()),
        "gu" | "guj" | "gujarati" => Some("Gujarati".to_string()),
        "ur" | "urd" | "urdu" => Some("Urdu".to_string()),
        "es" | "spa" | "spanish" => Some("Spanish".to_string()),
        "fr" | "fra" | "fre" | "french" => Some("French".to_string()),
        "de" | "deu" | "ger" | "german" => Some("German".to_string()),
        "zh" | "zho" | "chi" | "chinese" => Some("Chinese".to_string()),
        "cmn" | "mandarin" => Some("Mandarin".to_string()),
        "yue" | "cantonese" => Some("Cantonese".to_string()),
        "pt" | "por" | "portuguese" => Some("Portuguese".to_string()),
        "pob" | "pb" | "pt-br" => Some("Portuguese (Brazil)".to_string()),
        "ru" | "rus" | "russian" => Some("Russian".to_string()),
        "it" | "ita" | "italian" => Some("Italian".to_string()),
        "ar" | "ara" | "arabic" => Some("Arabic".to_string()),
        "tr" | "tur" | "turkish" => Some("Turkish".to_string()),
        "th" | "tha" | "thai" => Some("Thai".to_string()),
        "id" | "ind" | "indonesian" => Some("Indonesian".to_string()),
        "vi" | "vie" | "vietnamese" => Some("Vietnamese".to_string()),
        "ms" | "msa" | "may" | "malay" => Some("Malay".to_string()),
        "fil" | "tl" | "tgl" | "filipino" | "tagalog" => Some("Filipino".to_string()),
        "pl" | "pol" | "polish" => Some("Polish".to_string()),
        "nl" | "nld" | "dut" | "dutch" => Some("Dutch".to_string()),
        "sv" | "swe" | "swedish" => Some("Swedish".to_string()),
        "no" | "nor" | "norwegian" => Some("Norwegian".to_string()),
        "da" | "dan" | "danish" => Some("Danish".to_string()),
        "fi" | "fin" | "finnish" => Some("Finnish".to_string()),
        "uk" | "ukr" | "ukrainian" => Some("Ukrainian".to_string()),
        "fa" | "fas" | "per" | "persian" => Some("Persian".to_string()),
        _ => None,
    }
}

fn push_unique_audio_lang(out: &mut Vec<String>, candidate: String) {
    if out.len() >= 8 || candidate.trim().is_empty() {
        return;
    }
    if !out.iter().any(|existing| existing.eq_ignore_ascii_case(&candidate)) {
        out.push(candidate);
    }
}

fn extract_bracketed_segments(text: &str) -> Vec<&str> {
    let mut segments = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let close_char = match bytes[i] {
            b'[' => b']',
            b'(' => b')',
            _ => {
                i += 1;
                continue;
            }
        };
        if let Some(rel_end) = text[i + 1..].find(|c: char| c as u8 == close_char) {
            let inner = text[i + 1..i + 1 + rel_end].trim();
            if !inner.is_empty() {
                segments.push(inner);
            }
            i = i + 2 + rel_end;
        } else {
            i += 1;
        }
    }
    segments
}

pub fn extract_audio_languages_from_title_or_label(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let lower_full = text.to_ascii_lowercase();
    if lower_full.contains("dual audio") || lower_full.contains("dual-audio") {
        push_unique_audio_lang(&mut out, "Dual Audio".to_string());
    }
    if lower_full.contains("multi audio") || lower_full.contains("multi-audio") {
        push_unique_audio_lang(&mut out, "Multi Audio".to_string());
    }

    for seg in extract_bracketed_segments(text) {
        let seg_lower = seg.to_ascii_lowercase();
        if seg_lower.contains("sub") && !seg_lower.contains("dub") && !seg_lower.contains("audio") {
            continue;
        }
        for part in seg.split([',', '/', '|', '&', '+', '·', '-']) {
            if let Some(norm) = normalize_audio_language_token(part) {
                push_unique_audio_lang(&mut out, norm);
            }
        }
    }
    out
}

pub fn extract_audio_languages_from_source_label(label: &str) -> Vec<String> {
    let mut out = extract_audio_languages_from_title_or_label(label);
    for part in label.split([',', '/', '|', '&', '+', '·', '—', '–', '[', ']', '(', ')', ' ']) {
        let trimmed = part.trim();
        if trimmed.len() <= 3 {
            // Only treat short 2-3 letter tokens in free-form source labels as language codes if uppercase
            if !trimmed.chars().all(|c| c.is_ascii_uppercase()) {
                continue;
            }
        }
        if let Some(norm) = normalize_audio_language_token(trimmed) {
            push_unique_audio_lang(&mut out, norm);
        }
    }
    out
}

pub fn country_to_primary_language(raw: &str) -> Option<String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "united states" | "usa" | "u.s.a." | "u.s." | "us" | "united kingdom" | "uk" | "u.k."
        | "great britain" | "england" | "australia" | "new zealand" | "ireland" | "canada" => {
            Some("English".to_string())
        }
        "south korea" | "korea" | "republic of korea" => Some("Korean".to_string()),
        "japan" => Some("Japanese".to_string()),
        "france" => Some("French".to_string()),
        "germany" | "austria" => Some("German".to_string()),
        "spain" | "mexico" | "argentina" | "colombia" | "chile" | "peru" => {
            Some("Spanish".to_string())
        }
        "italy" => Some("Italian".to_string()),
        "brazil" | "portugal" => Some("Portuguese".to_string()),
        "russia" => Some("Russian".to_string()),
        "turkey" => Some("Turkish".to_string()),
        "thailand" => Some("Thai".to_string()),
        "indonesia" => Some("Indonesian".to_string()),
        "vietnam" => Some("Vietnamese".to_string()),
        "poland" => Some("Polish".to_string()),
        "netherlands" => Some("Dutch".to_string()),
        "sweden" => Some("Swedish".to_string()),
        "norway" => Some("Norwegian".to_string()),
        "denmark" => Some("Danish".to_string()),
        "finland" => Some("Finnish".to_string()),
        "china" | "taiwan" | "hong kong" => Some("Chinese".to_string()),
        "philippines" => Some("Filipino".to_string()),
        "egypt" | "saudi arabia" | "united arab emirates" | "uae" | "lebanon" | "jordan" => {
            Some("Arabic".to_string())
        }
        "iran" => Some("Persian".to_string()),
        "ukraine" => Some("Ukrainian".to_string()),
        _ => None,
    }
}

pub fn infer_languages_from_genres_and_section(
    genres: &[String],
    section: Option<&str>,
) -> Vec<String> {
    let mut out = Vec::new();
    let mut tags: Vec<&str> = genres.iter().map(String::as_str).collect();
    if let Some(sec) = section {
        if !sec.trim().is_empty() {
            tags.push(sec);
        }
    }

    for tag in tags {
        let lower = tag.trim().to_ascii_lowercase();
        if lower.is_empty() {
            continue;
        }
        if lower.contains("k-drama") || lower.contains("k drama") || lower.contains("kdrama") {
            push_unique_audio_lang(&mut out, "Korean".to_string());
        }
        if lower.contains("bollywood") {
            push_unique_audio_lang(&mut out, "Hindi".to_string());
        }
        if lower.contains("hollywood") {
            push_unique_audio_lang(&mut out, "English".to_string());
        }
        for part in tag.split([',', '/', '|', '&', '+', '·', '—', '–', '[', ']', '(', ')', ' ', '-']) {
            let trimmed = part.trim();
            if trimmed.len() <= 3 && !trimmed.chars().all(|c| c.is_ascii_uppercase()) {
                continue;
            }
            if let Some(norm) = normalize_audio_language_token(trimmed) {
                push_unique_audio_lang(&mut out, norm);
            }
        }
    }

    out
}

fn strip_bracket_tags(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;
    for ch in raw.chars() {
        match ch {
            '[' => bracket_depth += 1,
            ']' => bracket_depth = bracket_depth.saturating_sub(1),
            '(' => paren_depth += 1,
            ')' => paren_depth = paren_depth.saturating_sub(1),
            _ if paren_depth == 0 && bracket_depth == 0 => out.push(ch),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn normalize_match_title(raw: &str) -> String {
    let stripped = strip_bracket_tags(raw);
    let mut out = String::with_capacity(stripped.len());
    let mut prev_space = true;
    for ch in stripped.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_space = false;
        } else if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    out.trim().to_string()
}

fn extract_meta_audio_languages(meta: &Value, title: &str) -> Vec<String> {
    let mut out = Vec::new();

    for key in ["language", "languages", "audioLanguages", "audio"] {
        let Some(val) = meta.get(key) else {
            continue;
        };
        match val {
            Value::String(s) => {
                for part in s.split([',', '/', '|', '&']) {
                    if let Some(norm) = normalize_audio_language_token(part) {
                        push_unique_audio_lang(&mut out, norm);
                    }
                }
            }
            Value::Array(arr) => {
                for entry in arr.iter().filter_map(Value::as_str) {
                    for part in entry.split([',', '/', '|', '&']) {
                        if let Some(norm) = normalize_audio_language_token(part) {
                            push_unique_audio_lang(&mut out, norm);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    if let Some(links) = meta.get("links").and_then(Value::as_array) {
        for link in links {
            let cat = link.get("category").and_then(Value::as_str).unwrap_or("");
            if cat.eq_ignore_ascii_case("language") {
                if let Some(name) = link.get("name").and_then(Value::as_str) {
                    if let Some(norm) = normalize_audio_language_token(name) {
                        push_unique_audio_lang(&mut out, norm);
                    }
                }
            }
        }
    }

    for lang in extract_audio_languages_from_title_or_label(title) {
        push_unique_audio_lang(&mut out, lang);
    }

    if out.is_empty() {
        if let Some(country_val) = meta.get("country") {
            match country_val {
                Value::String(s) => {
                    for part in s.split([',', '/']) {
                        if let Some(lang) = country_to_primary_language(part) {
                            push_unique_audio_lang(&mut out, lang);
                        }
                    }
                }
                Value::Array(arr) => {
                    for entry in arr.iter().filter_map(Value::as_str) {
                        for part in entry.split([',', '/']) {
                            if let Some(lang) = country_to_primary_language(part) {
                                push_unique_audio_lang(&mut out, lang);
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        if let Some(links) = meta.get("links").and_then(Value::as_array) {
            for link in links {
                let cat = link.get("category").and_then(Value::as_str).unwrap_or("");
                if cat.eq_ignore_ascii_case("country") {
                    if let Some(name) = link.get("name").and_then(Value::as_str) {
                        if let Some(lang) = country_to_primary_language(name) {
                            push_unique_audio_lang(&mut out, lang);
                        }
                    }
                }
            }
        }
    }

    out
}

async fn fetch_cinemeta_meta_languages(
    http: &Client,
    stremio_type: &str,
    imdb_id: &str,
    title: &str,
) -> Vec<String> {
    let url = format!(
        "https://v3-cinemeta.strem.io/meta/{}/{}.json",
        encode_path_segment(stremio_type),
        encode_path_segment(imdb_id)
    );
    let Ok(resp) = http.get(&url).send().await else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(body) = resp.json::<Value>().await else {
        return Vec::new();
    };
    let Some(meta) = body.get("meta") else {
        return Vec::new();
    };
    extract_meta_audio_languages(meta, title)
}

pub async fn enrich_item_language_from_metadata(
    http: &Client,
    addons: &[(String, String, String)],
    item: &CatalogItem,
) -> (Vec<String>, Option<String>) {
    let mut local = extract_audio_languages_from_title_or_label(&item.title);
    for lang in infer_languages_from_genres_and_section(&item.genres, item.section.as_deref()) {
        push_unique_audio_lang(&mut local, lang);
    }
    if !local.is_empty() {
        return (local, None);
    }

    let cinemeta_primary = map_category_to_stremio_type(item.category);
    let cinemeta_alt = if cinemeta_primary == "series" {
        "movie"
    } else {
        "series"
    };

    if let Some(tt_id) = item
        .external_ids
        .imdb_id
        .as_deref()
        .map(str::trim)
        .filter(|s| s.starts_with("tt"))
    {
        for cand_type in [cinemeta_primary, cinemeta_alt] {
            let langs = fetch_cinemeta_meta_languages(http, cand_type, tt_id, &item.title).await;
            if !langs.is_empty() {
                return (langs, None);
            }
        }
    }

    // Query the owning addon's /meta endpoint for direct language metadata or linked IMDb ID
    if let Some((_, source_url, raw_manifest)) =
        addons.iter().find(|(repo_id, _, _)| repo_id == &item.plugin_id)
    {
        if let Ok(manifest) = serde_json::from_str::<Value>(raw_manifest) {
            let base_url = strip_manifest_base(source_url);
            let preferred_type = item
                .stremio_type
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(cinemeta_primary);
            for cand_type in build_candidate_stremio_types(preferred_type, &manifest, "meta", &item.item_id) {
                let url = format!(
                    "{base_url}/meta/{}/{}.json",
                    encode_path_segment(&cand_type),
                    encode_path_segment(&item.item_id)
                );
                let Ok(resp) = http.get(&url).send().await else {
                    continue;
                };
                if !resp.status().is_success() {
                    continue;
                }
                let Ok(body) = resp.json::<Value>().await else {
                    continue;
                };
                let Some(meta) = body
                    .get("meta")
                    .filter(|m| m.as_object().is_some_and(|obj| !obj.is_empty()))
                else {
                    continue;
                };
                let found_imdb = meta
                    .get("imdb_id")
                    .or_else(|| meta.get("id"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| s.starts_with("tt"))
                    .map(ToString::to_string);

                let langs = extract_meta_audio_languages(meta, &item.title);
                if !langs.is_empty() {
                    return (langs, found_imdb);
                }
                if let Some(ref tt) = found_imdb {
                    let cm_types = if cand_type.eq_ignore_ascii_case("series") {
                        ["series", "movie"]
                    } else if cand_type.eq_ignore_ascii_case("movie") {
                        ["movie", "series"]
                    } else {
                        [cinemeta_primary, cinemeta_alt]
                    };
                    for cm_type in cm_types {
                        let cm_langs =
                            fetch_cinemeta_meta_languages(http, cm_type, tt, &item.title).await;
                        if !cm_langs.is_empty() {
                            return (cm_langs, Some(tt.clone()));
                        }
                    }
                }
                if is_meaningful_stremio_meta(meta) {
                    break;
                }
            }
        }
    }

    // Final fallback: exact-title Cinemeta search match
    let clean_title = strip_bracket_tags(&item.title);
    let target_norm = normalize_match_title(&clean_title);
    if target_norm.len() >= 2 {
        for cand_type in [cinemeta_primary, cinemeta_alt] {
            let search_url = format!(
                "https://v3-cinemeta.strem.io/catalog/{}/top/search={}.json",
                encode_path_segment(cand_type),
                encode_path_segment(&clean_title)
            );
            let Ok(resp) = http.get(&search_url).send().await else {
                continue;
            };
            if !resp.status().is_success() {
                continue;
            }
            let Ok(body) = resp.json::<Value>().await else {
                continue;
            };
            let Some(metas) = body.get("metas").and_then(Value::as_array) else {
                continue;
            };

            let matched = metas.iter().find(|m| {
                let candidate_name = m
                    .get("name")
                    .or_else(|| m.get("title"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if normalize_match_title(candidate_name) != target_norm {
                    return false;
                }
                if let (Some(item_yr), Some(meta_yr)) = (
                    item.year,
                    m.get("releaseInfo")
                        .and_then(Value::as_str)
                        .and_then(parse_year_prefix),
                ) {
                    (meta_yr - item_yr).abs() <= 1
                } else {
                    true
                }
            });

            if let Some(m) = matched {
                let matched_id = m.get("id").and_then(Value::as_str).map(str::trim);
                let direct_langs = extract_meta_audio_languages(m, &item.title);
                if !direct_langs.is_empty() {
                    let tt_opt = matched_id
                        .filter(|id| id.starts_with("tt"))
                        .map(ToString::to_string);
                    return (direct_langs, tt_opt);
                }
                if let Some(id) = matched_id {
                    let cm_langs =
                        fetch_cinemeta_meta_languages(http, cand_type, id, &item.title).await;
                    if !cm_langs.is_empty() {
                        let tt_opt = id.starts_with("tt").then(|| id.to_string());
                        return (cm_langs, tt_opt);
                    }
                }
            }
        }
    }

    (Vec::new(), None)
}

pub fn format_stremio_stream_label(stream_name: &str, stream_title: &str) -> String {
    let normalize_lines = |raw: &str| -> String {
        raw.lines()
            .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    };

    let clean_name = normalize_lines(stream_name);
    let clean_title = normalize_lines(stream_title);
    let combined = match (clean_name.is_empty(), clean_title.is_empty()) {
        (false, false) if !clean_name.eq_ignore_ascii_case(&clean_title) => {
            format!("{clean_name} — {clean_title}")
        }
        (false, _) => clean_name,
        (_, false) => clean_title,
        (true, true) => "Stream".to_string(),
    };

    combined.chars().take(320).collect()
}

fn has_quality_token(text: &str, token: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let token_lower = token.to_ascii_lowercase();
    lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|part| part == token_lower)
}

pub fn infer_stremio_quality(label: &str, url: &str, stream_type: StreamType) -> QualityBadge {
    let detect = |text: &str| -> Option<QualityBadge> {
        if has_quality_token(text, "2160p")
            || has_quality_token(text, "4k")
            || has_quality_token(text, "uhd")
        {
            Some(QualityBadge::Uhd4k)
        } else if has_quality_token(text, "1080p") || has_quality_token(text, "fhd") {
            Some(QualityBadge::Fhd1080p)
        } else if has_quality_token(text, "720p") || has_quality_token(text, "hd") {
            Some(QualityBadge::Hd720p)
        } else if has_quality_token(text, "480p")
            || has_quality_token(text, "360p")
            || has_quality_token(text, "sd")
        {
            Some(QualityBadge::Sd)
        } else {
            None
        }
    };

    if let Some(q) = detect(label) {
        return q;
    }
    if let Some(q) = detect(url) {
        return q;
    }
    if stream_type == StreamType::Hls {
        QualityBadge::Hls
    } else {
        QualityBadge::Sd
    }
}

pub fn extract_catalog_genre_options(cat: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push_opt = |raw: &str| {
        let trimmed = raw.trim();
        if !trimmed.is_empty() && !out.iter().any(|e| e.eq_ignore_ascii_case(trimmed)) {
            out.push(trimmed.to_string());
        }
    };

    if let Some(extra_arr) = cat.get("extra").and_then(Value::as_array) {
        for e in extra_arr {
            if e.get("name").and_then(Value::as_str) == Some("genre") {
                if let Some(opts) = e.get("options").and_then(Value::as_array) {
                    for opt in opts.iter().filter_map(Value::as_str) {
                        push_opt(opt);
                    }
                }
            }
        }
    }

    if let Some(legacy_genres) = cat.get("genres").and_then(Value::as_array) {
        for opt in legacy_genres.iter().filter_map(Value::as_str) {
            push_opt(opt);
        }
    }

    out
}

pub(crate) fn collect_searchable_catalog_targets(
    addons: &[(String, String, String)],
    category: &str,
    query: &str,
) -> Vec<(String, String, String, String)> {
    let trimmed_q = query.trim();
    if trimmed_q.len() < 2 {
        return Vec::new();
    }
    let cat_lower = category.trim().to_ascii_lowercase();

    let mut ordered: Vec<&(String, String, String)> = addons.iter().collect();
    ordered.sort_by_key(|(repo_id, source_url, _)| {
        let is_cinemeta = source_url.to_ascii_lowercase().contains("v3-cinemeta.strem.io")
            || repo_id.to_ascii_lowercase().contains("cinemeta");
        if is_cinemeta { 0u8 } else { 1u8 }
    });

    let encoded_q = encode_path_segment(trimmed_q);
    let mut targets: Vec<(String, String, String, String)> = Vec::new();
    let mut seen_urls: HashSet<String> = HashSet::new();

    for (repo_id, source_url, raw_manifest) in ordered {
        if targets.len() >= 12 {
            break;
        }
        let Ok(manifest) = serde_json::from_str::<Value>(raw_manifest) else {
            continue;
        };
        let addon_name = manifest
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Stremio Addon")
            .to_string();
        let base_url = strip_manifest_base(source_url);
        let Some(catalogs) = manifest.get("catalogs").and_then(Value::as_array) else {
            continue;
        };

        let mut per_repo_type_count: HashMap<String, usize> = HashMap::new();
        for cat in catalogs {
            if targets.len() >= 12 {
                break;
            }
            let Some(c_type) = cat.get("type").and_then(Value::as_str).map(str::trim) else {
                continue;
            };
            let Some(c_id) = cat.get("id").and_then(Value::as_str).map(str::trim) else {
                continue;
            };
            if c_type.is_empty() || c_id.is_empty() {
                continue;
            }

            let c_type_lower = c_type.to_ascii_lowercase();
            let type_ok = match cat_lower.as_str() {
                "movies" => c_type_lower == "movie",
                "series" => c_type_lower == "series",
                "anime" => matches!(c_type_lower.as_str(), "anime" | "series" | "movie"),
                "live" => matches!(c_type_lower.as_str(), "tv" | "channel"),
                _ => true,
            };
            if !type_ok {
                continue;
            }

            let mut supports_search = false;
            let mut has_other_required = false;
            if let Some(extra_arr) = cat.get("extra").and_then(Value::as_array) {
                for e in extra_arr {
                    let e_name = e.get("name").and_then(Value::as_str).unwrap_or("");
                    if e_name.eq_ignore_ascii_case("search") {
                        supports_search = true;
                    } else if e.get("isRequired").and_then(Value::as_bool) == Some(true) {
                        has_other_required = true;
                    }
                }
            }
            if !supports_search {
                if let Some(legacy_arr) = cat.get("extraSupported").and_then(Value::as_array) {
                    supports_search = legacy_arr
                        .iter()
                        .filter_map(Value::as_str)
                        .any(|s| s.eq_ignore_ascii_case("search"));
                }
            }
            if !supports_search || has_other_required {
                continue;
            }

            let cnt = per_repo_type_count.entry(c_type_lower).or_insert(0);
            if *cnt >= 2 {
                continue;
            }

            let url = format!(
                "{base_url}/catalog/{}/{}/search={encoded_q}.json",
                encode_path_segment(c_type),
                encode_path_segment(c_id)
            );
            if seen_urls.insert(url.clone()) {
                *cnt += 1;
                targets.push((repo_id.clone(), addon_name.clone(), c_type.to_string(), url));
            }
        }
    }

    targets
}

pub async fn search_stremio_addons(
    addons: &[(String, String, String)],
    query: &str,
    category: &str,
    limit: usize,
) -> Vec<(String, String, MediaItem)> {
    let targets = collect_searchable_catalog_targets(addons, category, query);
    if targets.is_empty() {
        return Vec::new();
    }

    let cap = limit.clamp(1, 60);
    let want_anime = category.trim().eq_ignore_ascii_case("anime");
    let http = build_http_client(8);
    let mut join = JoinSet::new();

    for (idx, (repo_id, addon_name, fallback_type, url)) in targets.into_iter().enumerate() {
        let client = http.clone();
        join.spawn(async move {
            let Ok(resp) = client
                .get(&url)
                .timeout(Duration::from_secs(6))
                .send()
                .await
            else {
                return (idx, repo_id, addon_name, fallback_type, None);
            };
            if !resp.status().is_success() {
                return (idx, repo_id, addon_name, fallback_type, None);
            }
            let body = resp.json::<Value>().await.ok();
            (idx, repo_id, addon_name, fallback_type, body)
        });
    }

    let mut responses = Vec::new();
    while let Some(res) = join.join_next().await {
        if let Ok(entry) = res {
            responses.push(entry);
        }
    }
    responses.sort_by_key(|(idx, _, _, _, _)| *idx);

    let mut out = Vec::new();
    let mut seen_ids: HashSet<String> = HashSet::new();

    for (_idx, repo_id, addon_name, fallback_type, body_opt) in responses {
        let Some(metas) = body_opt
            .as_ref()
            .and_then(|v| v.get("metas"))
            .and_then(Value::as_array)
        else {
            continue;
        };

        for meta in metas {
            if out.len() >= cap {
                break;
            }
            let Some(item_id) = meta.get("id").and_then(Value::as_str).map(str::trim) else {
                continue;
            };
            if item_id.is_empty() || seen_ids.contains(item_id) {
                continue;
            }
            let title = meta
                .get("name")
                .or_else(|| meta.get("title"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let Some(title) = title else {
                continue;
            };
            let m_type = meta
                .get("type")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(&fallback_type);
            let mut cat = map_stremio_type_to_category(m_type);
            let genres = extract_meta_genres(meta);
            let country = meta
                .get("country")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let is_anime = m_type.eq_ignore_ascii_case("anime")
                || genres.iter().any(|g| g.eq_ignore_ascii_case("anime"))
                || crate::enrichment::is_japanese_animation(&genres, country);
            if is_anime && cat != MediaCategory::Live {
                cat = MediaCategory::Anime;
            }
            if want_anime && cat != MediaCategory::Anime {
                continue;
            }
            let poster_url = meta
                .get("poster")
                .and_then(Value::as_str)
                .and_then(|u| validate_http_url(u, "search.poster").ok());
            let backdrop_url = meta
                .get("background")
                .and_then(Value::as_str)
                .and_then(|u| validate_http_url(u, "search.background").ok());
            let rating = extract_meta_rating(meta.get("imdbRating"));
            let description = meta
                .get("description")
                .and_then(Value::as_str)
                .map(|s| s.chars().take(1000).collect());
            let year = meta
                .get("releaseInfo")
                .and_then(Value::as_str)
                .and_then(parse_year_prefix);
            let mut audio_languages = extract_meta_audio_languages(meta, title);
            audio_languages.truncate(8);
            let tmdb_id = meta
                .get("moviedb_id")
                .or_else(|| meta.get("tmdb_id"))
                .or_else(|| meta.get("tmdbId"))
                .and_then(json_u64)
                .filter(|&n| n > 0)
                .or_else(|| parse_tmdb_prefix_id(item_id));
            let external_ids = if item_id.starts_with("tt") || tmdb_id.is_some() {
                Some(ExternalIds {
                    imdb_id: item_id.starts_with("tt").then(|| item_id.to_string()),
                    tmdb_id,
                    ..Default::default()
                })
            } else {
                None
            };

            seen_ids.insert(item_id.to_string());
            out.push((
                repo_id.clone(),
                addon_name.clone(),
                MediaItem {
                    id: item_id.to_string(),
                    title: title.to_string(),
                    category: cat,
                    stream_url: None,
                    stream_type: Some(StreamType::Hls),
                    quality: QualityBadge::Hls,
                    sources: None,
                    seasons: None,
                    poster_url,
                    aspect_ratio: if cat == MediaCategory::Live {
                        AspectRatio::Landscape
                    } else {
                        AspectRatio::Poster
                    },
                    description,
                    year,
                    duration_label: None,
                    external_ids,
                    section: Some("__search_cache__".to_string()),
                    backdrop_url,
                    rating,
                    genres,
                    audio_languages,
                    stremio_type: Some(m_type.to_string()),
                },
            ));
        }
        if out.len() >= cap {
            break;
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn normalizes_stremio_urls_and_detects_manifests() {
        assert_eq!(
            normalize_stremio_url("stremio://v3-cinemeta.strem.io/manifest.json"),
            "https://v3-cinemeta.strem.io/manifest.json"
        );
        assert_eq!(
            strip_manifest_base("https://v3-cinemeta.strem.io/manifest.json?foo=1"),
            "https://v3-cinemeta.strem.io"
        );

        let stremio = json!({
            "id": "com.linvo.cinemeta",
            "version": "3.0.13",
            "name": "Cinemeta",
            "resources": ["catalog", "meta"],
            "types": ["movie", "series"]
        });
        assert!(is_stremio_manifest(&stremio));
        assert!(!is_cloudstream_repo(&stremio));

        let cloudstream = json!({
            "name": "MegaRepo",
            "manifestVersion": 1,
            "pluginLists": ["https://example.com/plugins.json"]
        });
        assert!(is_cloudstream_repo(&cloudstream));
        assert!(!is_stremio_manifest(&cloudstream));
    }

    #[test]
    fn extracts_only_safe_proxy_headers() {
        let obj = json!({
            "url": "https://cdn.example.com/stream.m3u8",
            "headers": {
                "Accept-Language": "en-US,en;q=0.9",
                "Host": "spoofed.example.com"
            },
            "behaviorHints": {
                "proxyHeaders": {
                    "request": {
                        "User-Agent": "CustomPlayer/1.0",
                        "Referer": "https://embed.example.com/",
                        "Cookie": "signed=abc123",
                        "X-Token": "bridge_xyz",
                        "Transfer-Encoding": "chunked",
                        "X-Bad": "line\r\nbreak"
                    }
                }
            }
        });
        let headers = extract_safe_proxy_headers(&obj).expect("safe headers present");
        assert_eq!(headers.get("User-Agent").map(String::as_str), Some("CustomPlayer/1.0"));
        assert_eq!(headers.get("Referer").map(String::as_str), Some("https://embed.example.com/"));
        assert_eq!(headers.get("Cookie").map(String::as_str), Some("signed=abc123"));
        assert_eq!(headers.get("X-Token").map(String::as_str), Some("bridge_xyz"));
        assert_eq!(headers.get("Accept-Language").map(String::as_str), Some("en-US,en;q=0.9"));
        assert!(!headers.contains_key("Host"));
        assert!(!headers.contains_key("Transfer-Encoding"));
        assert!(!headers.contains_key("X-Bad"));
    }

    #[test]
    fn encodes_path_segments_and_parses_single_or_multi_videos() {
        assert_eq!(encode_path_segment("show id:1:2"), "show%20id:1:2");

        let single_movie = json!({
            "type": "movie",
            "videos": [{ "id": "vid-movie-1", "title": "Main" }]
        });
        let parsed_movie = parse_stremio_meta_value(&single_movie);
        assert_eq!(parsed_movie.single_video_id.as_deref(), Some("vid-movie-1"));
        assert!(parsed_movie.seasons.is_empty());

        let multi_without_ep = json!({
            "type": "series",
            "videos": [
                { "id": "ep-a", "title": "Part 1", "season": 1 },
                { "id": "ep-b", "title": "Part 2", "season": 1 }
            ]
        });
        let parsed_series = parse_stremio_meta_value(&multi_without_ep);
        assert_eq!(parsed_series.seasons.len(), 1);
        assert_eq!(parsed_series.seasons[0].episodes.len(), 2);
        assert_eq!(parsed_series.seasons[0].episodes[0].episode_key, "S01E01");
        assert_eq!(
            parsed_series.seasons[0].episodes[1].stremio_video_id.as_deref(),
            Some("ep-b")
        );
    }

    #[test]
    fn formats_catalog_sections_and_extracts_ratings() {
        assert_eq!(
            format_catalog_section_name(Some("  Trending Movies "), "top_movies", "movie"),
            "Trending Movies"
        );
        assert_eq!(
            format_catalog_section_name(None, "top_movies-hindi", "movie"),
            "Top Movies Hindi"
        );
        assert_eq!(
            extract_meta_rating(Some(&json!("8.4"))).as_deref(),
            Some("8.4")
        );
        assert_eq!(
            extract_meta_rating(Some(&json!(7.72))).as_deref(),
            Some("7.7")
        );
        assert_eq!(extract_meta_rating(Some(&json!("N/A"))), None);
        assert_eq!(extract_meta_rating(Some(&json!("0"))), None);
        assert_eq!(extract_meta_rating(Some(&json!(""))), None);
    }

    #[test]
    fn infers_stream_type_from_url_not_display_label() {
        assert_eq!(
            infer_stremio_stream_type("https://bridge.example.com/playback/abc123?token=1"),
            StreamType::Hls
        );
        assert_eq!(
            infer_stremio_stream_type("https://cdn.example.com/vod/master.m3u8?e=999"),
            StreamType::Hls
        );
        assert_eq!(
            infer_stremio_stream_type("https://cdn.example.com/files/movie.mp4?token=abc"),
            StreamType::Mp4
        );
        assert_eq!(
            infer_stremio_stream_type("https://cdn.example.com/files/show.mkv"),
            StreamType::Mp4
        );
    }

    #[test]
    fn extracts_catalog_genre_options_from_extra_and_legacy_fields() {
        let cat = json!({
            "type": "movie",
            "id": "top",
            "genres": ["Thriller", "Action"],
            "extra": [
                { "name": "genre", "options": ["Action", "Sci-Fi", "Horror"], "isRequired": false },
                { "name": "skip", "isRequired": false }
            ]
        });
        let opts = extract_catalog_genre_options(&cat);
        assert_eq!(opts, vec!["Action", "Sci-Fi", "Horror", "Thriller"]);
    }

    #[test]
    fn extracts_audio_languages_from_titles_meta_and_ignores_subtitles() {
        assert_eq!(
            extract_audio_languages_from_title_or_label("Panchayat [Hindi]"),
            vec!["Hindi"]
        );
        assert_eq!(
            extract_audio_languages_from_title_or_label("Show (Hindi / Tamil) [Dual Audio]"),
            vec!["Dual Audio", "Hindi", "Tamil"]
        );
        assert!(extract_audio_languages_from_title_or_label("Anime Episode 1 [Eng Sub]").is_empty());

        let meta = json!({
            "name": "Tantara [KOR Dub]",
            "language": "ko",
            "audioLanguages": ["Korean", "eng"]
        });
        assert_eq!(
            extract_meta_audio_languages(&meta, "Tantara [KOR Dub]"),
            vec!["Korean", "English"]
        );

        let us_cinemeta = json!({
            "name": "Avatar: The Last Airbender",
            "language": Value::Null,
            "country": "United States"
        });
        assert_eq!(country_to_primary_language("United States").as_deref(), Some("English"));
        assert_eq!(country_to_primary_language("India"), None);
        assert_eq!(
            extract_meta_audio_languages(&us_cinemeta, "Avatar: The Last Airbender"),
            vec!["English"]
        );

        assert_eq!(
            infer_languages_from_genres_and_section(&["Action".to_string()], Some("Hollywood")),
            vec!["English"]
        );
        assert_eq!(
            infer_languages_from_genres_and_section(&["Romance".to_string()], Some("Bollywood")),
            vec!["Hindi"]
        );
        assert_eq!(
            infer_languages_from_genres_and_section(&[], Some("Original K-Dramas")),
            vec!["Korean"]
        );
        assert_eq!(
            normalize_match_title("Avatar: The Last Airbender (2024) [Dual Audio]"),
            "avatar the last airbender"
        );
    }

    #[test]
    fn builds_manifest_aware_stremio_candidate_types_including_other() {
        let multi_type_manifest = json!({
            "id": "bridge.multi",
            "version": "1.0.0",
            "name": "Bridge",
            "resources": ["catalog", "meta", "stream"],
            "types": ["movie", "series", "other"]
        });
        assert_eq!(
            collect_manifest_resource_types(&multi_type_manifest, "meta", "gotaku_1"),
            vec!["movie", "series", "other"]
        );
        assert_eq!(
            build_candidate_stremio_types("movie", &multi_type_manifest, "meta", "gotaku_1"),
            vec!["movie", "series", "other"]
        );

        let scoped_manifest = json!({
            "id": "bridge.scoped",
            "version": "1.0.0",
            "name": "Scoped",
            "resources": [
                { "name": "meta", "types": ["other", "anime"], "idPrefixes": ["gotaku:"] }
            ],
            "types": ["movie", "series"]
        });
        assert_eq!(
            build_candidate_stremio_types("movie", &scoped_manifest, "meta", "gotaku:one-piece"),
            vec!["other", "anime"]
        );
        assert!(
            build_candidate_stremio_types("movie", &scoped_manifest, "meta", "tt123456").is_empty()
        );
    }

    #[test]
    fn parses_stremio_meta_videos_with_string_or_int_numbers() {
        let meta = json!({
            "type": "other",
            "name": "ONE PIECE",
            "description": "Straw Hat Pirates.",
            "moviedb_id": 37854,
            "videos": [
                { "id": "gotaku:1:81", "title": "Ep 81", "season": "1", "episode": "81" },
                { "id": "gotaku:1:82", "title": "Ep 82", "season": 1, "episode": 82 }
            ]
        });
        assert!(is_meaningful_stremio_meta(&meta));
        let parsed = parse_stremio_meta_value(&meta);
        assert_eq!(parsed.tmdb_id, Some(37854));
        assert_eq!(parsed.seasons.len(), 1);
        assert_eq!(parsed.seasons[0].season_number, 1);
        assert_eq!(parsed.seasons[0].episodes.len(), 2);
        assert_eq!(parsed.seasons[0].episodes[0].episode_key, "S01E81");
        assert_eq!(parsed.seasons[0].episodes[1].episode_key, "S01E82");
        assert_eq!(
            parsed.seasons[0].episodes[0].stremio_video_id.as_deref(),
            Some("gotaku:1:81")
        );
    }

    #[test]
    fn sorts_regular_seasons_before_season_zero_specials() {
        let meta = json!({
            "id": "tt0903747",
            "type": "series",
            "videos": [
                { "id": "tt0903747:0:1", "season": 0, "episode": 1, "name": "Good Cop Bad Cop" },
                { "id": "tt0903747:2:1", "season": 2, "episode": 1, "name": "Seven Thirty-Seven" },
                { "id": "tt0903747:1:1", "season": 1, "episode": 1, "name": "Pilot" }
            ]
        });
        let parsed = parse_stremio_meta_value(&meta);
        assert_eq!(parsed.seasons.len(), 3);
        assert_eq!(parsed.seasons[0].season_number, 1);
        assert_eq!(parsed.seasons[0].title.as_deref(), Some("Season 1"));
        assert_eq!(parsed.seasons[1].season_number, 2);
        assert_eq!(parsed.seasons[1].title.as_deref(), Some("Season 2"));
        assert_eq!(parsed.seasons[2].season_number, 0);
        assert_eq!(parsed.seasons[2].title.as_deref(), Some("Specials"));
    }

    #[test]
    fn extracts_tmdb_id_from_prefix_or_string_field() {
        let meta_prefix = json!({ "id": "tmdb:27205:1:2", "type": "series", "name": "Demo" });
        assert_eq!(parse_stremio_meta_value(&meta_prefix).tmdb_id, Some(27205));
        let meta_str = json!({ "id": "tt1375666", "moviedb_id": "27205", "type": "movie", "name": "Inception" });
        assert_eq!(parse_stremio_meta_value(&meta_str).tmdb_id, Some(27205));
        assert_eq!(parse_tmdb_prefix_id("tt1375666"), None);
    }

    #[test]
    fn preserves_stream_labels_past_80_chars_and_avoids_false_4k_from_url_tokens() {
        let label = format_stremio_stream_label(
            "CineStream\n1080p · CNCVerse Bridge",
            "Dune: Part Three\n1080p WEB-DL\nServer: MovieBox · Size: 2.1 GB\nHindi / English Dual Audio",
        );
        assert!(label.len() > 80);
        assert!(label.contains("Hindi / English Dual Audio"));
        assert!(label.contains("Server: MovieBox"));

        assert_eq!(
            infer_stremio_quality(
                "CineStream 1080p · Hindi / English",
                "https://cdn.example.com/playback/a94k7b21?sig=xy4k9",
                StreamType::Hls
            ),
            QualityBadge::Fhd1080p
        );
        assert_eq!(
            infer_stremio_quality(
                "CineStream 1080p · Movie",
                "https://cdn.example.com/stream/4k/master.m3u8",
                StreamType::Hls
            ),
            QualityBadge::Fhd1080p
        );
        assert_eq!(
            infer_stremio_quality(
                "CineStream 4K HDR",
                "https://cdn.example.com/master.m3u8",
                StreamType::Hls
            ),
            QualityBadge::Uhd4k
        );
    }

    #[test]
    fn detects_whether_any_stremio_addon_declares_stream_resource() {
        let catalog_only = vec![(
            "catalog-addon".to_string(),
            "https://catalog.example/manifest.json".to_string(),
            r#"{"id":"pw.ers.netflix-catalog","resources":["catalog"],"types":["movie"]}"#
                .to_string(),
        )];
        assert!(!any_addon_declares_stream_resource(&catalog_only));
        assert!(!any_addon_declares_stream_resource(&[]));

        let stream_str = vec![(
            "stream-addon".to_string(),
            "https://stream.example/manifest.json".to_string(),
            r#"{"id":"org.example.stream","resources":["catalog","stream"],"types":["movie"]}"#
                .to_string(),
        )];
        assert!(any_addon_declares_stream_resource(&stream_str));

        let stream_obj = vec![(
            "stream-obj-addon".to_string(),
            "https://stream2.example/manifest.json".to_string(),
            r#"{"id":"org.example.stream2","resources":[{"name":"stream","types":["movie"],"idPrefixes":["tt"]}]}"#
                .to_string(),
        )];
        assert!(any_addon_declares_stream_resource(&stream_obj));
    }

    #[test]
    fn detects_unconfigured_manifests_normalizes_missing_suffix_and_flat_proxy_headers() {
        assert_eq!(
            normalize_stremio_url("stremio://example.com/addon"),
            "https://example.com/addon/manifest.json"
        );
        assert_eq!(
            normalize_stremio_url("https://example.com/addon?foo=1"),
            "https://example.com/addon/manifest.json?foo=1"
        );
        assert_eq!(
            normalize_stremio_url("https://example.com/playlist.m3u8"),
            "https://example.com/playlist.m3u8"
        );
        let unconfigured: Value = serde_json::from_str(
            r#"{"id":"a","name":"A","version":"1.0","resources":[],"behaviorHints":{"configurationRequired":true}}"#,
        )
        .unwrap();
        assert!(is_stremio_unconfigured(&unconfigured));

        let stream_obj: Value = serde_json::from_str(
            r#"{"url":"https://cdn.example/v.mp4","behaviorHints":{"proxyHeaders":{"Referer":"https://player.example/","User-Agent":"TestUA"}}}"#,
        )
        .unwrap();
        let headers = extract_safe_proxy_headers(&stream_obj).expect("flat proxy headers");
        assert_eq!(headers.get("Referer").map(String::as_str), Some("https://player.example/"));
        assert_eq!(headers.get("User-Agent").map(String::as_str), Some("TestUA"));
    }

    #[test]
    fn redacts_addon_paths_and_tokens_when_formatting_log_hosts() {
        let host = redacted_addon_host(
            "https://cncverse.dpdns.org/secret-profile-token/stream/other/cnc:abc.json?key=xyz",
        );
        assert_eq!(host, "cncverse.dpdns.org");
        assert!(!host.contains("secret-profile-token"));
        assert!(!host.contains("xyz"));
        assert_eq!(redacted_addon_host("not-a-url"), "unknown-host");
    }

    #[test]
    fn collects_searchable_catalog_targets_prioritizing_cinemeta() {
        let addons = vec![
            (
                "stremio-kitsu".to_string(),
                "https://anime-kitsu.strem.fun/manifest.json".to_string(),
                r#"{
                    "name": "Anime Kitsu",
                    "catalogs": [
                        { "type": "anime", "id": "kitsu-anime-list", "extraSupported": ["search"] }
                    ]
                }"#
                .to_string(),
            ),
            (
                "stremio-com-linvo-cinemeta".to_string(),
                "https://v3-cinemeta.strem.io/manifest.json".to_string(),
                r#"{
                    "name": "Cinemeta",
                    "catalogs": [
                        { "type": "movie", "id": "top", "extra": [{ "name": "search" }, { "name": "genre" }] },
                        { "type": "series", "id": "top", "extra": [{ "name": "search" }] },
                        { "type": "movie", "id": "skipme", "extra": [{ "name": "search" }, { "name": "auth", "isRequired": true }] }
                    ]
                }"#
                .to_string(),
            ),
        ];

        assert!(collect_searchable_catalog_targets(&addons, "all", "a").is_empty());

        let all = collect_searchable_catalog_targets(&addons, "all", "Meet Joe Black");
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].0, "stremio-com-linvo-cinemeta");
        assert_eq!(
            all[0].3,
            "https://v3-cinemeta.strem.io/catalog/movie/top/search=Meet%20Joe%20Black.json"
        );
        assert_eq!(all[1].2, "series");
        assert_eq!(all[2].0, "stremio-kitsu");

        let movies = collect_searchable_catalog_targets(&addons, "movies", "Inception");
        assert_eq!(movies.len(), 1);
        assert_eq!(movies[0].2, "movie");

        assert!(collect_searchable_catalog_targets(&addons, "live", "News").is_empty());
    }
}
