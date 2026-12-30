use crate::error::AppError;
use crate::models::{MediaCategory, PluginRepository, StreamSource};
use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::Duration;
use url::Url;

const MAX_REPO_BYTES: usize = 5 * 1024 * 1024;
const FORBIDDEN_HOP_HEADERS: [&str; 13] = [
    "host",
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
    "content-length",
    "expect",
    "via",
    "forwarded",
];

pub fn validate_http_url(raw: &str, field_name: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!("{field_name} cannot be empty"));
    }
    if trimmed.starts_with('-') {
        return Err(format!("{field_name} cannot start with '-'"));
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err(format!("{field_name} contains invalid control characters"));
    }

    let parsed = Url::parse(trimmed).map_err(|e| format!("{field_name} is not a valid URL: {e}"))?;
    let scheme = parsed.scheme();
    if scheme != "http" && scheme != "https" {
        return Err(format!(
            "{field_name} must use http:// or https:// (got {scheme}://)"
        ));
    }
    if parsed.host_str().is_none() {
        return Err(format!("{field_name} is missing a host"));
    }
    Ok(trimmed.to_string())
}

pub fn is_disallowed_ssrf_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_multicast()
                || v4.is_broadcast()
                || (v4.octets()[0] == 100 && (64..=127).contains(&v4.octets()[1]))
        }
        std::net::IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_disallowed_ssrf_ip(std::net::IpAddr::V4(mapped));
            }
            let seg0 = v6.segments()[0];
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (seg0 & 0xfe00) == 0xfc00
                || (seg0 & 0xffc0) == 0xfe80
        }
    }
}

pub fn validate_public_http_url(raw: &str, field_name: &str) -> Result<String, String> {
    let valid = validate_http_url(raw, field_name)?;
    let parsed = Url::parse(&valid).map_err(|e| format!("{field_name} is not a valid URL: {e}"))?;
    if let Some(host) = parsed.host_str() {
        let lower = host.trim_matches(['[', ']']).to_ascii_lowercase();
        if lower == "localhost"
            || lower.ends_with(".localhost")
            || lower.ends_with(".local")
            || lower.ends_with(".internal")
            || lower == "metadata.google.internal"
        {
            return Err(format!("{field_name} cannot target local/internal host '{host}'"));
        }
        if let Ok(ip) = lower.parse::<std::net::IpAddr>() {
            if is_disallowed_ssrf_ip(ip) {
                return Err(format!("{field_name} cannot target private/loopback IP '{ip}'"));
            }
        }
    }
    Ok(valid)
}

pub fn sanitize_title(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control())
        .take(160)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "WinStream Playback".to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn canonicalize_playback_header(key: &str, value: &str) -> Result<(String, String), String> {
    let key_trimmed = key.trim();
    if key_trimmed.is_empty()
        || key_trimmed.len() > 64
        || !key_trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return Err(format!("Header name '{key}' contains invalid characters"));
    }

    let lower = key_trimmed.to_ascii_lowercase();
    if FORBIDDEN_HOP_HEADERS.iter().any(|&h| h == lower) {
        return Err(format!(
            "Header '{key_trimmed}' is restricted and cannot be forwarded"
        ));
    }

    let canonical = match lower.as_str() {
        "referer" => "Referer".to_string(),
        "origin" => "Origin".to_string(),
        "user-agent" => "User-Agent".to_string(),
        "accept" => "Accept".to_string(),
        "accept-language" => "Accept-Language".to_string(),
        "cookie" => "Cookie".to_string(),
        "authorization" => "Authorization".to_string(),
        _ => key_trimmed.to_string(),
    };

    let val_trimmed = value.trim();
    let max_len = if matches!(lower.as_str(), "cookie" | "referer" | "authorization")
        || lower.starts_with("x-")
    {
        4096
    } else {
        1024
    };
    if val_trimmed.is_empty() || val_trimmed.len() > max_len {
        return Err(format!(
            "Header '{canonical}' value length must be 1..={max_len} chars"
        ));
    }
    if val_trimmed.chars().any(|c| c.is_control()) {
        return Err(format!("Header '{canonical}' contains control characters"));
    }

    if matches!(canonical.as_str(), "Referer" | "Origin") {
        validate_http_url(val_trimmed, &canonical)?;
    }

    Ok((canonical, val_trimmed.to_string()))
}

pub fn sanitize_headers(headers: &HashMap<String, String>) -> Result<Vec<(String, String)>, String> {
    let mut sanitized = Vec::with_capacity(headers.len());
    for (key, value) in headers {
        let (canonical, clean_val) = canonicalize_playback_header(key, value)?;
        sanitized.push((canonical, clean_val));
    }
    Ok(sanitized)
}

fn validate_sources(sources: &[StreamSource], ctx: &str) -> Result<(), AppError> {
    for (idx, src) in sources.iter().enumerate() {
        if src.label.trim().is_empty() {
            return Err(AppError::RepoValidationFailed {
                message: format!("{ctx}.sources[{idx}].label cannot be empty"),
            });
        }
        validate_http_url(&src.url, &format!("{ctx}.sources[{idx}].url")).map_err(|msg| {
            AppError::RepoValidationFailed { message: msg }
        })?;

        if let Some(headers) = &src.headers {
            sanitize_headers(headers).map_err(|msg| AppError::RepoValidationFailed { message: msg })?;
        }
        if let Some(subs) = &src.subtitles {
            for (s_idx, sub) in subs.iter().enumerate() {
                if sub.label.trim().is_empty() {
                    return Err(AppError::RepoValidationFailed {
                        message: format!("{ctx}.sources[{idx}].subtitles[{s_idx}].label cannot be empty"),
                    });
                }
                validate_http_url(
                    &sub.url,
                    &format!("{ctx}.sources[{idx}].subtitles[{s_idx}].url"),
                )
                .map_err(|msg| AppError::RepoValidationFailed { message: msg })?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
pub fn validate_repository(repo: &PluginRepository) -> Result<(), AppError> {
    validate_repository_with_options(repo, false)
}

pub fn validate_repository_with_options(
    repo: &PluginRepository,
    allow_stremio_deferred: bool,
) -> Result<(), AppError> {
    if repo.repo_version != 1 {
        return Err(AppError::RepoValidationFailed {
            message: format!("Unsupported repoVersion {} (expected 1)", repo.repo_version),
        });
    }

    let id = repo.id.trim();
    if id.len() < 2
        || id.len() > 64
        || !id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        return Err(AppError::RepoValidationFailed {
            message: "Repository id must be 2..=64 lowercase alphanumeric or hyphen characters"
                .to_string(),
        });
    }

    if repo.name.trim().is_empty() {
        return Err(AppError::RepoValidationFailed {
            message: "Repository name cannot be empty".to_string(),
        });
    }

    if repo.items.is_empty() && !allow_stremio_deferred {
        return Err(AppError::RepoValidationFailed {
            message: "Repository must contain at least 1 stream item".to_string(),
        });
    }

    for (idx, item) in repo.items.iter().enumerate() {
        let ctx = format!("items[{idx}]");
        if item.id.trim().is_empty() || item.title.trim().is_empty() {
            return Err(AppError::RepoValidationFailed {
                message: format!("{ctx} must define non-empty id and title"),
            });
        }
        if let Some(poster) = &item.poster_url {
            validate_http_url(poster, &format!("{ctx}.posterUrl"))
                .map_err(|msg| AppError::RepoValidationFailed { message: msg })?;
        }
        if let Some(backdrop) = &item.backdrop_url {
            validate_http_url(backdrop, &format!("{ctx}.backdropUrl"))
                .map_err(|msg| AppError::RepoValidationFailed { message: msg })?;
        }
        if let Some(sources) = &item.sources {
            validate_sources(sources, &ctx)?;
        }

        match item.category {
            MediaCategory::Series => {
                if allow_stremio_deferred && item.seasons.is_none() {
                    continue;
                }
                let seasons = item.seasons.as_ref().ok_or_else(|| AppError::RepoValidationFailed {
                    message: format!("{ctx}: series items must define at least 1 season"),
                })?;
                if seasons.is_empty() {
                    return Err(AppError::RepoValidationFailed {
                        message: format!("{ctx}: seasons cannot be empty"),
                    });
                }
                for (s_idx, season) in seasons.iter().enumerate() {
                    if season.episodes.is_empty() {
                        return Err(AppError::RepoValidationFailed {
                            message: format!("{ctx}.seasons[{s_idx}].episodes cannot be empty"),
                        });
                    }
                    for (e_idx, ep) in season.episodes.iter().enumerate() {
                        let ep_ctx = format!("{ctx}.seasons[{s_idx}].episodes[{e_idx}]");
                        if ep.episode_number == 0 || ep.title.trim().is_empty() {
                            return Err(AppError::RepoValidationFailed {
                                message: format!("{ep_ctx} must have episodeNumber >= 1 and non-empty title"),
                            });
                        }
                        if let Some(url) = &ep.stream_url {
                            validate_http_url(url, &format!("{ep_ctx}.streamUrl"))
                                .map_err(|msg| AppError::RepoValidationFailed { message: msg })?;
                        }
                        if let Some(ep_sources) = &ep.sources {
                            validate_sources(ep_sources, &ep_ctx)?;
                        }
                        let has_direct = ep.stream_url.is_some() && ep.stream_type.is_some();
                        let has_sources = ep.sources.as_ref().is_some_and(|s| !s.is_empty());
                        if !has_direct && !has_sources {
                            return Err(AppError::RepoValidationFailed {
                                message: format!(
                                    "{ep_ctx} must provide either streamUrl (+ streamType) or sources[]"
                                ),
                            });
                        }
                    }
                }
            }
            MediaCategory::Anime => {
                if allow_stremio_deferred && item.seasons.is_none() && item.stream_url.is_none() && item.sources.is_none() {
                    continue;
                }
                if let Some(seasons) = &item.seasons {
                    if seasons.is_empty() {
                        return Err(AppError::RepoValidationFailed {
                            message: format!("{ctx}: seasons cannot be empty"),
                        });
                    }
                    for (s_idx, season) in seasons.iter().enumerate() {
                        if season.episodes.is_empty() {
                            return Err(AppError::RepoValidationFailed {
                                message: format!("{ctx}.seasons[{s_idx}].episodes cannot be empty"),
                            });
                        }
                        for (e_idx, ep) in season.episodes.iter().enumerate() {
                            let ep_ctx = format!("{ctx}.seasons[{s_idx}].episodes[{e_idx}]");
                            if ep.episode_number == 0 || ep.title.trim().is_empty() {
                                return Err(AppError::RepoValidationFailed {
                                    message: format!("{ep_ctx} must have episodeNumber >= 1 and non-empty title"),
                                });
                            }
                            if let Some(url) = &ep.stream_url {
                                validate_http_url(url, &format!("{ep_ctx}.streamUrl"))
                                    .map_err(|msg| AppError::RepoValidationFailed { message: msg })?;
                            }
                            if let Some(ep_sources) = &ep.sources {
                                validate_sources(ep_sources, &ep_ctx)?;
                            }
                            let has_direct = ep.stream_url.is_some() && ep.stream_type.is_some();
                            let has_sources = ep.sources.as_ref().is_some_and(|s| !s.is_empty());
                            if !has_direct && !has_sources {
                                return Err(AppError::RepoValidationFailed {
                                    message: format!(
                                        "{ep_ctx} must provide either streamUrl (+ streamType) or sources[]"
                                    ),
                                });
                            }
                        }
                    }
                } else {
                    if let Some(url) = &item.stream_url {
                        validate_http_url(url, &format!("{ctx}.streamUrl"))
                            .map_err(|msg| AppError::RepoValidationFailed { message: msg })?;
                    }
                    let has_direct = item.stream_url.is_some() && item.stream_type.is_some();
                    let has_sources = item.sources.as_ref().is_some_and(|s| !s.is_empty());
                    if !allow_stremio_deferred && !has_direct && !has_sources {
                        return Err(AppError::RepoValidationFailed {
                            message: format!(
                                "{ctx}: anime items must declare seasons[], streamUrl (+ streamType), or sources[]"
                            ),
                        });
                    }
                }
            }
            MediaCategory::Movies | MediaCategory::Live => {
                if let Some(url) = &item.stream_url {
                    validate_http_url(url, &format!("{ctx}.streamUrl"))
                        .map_err(|msg| AppError::RepoValidationFailed { message: msg })?;
                }
                let has_direct = item.stream_url.is_some() && item.stream_type.is_some();
                let has_sources = item.sources.as_ref().is_some_and(|s| !s.is_empty());
                if !has_direct && !has_sources && !allow_stremio_deferred {
                    return Err(AppError::RepoValidationFailed {
                        message: format!(
                            "{ctx} must provide either streamUrl (+ streamType) or sources[]"
                        ),
                    });
                }
            }
        }
    }

    Ok(())
}

pub async fn fetch_remote_repo_json(url: &str) -> Result<String, AppError> {
    let valid_url =
        validate_public_http_url(url, "Repository URL").map_err(|message| AppError::RepoFetchFailed {
            url: url.to_string(),
            message,
        })?;

    static REPO_HTTP_CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();
    let client = REPO_HTTP_CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .timeout(Duration::from_secs(15))
                .redirect(crate::providers::native::public_redirect_policy(5))
                .dns_resolver(crate::providers::native::SsrfSafeDnsResolver::public_only())
                .user_agent(concat!("WinStream/", env!("CARGO_PKG_VERSION")))
                .build()
                .map_err(|e| e.to_string())
        })
        .as_ref()
        .map_err(|message| AppError::RepoFetchFailed {
            url: valid_url.clone(),
            message: message.clone(),
        })?;

    let resp = client
        .get(&valid_url)
        .send()
        .await
        .map_err(|e| AppError::RepoFetchFailed {
            url: valid_url.clone(),
            message: e.to_string(),
        })?;

    if !resp.status().is_success() {
        return Err(AppError::RepoFetchFailed {
            url: valid_url,
            message: format!("HTTP {}", resp.status()),
        });
    }

    if let Some(len) = resp.content_length() {
        if len as usize > MAX_REPO_BYTES {
            return Err(AppError::RepoFetchFailed {
                url: valid_url,
                message: "Repository manifest exceeds 5 MB limit".to_string(),
            });
        }
    }

    let bytes = resp.bytes().await.map_err(|e| AppError::RepoFetchFailed {
        url: valid_url.clone(),
        message: e.to_string(),
    })?;

    if bytes.len() > MAX_REPO_BYTES {
        return Err(AppError::RepoFetchFailed {
            url: valid_url,
            message: "Repository manifest exceeds 5 MB limit".to_string(),
        });
    }

    String::from_utf8(bytes.to_vec()).map_err(|_| AppError::RepoFetchFailed {
        url: valid_url,
        message: "Response body is not valid UTF-8 text".to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_hls_manifest() {
        let manifest_json = r#"{
          "repoVersion": 1,
          "id": "sample-hls-repo",
          "name": "Sample HLS Repo",
          "description": "Test HLS manifest",
          "items": [
            {
              "id": "bbb-hls",
              "title": "Big Buck Bunny",
              "category": "movies",
              "streamUrl": "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
              "streamType": "hls",
              "quality": "1080p",
              "aspectRatio": "16:9"
            }
          ]
        }"#;
        let repo: PluginRepository =
            serde_json::from_str(manifest_json).expect("manifest JSON must parse");
        validate_repository(&repo).expect("repo must pass strict validation");
        assert_eq!(repo.id, "sample-hls-repo");
        assert_eq!(repo.items.len(), 1);
    }

    #[test]
    fn rejects_unsafe_stream_urls() {
        assert!(validate_http_url("file:///C:/secret.mp4", "streamUrl").is_err());
        assert!(validate_http_url("javascript:alert(1)", "streamUrl").is_err());
        assert!(validate_http_url("--flag-injection", "streamUrl").is_err());
        assert!(validate_http_url("https://example.com/a\nb.m3u8", "streamUrl").is_err());
        assert!(validate_http_url("https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8", "streamUrl").is_ok());
    }

    #[test]
    fn sanitizes_headers_strictly() {
        let mut ok = HashMap::new();
        ok.insert("referer".to_string(), "https://example.com/".to_string());
        ok.insert("User-Agent".to_string(), "WinStream/0.1".to_string());
        ok.insert("cookie".to_string(), "session=abc123".to_string());
        ok.insert("Accept-Language".to_string(), "en-US,en;q=0.9".to_string());
        ok.insert("X-Playback-Token".to_string(), "tok_987".to_string());
        let cleaned = sanitize_headers(&ok).expect("allowed headers succeed");
        assert_eq!(cleaned.len(), 5);

        let mut bad_host = HashMap::new();
        bad_host.insert("Host".to_string(), "evil.example.com".to_string());
        assert!(sanitize_headers(&bad_host).is_err());

        let mut bad_te = HashMap::new();
        bad_te.insert("Transfer-Encoding".to_string(), "chunked".to_string());
        assert!(sanitize_headers(&bad_te).is_err());

        let mut bad_proxy_auth = HashMap::new();
        bad_proxy_auth.insert("Proxy-Authorization".to_string(), "Basic 123".to_string());
        assert!(sanitize_headers(&bad_proxy_auth).is_err());

        let mut bad_key = HashMap::new();
        bad_key.insert("Bad:Key".to_string(), "value".to_string());
        assert!(sanitize_headers(&bad_key).is_err());

        let mut crlf = HashMap::new();
        crlf.insert("User-Agent".to_string(), "Bad\r\nHeader".to_string());
        assert!(sanitize_headers(&crlf).is_err());
    }

    #[tokio::test]
    async fn fetch_remote_repo_json_rejects_loopback_and_metadata_urls() {
        let err_loopback = fetch_remote_repo_json("http://127.0.0.1/repo.json")
            .await
            .expect_err("loopback repo URL must be rejected");
        assert!(matches!(err_loopback, AppError::RepoFetchFailed { .. }));

        let err_metadata = fetch_remote_repo_json("http://169.254.169.254/latest/meta-data/")
            .await
            .expect_err("metadata repo URL must be rejected");
        assert!(matches!(err_metadata, AppError::RepoFetchFailed { .. }));
    }
}
