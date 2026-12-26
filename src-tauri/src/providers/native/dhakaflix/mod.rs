use crate::diagnostics;
use crate::providers::native::{
    build_origin_locked_http_client, detect_audio_language, detect_codec, detect_resolution_label,
    extract_4digit_year, extract_url_origin, format_size_label, has_path_traversal,
    is_allowed_bdix_url, parse_episode_key_pair, parse_resolution, parse_season_episode,
    percent_decode_lossy, read_capped_bytes, read_capped_text, NativeProviderExt, UrlOrigin,
    DEFAULT_BROWSER_UA,
};
use crate::providers::{
    MediaProvider, ProviderMediaDetails, ProviderMediaItem, ProviderStreamSource,
};
use async_trait::async_trait;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};
use tokio::task::JoinSet;
use url::Url;

const DEFAULT_SERVERS: &[(&str, &str)] = &[
    ("http://172.16.50.7", "/DHAKA-FLIX-7/"),
    ("http://172.16.50.14", "/DHAKA-FLIX-14/"),
    ("http://172.16.50.12", "/DHAKA-FLIX-12/"),
    ("http://172.16.50.9", "/DHAKA-FLIX-9/"),
];
const DEAD_TTL: Duration = Duration::from_secs(60);

struct DhakaFlixEndpointState {
    client: reqwest::Client,
    servers: Vec<(String, String, UrlOrigin)>,
    source: &'static str,
}

pub struct DhakaFlixProvider {
    endpoint: RwLock<DhakaFlixEndpointState>,
    allow_loopback_for_test: bool,
    recent_fails: Arc<RwLock<HashMap<String, Instant>>>,
}

fn env_dhakaflix_servers() -> Option<Vec<(String, String)>> {
    std::env::var("WINSTREAM_DHAKAFLIX_URL")
        .ok()
        .and_then(|raw| parse_custom_server_specs(&raw).ok())
}

fn default_server_pairs() -> Vec<(String, String)> {
    DEFAULT_SERVERS
        .iter()
        .map(|(b, p)| ((*b).to_string(), (*p).to_string()))
        .collect()
}

fn build_endpoint_state(
    servers: Vec<(String, String)>,
    allow_loopback_for_test: bool,
    source: &'static str,
) -> Result<DhakaFlixEndpointState, String> {
    let mut validated = Vec::new();
    let mut origins = Vec::new();
    for (base, share) in servers {
        let clean_base = base.trim().trim_end_matches('/').to_string();
        if !is_allowed_bdix_url(&clean_base, allow_loopback_for_test) {
            return Err(format!(
                "Unsafe or invalid DhakaFlix server URL '{clean_base}'. Loopback, link-local/metadata, and credentialed URLs are blocked."
            ));
        }
        let parsed = Url::parse(&clean_base)
            .map_err(|e| format!("Invalid DhakaFlix URL '{clean_base}': {e}"))?;
        let origin = extract_url_origin(&parsed)
            .ok_or_else(|| format!("Invalid DhakaFlix origin '{clean_base}'"))?;
        let clean_share = if share.trim_matches('/').is_empty() {
            "/".to_string()
        } else {
            format!("/{}/", share.trim_matches('/'))
        };
        origins.push(origin.clone());
        validated.push((clean_base, clean_share, origin));
    }
    if validated.is_empty() {
        return Err("DhakaFlix requires at least one configured server.".to_string());
    }
    let client = build_origin_locked_http_client(
        5,
        2,
        Some(DEFAULT_BROWSER_UA),
        origins,
        allow_loopback_for_test,
    );
    Ok(DhakaFlixEndpointState {
        client,
        servers: validated,
        source,
    })
}

impl DhakaFlixProvider {
    pub fn from_env() -> Self {
        let state = match env_dhakaflix_servers() {
            Some(servers) => build_endpoint_state(servers, false, "env").unwrap_or_else(|_| {
                build_endpoint_state(default_server_pairs(), false, "default")
                    .expect("valid default BDIX servers")
            }),
            None => build_endpoint_state(default_server_pairs(), false, "default")
                .expect("valid default BDIX servers"),
        };
        Self {
            endpoint: RwLock::new(state),
            allow_loopback_for_test: false,
            recent_fails: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    #[cfg(test)]
    pub fn with_servers(servers: Vec<(String, String)>) -> Result<Self, String> {
        Self::with_servers_inner(servers, false)
    }

    #[cfg(test)]
    fn with_servers_inner(
        servers: Vec<(String, String)>,
        allow_loopback_for_test: bool,
    ) -> Result<Self, String> {
        let state = build_endpoint_state(servers, allow_loopback_for_test, "default")?;
        Ok(Self {
            endpoint: RwLock::new(state),
            allow_loopback_for_test,
            recent_fails: Arc::new(RwLock::new(HashMap::new())),
        })
    }

    fn snapshot_endpoint(&self) -> (reqwest::Client, Vec<(String, String, UrlOrigin)>, &'static str) {
        let guard = self.endpoint.read().unwrap_or_else(|e| e.into_inner());
        (guard.client.clone(), guard.servers.clone(), guard.source)
    }

    fn healthy_servers(
        &self,
        servers: &[(String, String, UrlOrigin)],
    ) -> Vec<(String, String)> {
        let guard = self.recent_fails.read().unwrap_or_else(|e| e.into_inner());
        servers
            .iter()
            .filter(|(base, _, _)| guard.get(base).is_none_or(|at| at.elapsed() >= DEAD_TTL))
            .map(|(b, p, _)| (b.clone(), p.clone()))
            .collect()
    }

    fn match_configured_server(
        &self,
        servers: &[(String, String, UrlOrigin)],
        raw_base: &str,
    ) -> Option<(String, String, UrlOrigin)> {
        if !is_allowed_bdix_url(raw_base, self.allow_loopback_for_test) {
            return None;
        }
        let parsed = Url::parse(raw_base).ok()?;
        let origin = extract_url_origin(&parsed)?;
        servers.iter().find(|(_, _, o)| o == &origin).cloned()
    }
}

fn parse_custom_server_spec(raw: &str) -> Option<(String, String)> {
    let url = Url::parse(raw.trim()).ok()?;
    let base = format!("{}://{}", url.scheme(), url.host_str()?);
    let base = match url.port() {
        Some(port) => format!("{base}:{port}"),
        None => base,
    };
    let path = if url.path().trim_matches('/').is_empty() {
        "/".to_string()
    } else {
        format!("/{}/", url.path().trim_matches('/'))
    };
    Some((base, path))
}

fn parse_custom_server_specs(raw: &str) -> Result<Vec<(String, String)>, String> {
    let mut parsed = Vec::new();
    for entry in raw.split([',', '\n', '\r']) {
        let trimmed = entry.trim();
        if trimmed.is_empty() {
            continue;
        }
        let pair = parse_custom_server_spec(trimmed)
            .ok_or_else(|| format!("Invalid DhakaFlix server URL '{trimmed}'."))?;
        parsed.push(pair);
    }
    if parsed.is_empty() {
        return Err("DhakaFlix requires at least one configured server URL.".to_string());
    }
    Ok(parsed)
}

fn parse_dhakaflix_id(id: &str) -> Option<(&str, &str)> {
    let scheme_end = id.find("://")? + 3;
    let rel_slash = id[scheme_end..].find('/')?;
    let sep = scheme_end + rel_slash - 1;
    if id[sep..].starts_with(":/") {
        Some((&id[..sep], &id[sep + 1..]))
    } else {
        None
    }
}

fn join_under_share(
    base_url: &str,
    expected_origin: &UrlOrigin,
    share_prefix: &str,
    href: &str,
    allow_loopback_for_test: bool,
) -> Option<String> {
    if has_path_traversal(href) {
        return None;
    }
    let base = Url::parse(base_url).ok()?;
    let joined = base.join(href).ok()?;
    if !is_allowed_bdix_url(joined.as_str(), allow_loopback_for_test)
        || has_path_traversal(joined.as_str())
        || extract_url_origin(&joined).as_ref() != Some(expected_origin)
        || !joined.path().starts_with(share_prefix)
    {
        return None;
    }
    Some(joined.to_string())
}

fn parse_title_and_year(raw: &str) -> (String, Option<i32>) {
    let trimmed = raw.trim();
    if let Some(start) = trimmed.rfind('(') {
        if let Some(rel_end) = trimmed[start..].find(')') {
            let inside = trimmed[start + 1..start + rel_end].trim();
            if inside.len() == 4 && inside.bytes().all(|b| b.is_ascii_digit()) {
                if let Some(year) = extract_4digit_year(inside) {
                    return (trimmed[..start].trim().to_string(), Some(year));
                }
            }
        }
    }
    (trimmed.to_string(), extract_4digit_year(trimmed))
}

fn quality_rank(name: &str) -> u8 {
    match parse_resolution(name) {
        Some(r) if r >= 2160 => 3,
        Some(1080) => 2,
        Some(720) => 1,
        _ => 0,
    }
}

#[async_trait]
impl MediaProvider for DhakaFlixProvider {
    fn id(&self) -> &str {
        "bdix-dhakaflix"
    }

    fn name(&self) -> &str {
        "DhakaFlix (BDIX)"
    }

    fn kind(&self) -> &str {
        "native"
    }

    async fn search(&self, query: &str) -> Result<Vec<ProviderMediaItem>, String> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        let (base_client, configured_servers, _) = self.snapshot_endpoint();
        let servers = self.healthy_servers(&configured_servers);
        if servers.is_empty() {
            return Err("DhakaFlix servers temporarily unreachable (requires BDIX network).".to_string());
        }

        let mut join = JoinSet::new();
        for (base_url, href) in servers {
            let client = base_client.clone();
            let fails = self.recent_fails.clone();
            let q = trimmed.to_string();
            let allow_loopback = self.allow_loopback_for_test;
            join.spawn(async move {
                let url = format!("{base_url}{href}");
                if !is_allowed_bdix_url(&url, allow_loopback) {
                    return (Vec::new(), false);
                }
                let body = json!({
                    "action": "get",
                    "search": { "href": href, "pattern": q, "ignorecase": true }
                });
                let mut found: Vec<(ProviderMediaItem, u8)> = Vec::new();
                let mut ok = false;
                match client.post(&url).json(&body).send().await {
                    Ok(resp) if resp.status().is_success() => {
                        if let Ok(text) = read_capped_text(resp, 8 * 1024 * 1024).await {
                            if let Ok(val) = serde_json::from_str::<Value>(&text) {
                                ok = true;
                                if let Some(arr) = val.get("search").and_then(Value::as_array) {
                                    for item in arr {
                                        let Some(item_href) =
                                            item.get("href").and_then(Value::as_str)
                                        else {
                                            continue;
                                        };
                                        let is_dir = item_href.ends_with('/');
                                        let mut parts: Vec<&str> = item_href
                                            .split('/')
                                            .filter(|p| !p.is_empty())
                                            .collect();
                                        if !is_dir && parts.len() > 1 {
                                            parts.pop();
                                        }
                                        let Some(last) = parts.last() else {
                                            continue;
                                        };
                                        let folder_path = format!("/{}/", parts.join("/"));
                                        let decoded = percent_decode_lossy(last);
                                        let rank = quality_rank(&decoded);
                                        let (title, year) = parse_title_and_year(&decoded);
                                        found.push((
                                            ProviderMediaItem {
                                                id: format!(
                                                    "{base_url}:{href}{}",
                                                    folder_path.trim_start_matches(&href)
                                                ),
                                                title,
                                                poster: String::new(),
                                                media_type: "movie".to_string(),
                                                year,
                                                genres: Vec::new(),
                                                section: None,
                                                language: None,
                                            },
                                            rank,
                                        ));
                                    }
                                }
                            }
                        }
                    }
                    Ok(resp) => {
                        diagnostics::log_warn(
                            "dhakaflix",
                            format!("search returned HTTP {}", resp.status().as_u16()),
                        );
                        if let Ok(mut guard) = fails.write() {
                            guard.insert(base_url, Instant::now());
                        }
                    }
                    Err(err) => {
                        diagnostics::log_warn("dhakaflix", format!("search failed: {err}"));
                        if let Ok(mut guard) = fails.write() {
                            guard.insert(base_url, Instant::now());
                        }
                    }
                }
                (found, ok)
            });
        }

        let mut any_ok = false;
        let mut best: HashMap<(String, Option<i32>), (ProviderMediaItem, u8)> = HashMap::new();
        while let Some(res) = join.join_next().await {
            if let Ok((items, ok)) = res {
                any_ok |= ok;
                for (item, rank) in items {
                    let key = (item.title.to_ascii_lowercase(), item.year);
                    if best.get(&key).is_none_or(|(_, prev)| rank > *prev) {
                        best.insert(key, (item, rank));
                    }
                }
            }
        }
        if !any_ok {
            return Err("All DhakaFlix servers failed or are unreachable (requires BDIX network).".to_string());
        }
        let mut out: Vec<ProviderMediaItem> = best.into_values().map(|(item, _)| item).collect();
        out.sort_by_key(|item| item.title.to_ascii_lowercase());
        Ok(out)
    }

    async fn get_details(&self, media_id: &str) -> Result<ProviderMediaDetails, String> {
        let (raw_base, path) =
            parse_dhakaflix_id(media_id).ok_or_else(|| "Invalid DhakaFlix item id.".to_string())?;
        let (_, configured_servers, _) = self.snapshot_endpoint();
        if self
            .match_configured_server(&configured_servers, raw_base)
            .is_none()
        {
            return Err("DhakaFlix item id does not match a configured BDIX server.".to_string());
        }
        let title = path
            .split('/')
            .rfind(|p| !p.is_empty())
            .map(percent_decode_lossy)
            .unwrap_or_else(|| "Unknown".to_string());
        let (clean_title, _) = parse_title_and_year(&title);
        Ok(ProviderMediaDetails {
            id: media_id.to_string(),
            title: clean_title,
            poster: String::new(),
            description: String::new(),
            media_type: "movie".to_string(),
            episodes: Vec::new(),
            dubs: Vec::new(),
        })
    }

    async fn get_streams(
        &self,
        media_id: &str,
        episode_id: Option<&str>,
    ) -> Result<Vec<ProviderStreamSource>, String> {
        let Some((raw_base, path)) = parse_dhakaflix_id(media_id) else {
            return Err("Invalid DhakaFlix item id.".to_string());
        };
        let (client, configured_servers, _) = self.snapshot_endpoint();
        // Reject any media_id whose origin is not in the configured BDIX server allowlist.
        let Some((base_url, share_prefix, expected_origin)) =
            self.match_configured_server(&configured_servers, raw_base)
        else {
            return Err("Blocked DhakaFlix item id: host is not in configured BDIX servers.".to_string());
        };
        if has_path_traversal(path) || !path.starts_with(share_prefix.as_str()) {
            return Err("Blocked DhakaFlix item id: invalid share path.".to_string());
        }

        let api_url = format!("{base_url}{share_prefix}");
        if !is_allowed_bdix_url(&api_url, self.allow_loopback_for_test) {
            return Err("Blocked unsafe DhakaFlix API URL.".to_string());
        }
        let body = json!({
            "action": "get",
            "items": { "href": path, "what": 1 }
        });
        let resp = client
            .post(&api_url)
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("DhakaFlix unreachable (requires BDIX network): {e}"))?
            .error_for_status()
            .map_err(|e| format!("DhakaFlix HTTP error: {e}"))?;
        let bytes = read_capped_bytes(resp, 8 * 1024 * 1024).await?;
        let json: Value = serde_json::from_slice(&bytes)
            .map_err(|e| format!("Invalid DhakaFlix items JSON: {e}"))?;
        let items = json
            .get("items")
            .and_then(Value::as_array)
            .ok_or_else(|| "DhakaFlix response missing items array.".to_string())?;

        let target = {
            let pair = parse_episode_key_pair(episode_id);
            (pair.0 > 0 || pair.1 > 0).then_some(pair)
        };

        let mut sources = Vec::new();
        for item in items {
            let Some(href) = item.get("href").and_then(Value::as_str) else {
                continue;
            };
            let size = item.get("size").and_then(Value::as_u64).unwrap_or(0);
            let decoded = percent_decode_lossy(href.rsplit('/').next().unwrap_or("video"));
            let lower = decoded.to_ascii_lowercase();
            if !lower.ends_with(".mkv")
                && !lower.ends_with(".mp4")
                && !lower.ends_with(".avi")
                && !lower.ends_with(".webm")
            {
                continue;
            }
            if let Some(t) = target {
                if parse_season_episode(&decoded) != Some(t) {
                    continue;
                }
            }
            let Some(stream_url) = join_under_share(
                &base_url,
                &expected_origin,
                &share_prefix,
                href,
                self.allow_loopback_for_test,
            ) else {
                continue;
            };
            let mut parts = Vec::new();
            if let Some(q) = detect_resolution_label(&lower) {
                parts.push(q);
            }
            if let Some(c) = detect_codec(&lower) {
                parts.push(c);
            }
            if size > 0 {
                parts.push(format_size_label(size));
            }
            if let Some(l) = detect_audio_language(&lower) {
                parts.push(l);
            }
            parts.push("DhakaFlix".to_string());

            sources.push(ProviderStreamSource {
                url: stream_url,
                quality: parts.join(" · "),
                referer: None,
                user_agent: Some(DEFAULT_BROWSER_UA.to_string()),
                headers: HashMap::new(),
                subtitles: Vec::new(),
            });
        }
        if sources.is_empty() {
            return Err("DhakaFlix returned no playable video files.".to_string());
        }
        Ok(sources)
    }
}

impl NativeProviderExt for DhakaFlixProvider {
    fn runtime_note(&self) -> Option<String> {
        Some("Requires Bangladesh BDIX LAN (origin-locked, loopback/metadata blocked).".to_string())
    }

    fn env_vars(&self) -> &'static [&'static str] {
        &["WINSTREAM_DHAKAFLIX_URL"]
    }

    fn config_source(&self) -> &'static str {
        self.snapshot_endpoint().2
    }

    fn supports_ui_config(&self) -> bool {
        true
    }

    fn current_endpoint(&self) -> Option<String> {
        let (_, servers, _) = self.snapshot_endpoint();
        Some(
            servers
                .iter()
                .map(|(b, p, _)| format!("{b}{p}"))
                .collect::<Vec<_>>()
                .join(", "),
        )
    }

    fn default_endpoint(&self) -> Option<String> {
        Some(
            DEFAULT_SERVERS
                .iter()
                .map(|(b, p)| format!("{b}{p}"))
                .collect::<Vec<_>>()
                .join(", "),
        )
    }

    fn set_endpoint_override(&self, url: Option<&str>) -> Result<(), String> {
        let next = match url.map(str::trim).filter(|s| !s.is_empty()) {
            Some(raw) => {
                let pairs = parse_custom_server_specs(raw)?;
                build_endpoint_state(pairs, self.allow_loopback_for_test, "ui")?
            }
            None => match env_dhakaflix_servers()
                .and_then(|s| build_endpoint_state(s, self.allow_loopback_for_test, "env").ok())
            {
                Some(state) => state,
                None => build_endpoint_state(
                    default_server_pairs(),
                    self.allow_loopback_for_test,
                    "default",
                )?,
            },
        };
        {
            let mut guard = self
                .endpoint
                .write()
                .map_err(|_| "DhakaFlix endpoint lock poisoned".to_string())?;
            *guard = next;
        }
        if let Ok(mut fails) = self.recent_fails.write() {
            fails.clear();
        }
        Ok(())
    }

    fn bdix_allowlist(&self) -> Vec<(UrlOrigin, Option<String>)> {
        let (_, servers, _) = self.snapshot_endpoint();
        servers
            .into_iter()
            .map(|(_, share, origin)| (origin, Some(share)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn validates_bdix_servers_and_share_containment() {
        assert!(DhakaFlixProvider::with_servers(vec![("http://127.0.0.1:9200".into(), "/".into())]).is_err());
        assert!(DhakaFlixProvider::with_servers(vec![("http://169.254.169.254".into(), "/".into())]).is_err());
        assert!(DhakaFlixProvider::with_servers(vec![("http://172.16.50.7".into(), "/DHAKA-FLIX-7/".into())]).is_ok());

        let origin = extract_url_origin(&Url::parse("http://172.16.50.7").unwrap()).unwrap();
        assert!(join_under_share("http://172.16.50.7", &origin, "/DHAKA-FLIX-7/", "/DHAKA-FLIX-7/a.mkv", false).is_some());
        assert!(join_under_share("http://172.16.50.7", &origin, "/DHAKA-FLIX-7/", "/DHAKA-FLIX-7/../secret.mkv", false).is_none());
        assert!(join_under_share("http://172.16.50.7", &origin, "/DHAKA-FLIX-7/", "/OTHER/a.mkv", false).is_none());
        assert!(join_under_share("http://172.16.50.7", &origin, "/DHAKA-FLIX-7/", "http://172.16.50.7:8080/DHAKA-FLIX-7/a.mkv", false).is_none());
    }

    #[tokio::test]
    async fn dhakaflix_rejects_forged_media_id_targeting_unconfigured_host_or_traversal() {
        let provider = DhakaFlixProvider::with_servers(vec![(
            "http://172.16.50.7".to_string(),
            "/DHAKA-FLIX-7/".to_string(),
        )])
        .unwrap();
        assert!(provider
            .get_streams("http://127.0.0.1:9200:/_search", None)
            .await
            .is_err());
        assert!(provider
            .get_streams("http://172.16.50.7:/DHAKA-FLIX-7/../../etc/passwd", None)
            .await
            .is_err());
        assert!(provider
            .get_streams("http://172.16.50.7:/OTHER-SHARE/movie/", None)
            .await
            .is_err());
        assert!(provider
            .get_details("http://169.254.169.254:/latest/meta-data/")
            .await
            .is_err());
    }

    #[tokio::test]
    async fn dhakaflix_blocks_redirect_to_localhost_or_other_origin() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener.accept().await {
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf).await;
                let resp = "HTTP/1.1 302 Found\r\nLocation: http://169.254.169.254/latest/meta-data/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });
        let provider = DhakaFlixProvider::with_servers_inner(
            vec![(format!("http://{addr}"), "/".to_string())],
            true,
        )
        .unwrap();
        assert!(provider.search("inception").await.is_err());
    }

    #[tokio::test]
    async fn dhakaflix_mock_server_search_and_streams() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for _ in 0..2 {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = vec![0u8; 2048];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let body = if req.contains("\"search\"") {
                    r#"{"search":[{"href":"/Movies/Inception%20(2010)/"}]}"#
                } else {
                    r#"{"items":[{"href":"/Movies/Inception.2010.2160p.HEVC.Dual.mkv","size":4294967296},{"href":"/Movies/readme.txt","size":128}]}"#
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });

        let provider = DhakaFlixProvider::with_servers_inner(
            vec![(format!("http://{addr}"), "/".to_string())],
            true,
        )
        .unwrap();
        let items = provider.search("inception").await.expect("search");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Inception");
        assert_eq!(items[0].year, Some(2010));

        let streams = provider.get_streams(&items[0].id, None).await.expect("streams");
        assert_eq!(streams.len(), 1);
        assert!(streams[0].quality.contains("2160p"));
        assert!(streams[0].quality.contains("HEVC"));
        assert!(streams[0].quality.contains("Dual Audio"));
    }

    #[test]
    fn dhakaflix_live_endpoint_override_updates_allowlist_and_rejects_bad_specs() {
        let provider = DhakaFlixProvider::with_servers(default_server_pairs()).unwrap();
        assert!(provider.set_endpoint_override(Some("http://127.0.0.1:9200/")).is_err());
        assert!(provider.set_endpoint_override(Some("http://169.254.169.254/")).is_err());
        assert!(provider.set_endpoint_override(Some("not-a-url")).is_err());
        provider
            .set_endpoint_override(Some("http://172.16.50.20/SHARE-A/\nhttp://172.16.50.21/SHARE-B"))
            .expect("valid BDIX multi-server override");
        assert_eq!(provider.config_source(), "ui");
        assert_eq!(
            provider.current_endpoint().as_deref(),
            Some("http://172.16.50.20/SHARE-A/, http://172.16.50.21/SHARE-B/")
        );
        let allowlist = provider.bdix_allowlist();
        assert_eq!(allowlist.len(), 2);
        assert_eq!(allowlist[0].0 .1, "172.16.50.20");
        assert_eq!(allowlist[0].1.as_deref(), Some("/SHARE-A/"));
        assert_eq!(allowlist[1].0 .1, "172.16.50.21");
        assert_eq!(allowlist[1].1.as_deref(), Some("/SHARE-B/"));

        provider.set_endpoint_override(None).expect("reset");
        assert_eq!(provider.config_source(), "default");
        assert_eq!(provider.bdix_allowlist().len(), DEFAULT_SERVERS.len());
    }
}
