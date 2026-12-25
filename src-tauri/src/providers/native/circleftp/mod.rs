use crate::providers::native::{
    absolutize_url, build_origin_locked_http_client, detect_audio_language, detect_codec,
    detect_resolution_label, encode_query_value, extract_4digit_year, extract_url_origin,
    format_size_label, has_path_traversal, is_allowed_bdix_url, parse_episode_key_pair,
    percent_decode_lossy, read_capped_bytes, NativeProviderExt, UrlOrigin,
};
use crate::providers::{
    MediaProvider, ProviderEpisode, ProviderMediaDetails, ProviderMediaItem,
    ProviderStreamSource,
};
use async_trait::async_trait;
use reqwest::Client;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use url::Url;

const DEFAULT_BASE_URL: &str = "http://new.circleftp.net:5000";
const POST_CACHE_TTL: Duration = Duration::from_secs(60);

type PostCache = Arc<Mutex<Option<(String, Instant, Value)>>>;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CircleFtpPost {
    id: u64,
    title: Option<String>,
    name: Option<String>,
    r#type: Option<String>,
    year: Option<Value>,
    image: Option<String>,
    image_sm: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CircleFtpSearchResponse {
    posts: Option<Vec<CircleFtpPost>>,
}

pub struct CircleFtpProvider {
    client: Client,
    base_url: Url,
    origin: UrlOrigin,
    allow_loopback_for_test: bool,
    post_cache: PostCache,
}

impl CircleFtpProvider {
    pub fn from_env() -> Self {
        let base = std::env::var("WINSTREAM_CIRCLEFTP_URL")
            .unwrap_or_else(|_| DEFAULT_BASE_URL.to_string());
        Self::with_base_url(&base)
            .unwrap_or_else(|_| Self::with_base_url(DEFAULT_BASE_URL).expect("valid default"))
    }

    pub fn with_base_url(base: &str) -> Result<Self, String> {
        Self::with_base_url_inner(base, false)
    }

    fn with_base_url_inner(base: &str, allow_loopback_for_test: bool) -> Result<Self, String> {
        let clean = base.trim().trim_end_matches('/');
        if !is_allowed_bdix_url(clean, allow_loopback_for_test) {
            return Err(format!(
                "Unsafe or invalid CircleFTP URL '{base}'. Loopback, link-local/metadata, and credentialed URLs are blocked."
            ));
        }
        let base_url =
            Url::parse(clean).map_err(|e| format!("Invalid CircleFTP URL '{base}': {e}"))?;
        let origin = extract_url_origin(&base_url)
            .ok_or_else(|| format!("Invalid CircleFTP origin '{base}'"))?;
        let client = build_origin_locked_http_client(
            6,
            3,
            None,
            vec![origin.clone()],
            allow_loopback_for_test,
        );
        Ok(Self {
            client,
            base_url,
            origin,
            allow_loopback_for_test,
            post_cache: Arc::new(Mutex::new(None)),
        })
    }

    fn validate_request_url(&self, raw: &str) -> Result<Url, String> {
        if !is_allowed_bdix_url(raw, self.allow_loopback_for_test) || has_path_traversal(raw) {
            return Err("Blocked unsafe CircleFTP request URL.".to_string());
        }
        let parsed = Url::parse(raw).map_err(|e| format!("Invalid CircleFTP URL: {e}"))?;
        if extract_url_origin(&parsed).as_ref() != Some(&self.origin) {
            return Err("CircleFTP request URL escaped configured origin.".to_string());
        }
        Ok(parsed)
    }

    fn uploads_base(&self) -> String {
        format!("{}/uploads/", self.base_url.as_str().trim_end_matches('/'))
    }

    fn resolve_link(&self, link: &str) -> Option<String> {
        let trimmed = link.trim();
        if trimmed.is_empty() || has_path_traversal(trimmed) {
            return None;
        }
        let target = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            Url::parse(trimmed).ok()?
        } else {
            self.base_url.join(trimmed).ok()?
        };
        if !is_allowed_bdix_url(target.as_str(), self.allow_loopback_for_test)
            || has_path_traversal(target.as_str())
            || extract_url_origin(&target).as_ref() != Some(&self.origin)
        {
            return None;
        }
        Some(target.to_string())
    }

    async fn fetch_post(&self, id: &str) -> Result<Value, String> {
        let clean_id = id.trim();
        if clean_id.is_empty() || !clean_id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err("Invalid CircleFTP item id".to_string());
        }
        if let Ok(guard) = self.post_cache.lock() {
            if let Some((cached_id, at, val)) = guard.as_ref() {
                if cached_id == clean_id && at.elapsed() < POST_CACHE_TTL {
                    return Ok(val.clone());
                }
            }
        }
        let raw_url = format!(
            "{}/api/posts/{clean_id}",
            self.base_url.as_str().trim_end_matches('/')
        );
        let url = self.validate_request_url(&raw_url)?;
        let resp = self
            .client
            .get(url)
            .send()
            .await
            .map_err(|e| format!("CircleFTP unreachable (requires BDIX network): {e}"))?
            .error_for_status()
            .map_err(|e| format!("CircleFTP HTTP error: {e}"))?;
        let bytes = read_capped_bytes(resp, 8 * 1024 * 1024).await?;
        let json: Value = serde_json::from_slice(&bytes)
            .map_err(|e| format!("Invalid CircleFTP JSON response: {e}"))?;
        if let Ok(mut guard) = self.post_cache.lock() {
            *guard = Some((clean_id.to_string(), Instant::now(), json.clone()));
        }
        Ok(json)
    }

    async fn fetch_size(&self, link: &str) -> Option<u64> {
        let url = self.validate_request_url(link).ok()?;
        let resp = tokio::time::timeout(Duration::from_millis(1200), self.client.head(url).send())
            .await
            .ok()?
            .ok()?;
        resp.headers()
            .get(reqwest::header::CONTENT_LENGTH)?
            .to_str()
            .ok()?
            .parse::<u64>()
            .ok()
    }
}

#[async_trait]
impl MediaProvider for CircleFtpProvider {
    fn id(&self) -> &str {
        "bdix-circleftp"
    }

    fn name(&self) -> &str {
        "CircleFTP (BDIX)"
    }

    fn kind(&self) -> &str {
        "native"
    }

    async fn search(&self, query: &str) -> Result<Vec<ProviderMediaItem>, String> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        let raw_url = format!(
            "{}/api/posts?searchTerm={}&order=desc",
            self.base_url.as_str().trim_end_matches('/'),
            encode_query_value(trimmed)
        );
        let url = self.validate_request_url(&raw_url)?;
        let resp = self
            .client
            .get(url)
            .send()
            .await
            .map_err(|e| format!("CircleFTP unreachable (requires BDIX network): {e}"))?
            .error_for_status()
            .map_err(|e| format!("CircleFTP HTTP error: {e}"))?;
        let bytes = read_capped_bytes(resp, 8 * 1024 * 1024).await?;
        let parsed: CircleFtpSearchResponse = serde_json::from_slice(&bytes)
            .map_err(|e| format!("Invalid CircleFTP search JSON: {e}"))?;
        let uploads = self.uploads_base();

        Ok(parsed
            .posts
            .unwrap_or_default()
            .into_iter()
            .map(|post| {
                let title = post
                    .title
                    .or(post.name)
                    .unwrap_or_else(|| "Unknown".to_string());
                let is_series = post
                    .r#type
                    .as_deref()
                    .is_some_and(|t| t.eq_ignore_ascii_case("series") || t.eq_ignore_ascii_case("tv"));
                let year = post.year.and_then(|v| {
                    v.as_i64()
                        .map(|n| n as i32)
                        .or_else(|| v.as_str().and_then(extract_4digit_year))
                });
                let poster = post
                    .image
                    .or(post.image_sm)
                    .map(|img| absolutize_url(&uploads, &img))
                    .unwrap_or_default();
                ProviderMediaItem {
                    id: post.id.to_string(),
                    title,
                    poster,
                    media_type: if is_series { "tv" } else { "movie" }.to_string(),
                    year,
                    genres: Vec::new(),
                    section: None,
                    language: None,
                }
            })
            .collect())
    }

    async fn get_details(&self, media_id: &str) -> Result<ProviderMediaDetails, String> {
        let json = self.fetch_post(media_id).await?;
        let title = json
            .get("title")
            .or_else(|| json.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("Unknown")
            .to_string();
        let raw_type = json.get("type").and_then(Value::as_str).unwrap_or("");
        let is_series = raw_type.eq_ignore_ascii_case("series") || raw_type.eq_ignore_ascii_case("tv");
        let uploads = self.uploads_base();
        let poster = json
            .get("image")
            .or_else(|| json.get("imageSm"))
            .and_then(Value::as_str)
            .map(|img| absolutize_url(&uploads, img))
            .unwrap_or_default();
        let description = json
            .get("metaData")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();

        let mut episodes = Vec::new();
        if is_series {
            if let Some(content) = json.get("content").and_then(Value::as_array) {
                for (s_idx, s_val) in content.iter().enumerate() {
                    if let Some(ep_arr) = s_val.get("episodes").and_then(Value::as_array) {
                        for (e_idx, e_val) in ep_arr.iter().enumerate() {
                            let s_num = (s_idx + 1) as u32;
                            let e_num = (e_idx + 1) as u32;
                            let ep_title = e_val
                                .get("title")
                                .and_then(Value::as_str)
                                .filter(|s| !s.trim().is_empty())
                                .map(ToString::to_string)
                                .unwrap_or_else(|| format!("Episode {e_num}"));
                            episodes.push(ProviderEpisode {
                                id: format!("{s_num}:{e_num}"),
                                season: s_num,
                                episode: e_num,
                                title: ep_title,
                            });
                        }
                    }
                }
            }
        }

        Ok(ProviderMediaDetails {
            id: media_id.to_string(),
            title,
            poster,
            description,
            media_type: if is_series { "tv" } else { "movie" }.to_string(),
            episodes,
            dubs: Vec::new(),
        })
    }

    async fn get_streams(
        &self,
        media_id: &str,
        episode_id: Option<&str>,
    ) -> Result<Vec<ProviderStreamSource>, String> {
        let json = self.fetch_post(media_id).await?;
        let raw_type = json.get("type").and_then(Value::as_str).unwrap_or("");
        let is_series = raw_type.eq_ignore_ascii_case("series") || raw_type.eq_ignore_ascii_case("tv");
        let quality_raw = json.get("quality").and_then(Value::as_str).unwrap_or("");
        let title_raw = json.get("title").and_then(Value::as_str).unwrap_or("");
        let quality_label = detect_resolution_label(quality_raw)
            .or_else(|| detect_resolution_label(title_raw));
        let codec = detect_codec(title_raw);
        let lang = detect_audio_language(title_raw);

        let link_opt = if is_series {
            let (s_num, e_num) = parse_episode_key_pair(episode_id);
            if s_num == 0 || e_num == 0 {
                None
            } else {
                json.get("content")
                    .and_then(Value::as_array)
                    .and_then(|seasons| seasons.get((s_num - 1) as usize))
                    .and_then(|s_val| s_val.get("episodes"))
                    .and_then(Value::as_array)
                    .and_then(|eps| eps.get((e_num - 1) as usize))
                    .and_then(|e_val| e_val.get("link"))
                    .and_then(Value::as_str)
            }
        } else {
            json.get("content").and_then(Value::as_str)
        };

        let Some(raw_link) = link_opt else {
            return Err(format!("CircleFTP returned no playable link for '{media_id}'."));
        };
        let Some(resolved) = self.resolve_link(raw_link) else {
            return Err("CircleFTP returned an invalid, cross-origin, or traversal link.".to_string());
        };
        let size_bytes = self.fetch_size(&resolved).await;
        let filename = percent_decode_lossy(resolved.rsplit('/').next().unwrap_or("video"));

        let mut parts = Vec::new();
        if let Some(q) = quality_label {
            parts.push(q);
        }
        if let Some(c) = codec {
            parts.push(c);
        }
        if let Some(sz) = size_bytes {
            parts.push(format_size_label(sz));
        }
        if let Some(l) = lang {
            parts.push(l);
        }
        if parts.is_empty() {
            parts.push(filename);
        }
        parts.push("CircleFTP".to_string());

        Ok(vec![ProviderStreamSource {
            url: resolved,
            quality: parts.join(" · "),
            referer: None,
            user_agent: None,
            headers: HashMap::new(),
            subtitles: Vec::new(),
        }])
    }
}

impl NativeProviderExt for CircleFtpProvider {
    fn runtime_note(&self) -> Option<String> {
        Some("Requires Bangladesh BDIX network (origin-locked, loopback/metadata blocked).".to_string())
    }

    fn env_vars(&self) -> &'static [&'static str] {
        &["WINSTREAM_CIRCLEFTP_URL"]
    }

    fn config_source(&self) -> &'static str {
        if std::env::var("WINSTREAM_CIRCLEFTP_URL").is_ok() {
            "env"
        } else {
            "default"
        }
    }

    fn bdix_allowlist(&self) -> Vec<(UrlOrigin, Option<String>)> {
        vec![(self.origin.clone(), None)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn rejects_unsafe_circleftp_base_urls_and_cross_origin_links() {
        assert!(CircleFtpProvider::with_base_url("http://127.0.0.1:5000").is_err());
        assert!(CircleFtpProvider::with_base_url("http://[::1]:5000").is_err());
        assert!(CircleFtpProvider::with_base_url("http://169.254.169.254/").is_err());
        assert!(CircleFtpProvider::with_base_url("http://user:pass@new.circleftp.net:5000").is_err());
        let ok = CircleFtpProvider::with_base_url("http://new.circleftp.net:5000").expect("valid BDIX");
        assert!(ok.resolve_link("/movies/a.mkv").is_some());
        assert!(ok.resolve_link("http://new.circleftp.net:8080/movies/a.mkv").is_none());
        assert!(ok.resolve_link("http://evil.example/movies/a.mkv").is_none());
        assert!(ok.resolve_link("/movies/../../etc/passwd").is_none());
    }

    #[tokio::test]
    async fn circleftp_blocks_cross_origin_redirect_to_localhost_or_metadata() {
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
        let provider = CircleFtpProvider::with_base_url_inner(&format!("http://{addr}"), true).unwrap();
        assert!(provider.search("dune").await.is_err());
    }

    #[tokio::test]
    async fn circleftp_mock_server_handles_movies_and_series() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for _ in 0..6 {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = vec![0u8; 2048];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                if first_line.starts_with("HEAD ") {
                    let resp = "HTTP/1.1 200 OK\r\nContent-Length: 104857600\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes()).await;
                    continue;
                }
                let body = if first_line.contains("searchTerm=") {
                    r#"{"posts":[{"id":101,"title":"Dune 1080p Hindi","type":"movie","year":2024,"image":"dune.jpg"}]}"#
                } else {
                    r#"{"title":"Dune 1080p x265 Hindi","type":"movie","quality":"1080p","image":"dune.jpg","content":"/movies/Dune%202024.mkv","metaData":"Desert planet"}"#
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });

        let provider = CircleFtpProvider::with_base_url_inner(&format!("http://{addr}"), true).unwrap();
        let items = provider.search("dune").await.expect("search");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "101");
        assert_eq!(items[0].year, Some(2024));

        let details = provider.get_details("101").await.expect("details");
        assert_eq!(details.description, "Desert planet");

        let streams = provider.get_streams("101", None).await.expect("streams");
        assert_eq!(streams.len(), 1);
        assert!(streams[0].url.ends_with("/movies/Dune%202024.mkv"));
        assert!(streams[0].quality.contains("1080p"));
        assert!(streams[0].quality.contains("HEVC"));
    }
}
