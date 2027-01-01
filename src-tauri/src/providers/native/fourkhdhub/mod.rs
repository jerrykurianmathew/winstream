pub mod hubcloud;
pub mod parser;

use crate::providers::native::{
    build_native_http_client, format_size_label, is_public_https_or_http_url,
    parse_episode_key_pair, read_capped_bytes, read_capped_text, verify_public_dns_host,
    NativeProviderExt, DEFAULT_BROWSER_UA,
};
use crate::providers::{
    MediaProvider, ProviderMediaDetails, ProviderMediaItem, ProviderStreamSource,
};
use async_trait::async_trait;
use reqwest::header::RANGE;
use reqwest::{Client, StatusCode};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use tokio::task::JoinSet;
use url::Url;

const DEFAULT_BASE_URL: &str = "https://4khdhub.lol/";
const PAGE_CACHE_TTL: Duration = Duration::from_secs(60);

type PageCache = Arc<Mutex<Option<(String, Instant, String)>>>;

struct FourKHdHubEndpointState {
    base_url: Url,
    source: &'static str,
}

pub struct FourKHdHubProvider {
    client: Client,
    endpoint: RwLock<FourKHdHubEndpointState>,
    page_cache: PageCache,
    allow_private: bool,
}

fn env_base_url() -> Option<String> {
    std::env::var("WINSTREAM_FOURKHDHUB_URL")
        .or_else(|_| std::env::var("MOVIEBOX_FOURKHDHUB_URL"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn parse_base_url(base: &str, allow_private: bool) -> Result<Url, String> {
    let trimmed = base.trim();
    if !is_public_https_or_http_url(trimmed, !allow_private, allow_private) {
        return Err(format!("Unsafe or invalid 4KHDHub base URL '{trimmed}'"));
    }
    Url::parse(trimmed).map_err(|e| format!("Invalid 4KHDHub URL '{trimmed}': {e}"))
}

fn enrich_fourkhdhub_dns_error(err: String) -> String {
    if err.starts_with("DNS resolution failed") {
        format!("{err} — domain may be offline or rotated. Update the 4KHDHub URL or disable it in Plugins / Repos.")
    } else {
        err
    }
}

fn select_quality_diverse<T, F>(items: Vec<T>, res_of: F, max_items: usize) -> Vec<T>
where
    F: Fn(&T) -> u32,
{
    if items.len() <= max_items || max_items == 0 {
        return items;
    }
    let mut buckets: std::collections::BTreeMap<
        std::cmp::Reverse<u32>,
        std::collections::VecDeque<T>,
    > = std::collections::BTreeMap::new();
    for item in items {
        let bucket = res_of(&item);
        buckets
            .entry(std::cmp::Reverse(bucket))
            .or_default()
            .push_back(item);
    }
    let mut selected = Vec::with_capacity(max_items);
    while selected.len() < max_items {
        let mut progressed = false;
        for queue in buckets.values_mut() {
            if let Some(item) = queue.pop_front() {
                selected.push(item);
                progressed = true;
                if selected.len() >= max_items {
                    break;
                }
            }
        }
        if !progressed {
            break;
        }
    }
    selected
}

impl FourKHdHubProvider {
    pub fn from_env() -> Self {
        let (base_url, source) = match env_base_url() {
            Some(env_url) => match parse_base_url(&env_url, false) {
                Ok(parsed) => (parsed, "env"),
                Err(_) => (
                    parse_base_url(DEFAULT_BASE_URL, false).expect("valid default URL"),
                    "default",
                ),
            },
            None => (
                parse_base_url(DEFAULT_BASE_URL, false).expect("valid default URL"),
                "default",
            ),
        };
        let client = build_native_http_client(18, 5, Some(DEFAULT_BROWSER_UA), false, false);
        Self {
            client,
            endpoint: RwLock::new(FourKHdHubEndpointState { base_url, source }),
            page_cache: Arc::new(Mutex::new(None)),
            allow_private: false,
        }
    }

    #[cfg(test)]
    pub fn with_base_url(base: &str, allow_private: bool) -> Result<Self, String> {
        let base_url = parse_base_url(base, allow_private)?;
        let client =
            build_native_http_client(18, 5, Some(DEFAULT_BROWSER_UA), allow_private, allow_private);
        Ok(Self {
            client,
            endpoint: RwLock::new(FourKHdHubEndpointState {
                base_url,
                source: "default",
            }),
            page_cache: Arc::new(Mutex::new(None)),
            allow_private,
        })
    }

    fn current_endpoint_state(&self) -> (Url, &'static str) {
        let guard = self.endpoint.read().unwrap_or_else(|e| e.into_inner());
        (guard.base_url.clone(), guard.source)
    }

    fn clear_cache(&self) {
        if let Ok(mut guard) = self.page_cache.lock() {
            *guard = None;
        }
    }

    fn provider_url(&self, id: &str) -> Result<Url, String> {
        let (base_url, _) = self.current_endpoint_state();
        let url = base_url
            .join(id.trim_start_matches('/'))
            .map_err(|e| format!("Invalid 4KHDHub item path '{id}': {e}"))?;
        if url.host_str() != base_url.host_str() {
            return Err(format!("Refusing cross-host 4KHDHub path '{id}'"));
        }
        Ok(url)
    }

    async fn fetch_text(&self, url: Url) -> Result<String, String> {
        if !is_public_https_or_http_url(url.as_str(), !self.allow_private, self.allow_private) {
            return Err("Blocked unsafe 4KHDHub request URL".to_string());
        }
        if !self.allow_private {
            verify_public_dns_host(url.as_str())
                .await
                .map_err(enrich_fourkhdhub_dns_error)?;
        }
        let resp = self
            .client
            .get(url)
            .send()
            .await
            .map_err(|e| format!("4KHDHub request failed: {e}"))?
            .error_for_status()
            .map_err(|e| format!("4KHDHub HTTP error: {e}"))?;
        read_capped_text(resp, 8 * 1024 * 1024).await
    }

    async fn fetch_cached_page(&self, id: &str) -> Result<String, String> {
        let url = self.provider_url(id)?;
        let key = url.to_string();
        if let Ok(guard) = self.page_cache.lock() {
            if let Some((k, at, html)) = guard.as_ref() {
                if k == &key && at.elapsed() < PAGE_CACHE_TTL {
                    return Ok(html.clone());
                }
            }
        }
        let html = self.fetch_text(url).await?;
        if let Ok(mut guard) = self.page_cache.lock() {
            *guard = Some((key, Instant::now(), html.clone()));
        }
        Ok(html)
    }

    async fn preflight_mirror(
        client: &Client,
        allow_private: bool,
        url: &str,
        referer: &str,
    ) -> Result<(String, bool), String> {
        let valid = hubcloud::validate_playback_url(url, allow_private)?;
        if !allow_private {
            verify_public_dns_host(&valid).await?;
        }
        let resp = tokio::time::timeout(
            Duration::from_millis(3500),
            client
                .get(&valid)
                .header(RANGE, "bytes=0-8191")
                .header("Referer", referer)
                .send(),
        )
        .await
        .map_err(|_| "Mirror probe timed out".to_string())?
        .map_err(|e| format!("Mirror probe failed: {e}"))?
        .error_for_status()
        .map_err(|e| format!("Mirror returned HTTP error: {e}"))?;

        let seekable = resp.status() == StatusCode::PARTIAL_CONTENT;
        let final_url = resp.url().to_string();
        hubcloud::validate_playback_url(&final_url, allow_private)?;
        let ctype = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if ctype.contains("text/html")
            || ctype.contains("application/zip")
            || ctype.contains("text/plain")
        {
            let body = read_capped_bytes(resp, 64 * 1024).await.unwrap_or_default();
            let lower = String::from_utf8_lossy(&body).to_ascii_lowercase();
            if body_reports_expired(&lower) {
                return Err("Upstream mirror reported expired file link".to_string());
            }
            return Err(format!("Non-media content type: {ctype}"));
        }
        Ok((final_url, seekable))
    }
}

fn body_reports_expired(body_lower: &str) -> bool {
    [
        "failed to extract link",
        "token expired",
        "file not found",
        "404 not found",
        "link has expired",
        "access denied",
        "downloadquotaexceeded",
        "generate link again",
    ]
    .iter()
    .any(|p| body_lower.contains(p))
}

fn format_release_label(rel: &parser::ParsedRelease, mirror_label: &str) -> String {
    let mut parts = Vec::new();
    if let Some(q) = &rel.quality {
        parts.push(q.clone());
    }
    if let Some(c) = &rel.codec {
        parts.push(c.clone());
    }
    if let Some(sz) = rel.size_bytes {
        parts.push(format_size_label(sz));
    }
    if let Some(lang) = &rel.language {
        parts.push(lang.clone());
    }
    let clean_mirror = mirror_label.trim();
    if !clean_mirror.is_empty() {
        parts.push(clean_mirror.to_string());
    }
    if parts.is_empty() {
        rel.filename.clone()
    } else {
        parts.join(" · ")
    }
}

#[async_trait]
impl MediaProvider for FourKHdHubProvider {
    fn id(&self) -> &str {
        "fourkhdhub"
    }

    fn name(&self) -> &str {
        "4KHDHub"
    }

    fn kind(&self) -> &str {
        "native"
    }

    fn supported_feeds(&self) -> (bool, bool, bool) {
        (true, true, true)
    }

    async fn get_feed(&self, feed: &str) -> Result<Vec<ProviderMediaItem>, String> {
        let (base_url, _) = self.current_endpoint_state();
        let html = self.fetch_cached_page("/").await?;
        let all = parser::parse_search(&base_url, &html);
        let filtered = match feed.trim().to_ascii_lowercase().as_str() {
            "movies" => all
                .into_iter()
                .filter(|item| item.media_type.eq_ignore_ascii_case("movie"))
                .collect(),
            "series" => all
                .into_iter()
                .filter(|item| {
                    let lower = item.media_type.to_ascii_lowercase();
                    lower == "tv" || lower == "series"
                })
                .collect(),
            _ => all,
        };
        Ok(filtered)
    }

    async fn search(&self, query: &str) -> Result<Vec<ProviderMediaItem>, String> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        let (base_url, _) = self.current_endpoint_state();
        let mut url = base_url.clone();
        url.query_pairs_mut().append_pair("s", trimmed);
        let html = self.fetch_text(url).await?;
        Ok(parser::parse_search(&base_url, &html))
    }

    async fn get_details(&self, media_id: &str) -> Result<ProviderMediaDetails, String> {
        let html = self.fetch_cached_page(media_id).await?;
        parser::parse_details(media_id, &html)
    }

    async fn get_streams(
        &self,
        media_id: &str,
        episode_id: Option<&str>,
    ) -> Result<Vec<ProviderStreamSource>, String> {
        let (base_url, _) = self.current_endpoint_state();
        let html = self.fetch_cached_page(media_id).await?;
        let (season, episode) = parse_episode_key_pair(episode_id);
        let releases = parser::parse_releases_with_options(&html, season, episode, self.allow_private);
        if releases.is_empty() {
            return Err("4KHDHub found no releases for this title/episode.".to_string());
        }

        let referer = base_url.as_str().trim_end_matches('/').to_string();
        let selected_releases = select_quality_diverse(releases, |r| r.resolution_u32, 10);
        let max_mirrors = selected_releases
            .iter()
            .map(|r| r.mirrors.len())
            .max()
            .unwrap_or(0)
            .min(4);
        let mut tasks = JoinSet::new();
        let mut launched = 0usize;
        for mirror_idx in 0..max_mirrors {
            if launched >= 18 {
                break;
            }
            for rel in &selected_releases {
                if launched >= 18 {
                    break;
                }
                let Some(mirror) = rel.mirrors.get(mirror_idx) else {
                    continue;
                };
                launched += 1;
                let client = self.client.clone();
                let m_url = mirror.url.clone();
                let m_label = mirror.label.clone();
                let rel_clone = rel.clone();
                let allow_private = self.allow_private;
                tasks.spawn(async move {
                    let resolved = tokio::time::timeout(Duration::from_secs(7), async {
                        if m_url.contains("hubcloud.") {
                            hubcloud::resolve_hubcloud(&client, &m_url).await
                        } else if m_url.contains("hubdrive.") {
                            hubcloud::resolve_hubdrive(&client, &m_url).await
                        } else if m_url.contains("greenmotors.")
                            || m_url.contains("greenmountmotors.")
                        {
                            hubcloud::resolve_greenmotors(&client, &m_url).await
                        } else {
                            hubcloud::validate_playback_url(&m_url, allow_private)
                                .map(|u| vec![(u, m_label)])
                        }
                    })
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or_default();
                    (rel_clone, resolved)
                });
            }
        }

        const FOURK_TAIL_GRACE_MS: u64 = 3_500;
        let mut raw_candidates: Vec<(u8, u32, u64, String, String, String)> = Vec::new();
        let mut seen = HashSet::new();
        let mut tail_deadline: Option<tokio::time::Instant> = None;
        while !tasks.is_empty() {
            let next_res = if let Some(deadline) = tail_deadline {
                let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
                if remaining.is_zero() {
                    tasks.abort_all();
                    break;
                }
                match tokio::time::timeout(remaining, tasks.join_next()).await {
                    Ok(Some(res)) => res,
                    Ok(None) => break,
                    Err(_) => {
                        tasks.abort_all();
                        break;
                    }
                }
            } else {
                match tasks.join_next().await {
                    Some(res) => res,
                    None => break,
                }
            };
            if let Ok((rel, list)) = next_res {
                for (url, label) in list {
                    if seen.insert(url.clone()) {
                        let s = hubcloud::score_mirror(&url, &label);
                        raw_candidates.push((
                            s,
                            rel.resolution_u32,
                            rel.size_bytes.unwrap_or(0),
                            url,
                            format_release_label(&rel, &label),
                            label,
                        ));
                    }
                }
                if tail_deadline.is_none() && raw_candidates.len() >= 4 {
                    tail_deadline =
                        Some(tokio::time::Instant::now() + Duration::from_millis(FOURK_TAIL_GRACE_MS));
                }
            }
        }
        if raw_candidates.is_empty() {
            return Err("4KHDHub could not resolve any working mirror links.".to_string());
        }

        raw_candidates.sort_by_key(|(score, res, size, _, _, _)| (*score, std::cmp::Reverse(*res), std::cmp::Reverse(*size)));

        // Preflight quality-diverse candidates concurrently so all resolution tiers stay represented
        let mut probes = JoinSet::new();
        let preflight_targets =
            select_quality_diverse(raw_candidates, |(_, res, _, _, _, _)| *res, 14);
        for (score, res, size, url, quality_label, _) in preflight_targets {
            let client = self.client.clone();
            let ref_clone = referer.clone();
            let allow_private = self.allow_private;
            probes.spawn(async move {
                let (playable_url, seekable) =
                    FourKHdHubProvider::preflight_mirror(&client, allow_private, &url, &ref_clone)
                        .await?;
                Ok::<_, String>((seekable, score, res, size, playable_url, quality_label))
            });
        }

        let mut working: Vec<(bool, u8, u32, u64, ProviderStreamSource)> = Vec::new();
        let mut seen_final = HashSet::new();
        while let Some(res) = probes.join_next().await {
            if let Ok(Ok((seekable, score, res_u32, size, url, quality))) = res {
                if seen_final.insert(url.clone()) {
                    working.push((
                        seekable,
                        score,
                        res_u32,
                        size,
                        ProviderStreamSource {
                            url,
                            quality,
                            referer: Some(referer.clone()),
                            user_agent: Some(DEFAULT_BROWSER_UA.to_string()),
                            headers: HashMap::new(),
                            subtitles: Vec::new(),
                        },
                    ));
                }
            }
        }

        if working.is_empty() {
            return Err("4KHDHub candidate mirrors failed preflight checks.".to_string());
        }

        working.sort_by_key(|(seekable, score, res, size, _)| {
            (!*seekable, *score, std::cmp::Reverse(*res), std::cmp::Reverse(*size))
        });

        Ok(working.into_iter().map(|(_, _, _, _, s)| s).collect())
    }
}

impl NativeProviderExt for FourKHdHubProvider {
    fn runtime_note(&self) -> Option<String> {
        let (base_url, _) = self.current_endpoint_state();
        Some(format!("Host: {}", base_url.host_str().unwrap_or("4khdhub")))
    }

    fn env_vars(&self) -> &'static [&'static str] {
        &["WINSTREAM_FOURKHDHUB_URL", "MOVIEBOX_FOURKHDHUB_URL"]
    }

    fn config_source(&self) -> &'static str {
        self.current_endpoint_state().1
    }

    fn supports_ui_config(&self) -> bool {
        true
    }

    fn current_endpoint(&self) -> Option<String> {
        Some(self.current_endpoint_state().0.to_string())
    }

    fn default_endpoint(&self) -> Option<String> {
        Some(DEFAULT_BASE_URL.to_string())
    }

    fn set_endpoint_override(&self, url: Option<&str>) -> Result<(), String> {
        let next = match url.map(str::trim).filter(|s| !s.is_empty()) {
            Some(raw) => FourKHdHubEndpointState {
                base_url: parse_base_url(raw, self.allow_private)?,
                source: "ui",
            },
            None => match env_base_url().and_then(|e| parse_base_url(&e, self.allow_private).ok()) {
                Some(parsed) => FourKHdHubEndpointState {
                    base_url: parsed,
                    source: "env",
                },
                None => FourKHdHubEndpointState {
                    base_url: parse_base_url(DEFAULT_BASE_URL, self.allow_private)?,
                    source: "default",
                },
            },
        };
        {
            let mut guard = self
                .endpoint
                .write()
                .map_err(|_| "4KHDHub endpoint lock poisoned".to_string())?;
            *guard = next;
        }
        self.clear_cache();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn rejects_unsafe_fourkhdhub_base_urls() {
        assert!(FourKHdHubProvider::with_base_url("http://4khdhub.one/", false).is_err());
        assert!(FourKHdHubProvider::with_base_url("https://127.0.0.1:8443/", false).is_err());
        assert!(FourKHdHubProvider::with_base_url("https://169.254.169.254/", false).is_err());
        assert!(FourKHdHubProvider::with_base_url("https://user:pass@4khdhub.one/", false).is_err());
        assert!(FourKHdHubProvider::with_base_url("https://4khdhub.one/", false).is_ok());
    }

    #[tokio::test]
    async fn fourkhdhub_mock_server_end_to_end_and_rejects_expired_mirrors() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let base = format!("http://{addr}/");
        tokio::spawn(async move {
            for _ in 0..8 {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = vec![0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let (status, ctype, body) = if first_line.contains("?s=") {
                    (
                        "200 OK",
                        "text/html",
                        r#"<a class="movie-card" href="/movie-dune-2024"><span class="movie-card-title">Dune</span><span class="movie-card-meta">2024</span></a>"#.to_string(),
                    )
                } else if first_line.contains("/movie-dune-2024") {
                    (
                        "200 OK",
                        "text/html",
                        format!(
                            r#"<h1>Dune (2024)</h1><div class="download-item"><span class="file-title">Dune.2024.1080p.x265.mkv</span><span class="badge-size">2.0 GB</span><a href="http://{addr}/video.mkv">Direct</a><a href="http://{addr}/expired.mkv">Expired</a></div>"#
                        ),
                    )
                } else if first_line.contains("/expired.mkv") {
                    ("200 OK", "text/html", "<html>token expired</html>".to_string())
                } else {
                    ("206 Partial Content", "video/x-matroska", "01234567".to_string())
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });

        let provider = FourKHdHubProvider::with_base_url(&base, true).unwrap();
        let results = provider.search("dune").await.expect("search");
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].title, "Dune");

        let details = provider.get_details(&results[0].id).await.expect("details");
        assert_eq!(details.title, "Dune");

        let streams = provider.get_streams(&results[0].id, None).await.expect("streams");
        assert_eq!(streams.len(), 1);
        assert!(streams[0].url.ends_with("/video.mkv"));
        assert!(streams[0].quality.contains("1080p"));
        assert!(streams[0].quality.contains("HEVC"));
        assert_eq!(
            streams[0].referer.as_deref(),
            Some(base.trim_end_matches('/'))
        );
        assert_eq!(
            streams[0].user_agent.as_deref(),
            Some(DEFAULT_BROWSER_UA)
        );
    }

    #[tokio::test]
    async fn fourkhdhub_get_feed_returns_home_movies_and_series() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener.accept().await {
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf).await;
                let body = r#"<html><body>
                  <a class="movie-card" href="/dune-part-two-movie-2024/"><img src="https://img.example/1.jpg"><h3 class="movie-card-title">Dune Part Two</h3><span class="movie-card-meta">2024</span></a>
                  <a class="movie-card" href="/fallout-series-2024/"><img src="https://img.example/2.jpg"><h3 class="movie-card-title">Fallout</h3><span class="movie-card-meta">2024</span></a>
                </body></html>"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });
        let provider =
            FourKHdHubProvider::with_base_url(&format!("http://{addr}/"), true).expect("init");
        assert_eq!(provider.supported_feeds(), (true, true, true));
        let home = provider.get_feed("home").await.expect("home feed");
        assert_eq!(home.len(), 2);
        let movies = provider.get_feed("movies").await.expect("movies feed");
        assert_eq!(movies.len(), 1);
        assert_eq!(movies[0].title, "Dune Part Two");
        let series = provider.get_feed("series").await.expect("series feed");
        assert_eq!(series.len(), 1);
        assert_eq!(series[0].title, "Fallout");
    }

    #[tokio::test]
    async fn fourkhdhub_live_endpoint_override_validates_clears_cache_and_resets() {
        let strict = FourKHdHubProvider::with_base_url(DEFAULT_BASE_URL, false).unwrap();
        assert!(strict.set_endpoint_override(Some("http://mirror.example.com/")).is_err());
        assert!(strict.set_endpoint_override(Some("https://127.0.0.1/")).is_err());
        strict
            .set_endpoint_override(Some("https://mirror.example.com/"))
            .expect("valid https mirror");
        assert_eq!(strict.config_source(), "ui");
        assert_eq!(
            strict.current_endpoint().as_deref(),
            Some("https://mirror.example.com/")
        );
        strict.set_endpoint_override(None).expect("reset to default");
        assert_eq!(strict.config_source(), "default");
        assert_eq!(strict.current_endpoint().as_deref(), Some(DEFAULT_BASE_URL));

        // Prove cache invalidation when switching endpoint live
        let listener_a = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr_a = listener_a.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener_a.accept().await {
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf).await;
                let body = r#"<a class="movie-card" href="/a/"><h3 class="movie-card-title">Title A</h3></a>"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });
        let listener_b = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr_b = listener_b.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener_b.accept().await {
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf).await;
                let body = r#"<a class="movie-card" href="/b/"><h3 class="movie-card-title">Title B</h3></a>"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });

        let provider =
            FourKHdHubProvider::with_base_url(&format!("http://{addr_a}/"), true).unwrap();
        let feed_a = provider.get_feed("home").await.expect("feed A");
        assert_eq!(feed_a[0].title, "Title A");

        provider
            .set_endpoint_override(Some(&format!("http://{addr_b}/")))
            .expect("switch to server B");
        let feed_b = provider.get_feed("home").await.expect("feed B");
        assert_eq!(feed_b[0].title, "Title B");
    }

    #[test]
    fn select_quality_diverse_retains_all_resolution_tiers() {
        let items = vec![
            (2160u32, "4k-1"),
            (2160, "4k-2"),
            (2160, "4k-3"),
            (2160, "4k-4"),
            (1080, "1080-1"),
            (1080, "1080-2"),
            (720, "720-1"),
            (480, "480-1"),
        ];
        let picked = select_quality_diverse(items, |(res, _)| *res, 5);
        let resolutions: std::collections::HashSet<u32> =
            picked.iter().map(|(res, _)| *res).collect();
        assert_eq!(picked.len(), 5);
        assert!(resolutions.contains(&2160));
        assert!(resolutions.contains(&1080));
        assert!(resolutions.contains(&720));
        assert!(resolutions.contains(&480));
    }
}
