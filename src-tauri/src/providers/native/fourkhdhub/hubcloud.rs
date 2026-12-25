use crate::providers::native::{
    is_public_https_or_http_url, percent_encode_path_segment, read_capped_text,
    verify_public_dns_host,
};
use base64::Engine;
use reqwest::Client;
use scraper::{Html, Selector};
use std::net::IpAddr;
use std::sync::LazyLock;
use url::Url;

static SEL_DOWNLOAD: LazyLock<Selector> = LazyLock::new(|| {
    Selector::parse("a#download, a.btn-primary, a.btn-success, a.btn[href*='/download/'], a[href*='/download/'], a[href*='gamerxyt.com'], a[href*='hubcloud.php']").unwrap()
});
static SEL_LINKS: LazyLock<Selector> = LazyLock::new(|| Selector::parse("a[href]").unwrap());

const MAX_PAGE_BYTES: usize = 8 * 1024 * 1024;

pub async fn resolve_hubcloud(client: &Client, drive_url: &str) -> Result<Vec<(String, String)>, String> {
    resolve_hubcloud_with_options(client, drive_url, false).await
}

pub async fn resolve_hubcloud_with_options(
    client: &Client,
    drive_url: &str,
    allow_private: bool,
) -> Result<Vec<(String, String)>, String> {
    if !allow_private {
        validate_hubcloud_url(drive_url)?;
        if !is_public_https_or_http_url(drive_url, true, false) {
            return Err("HubCloud URL rejected by SSRF guard".to_string());
        }
        verify_public_dns_host(drive_url).await?;
    } else if !is_public_https_or_http_url(drive_url, false, true) {
        return Err("Invalid HubCloud URL".to_string());
    }
    let resp = client
        .get(drive_url)
        .send()
        .await
        .map_err(|e| format!("HubCloud fetch failed: {e}"))?
        .error_for_status()
        .map_err(|e| format!("HubCloud HTTP error: {e}"))?;
    let drive_html = read_capped_text(resp, MAX_PAGE_BYTES).await?;
    let resolver_url = {
        let doc = Html::parse_document(&drive_html);
        doc.select(&SEL_DOWNLOAD)
            .filter_map(|node| node.value().attr("href"))
            .find(|href| href.starts_with("https://") || (allow_private && href.starts_with("http://")))
            .map(ToString::to_string)
            .ok_or_else(|| "HubCloud resolver link missing".to_string())?
    };
    if !is_public_https_or_http_url(&resolver_url, !allow_private, allow_private) {
        return Err("HubCloud resolver URL rejected".to_string());
    }
    if !allow_private {
        verify_public_dns_host(&resolver_url).await?;
    }

    let resp = client
        .get(&resolver_url)
        .send()
        .await
        .map_err(|e| format!("HubCloud resolver failed: {e}"))?
        .error_for_status()
        .map_err(|e| format!("HubCloud resolver HTTP error: {e}"))?;
    let html = read_capped_text(resp, MAX_PAGE_BYTES).await?;
    let doc = Html::parse_document(&html);

    let mut candidates: Vec<(u8, String, String)> = extract_script_pixeldrain_urls(&html)
        .into_iter()
        .map(|u| (score_mirror(&u, "PixelDrain"), u, "PixelDrain".to_string()))
        .collect();

    for node in doc.select(&SEL_LINKS) {
        let Some(href) = node.value().attr("href") else {
            continue;
        };
        let label = node.text().collect::<String>();
        if let Some(unwrapped) = unwrap_watch_online_url(href) {
            if let Ok(valid) = validate_playback_url(&unwrapped, allow_private) {
                candidates.push((score_mirror(&valid, "Watch Online"), valid, "Watch Online".to_string()));
                continue;
            }
        }
        if let Ok(url) = validate_playback_url(href, allow_private) {
            let final_url = pixeldrain_api_url(&url).unwrap_or(url);
            let clean = clean_label(&label);
            candidates.push((score_mirror(&final_url, &clean), final_url, clean));
        }
    }

    candidates.sort_by_key(|(s, _, _)| *s);
    let mut resolved: Vec<(String, String)> = candidates
        .into_iter()
        .map(|(_, url, label)| (url, label))
        .collect();
    resolved.dedup_by(|a, b| a.0 == b.0);
    if resolved.is_empty() {
        Err("No HubCloud mirror candidates found".to_string())
    } else {
        Ok(resolved)
    }
}

pub async fn resolve_hubdrive(client: &Client, drive_url: &str) -> Result<Vec<(String, String)>, String> {
    resolve_hubdrive_with_options(client, drive_url, false).await
}

pub async fn resolve_hubdrive_with_options(
    client: &Client,
    drive_url: &str,
    allow_private: bool,
) -> Result<Vec<(String, String)>, String> {
    if !allow_private {
        validate_hubdrive_url(drive_url)?;
        if !is_public_https_or_http_url(drive_url, true, false) {
            return Err("HubDrive URL rejected by SSRF guard".to_string());
        }
        verify_public_dns_host(drive_url).await?;
    } else if !is_public_https_or_http_url(drive_url, false, true) {
        return Err("Invalid HubDrive URL".to_string());
    }
    let resp = client
        .get(drive_url)
        .send()
        .await
        .map_err(|e| format!("HubDrive fetch failed: {e}"))?
        .error_for_status()
        .map_err(|e| format!("HubDrive HTTP error: {e}"))?;
    let html = read_capped_text(resp, MAX_PAGE_BYTES).await?;
    let hubcloud_url = extract_hubcloud_drive_url(&html)
        .ok_or_else(|| "HubDrive HubCloud mirror missing".to_string())?;
    resolve_hubcloud_with_options(client, &hubcloud_url, allow_private).await
}

pub async fn resolve_greenmotors(client: &Client, page_url: &str) -> Result<Vec<(String, String)>, String> {
    resolve_greenmotors_with_options(client, page_url, false).await
}

pub async fn resolve_greenmotors_with_options(
    client: &Client,
    page_url: &str,
    allow_private: bool,
) -> Result<Vec<(String, String)>, String> {
    if !allow_private {
        validate_greenmotors_url(page_url)?;
        if !is_public_https_or_http_url(page_url, true, false) {
            return Err("GreenMotors URL rejected by SSRF guard".to_string());
        }
        verify_public_dns_host(page_url).await?;
    } else if !is_public_https_or_http_url(page_url, false, true) {
        return Err("Invalid GreenMotors URL".to_string());
    }
    let resp = client
        .get(page_url)
        .send()
        .await
        .map_err(|e| format!("GreenMotors fetch failed: {e}"))?
        .error_for_status()
        .map_err(|e| format!("GreenMotors HTTP error: {e}"))?;
    let html = read_capped_text(resp, MAX_PAGE_BYTES).await?;
    let target = unpack_greenmotors_url(&html)
        .ok_or_else(|| "GreenMotors mirror target missing".to_string())?;
    if target.contains("hubcloud.") {
        resolve_hubcloud_with_options(client, &target, allow_private).await
    } else if target.contains("hubdrive.") {
        resolve_hubdrive_with_options(client, &target, allow_private).await
    } else {
        validate_playback_url(&target, allow_private).map(|url| vec![(url, "Direct".to_string())])
    }
}

pub fn host_matches_brand(host: &str, brand: &str) -> bool {
    let clean = host.trim_end_matches('.').to_ascii_lowercase();
    if clean == "localhost" || clean.ends_with(".local") || clean.parse::<IpAddr>().is_ok() {
        return false;
    }
    clean.rsplit('.').nth(1) == Some(brand)
}

pub fn validate_hubcloud_url(raw: &str) -> Result<(), String> {
    let url = Url::parse(raw).map_err(|_| format!("Invalid HubCloud URL: {raw}"))?;
    let host = url.host_str().unwrap_or_default();
    if url.scheme() != "https" || !host_matches_brand(host, "hubcloud") || !url.path().starts_with("/drive/") {
        return Err(format!("Unsupported HubCloud URL: {raw}"));
    }
    Ok(())
}

pub fn validate_hubdrive_url(raw: &str) -> Result<(), String> {
    let url = Url::parse(raw).map_err(|_| format!("Invalid HubDrive URL: {raw}"))?;
    let host = url.host_str().unwrap_or_default();
    if url.scheme() != "https" || !host_matches_brand(host, "hubdrive") || !url.path().starts_with("/file/") {
        return Err(format!("Unsupported HubDrive URL: {raw}"));
    }
    Ok(())
}

pub fn validate_greenmotors_url(raw: &str) -> Result<(), String> {
    let url = Url::parse(raw).map_err(|_| format!("Invalid GreenMotors URL: {raw}"))?;
    let host = url.host_str().unwrap_or_default();
    if url.scheme() != "https"
        || (!host_matches_brand(host, "greenmotors")
            && !host_matches_brand(host, "greenmountmotors"))
    {
        return Err(format!("Unsupported GreenMotors URL: {raw}"));
    }
    Ok(())
}

pub fn unpack_greenmotors_url(html: &str) -> Option<String> {
    let payload = extract_greenmotors_payload(html)?;
    decode_greenmotors_payload(&payload)
}

fn extract_greenmotors_payload(html: &str) -> Option<String> {
    let needle = "s(";
    let mut idx = 0usize;
    while let Some(pos) = html[idx..].find(needle) {
        let abs = idx + pos + needle.len();
        let rest = html[abs..].trim_start();
        let after_key = rest
            .strip_prefix("'o'")
            .or_else(|| rest.strip_prefix("\"o\""));
        let Some(after_key) = after_key else {
            idx = abs;
            continue;
        };
        let Some(after_comma) = after_key.trim_start().strip_prefix(',') else {
            idx = abs;
            continue;
        };
        let trimmed = after_comma.trim_start();
        let Some(quote @ ('\'' | '"')) = trimmed.chars().next() else {
            idx = abs;
            continue;
        };
        let body = &trimmed[1..];
        if let Some(end) = body.find(quote) {
            return Some(body[..end].to_string());
        }
        idx = abs;
    }
    None
}

fn rot13(input: &str) -> String {
    input
        .chars()
        .map(|c| match c {
            'a'..='m' | 'A'..='M' => ((c as u8) + 13) as char,
            'n'..='z' | 'N'..='Z' => ((c as u8) - 13) as char,
            _ => c,
        })
        .collect()
}

pub fn decode_greenmotors_payload(payload: &str) -> Option<String> {
    let b64 = &base64::engine::general_purpose::STANDARD;
    let s1 = String::from_utf8(b64.decode(payload.as_bytes()).ok()?).ok()?;
    let s2 = String::from_utf8(b64.decode(s1.as_bytes()).ok()?).ok()?;
    let s3 = rot13(&s2);
    let s4 = String::from_utf8(b64.decode(s3.as_bytes()).ok()?).ok()?;
    let val: serde_json::Value = serde_json::from_str(&s4).ok()?;
    let target_b64 = val.get("o")?.as_str()?;
    String::from_utf8(b64.decode(target_b64.as_bytes()).ok()?).ok()
}

fn extract_hubcloud_drive_url(html: &str) -> Option<String> {
    let doc = Html::parse_document(html);
    doc.select(&SEL_LINKS).find_map(|node| {
        let raw = node.value().attr("href")?;
        let url = Url::parse(raw).ok()?;
        let host = url.host_str()?;
        (host_matches_brand(host, "hubcloud") && url.path().starts_with("/drive/"))
            .then(|| url.to_string())
    })
}

fn unwrap_watch_online_url(raw: &str) -> Option<String> {
    let url = Url::parse(raw).ok()?;
    let host = url.host_str()?;
    if host == "pages.dev" || host.ends_with(".pages.dev") {
        let b64 = url
            .query_pairs()
            .find(|(k, _)| k == "u")
            .map(|(_, v)| v.into_owned())?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(b64.as_bytes())
            .ok()?;
        let decoded = String::from_utf8(bytes).ok()?;
        if decoded.starts_with("https://") {
            return Some(decoded);
        }
    }
    None
}

fn extract_script_pixeldrain_urls(html: &str) -> Vec<String> {
    let mut urls = Vec::new();
    for prefix in [
        "https://pixeldrain.dev/u/",
        "https://pixeldrain.com/u/",
        "https://pixeldrain.dev/api/file/",
        "https://pixeldrain.com/api/file/",
    ] {
        let mut rest = html;
        while let Some(pos) = rest.find(prefix) {
            let cand = &rest[pos..];
            let end = cand
                .find(|c: char| matches!(c, '"' | '\'' | '<' | '\\') || c.is_whitespace())
                .unwrap_or(cand.len());
            if let Some(api_url) = pixeldrain_api_url(&cand[..end]) {
                if !urls.contains(&api_url) {
                    urls.push(api_url);
                }
            }
            rest = &cand[end..];
        }
    }
    urls
}

fn pixeldrain_api_url(raw: &str) -> Option<String> {
    let url = Url::parse(raw).ok()?;
    let host = url.host_str()?;
    if !host_matches_brand(host, "pixeldrain") {
        return None;
    }
    let id = url
        .path()
        .strip_prefix("/u/")
        .or_else(|| url.path().strip_prefix("/api/file/"))?
        .trim_matches('/');
    if id.is_empty()
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return None;
    }
    Some(format!("https://{host}/api/file/{id}?download"))
}

pub fn validate_playback_url(raw: &str, allow_private: bool) -> Result<String, String> {
    let normalized = normalize_playback_url(raw)
        .ok_or_else(|| format!("Invalid playback URL: {raw}"))?;
    let require_https = !allow_private;
    if !is_public_https_or_http_url(normalized.as_str(), require_https, allow_private) {
        return Err(format!("Blocked playback URL: {raw}"));
    }
    let host = normalized
        .host_str()
        .unwrap_or_default()
        .trim_end_matches('.')
        .to_ascii_lowercase();
    let path = normalized.path().to_ascii_lowercase();
    if path.ends_with(".zip")
        || path.contains("login.php")
        || path.contains("logout")
        || host.contains("greenmotors.")
        || host.contains("greenmountmotors.")
    {
        return Err(format!("Non-playable link skipped: {raw}"));
    }
    Ok(normalized.to_string())
}

fn normalize_playback_url(raw: &str) -> Option<Url> {
    if let Ok(url) = Url::parse(raw) {
        return Some(url);
    }
    let idx = raw.find("://")?;
    let after_scheme = &raw[idx + 3..];
    let host_end = after_scheme
        .find(['/', '?', '#'])
        .unwrap_or(after_scheme.len());
    let host = &after_scheme[..host_end];
    if host.is_empty() || host.contains(' ') {
        return None;
    }
    let scheme_host = &raw[..idx + 3 + host_end];
    let rest = &after_scheme[host_end..];
    let (path_part, query_frag) = match rest.find(['?', '#']) {
        Some(pos) => (&rest[..pos], &rest[pos..]),
        None => (rest, ""),
    };
    let encoded_path = path_part
        .split('/')
        .map(percent_encode_path_segment)
        .collect::<Vec<_>>()
        .join("/");
    Url::parse(&format!("{scheme_host}{encoded_path}{query_frag}")).ok()
}

pub fn score_mirror(url: &str, label: &str) -> u8 {
    let val = format!("{url} {label}").to_ascii_lowercase();
    if val.contains("pixel.hubcloud.")
        || val.contains("googleusercontent.com")
        || val.contains("googlevideo.com")
        || val.contains("cloudflarestorage.com")
        || val.contains("r2.cloudflarestorage.com")
        || val.contains("fsl server")
        || val.contains("10gbps")
        || val.contains("r2.dev")
        || val.contains("watch online")
    {
        0
    } else if val.contains("storage.googleapis.com")
        || val.contains("hubcloud.cx/re/")
        || val.contains("hubcloud.fans/re/")
    {
        1
    } else if val.contains("pixeldrain") {
        2
    } else if val.contains("testzip.php")
        || val.contains("vcloud.php")
        || val.contains("drive.php")
        || val.contains("gpdl.")
    {
        3
    } else {
        4
    }
}

fn clean_label(label: &str) -> String {
    let clean = label.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.is_empty() {
        "Direct".to_string()
    } else {
        clean
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_mirror_domains_and_blocks_lookalikes_and_ssrf() {
        assert!(validate_hubcloud_url("https://hubcloud.ist/drive/abc").is_ok());
        assert!(validate_hubcloud_url("https://cdn.hubcloud.fans/drive/abc").is_ok());
        assert!(validate_hubcloud_url("https://hubcloud.evil.com/drive/abc").is_err());
        assert!(validate_hubdrive_url("https://hubdrive.space/file/123").is_ok());
        assert!(validate_hubdrive_url("https://hubdrive.evil.com/file/123").is_err());
        assert!(validate_greenmotors_url("https://greenmotors.net/v/1").is_ok());
        assert!(validate_greenmotors_url("https://greenmotors.evil.com/v/1").is_err());

        assert!(validate_playback_url("http://insecure.example/video.mkv", false).is_err());
        assert!(validate_playback_url("https://127.0.0.1/video.mkv", false).is_err());
        assert!(validate_playback_url("https://192.168.1.2/video.mkv", false).is_err());
        assert!(validate_playback_url("https://cdn.example/archive.zip", false).is_err());
        let spaces = validate_playback_url(
            "https://cdn.example.com/0:/My Show/Ep 01.mkv",
            false,
        )
        .expect("encodes spaces");
        assert!(spaces.contains("My%20Show/Ep%2001.mkv"));
    }

    #[tokio::test]
    async fn resolvers_reject_unsafe_initial_urls_when_private_disallowed() {
        let client = Client::new();
        assert!(
            resolve_hubcloud_with_options(&client, "http://127.0.0.1:8080/drive/abc", false)
                .await
                .is_err()
        );
        assert!(
            resolve_hubdrive_with_options(&client, "http://169.254.169.254/file/1", false)
                .await
                .is_err()
        );
        assert!(
            resolve_greenmotors_with_options(&client, "https://user:pass@greenmotors.net/v/1", false)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn resolves_multi_hop_hubcloud_mirror_and_normalizes_pixeldrain() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for _ in 0..2 {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = [0u8; 2048];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let body = if first_line.contains("/drive/abc") {
                    format!(r#"<a id="download" href="http://{addr}/download/step2">Generate</a>"#)
                } else {
                    r#"<script>const p = "https://pixeldrain.dev/u/AbC_123";</script><a href="https://r2.cloudflarestorage.com/movie.mkv">FSL Server 10Gbps</a>"#.to_string()
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });

        let client = Client::new();
        let out = resolve_hubcloud_with_options(&client, &format!("http://{addr}/drive/abc"), true)
            .await
            .expect("multi-hop hubcloud");
        assert_eq!(out.len(), 2);
        assert!(out[0].0.contains("cloudflarestorage.com"));
        assert_eq!(out[1].0, "https://pixeldrain.dev/api/file/AbC_123?download");
    }

    #[test]
    fn decodes_greenmotors_payload_and_scores_mirrors() {
        let payload = "Y214WE0xWjNZbXRhVUdwMmIxQldObFo2ZFRCeFZVOXRRbmxxYVV0UU9XRndla2w1YjNveGFYRlVPV3h3YkRWM2IxVkpka3RRT1dKdk1qRjViMVJUYUUxVVNXeExVRGgyV1ZCWGFWWjNZblpNU0hWR1dsUkJWa2RIVFZweVIzbHBUVk54V0c1NlYxVkNSMU51UkcxSmFreHRRVVZ4ZVdOV1JtRlBlRzlKU1RKTWJVRkNjbnBCYUVwaGVYbHZlWGswU25vMWVISktXbTFIZDFaMmMwUTlQUT09";
        let html = format!(r#"<script>s('o','{payload}',180000);</script>"#);
        assert_eq!(
            unpack_greenmotors_url(&html).as_deref(),
            Some("https://hubcloud.ist/drive/sssrvrzv1fwrssv")
        );
        assert_eq!(score_mirror("https://pixel.hubcloud.ist/?id=1", "10Gbps"), 0);
        assert_eq!(score_mirror("https://pixeldrain.com/api/file/abc?download", "PD"), 2);
        assert_eq!(score_mirror("https://unknown.example/file.mkv", "Other"), 4);
    }
}
