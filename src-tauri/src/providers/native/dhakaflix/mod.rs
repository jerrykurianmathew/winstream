use crate::diagnostics;
use crate::providers::native::{
    build_native_http_client, detect_audio_language, detect_codec, detect_resolution_label,
    extract_4digit_year, format_size_label, parse_episode_key_pair, parse_resolution,
    parse_season_episode, percent_decode_lossy, read_capped_bytes, read_capped_text,
    NativeProviderExt, DEFAULT_BROWSER_UA,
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

pub struct DhakaFlixProvider {
    client: reqwest::Client,
    servers: Vec<(String, String)>,
    recent_fails: Arc<RwLock<HashMap<String, Instant>>>,
}

impl DhakaFlixProvider {
    pub fn from_env() -> Self {
        let custom = std::env::var("WINSTREAM_DHAKAFLIX_URL")
            .ok()
            .and_then(|raw| parse_custom_server_spec(&raw));
        let servers = match custom {
            Some(pair) => vec![pair],
            None => DEFAULT_SERVERS
                .iter()
                .map(|(b, p)| ((*b).to_string(), (*p).to_string()))
                .collect(),
        };
        Self::with_servers(servers)
    }

    pub fn with_servers(servers: Vec<(String, String)>) -> Self {
        Self {
            client: build_native_http_client(5, 2, Some(DEFAULT_BROWSER_UA), true, true),
            servers,
            recent_fails: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    fn healthy_servers(&self) -> Vec<(String, String)> {
        let guard = self.recent_fails.read().unwrap_or_else(|e| e.into_inner());
        self.servers
            .iter()
            .filter(|(base, _)| guard.get(base).is_none_or(|at| at.elapsed() >= DEAD_TTL))
            .cloned()
            .collect()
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

fn join_under_share(base_url: &str, share_prefix: &str, href: &str) -> Option<String> {
    let base = Url::parse(base_url).ok()?;
    let joined = base.join(href).ok()?;
    if joined.host_str() != base.host_str() {
        return None;
    }
    if !joined.path().starts_with(share_prefix) {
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
        let servers = self.healthy_servers();
        if servers.is_empty() {
            return Err("DhakaFlix servers temporarily unreachable (requires BDIX network).".to_string());
        }

        let mut join = JoinSet::new();
        for (base_url, href) in servers {
            let client = self.client.clone();
            let fails = self.recent_fails.clone();
            let q = trimmed.to_string();
            join.spawn(async move {
                let url = format!("{base_url}{href}");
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
        let mut title = "Unknown".to_string();
        if let Some((_, path)) = parse_dhakaflix_id(media_id) {
            if let Some(last) = path.split('/').rfind(|p| !p.is_empty()) {
                title = percent_decode_lossy(last);
            }
        }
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
        let Some((base_url, path)) = parse_dhakaflix_id(media_id) else {
            return Err("Invalid DhakaFlix item id.".to_string());
        };
        let share_prefix = self
            .servers
            .iter()
            .find(|(b, _)| b == base_url)
            .map(|(_, h)| h.as_str())
            .unwrap_or("/");
        let api_url = format!("{base_url}{share_prefix}");
        let body = json!({
            "action": "get",
            "items": { "href": path, "what": 1 }
        });
        let resp = self
            .client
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
            let Some(stream_url) = join_under_share(base_url, share_prefix, href) else {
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
        Some("Requires Bangladesh BDIX private LAN access (172.16.50.x).".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn parses_dhakaflix_ids_and_share_containment() {
        let (base, path) =
            parse_dhakaflix_id("http://172.16.50.7:/DHAKA-FLIX-7/Movies/Dune/").unwrap();
        assert_eq!(base, "http://172.16.50.7");
        assert_eq!(path, "/DHAKA-FLIX-7/Movies/Dune/");
        assert!(join_under_share("http://172.16.50.7", "/DHAKA-FLIX-7/", "/DHAKA-FLIX-7/a.mkv").is_some());
        assert!(join_under_share("http://172.16.50.7", "/DHAKA-FLIX-7/", "/OTHER/a.mkv").is_none());
        assert!(join_under_share("http://172.16.50.7", "/DHAKA-FLIX-7/", "http://evil.com/a.mkv").is_none());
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

        let provider = DhakaFlixProvider::with_servers(vec![(format!("http://{addr}"), "/".to_string())]);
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
}
