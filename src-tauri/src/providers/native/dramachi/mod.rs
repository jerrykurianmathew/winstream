pub mod models;

use crate::diagnostics;
use crate::providers::native::{
    absolutize_url, build_native_http_client, encode_query_value, extract_4digit_year,
    format_size_label, is_public_https_or_http_url, parse_episode_key_pair, parse_resolution,
    parse_size_bytes, read_capped_bytes, verify_public_dns_host, NativeProviderExt,
};
use crate::providers::{
    MediaProvider, ProviderDubVariant, ProviderEpisode, ProviderMediaDetails, ProviderMediaItem,
    ProviderStreamSource,
};
use async_trait::async_trait;
use models::*;
use reqwest::Client;
use serde::de::DeserializeOwned;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use url::Url;

const DEFAULT_BASE_URL: &str = "https://api.nodeobjects.com/";
const IMAGE_CDN_BASE: &str = "https://static.nodeobjects.com/thumbnail/";
const CACHE_TTL: Duration = Duration::from_secs(60);

type TitleCache = Arc<Mutex<Option<(String, Instant, DramachiTitleDetailsResponse)>>>;
type EpListCache = Arc<Mutex<HashMap<(String, String), (Instant, Vec<DramachiEpisodeItem>)>>>;

struct DramachiEndpointState {
    base_url: String,
    source: &'static str,
}

pub struct DramachiProvider {
    client: Client,
    endpoint: RwLock<DramachiEndpointState>,
    title_cache: TitleCache,
    eplist_cache: EpListCache,
    allow_private: bool,
}

fn env_dramachi_url() -> Option<String> {
    std::env::var("WINSTREAM_DRAMACHI_URL")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn normalize_dramachi_base_url(raw: &str, allow_private: bool) -> Result<String, String> {
    let trimmed = raw.trim();
    if !is_public_https_or_http_url(trimmed, !allow_private, allow_private) {
        return Err(format!("Unsafe or invalid Dramachi base URL '{trimmed}'."));
    }
    let parsed = Url::parse(trimmed)
        .map_err(|e| format!("Invalid Dramachi base URL '{trimmed}': {e}"))?;
    Ok(parsed.to_string())
}

fn enrich_dramachi_dns_error(err: String) -> String {
    if err.starts_with("DNS resolution failed") {
        format!("{err} — domain may be offline or rotated. Update the Dramachi URL or disable it in Plugins / Repos.")
    } else {
        err
    }
}

impl DramachiProvider {
    pub fn from_env() -> Self {
        let (base_url, source) = match env_dramachi_url() {
            Some(env_url) => match normalize_dramachi_base_url(&env_url, false) {
                Ok(clean) => (clean, "env"),
                Err(_) => (DEFAULT_BASE_URL.to_string(), "default"),
            },
            None => (DEFAULT_BASE_URL.to_string(), "default"),
        };
        Self {
            client: build_native_http_client(15, 5, None, false, false),
            endpoint: RwLock::new(DramachiEndpointState { base_url, source }),
            title_cache: Arc::new(Mutex::new(None)),
            eplist_cache: Arc::new(Mutex::new(HashMap::new())),
            allow_private: false,
        }
    }

    #[cfg(test)]
    pub fn with_base_url(base_url: impl Into<String>, allow_private: bool) -> Result<Self, String> {
        let raw = base_url.into();
        let clean = normalize_dramachi_base_url(&raw, allow_private)?;
        Ok(Self {
            client: build_native_http_client(15, 5, None, allow_private, allow_private),
            endpoint: RwLock::new(DramachiEndpointState {
                base_url: clean,
                source: "default",
            }),
            title_cache: Arc::new(Mutex::new(None)),
            eplist_cache: Arc::new(Mutex::new(HashMap::new())),
            allow_private,
        })
    }

    fn current_endpoint_state(&self) -> (String, &'static str) {
        let guard = self.endpoint.read().unwrap_or_else(|e| e.into_inner());
        (guard.base_url.clone(), guard.source)
    }

    fn clear_caches(&self) {
        if let Ok(mut guard) = self.title_cache.lock() {
            *guard = None;
        }
        if let Ok(mut guard) = self.eplist_cache.lock() {
            guard.clear();
        }
    }

    async fn get_json<T: DeserializeOwned>(&self, url: &str) -> Result<T, String> {
        if !is_public_https_or_http_url(url, !self.allow_private, self.allow_private) {
            return Err("Blocked unsafe Dramachi request URL.".to_string());
        }
        if !self.allow_private {
            verify_public_dns_host(url)
                .await
                .map_err(enrich_dramachi_dns_error)?;
        }
        let resp = self
            .client
            .get(url)
            .send()
            .await
            .map_err(|e| format!("Dramachi request failed: {e}"))?
            .error_for_status()
            .map_err(|e| format!("Dramachi HTTP error: {e}"))?;
        let bytes = read_capped_bytes(resp, 8 * 1024 * 1024).await?;
        serde_json::from_slice(&bytes).map_err(|e| format!("Invalid Dramachi JSON: {e}"))
    }

    async fn fetch_title_details(
        &self,
        title_id: &str,
    ) -> Result<DramachiTitleDetailsResponse, String> {
        if let Ok(guard) = self.title_cache.lock() {
            if let Some((cached_id, at, data)) = guard.as_ref() {
                if cached_id == title_id && at.elapsed() < CACHE_TTL {
                    return Ok(data.clone());
                }
            }
        }
        let (base_url, _) = self.current_endpoint_state();
        let url = format!(
            "{base_url}?interface=title_v2&id={}",
            encode_query_value(title_id)
        );
        let data: DramachiTitleDetailsResponse = self.get_json(&url).await?;
        if let Ok(mut guard) = self.title_cache.lock() {
            *guard = Some((title_id.to_string(), Instant::now(), data.clone()));
        }
        Ok(data)
    }

    async fn fetch_episodes(
        &self,
        title_id: &str,
        rip: &str,
    ) -> Result<Vec<DramachiEpisodeItem>, String> {
        let key = (title_id.to_string(), rip.to_string());
        if let Ok(guard) = self.eplist_cache.lock() {
            if let Some((at, eps)) = guard.get(&key) {
                if at.elapsed() < CACHE_TTL {
                    return Ok(eps.clone());
                }
            }
        }
        let (base_url, _) = self.current_endpoint_state();
        let url = format!(
            "{base_url}?interface=eplist&season={}&id={}",
            encode_query_value(rip),
            encode_query_value(title_id)
        );
        let data: DramachiEpisodeListResponse = self.get_json(&url).await?;
        let mut episodes = data.episode_list.unwrap_or_default();
        episodes.truncate(5000);
        episodes.sort_by_key(|ep| parse_episode_number(&ep.f_title).unwrap_or(u32::MAX));
        if let Ok(mut guard) = self.eplist_cache.lock() {
            if guard.len() >= 16 {
                guard.clear();
            }
            guard.insert(key, (Instant::now(), episodes.clone()));
        }
        Ok(episodes)
    }

    async fn fetch_file_stream(&self, fid: &str, disk: &str) -> Result<String, String> {
        let (base_url, _) = self.current_endpoint_state();
        let url = format!(
            "{base_url}?interface=getFile&fid={}&findex={}",
            encode_query_value(fid),
            encode_query_value(disk)
        );
        let data: DramachiFileInfoResponse = self.get_json(&url).await?;
        let host = data
            .host_info
            .ok_or_else(|| "Dramachi getFile missing hostInfo".to_string())?
            .host;
        let clean_host = host.trim().trim_end_matches('/');
        if !is_valid_cdn_hostname(clean_host) {
            return Err("Dramachi getFile returned an invalid CDN host.".to_string());
        }
        let raw_url = data
            .file_info
            .and_then(|mut f| f.drain(..).next())
            .and_then(|fi| fi.url)
            .ok_or_else(|| "Dramachi getFile missing fileInfo.url".to_string())?;
        let stream_url = format!("https://{clean_host}/cdn/{}", raw_url.trim_start_matches('/'));
        if !is_public_https_or_http_url(&stream_url, !self.allow_private, self.allow_private) {
            return Err("Dramachi getFile returned an unsafe stream host.".to_string());
        }
        Ok(stream_url)
    }
}

fn is_valid_cdn_hostname(host: &str) -> bool {
    !host.is_empty()
        && !host.contains("://")
        && !host
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '/' | '\\' | '?' | '#' | '@'))
}

fn extract_leading_season_number(name: &str) -> Option<u32> {
    let lower = name.to_ascii_lowercase();
    let after = lower.strip_prefix("season")?.trim();
    let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
    digits.parse::<u32>().ok()
}

fn clean_episode_title(f_title: &str) -> String {
    let mut title = f_title.trim();
    for suffix in [
        " 720p",
        " 1080p",
        " 540p",
        " 480p",
        " 360p",
        " DUB",
        " hi DUB",
        " ENG Subbed Full",
    ] {
        if let Some(stripped) = title.strip_suffix(suffix) {
            title = stripped;
        }
    }
    title.to_string()
}

pub fn parse_episode_number(f_title: &str) -> Option<u32> {
    let cleaned = clean_episode_title(f_title);
    let upper = cleaned.to_ascii_uppercase();
    for prefix in ["EPISODE", "EP.", "EP", "E"] {
        let mut from = 0usize;
        while let Some(rel) = upper[from..].find(prefix) {
            let pos = from + rel;
            let prev = upper[..pos].chars().next_back();
            let valid_prev = match prev {
                None => true,
                Some(ch) => !ch.is_alphabetic() || (prefix == "E" && ch.is_ascii_digit()),
            };
            let rest = upper[pos + prefix.len()..].trim_start_matches([' ', '-', '.', '_']);
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            if valid_prev && !digits.is_empty() {
                if let Ok(num) = digits.parse::<u32>() {
                    return Some(num);
                }
            }
            from = pos + prefix.len();
        }
    }
    cleaned
        .split_whitespace()
        .last()
        .and_then(|tok| tok.parse::<u32>().ok())
}

#[async_trait]
impl MediaProvider for DramachiProvider {
    fn id(&self) -> &str {
        "dramachi"
    }

    fn name(&self) -> &str {
        "Dramachi"
    }

    fn kind(&self) -> &str {
        "native"
    }

    async fn search(&self, query: &str) -> Result<Vec<ProviderMediaItem>, String> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        let (base_url, _) = self.current_endpoint_state();
        let url = format!(
            "{base_url}?interface=search&q={}&filter=all&page=1",
            encode_query_value(trimmed)
        );
        let resp: DramachiSearchResponse = self.get_json(&url).await?;
        Ok(resp
            .data
            .unwrap_or_default()
            .into_iter()
            .map(|item| {
                let is_movie = item
                    .content
                    .as_deref()
                    .is_some_and(|c| c.eq_ignore_ascii_case("movies") || c.eq_ignore_ascii_case("movie"));
                let poster = item
                    .thumb
                    .filter(|t| !t.trim().is_empty())
                    .map(|t| absolutize_url(IMAGE_CDN_BASE, &t))
                    .unwrap_or_default();
                let year = item.year.as_deref().and_then(extract_4digit_year);
                ProviderMediaItem {
                    id: item.id,
                    title: item.title,
                    poster,
                    media_type: if is_movie { "movie" } else { "tv" }.to_string(),
                    year,
                    genres: Vec::new(),
                    section: None,
                    language: None,
                }
            })
            .collect())
    }

    async fn get_details(&self, media_id: &str) -> Result<ProviderMediaDetails, String> {
        let (title_id, target_dub_rip) = match media_id.split_once("::") {
            Some((t, r)) => (t.trim(), Some(r.trim())),
            None => (media_id.trim(), None),
        };
        if title_id.is_empty() {
            return Err("Invalid Dramachi id.".to_string());
        }
        let data = self.fetch_title_details(title_id).await?;
        let album = data
            .album
            .as_ref()
            .and_then(|a| a.first())
            .ok_or_else(|| "Dramachi title not found.".to_string())?;
        let is_movie = album
            .content
            .as_deref()
            .is_some_and(|c| c.eq_ignore_ascii_case("movies") || c.eq_ignore_ascii_case("movie"));
        let poster = album
            .thumb
            .as_deref()
            .filter(|t| !t.trim().is_empty())
            .map(|t| absolutize_url(IMAGE_CDN_BASE, t))
            .unwrap_or_default();

        let mut dubs = Vec::new();
        let mut episodes = Vec::new();

        if let Some(seasons_map) = data.seasons {
            let mut keys: Vec<String> = seasons_map.keys().cloned().collect();
            keys.sort_by_key(|k| extract_leading_season_number(k).unwrap_or(u32::MAX));

            for season_key in &keys {
                if let Some(versions) = seasons_map.get(season_key).and_then(|g| g.versions.as_ref())
                {
                    for v in versions {
                        let label = if seasons_map.len() > 1 {
                            format!("{season_key}: {}", v.version_name)
                        } else {
                            v.version_name.clone()
                        };
                        dubs.push(ProviderDubVariant {
                            id: format!("{title_id}::{}", v.rip),
                            label,
                        });
                    }
                }
            }

            if !is_movie {
                let mut tasks = JoinSet::new();
                let sem = Arc::new(Semaphore::new(4));
                for season_key in keys.iter().take(40) {
                    let versions = seasons_map.get(season_key).and_then(|g| g.versions.as_ref());
                    let rip = match (target_dub_rip, versions) {
                        (Some(target), Some(vs)) => match vs.iter().find(|v| v.rip == target) {
                            Some(v) => v.rip.clone(),
                            None => continue,
                        },
                        (None, Some(vs)) => vs
                            .first()
                            .map(|v| v.rip.clone())
                            .unwrap_or_else(|| season_key.clone()),
                        _ => season_key.clone(),
                    };
                    let season_num = extract_leading_season_number(season_key).unwrap_or(1);
                    let this_client = self.client.clone();
                    let (this_base, _) = self.current_endpoint_state();
                    let tid = title_id.to_string();
                    let permit_sem = sem.clone();
                    let allow_private = self.allow_private;
                    tasks.spawn(async move {
                        let Ok(_permit) = permit_sem.acquire_owned().await else {
                            return Vec::new();
                        };
                        let url = format!(
                            "{this_base}?interface=eplist&season={}&id={}",
                            encode_query_value(&rip),
                            encode_query_value(&tid)
                        );
                        if !is_public_https_or_http_url(&url, !allow_private, allow_private) {
                            return Vec::new();
                        }
                        if !allow_private && verify_public_dns_host(&url).await.is_err() {
                            return Vec::new();
                        }
                        let Ok(resp) = this_client.get(&url).send().await else {
                            return Vec::new();
                        };
                        let Ok(bytes) = read_capped_bytes(resp, 8 * 1024 * 1024).await else {
                            return Vec::new();
                        };
                        let Ok(list) = serde_json::from_slice::<DramachiEpisodeListResponse>(&bytes)
                        else {
                            return Vec::new();
                        };
                        let mut seen_ep = HashSet::new();
                        let mut out = Vec::new();
                        for (idx, ep) in list
                            .episode_list
                            .unwrap_or_default()
                            .into_iter()
                            .take(5000)
                            .enumerate()
                        {
                            let ep_num =
                                parse_episode_number(&ep.f_title).unwrap_or((idx + 1) as u32);
                            if seen_ep.insert(ep_num) {
                                out.push(ProviderEpisode {
                                    id: format!("{season_num}:{ep_num}"),
                                    season: season_num,
                                    episode: ep_num,
                                    title: clean_episode_title(&ep.f_title),
                                });
                            }
                        }
                        out
                    });
                }
                while let Some(res) = tasks.join_next().await {
                    if let Ok(list) = res {
                        episodes.extend(list);
                    }
                }
                episodes.sort_by_key(|e| (e.season, e.episode));
            }
        }

        let primary_id = target_dub_rip
            .map(|r| format!("{title_id}::{r}"))
            .unwrap_or_else(|| title_id.to_string());

        Ok(ProviderMediaDetails {
            id: primary_id,
            title: album.title.clone(),
            poster,
            description: album.storyline.clone().unwrap_or_default(),
            media_type: if is_movie && episodes.is_empty() {
                "movie"
            } else {
                "tv"
            }
            .to_string(),
            episodes,
            dubs,
        })
    }

    async fn get_streams(
        &self,
        media_id: &str,
        episode_id: Option<&str>,
    ) -> Result<Vec<ProviderStreamSource>, String> {
        let (title_id, target_rip) = match media_id.split_once("::") {
            Some((t, r)) => (t.trim(), Some(r.trim())),
            None => (media_id.trim(), None),
        };
        if title_id.is_empty() {
            return Err("Invalid Dramachi id.".to_string());
        }
        let (season, episode) = parse_episode_key_pair(episode_id);
        let rip = if let Some(r) = target_rip {
            r.to_string()
        } else {
            let data = self.fetch_title_details(title_id).await?;
            let resolved = data.seasons.as_ref().and_then(|seasons_map| {
                if season > 0 {
                    seasons_map
                        .iter()
                        .find(|(k, _)| extract_leading_season_number(k) == Some(season))
                        .and_then(|(_, g)| g.versions.as_ref())
                        .and_then(|vs| vs.first())
                        .map(|v| v.rip.clone())
                } else {
                    let mut keys: Vec<&String> = seasons_map.keys().collect();
                    keys.sort_by_key(|k| extract_leading_season_number(k).unwrap_or(u32::MAX));
                    keys.into_iter().find_map(|k| {
                        seasons_map
                            .get(k)
                            .and_then(|g| g.versions.as_ref())
                            .and_then(|vs| vs.first())
                            .map(|v| v.rip.clone())
                    })
                }
            });
            resolved.unwrap_or_else(|| {
                if season > 0 {
                    format!("Season {season:02}")
                } else {
                    "hd Rip".to_string()
                }
            })
        };

        let episodes = self.fetch_episodes(title_id, &rip).await?;
        let matched: Vec<DramachiEpisodeItem> = if season == 0 && episode == 0 {
            episodes
        } else {
            episodes
                .into_iter()
                .filter(|ep| parse_episode_number(&ep.f_title) == Some(episode))
                .collect()
        };

        let diversified: Vec<DramachiEpisodeItem> = {
            let mut buckets: std::collections::BTreeMap<
                std::cmp::Reverse<u32>,
                std::collections::VecDeque<DramachiEpisodeItem>,
            > = std::collections::BTreeMap::new();
            for ep in matched {
                let res = ep
                    .quality
                    .as_deref()
                    .and_then(parse_resolution)
                    .or_else(|| parse_resolution(&ep.f_title))
                    .unwrap_or(0);
                buckets
                    .entry(std::cmp::Reverse(res))
                    .or_default()
                    .push_back(ep);
            }
            let mut out = Vec::with_capacity(10);
            while out.len() < 10 {
                let mut progressed = false;
                for q in buckets.values_mut() {
                    if let Some(item) = q.pop_front() {
                        out.push(item);
                        progressed = true;
                        if out.len() >= 10 {
                            break;
                        }
                    }
                }
                if !progressed {
                    break;
                }
            }
            out
        };

        let mut sources = Vec::new();
        for ep in diversified {
            if ep.fid.is_empty() || ep.disk.is_empty() {
                continue;
            }
            match self.fetch_file_stream(&ep.fid, &ep.disk).await {
                Ok(stream_url) => {
                    let mut parts = Vec::new();
                    if let Some(q) = ep.quality.filter(|s| !s.trim().is_empty()) {
                        parts.push(q);
                    }
                    if let Some(sz) = ep.size.as_deref().and_then(parse_size_bytes) {
                        parts.push(format_size_label(sz));
                    }
                    parts.push("Dramachi".to_string());
                    sources.push(ProviderStreamSource {
                        url: stream_url,
                        quality: parts.join(" · "),
                        referer: None,
                        user_agent: None,
                        headers: HashMap::new(),
                        subtitles: Vec::new(),
                    });
                }
                Err(err) => {
                    diagnostics::log_warn(
                        "dramachi",
                        format!("getFile failed for fid {}: {err}", ep.fid),
                    );
                }
            }
        }
        if sources.is_empty() {
            return Err("Dramachi returned no playable streams.".to_string());
        }
        sources.sort_by_key(|s| std::cmp::Reverse(parse_resolution(&s.quality).unwrap_or(0)));
        Ok(sources)
    }
}

impl NativeProviderExt for DramachiProvider {
    fn runtime_note(&self) -> Option<String> {
        let (base_url, _) = self.current_endpoint_state();
        let host = Url::parse(&base_url)
            .ok()
            .and_then(|u| u.host_str().map(ToString::to_string))
            .unwrap_or_else(|| "api.nodeobjects.com".to_string());
        Some(format!("Public JSON API with dub variants (Host: {host})."))
    }

    fn env_vars(&self) -> &'static [&'static str] {
        &["WINSTREAM_DRAMACHI_URL"]
    }

    fn config_source(&self) -> &'static str {
        self.current_endpoint_state().1
    }

    fn supports_ui_config(&self) -> bool {
        true
    }

    fn current_endpoint(&self) -> Option<String> {
        Some(self.current_endpoint_state().0)
    }

    fn default_endpoint(&self) -> Option<String> {
        Some(DEFAULT_BASE_URL.to_string())
    }

    fn set_endpoint_override(&self, url: Option<&str>) -> Result<(), String> {
        let next = match url.map(str::trim).filter(|s| !s.is_empty()) {
            Some(raw) => DramachiEndpointState {
                base_url: normalize_dramachi_base_url(raw, self.allow_private)?,
                source: "ui",
            },
            None => match env_dramachi_url()
                .and_then(|e| normalize_dramachi_base_url(&e, self.allow_private).ok())
            {
                Some(clean) => DramachiEndpointState {
                    base_url: clean,
                    source: "env",
                },
                None => DramachiEndpointState {
                    base_url: DEFAULT_BASE_URL.to_string(),
                    source: "default",
                },
            },
        };
        {
            let mut guard = self
                .endpoint
                .write()
                .map_err(|_| "Dramachi endpoint lock poisoned".to_string())?;
            *guard = next;
        }
        self.clear_caches();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn rejects_unsafe_dramachi_base_urls_and_cdn_hosts() {
        assert!(DramachiProvider::with_base_url("http://api.nodeobjects.com/", false).is_err());
        assert!(DramachiProvider::with_base_url("https://127.0.0.1/", false).is_err());
        assert!(DramachiProvider::with_base_url("https://169.254.169.254/", false).is_err());
        assert!(DramachiProvider::with_base_url("https://user:pass@api.nodeobjects.com/", false).is_err());
        assert!(DramachiProvider::with_base_url("https://api.nodeobjects.com/", false).is_ok());

        assert!(is_valid_cdn_hostname("cdn.dramachi.example"));
        assert!(!is_valid_cdn_hostname("evil@127.0.0.1"));
        assert!(!is_valid_cdn_hostname("cdn.example/../../x"));
        assert!(!is_valid_cdn_hostname("https://cdn.example"));
    }

    #[test]
    fn parses_dramachi_episode_and_season_labels() {
        assert_eq!(parse_episode_number("Queen of Tears S01E16"), Some(16));
        assert_eq!(parse_episode_number("Squid Game S02E07 DUB"), Some(7));
        assert_eq!(parse_episode_number("Parasite 2019 002"), Some(2));
        assert_eq!(extract_leading_season_number("Season 03"), Some(3));
        assert_eq!(extract_leading_season_number("hd Rip"), None);
    }

    #[tokio::test]
    async fn dramachi_mock_server_multi_season_dubs_and_unsafe_cdn_rejection() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for _ in 0..10 {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = vec![0u8; 2048];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let body = if first_line.contains("interface=search") {
                    r#"{"data":[{"id":"d1","title":"Signal","content":"series","year":"2016","thumb":"signal.jpg"}]}"#
                } else if first_line.contains("interface=title_v2") {
                    r#"{"album":[{"title":"Signal","content":"series","storyline":"Walkie talkie mystery"}],"seasons":{"Season 01":{"versions":[{"version_name":"Original","rip":"s1_orig"},{"version_name":"English Dub","rip":"s1_eng"}]},"Season 02":{"versions":[{"version_name":"Original","rip":"s2_orig"}]}}}"#
                } else if first_line.contains("season=s2_orig") {
                    r#"{"episode_list":[{"f_title":"Signal S02E01 720p","fid":"f2","disk":"disk1","quality":"720p","size":"500 MB"}]}"#
                } else if first_line.contains("interface=eplist") {
                    r#"{"episode_list":[{"f_title":"Signal S01E01 1080p","fid":"f1","disk":"disk1","quality":"1080p","size":"900 MB"}]}"#
                } else if first_line.contains("fid=f2") {
                    r#"{"hostInfo":{"host":"evil@127.0.0.1"},"fileInfo":[{"url":"bad.mkv"}]}"#
                } else {
                    r#"{"hostInfo":{"host":"cdn.dramachi.example"},"fileInfo":[{"url":"signal-ep1.mkv"}]}"#
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });

        let provider = DramachiProvider::with_base_url(format!("http://{addr}/"), true).unwrap();
        let items = provider.search("signal").await.expect("search");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].media_type, "tv");

        let details = provider.get_details("d1").await.expect("details");
        assert_eq!(details.dubs.len(), 3);
        assert_eq!(details.episodes.len(), 2);
        assert_eq!(details.episodes[0].id, "1:1");
        assert_eq!(details.episodes[1].id, "2:1");

        let streams = provider.get_streams("d1::s1_eng", Some("1:1")).await.expect("streams");
        assert_eq!(streams.len(), 1);
        assert_eq!(streams[0].url, "https://cdn.dramachi.example/cdn/signal-ep1.mkv");
        assert!(streams[0].quality.contains("1080p"));

        // Malicious hostInfo.host must be rejected
        assert!(provider.get_streams("d1::s2_orig", Some("2:1")).await.is_err());
    }

    #[test]
    fn dramachi_live_endpoint_override_validates_and_resets() {
        let provider = DramachiProvider::with_base_url(DEFAULT_BASE_URL, false).unwrap();
        assert!(provider.set_endpoint_override(Some("http://api.example.com/")).is_err());
        assert!(provider.set_endpoint_override(Some("https://127.0.0.1/")).is_err());
        provider
            .set_endpoint_override(Some("https://dramachi.example.org"))
            .expect("valid https override");
        assert_eq!(provider.config_source(), "ui");
        assert_eq!(
            provider.current_endpoint().as_deref(),
            Some("https://dramachi.example.org/")
        );
        provider.set_endpoint_override(None).expect("reset");
        assert_eq!(provider.config_source(), "default");
        assert_eq!(provider.current_endpoint().as_deref(), Some(DEFAULT_BASE_URL));
    }
}
