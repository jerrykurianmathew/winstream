pub mod circleftp;
pub mod dhakaflix;
pub mod dramachi;
pub mod fourkhdhub;
pub mod moviebox;

use crate::models::DnsMode;
use crate::providers::MediaProvider;
use crate::repo::is_disallowed_ssrf_ip;
use reqwest::{Client, Response, Url};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::{Duration, Instant};

type DohCacheMap = HashMap<(u8, String), (Instant, Vec<IpAddr>)>;

static GLOBAL_DNS_MODE: AtomicU8 = AtomicU8::new(0);
static DOH_CLIENT: OnceLock<Client> = OnceLock::new();
static DOH_CACHE: OnceLock<RwLock<DohCacheMap>> = OnceLock::new();
const MAX_DOH_CACHE_ENTRIES: usize = 512;

fn dns_mode_to_u8(mode: DnsMode) -> u8 {
    match mode {
        DnsMode::System => 0,
        DnsMode::Cloudflare => 1,
        DnsMode::Google => 2,
    }
}

fn u8_to_dns_mode(value: u8) -> DnsMode {
    match value {
        1 => DnsMode::Cloudflare,
        2 => DnsMode::Google,
        _ => DnsMode::System,
    }
}

pub fn set_global_dns_mode(mode: DnsMode) {
    GLOBAL_DNS_MODE.store(dns_mode_to_u8(mode), Ordering::Relaxed);
    if let Some(cache) = DOH_CACHE.get() {
        if let Ok(mut guard) = cache.write() {
            guard.clear();
        }
    }
}

pub fn get_global_dns_mode() -> DnsMode {
    u8_to_dns_mode(GLOBAL_DNS_MODE.load(Ordering::Relaxed))
}

/// Dedicated DoH HTTP client. Intentionally omits `SsrfSafeDnsResolver` to avoid recursion
/// because it ONLY connects to hardcoded IP-literal DoH endpoints (`1.1.1.1`, `1.0.0.1`,
/// `8.8.8.8`, `8.8.4.4`).
fn doh_http_client() -> &'static Client {
    DOH_CLIENT.get_or_init(|| {
        Client::builder()
            .timeout(Duration::from_secs(4))
            .connect_timeout(Duration::from_secs(3))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("WinStream/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_else(|_| Client::new())
    })
}

fn doh_cache() -> &'static RwLock<DohCacheMap> {
    DOH_CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

pub(crate) fn parse_doh_json_response(body: &serde_json::Value) -> Result<(Vec<IpAddr>, u64), std::io::Error> {
    let status = body.get("Status").and_then(|v| v.as_u64()).unwrap_or(2);
    if status == 3 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "DoH NXDOMAIN",
        ));
    }
    if status != 0 {
        return Err(std::io::Error::other(format!(
            "DoH returned DNS status {status}"
        )));
    }

    let mut ips: Vec<IpAddr> = Vec::new();
    let mut min_ttl: Option<u64> = None;

    if let Some(answers) = body.get("Answer").and_then(|v| v.as_array()) {
        for ans in answers {
            let rr_type = ans.get("type").and_then(|v| v.as_u64()).unwrap_or(0);
            if rr_type != 1 && rr_type != 28 {
                continue;
            }
            let Some(data) = ans.get("data").and_then(|v| v.as_str()) else {
                continue;
            };
            let Ok(ip) = data.trim().parse::<IpAddr>() else {
                continue;
            };
            if !ips.contains(&ip) {
                ips.push(ip);
            }
            if let Some(ttl) = ans.get("TTL").and_then(|v| v.as_u64()) {
                min_ttl = Some(match min_ttl {
                    Some(prev) => prev.min(ttl),
                    None => ttl,
                });
            }
        }
    }

    let clamped_ttl = min_ttl.unwrap_or(120).clamp(60, 300);
    Ok((ips, clamped_ttl))
}

async fn query_doh_endpoint(
    endpoint: &str,
    host: &str,
    record_type: &str,
) -> std::io::Result<(Vec<IpAddr>, u64)> {
    let resp = doh_http_client()
        .get(endpoint)
        .query(&[("name", host), ("type", record_type)])
        .header(reqwest::header::ACCEPT, "application/dns-json")
        .send()
        .await
        .map_err(|e| std::io::Error::other(format!("DoH request failed: {e}")))?;

    if !resp.status().is_success() {
        return Err(std::io::Error::other(format!(
            "DoH HTTP {}",
            resp.status()
        )));
    }

    let body: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| std::io::Error::other(format!("DoH JSON parse failed: {e}")))?;
    parse_doh_json_response(&body)
}

async fn resolve_via_doh_uncached(host: &str, mode: DnsMode) -> std::io::Result<(Vec<IpAddr>, u64)> {
    let endpoints: &[&str] = match mode {
        DnsMode::Cloudflare => &["https://1.1.1.1/dns-query", "https://1.0.0.1/dns-query"],
        DnsMode::Google => &["https://8.8.8.8/resolve", "https://8.8.4.4/resolve"],
        DnsMode::System => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "System DNS mode does not use DoH",
            ));
        }
    };

    let mut last_err = std::io::Error::other("All DoH endpoints failed");
    for endpoint in endpoints {
        match query_doh_endpoint(endpoint, host, "A").await {
            Ok((ips, ttl)) if !ips.is_empty() => return Ok((ips, ttl)),
            Ok((_empty, _)) => match query_doh_endpoint(endpoint, host, "AAAA").await {
                Ok((v6_ips, v6_ttl)) if !v6_ips.is_empty() => return Ok((v6_ips, v6_ttl)),
                Ok(_) | Err(_) => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::NotFound,
                        format!("DoH returned no A/AAAA records for '{host}'"),
                    ));
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(e),
            Err(e) => {
                last_err = e;
            }
        }
    }
    Err(last_err)
}

async fn resolve_via_doh(host: &str, mode: DnsMode) -> std::io::Result<Vec<SocketAddr>> {
    let key = (dns_mode_to_u8(mode), host.to_ascii_lowercase());
    let now = Instant::now();
    if let Ok(guard) = doh_cache().read() {
        if let Some((expires_at, ips)) = guard.get(&key) {
            if now < *expires_at {
                return Ok(ips.iter().map(|ip| SocketAddr::new(*ip, 0)).collect());
            }
        }
    }

    let (ips, ttl) = resolve_via_doh_uncached(host, mode).await?;
    let addrs = ips.iter().map(|ip| SocketAddr::new(*ip, 0)).collect();
    if let Ok(mut guard) = doh_cache().write() {
        if guard.len() >= MAX_DOH_CACHE_ENTRIES && !guard.contains_key(&key) {
            let cutoff = Instant::now();
            guard.retain(|_, (exp, _)| cutoff < *exp);
            if guard.len() >= MAX_DOH_CACHE_ENTRIES {
                guard.clear();
            }
        }
        guard.insert(key, (Instant::now() + Duration::from_secs(ttl), ips));
    }
    Ok(addrs)
}

pub async fn test_doh_resolver(mode: DnsMode) -> Result<(Vec<IpAddr>, u64), String> {
    let started = Instant::now();
    let host = "example.com";
    let addrs: Vec<SocketAddr> = match mode {
        DnsMode::System => tokio::net::lookup_host((host, 443))
            .await
            .map_err(|e| format!("System DNS lookup failed for '{host}': {e}"))?
            .collect(),
        DnsMode::Cloudflare | DnsMode::Google => {
            let (ips, _ttl) = resolve_via_doh_uncached(host, mode)
                .await
                .map_err(|e| format!("DoH lookup failed for '{host}': {e}"))?;
            ips.into_iter().map(|ip| SocketAddr::new(ip, 443)).collect()
        }
    };
    let validated = validate_resolved_addrs(host, addrs, false)
        .map_err(|e| e.to_string())?;
    let mut unique_ips: Vec<IpAddr> = Vec::new();
    for addr in validated {
        if !unique_ips.contains(&addr.ip()) {
            unique_ips.push(addr.ip());
        }
    }
    Ok((unique_ips, started.elapsed().as_millis() as u64))
}

pub const DEFAULT_BROWSER_UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

pub trait NativeProviderExt: MediaProvider {
    fn is_configured(&self) -> bool {
        true
    }

    fn runtime_note(&self) -> Option<String> {
        None
    }

    fn env_vars(&self) -> &'static [&'static str] {
        &[]
    }

    fn config_source(&self) -> &'static str {
        "default"
    }

    fn supports_ui_config(&self) -> bool {
        false
    }

    fn bdix_allowlist(&self) -> Vec<(UrlOrigin, Option<String>)> {
        Vec::new()
    }

    fn current_endpoint(&self) -> Option<String> {
        None
    }

    fn default_endpoint(&self) -> Option<String> {
        None
    }

    fn set_endpoint_override(&self, _url: Option<&str>) -> Result<(), String> {
        Err("This provider does not support endpoint URL configuration.".to_string())
    }
}

#[derive(Clone)]
pub struct NativeProviderEntry {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub default_enabled: bool,
    pub provider: Arc<dyn NativeProviderExt>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeProviderStatus {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub description: String,
    pub enabled: bool,
    pub default_enabled: bool,
    pub configured: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_note: Option<String>,
    #[serde(default)]
    pub env_vars: Vec<String>,
    #[serde(default)]
    pub config_source: String,
    #[serde(default)]
    pub requires_restart_for_env: bool,
    #[serde(default)]
    pub supports_ui_config: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_endpoint_url: Option<String>,
    #[serde(default)]
    pub has_home: bool,
    #[serde(default)]
    pub has_movies: bool,
    #[serde(default)]
    pub has_series: bool,
}

pub fn builtin_native_providers(
    moviebox_provider: Arc<moviebox::MovieBoxNativeProvider>,
) -> Vec<NativeProviderEntry> {
    vec![
        NativeProviderEntry {
            id: "moviebox",
            name: "MovieBox-Compatible API (Custom)",
            description: "Custom adapter requiring an authorized compatible API endpoint and signing key — not automatically connected to the public MovieBox service.",
            default_enabled: false,
            provider: moviebox_provider,
        },
        NativeProviderEntry {
            id: "fourkhdhub",
            name: "4KHDHub",
            description: "HTML release index with HubCloud, HubDrive, and GreenMotors mirrors.",
            default_enabled: true,
            provider: Arc::new(fourkhdhub::FourKHdHubProvider::from_env()),
        },
        NativeProviderEntry {
            id: "dramachi",
            name: "Dramachi",
            description: "Public JSON catalog supporting movies, series, and dub variants.",
            default_enabled: true,
            provider: Arc::new(dramachi::DramachiProvider::from_env()),
        },
        NativeProviderEntry {
            id: "bdix-circleftp",
            name: "CircleFTP (BDIX)",
            description: "CircleFTP REST API (reachable on Bangladesh BDIX ISP networks).",
            default_enabled: false,
            provider: Arc::new(circleftp::CircleFtpProvider::from_env()),
        },
        NativeProviderEntry {
            id: "bdix-dhakaflix",
            name: "DhakaFlix (BDIX)",
            description: "DhakaFlix HTTP directory index (reachable on BDIX LAN networks).",
            default_enabled: false,
            provider: Arc::new(dhakaflix::DhakaFlixProvider::from_env()),
        },
    ]
}

pub type UrlOrigin = (String, String, Option<u16>);

pub fn extract_url_origin(url: &Url) -> Option<UrlOrigin> {
    let scheme = url.scheme().to_ascii_lowercase();
    let host = url
        .host_str()?
        .trim_matches(['[', ']'])
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    Some((scheme, host, url.port_or_known_default()))
}

fn has_blocked_hostname(lower_host: &str) -> bool {
    lower_host.is_empty()
        || lower_host == "localhost"
        || lower_host.ends_with(".localhost")
        || lower_host.ends_with(".local")
        || lower_host.ends_with(".internal")
        || lower_host == "metadata.google.internal"
}

pub fn is_disallowed_bdix_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_multicast()
                || v4.is_broadcast()
        }
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_disallowed_bdix_ip(IpAddr::V4(mapped));
            }
            let seg0 = v6.segments()[0];
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (seg0 & 0xffc0) == 0xfe80
        }
    }
}

pub fn is_public_https_or_http_url(raw: &str, require_https: bool, allow_private: bool) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return false;
    }
    let Ok(url) = Url::parse(trimmed) else {
        return false;
    };
    if !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    let scheme = url.scheme();
    if require_https && scheme != "https" {
        return false;
    }
    if scheme != "http" && scheme != "https" {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    if allow_private {
        return true;
    }
    let lower = host.trim_matches(['[', ']']).trim_end_matches('.').to_ascii_lowercase();
    if has_blocked_hostname(&lower) {
        return false;
    }
    if let Ok(ip) = lower.parse::<IpAddr>() {
        return !is_disallowed_ssrf_ip(ip);
    }
    true
}

/// Validates a BDIX provider URL: allows legitimate ISP/RFC1918 LAN addresses
/// (e.g. `172.16.50.x`, `new.circleftp.net:5000`) while blocking loopback,
/// link-local / cloud metadata (`169.254.169.254`), unspecified, multicast,
/// localhost/internal hostnames, and embedded URL credentials.
pub fn is_allowed_bdix_url(raw: &str, allow_loopback_for_test: bool) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return false;
    }
    let Ok(url) = Url::parse(trimmed) else {
        return false;
    };
    if !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    if !matches!(url.scheme(), "http" | "https") {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    if allow_loopback_for_test {
        return true;
    }
    let lower = host.trim_matches(['[', ']']).trim_end_matches('.').to_ascii_lowercase();
    if has_blocked_hostname(&lower) {
        return false;
    }
    if let Ok(ip) = lower.parse::<IpAddr>() {
        return !is_disallowed_bdix_ip(ip);
    }
    true
}

pub fn has_path_traversal(raw: &str) -> bool {
    let trimmed = raw.trim();
    let without_scheme = if let Some(idx) = trimmed.find("://") {
        let rest = &trimmed[idx + 3..];
        match rest.find('/') {
            Some(slash) => &rest[slash..],
            None => "",
        }
    } else {
        trimmed
    };
    let path_only = without_scheme
        .split(['?', '#'])
        .next()
        .unwrap_or("");
    let decoded_once = percent_decode_lossy(path_only);
    let decoded_twice = percent_decode_lossy(&decoded_once);
    for candidate in [path_only, decoded_once.as_str(), decoded_twice.as_str()] {
        if candidate.contains('\\') || candidate.split('/').any(|seg| seg == "..") {
            return true;
        }
    }
    false
}

/// Resolves a domain name (if not already an IP literal) and verifies that no
/// resolved address points to loopback, private, link-local, or metadata space.
pub async fn verify_public_dns_host(raw_url: &str) -> Result<(), String> {
    let url = Url::parse(raw_url.trim()).map_err(|e| format!("Invalid URL '{raw_url}': {e}"))?;
    let host = url
        .host_str()
        .ok_or_else(|| format!("URL missing host: '{raw_url}'"))?
        .trim_matches(['[', ']'])
        .trim_end_matches('.');
    if let Ok(ip) = host.parse::<IpAddr>() {
        return if is_disallowed_ssrf_ip(ip) {
            Err(format!("Blocked non-public IP '{ip}'"))
        } else {
            Ok(())
        };
    }
    let addrs = default_lookup_addrs(host.to_string())
        .await
        .map_err(|e| format!("DNS resolution failed for '{host}': {e}"))?;
    validate_resolved_addrs(host, addrs, false).map_err(|e| e.to_string())?;
    Ok(())
}

type LookupAddrsFn = Arc<
    dyn Fn(String) -> std::pin::Pin<Box<dyn std::future::Future<Output = std::io::Result<Vec<SocketAddr>>> + Send>>
        + Send
        + Sync,
>;

fn bdix_lookup_addrs(host: String) -> std::pin::Pin<Box<dyn std::future::Future<Output = std::io::Result<Vec<SocketAddr>>> + Send>> {
    Box::pin(async move {
        let iter = tokio::net::lookup_host((host.as_str(), 0)).await?;
        Ok(iter.collect())
    })
}

fn default_lookup_addrs(host: String) -> std::pin::Pin<Box<dyn std::future::Future<Output = std::io::Result<Vec<SocketAddr>>> + Send>> {
    Box::pin(async move {
        let mode = get_global_dns_mode();
        if mode != DnsMode::System {
            match resolve_via_doh(&host, mode).await {
                Ok(addrs) => return Ok(addrs),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(e),
                Err(_) => {
                    // Fall back to OS DNS if DoH endpoints are temporarily unreachable
                }
            }
        }
        let iter = tokio::net::lookup_host((host.as_str(), 0)).await?;
        Ok(iter.collect())
    })
}

fn validate_resolved_addrs(
    host: &str,
    addrs: Vec<std::net::SocketAddr>,
    allow_rfc1918_bdix: bool,
) -> Result<Vec<std::net::SocketAddr>, std::io::Error> {
    if addrs.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("DNS resolution returned no addresses for '{host}'"),
        ));
    }
    for addr in &addrs {
        let blocked = if allow_rfc1918_bdix {
            is_disallowed_bdix_ip(addr.ip())
        } else {
            is_disallowed_ssrf_ip(addr.ip())
        };
        if blocked {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!(
                    "Blocked host '{host}': DNS resolved to disallowed IP '{}'",
                    addr.ip()
                ),
            ));
        }
    }
    Ok(addrs)
}

/// Connect-time DNS resolver for `reqwest` that validates every resolved IP
/// against SSRF rules immediately before TCP connect, eliminating DNS-rebinding
/// TOCTOU gaps between a pre-flight lookup and the actual connection.
pub struct SsrfSafeDnsResolver {
    allow_rfc1918_bdix: bool,
    lookup: LookupAddrsFn,
}

impl SsrfSafeDnsResolver {
    pub fn public_only() -> Arc<Self> {
        Arc::new(Self {
            allow_rfc1918_bdix: false,
            lookup: Arc::new(default_lookup_addrs),
        })
    }

    pub fn bdix_lan() -> Arc<Self> {
        Arc::new(Self {
            allow_rfc1918_bdix: true,
            lookup: Arc::new(bdix_lookup_addrs),
        })
    }

    #[cfg(test)]
    pub fn with_lookup(allow_rfc1918_bdix: bool, lookup: LookupAddrsFn) -> Arc<Self> {
        Arc::new(Self {
            allow_rfc1918_bdix,
            lookup,
        })
    }
}

impl reqwest::dns::Resolve for SsrfSafeDnsResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().trim_matches(['[', ']']).trim_end_matches('.').to_string();
        let allow_bdix = self.allow_rfc1918_bdix;
        let lookup = self.lookup.clone();
        Box::pin(async move {
            if has_blocked_hostname(&host.to_ascii_lowercase()) {
                return Err(Box::new(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    format!("Blocked internal/local host '{host}'"),
                )) as Box<dyn std::error::Error + Send + Sync>);
            }
            if let Ok(ip) = host.parse::<IpAddr>() {
                let addr = std::net::SocketAddr::new(ip, 0);
                let ok = validate_resolved_addrs(&host, vec![addr], allow_bdix)?;
                return Ok(Box::new(ok.into_iter()) as reqwest::dns::Addrs);
            }
            let raw_addrs = (lookup)(host.clone()).await?;
            let valid = validate_resolved_addrs(&host, raw_addrs, allow_bdix)?;
            Ok(Box::new(valid.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

pub fn public_redirect_policy(max_redirects: usize) -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() >= max_redirects {
            return attempt.error("Too many redirects");
        }
        let target = attempt.url();
        if let Err(msg) = crate::repo::validate_public_http_url(target.as_str(), "redirect url") {
            return attempt.error(msg);
        }
        if target.scheme() == "http"
            && attempt
                .previous()
                .last()
                .is_some_and(|prev| prev.scheme() == "https")
        {
            return attempt.error("Blocked HTTPS to HTTP redirect downgrade");
        }
        attempt.follow()
    })
}

pub fn build_native_http_client(
    timeout_secs: u64,
    connect_timeout_secs: u64,
    user_agent: Option<&str>,
    allow_private_redirects: bool,
    allow_https_downgrade: bool,
) -> Client {
    let resolver = (!allow_private_redirects).then(SsrfSafeDnsResolver::public_only);
    build_native_http_client_inner(
        timeout_secs,
        connect_timeout_secs,
        user_agent,
        allow_private_redirects,
        allow_https_downgrade,
        resolver,
    )
}

fn build_native_http_client_inner(
    timeout_secs: u64,
    connect_timeout_secs: u64,
    user_agent: Option<&str>,
    allow_private_redirects: bool,
    allow_https_downgrade: bool,
    dns_resolver: Option<Arc<SsrfSafeDnsResolver>>,
) -> Client {
    let mut builder = Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .connect_timeout(Duration::from_secs(connect_timeout_secs))
        .redirect(reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() >= 5 {
                return attempt.error("too many redirects");
            }
            let target = attempt.url();
            if !is_public_https_or_http_url(target.as_str(), false, allow_private_redirects) {
                return attempt.stop();
            }
            if !allow_https_downgrade
                && target.scheme() == "http"
                && attempt
                    .previous()
                    .last()
                    .is_some_and(|prev| prev.scheme() == "https")
            {
                return attempt.stop();
            }
            attempt.follow()
        }));

    if let Some(resolver) = dns_resolver {
        builder = builder.dns_resolver(resolver);
    }
    if let Some(ua) = user_agent {
        builder = builder.user_agent(ua);
    }
    builder.build().unwrap_or_else(|_| Client::new())
}

pub fn build_origin_locked_http_client(
    timeout_secs: u64,
    connect_timeout_secs: u64,
    user_agent: Option<&str>,
    allowed_origins: Vec<UrlOrigin>,
    allow_loopback_for_test: bool,
) -> Client {
    let mut builder = Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .connect_timeout(Duration::from_secs(connect_timeout_secs))
        .redirect(reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() >= 5 {
                return attempt.error("too many redirects");
            }
            let target = attempt.url();
            if !is_allowed_bdix_url(target.as_str(), allow_loopback_for_test) {
                return attempt.stop();
            }
            if target.scheme() == "http"
                && attempt
                    .previous()
                    .last()
                    .is_some_and(|prev| prev.scheme() == "https")
            {
                return attempt.stop();
            }
            let Some(origin) = extract_url_origin(target) else {
                return attempt.stop();
            };
            if !allowed_origins.contains(&origin) {
                return attempt.stop();
            }
            attempt.follow()
        }));

    if !allow_loopback_for_test {
        builder = builder.dns_resolver(SsrfSafeDnsResolver::bdix_lan());
    }
    if let Some(ua) = user_agent {
        builder = builder.user_agent(ua);
    }
    builder.build().unwrap_or_else(|_| Client::new())
}

pub fn build_no_redirect_http_client(
    timeout_secs: u64,
    connect_timeout_secs: u64,
    user_agent: Option<&str>,
    allow_private_dns: bool,
) -> Client {
    let mut builder = Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .connect_timeout(Duration::from_secs(connect_timeout_secs))
        .redirect(reqwest::redirect::Policy::none());
    if !allow_private_dns {
        builder = builder.dns_resolver(SsrfSafeDnsResolver::public_only());
    }
    if let Some(ua) = user_agent {
        builder = builder.user_agent(ua);
    }
    builder.build().unwrap_or_else(|_| Client::new())
}

pub async fn read_capped_bytes(mut resp: Response, max_bytes: usize) -> Result<Vec<u8>, String> {
    if let Some(len) = resp.content_length() {
        if usize::try_from(len).is_ok_and(|n| n > max_bytes) {
            return Err(format!("Response body exceeded {max_bytes} byte limit"));
        }
    }
    let mut out = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Failed reading response body: {e}"))?
    {
        if out.len().saturating_add(chunk.len()) > max_bytes {
            return Err(format!("Response body exceeded {max_bytes} byte limit"));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

pub async fn read_capped_text(resp: Response, max_bytes: usize) -> Result<String, String> {
    let bytes = read_capped_bytes(resp, max_bytes).await?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

pub fn encode_query_value(raw: &str) -> String {
    url::form_urlencoded::byte_serialize(raw.as_bytes()).collect()
}

pub fn percent_decode_lossy(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((h << 4) | l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub fn percent_encode_path_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for b in segment.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b':') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn absolutize_url(prefix: &str, value: &str) -> String {
    let v = value.trim();
    if v.starts_with("http://") || v.starts_with("https://") {
        v.to_string()
    } else {
        format!("{}{}", prefix, v.trim_start_matches('/'))
    }
}

pub fn extract_4digit_year(raw: &str) -> Option<i32> {
    raw.as_bytes()
        .windows(4)
        .find(|w| w.iter().all(u8::is_ascii_digit) && matches!(w[0], b'1' | b'2'))
        .and_then(|w| std::str::from_utf8(w).ok())
        .and_then(|s| s.parse::<i32>().ok())
        .filter(|&y| (1900..=2099).contains(&y))
}

pub fn parse_resolution(text: &str) -> Option<u32> {
    fn known(v: u32) -> bool {
        matches!(v, 2160 | 1440 | 1080 | 720 | 480 | 360 | 240)
    }
    fn boundary_after(bytes: &[u8], idx: usize) -> bool {
        match bytes.get(idx) {
            None | Some(b'p') => true,
            Some(c) => !c.is_ascii_alphanumeric(),
        }
    }

    let lower = text.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut best_strong: Option<u32> = None;
    let mut best_bare: Option<u32> = None;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            let prev_ok = start == 0 || !bytes[start - 1].is_ascii_alphanumeric();
            let Ok(val) = lower[start..i].parse::<u32>() else {
                continue;
            };
            if bytes.get(i) == Some(&b'x') && (3..=4).contains(&(i - start)) {
                let hs = i + 1;
                let mut he = hs;
                while he < bytes.len() && bytes[he].is_ascii_digit() {
                    he += 1;
                }
                if he > hs {
                    if let Ok(h) = lower[hs..he].parse::<u32>() {
                        if known(h) && boundary_after(bytes, he) {
                            best_strong = Some(best_strong.map_or(h, |b| b.max(h)));
                        }
                    }
                }
            }
            if known(val) {
                if bytes.get(i) == Some(&b'p') && boundary_after(bytes, i + 1) {
                    best_strong = Some(best_strong.map_or(val, |b| b.max(val)));
                } else if prev_ok && boundary_after(bytes, i) {
                    best_bare = Some(best_bare.map_or(val, |b| b.max(val)));
                }
            }
            continue;
        }
        i += 1;
    }
    for word in lower.split(|c: char| !c.is_alphanumeric()) {
        match word {
            "4k" | "uhd" => best_strong = Some(best_strong.map_or(2160, |b| b.max(2160))),
            "fhd" => best_strong = Some(best_strong.map_or(1080, |b| b.max(1080))),
            "hd" => best_strong = Some(best_strong.map_or(720, |b| b.max(720))),
            "sd" => best_strong = Some(best_strong.map_or(480, |b| b.max(480))),
            _ => {}
        }
    }
    best_strong.or(best_bare)
}

pub fn resolution_label(res: u32) -> String {
    format!("{res}p")
}

pub fn detect_resolution_label(text: &str) -> Option<String> {
    parse_resolution(text).map(resolution_label)
}

pub fn detect_codec(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    if lower.contains("x265")
        || lower.contains("h265")
        || lower.contains("h.265")
        || lower.contains("hevc")
    {
        Some("HEVC".to_string())
    } else if lower.contains("x264") || lower.contains("h264") || lower.contains("h.264") {
        Some("x264".to_string())
    } else if lower.contains("av1") {
        Some("AV1".to_string())
    } else if lower.contains("remux") {
        Some("REMUX".to_string())
    } else {
        None
    }
}

pub fn detect_audio_language(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    if lower.contains("hindi") {
        Some("Hindi".to_string())
    } else if lower.contains("bengali") || lower.contains("bangla") {
        Some("Bengali".to_string())
    } else if lower.contains("tamil") {
        Some("Tamil".to_string())
    } else if lower.contains("telugu") {
        Some("Telugu".to_string())
    } else if lower.contains("malayalam") {
        Some("Malayalam".to_string())
    } else if lower.contains("korean") {
        Some("Korean".to_string())
    } else if lower.contains("dual") {
        Some("Dual Audio".to_string())
    } else if lower.contains("multi") {
        Some("Multi Audio".to_string())
    } else if lower.contains("english") {
        Some("English".to_string())
    } else {
        None
    }
}

pub fn parse_season_episode(text: &str) -> Option<(u32, u32)> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    while i < len {
        if (bytes[i] == b'S' || bytes[i] == b's') && i + 1 < len && bytes[i + 1].is_ascii_digit() {
            let s_start = i + 1;
            let mut s_end = s_start;
            while s_end < len && bytes[s_end].is_ascii_digit() {
                s_end += 1;
            }
            if s_end < len && (s_end - s_start) <= 3 {
                if let Ok(s_num) = text[s_start..s_end].parse::<u32>() {
                    let mut e_idx = s_end;
                    while e_idx < len
                        && matches!(bytes[e_idx], b'.' | b' ' | b'_' | b'-')
                    {
                        e_idx += 1;
                    }
                    if e_idx < len
                        && (bytes[e_idx] == b'E' || bytes[e_idx] == b'e')
                        && e_idx + 1 < len
                        && bytes[e_idx + 1].is_ascii_digit()
                    {
                        let e_start = e_idx + 1;
                        let mut e_end = e_start;
                        while e_end < len && bytes[e_end].is_ascii_digit() {
                            e_end += 1;
                        }
                        if (e_end - e_start) <= 4 {
                            if let Ok(e_num) = text[e_start..e_end].parse::<u32>() {
                                return Some((s_num, e_num));
                            }
                        }
                    }
                }
            }
        }

        if (bytes[i] == b'x' || bytes[i] == b'X')
            && i > 0
            && bytes[i - 1].is_ascii_digit()
            && i + 1 < len
            && bytes[i + 1].is_ascii_digit()
        {
            let mut s_start = i - 1;
            while s_start > 0 && bytes[s_start - 1].is_ascii_digit() {
                s_start -= 1;
            }
            if s_start == 0 || !bytes[s_start - 1].is_ascii_alphanumeric() {
                let mut e_end = i + 1;
                while e_end < len && bytes[e_end].is_ascii_digit() {
                    e_end += 1;
                }
                let s_str = &text[s_start..i];
                let e_str = &text[i + 1..e_end];
                if s_str.len() <= 3 && e_str.len() <= 4 {
                    if let (Ok(s_num), Ok(e_num)) = (s_str.parse::<u32>(), e_str.parse::<u32>()) {
                        if s_num > 0 && s_num < 100 && e_num > 0 && e_num < 10_000 {
                            return Some((s_num, e_num));
                        }
                    }
                }
            }
        }
        i += 1;
    }

    let upper = text.to_ascii_uppercase();
    if let Some(season_pos) = upper.find("SEASON ") {
        let s_digits: String = upper[season_pos + 7..]
            .chars()
            .skip_while(|c| *c == ' ')
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if let Ok(s_num) = s_digits.parse::<u32>() {
            if let Some(ep_pos) = upper.find("EPISODE ") {
                let e_digits: String = upper[ep_pos + 8..]
                    .chars()
                    .skip_while(|c| *c == ' ')
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                if let Ok(e_num) = e_digits.parse::<u32>() {
                    return Some((s_num, e_num));
                }
            }
        }
    }

    if let Some(ep_pos) = upper.find("EPISODE ") {
        let e_digits: String = upper[ep_pos + 8..]
            .chars()
            .skip_while(|c| *c == ' ')
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if let Ok(e_num) = e_digits.parse::<u32>() {
            return Some((1, e_num));
        }
    }

    None
}

pub fn parse_size_bytes(text: &str) -> Option<u64> {
    let parts: Vec<&str> = text.split_whitespace().collect();
    for i in 0..parts.len() {
        let clean = parts[i].trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '.');
        if let Ok(num) = clean.parse::<f64>() {
            if i + 1 < parts.len() {
                let unit = parts[i + 1]
                    .trim_matches(|c: char| !c.is_ascii_alphabetic())
                    .to_ascii_uppercase();
                match unit.as_str() {
                    "TB" | "TIB" | "T" => return Some((num * 1_099_511_627_776.0) as u64),
                    "GB" | "GIB" | "G" => return Some((num * 1_073_741_824.0) as u64),
                    "MB" | "MIB" | "M" => return Some((num * 1_048_576.0) as u64),
                    "KB" | "KIB" | "K" => return Some((num * 1_024.0) as u64),
                    _ => {}
                }
            }
        }
        let upper = clean.to_ascii_uppercase();
        for (suffix, multiplier) in [
            ("TIB", 1_099_511_627_776.0),
            ("TB", 1_099_511_627_776.0),
            ("GIB", 1_073_741_824.0),
            ("GB", 1_073_741_824.0),
            ("MIB", 1_048_576.0),
            ("MB", 1_048_576.0),
            ("KIB", 1_024.0),
            ("KB", 1_024.0),
        ] {
            if let Some(num_str) = upper.strip_suffix(suffix) {
                if let Ok(num) = num_str.parse::<f64>() {
                    return Some((num * multiplier) as u64);
                }
            }
        }
    }
    None
}

pub fn format_size_label(bytes: u64) -> String {
    if bytes >= 1_073_741_824 {
        format!("{:.1} GB", bytes as f64 / 1_073_741_824.0)
    } else if bytes >= 1_048_576 {
        format!("{:.0} MB", bytes as f64 / 1_048_576.0)
    } else if bytes >= 1_024 {
        format!("{:.0} KB", bytes as f64 / 1_024.0)
    } else {
        format!("{bytes} B")
    }
}

pub fn parse_episode_key_pair(episode_id: Option<&str>) -> (u32, u32) {
    let Some(raw) = episode_id.map(str::trim).filter(|s| !s.is_empty()) else {
        return (0, 0);
    };
    if let Some((s, e)) = raw.split_once(':') {
        if let (Ok(sn), Ok(en)) = (s.trim().parse::<u32>(), e.trim().parse::<u32>()) {
            return (sn, en);
        }
    }
    parse_season_episode(raw).unwrap_or((0, 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_parsers_handle_resolution_episodes_and_sizes() {
        assert_eq!(parse_resolution("Movie.2024.2160p.HDR.x265"), Some(2160));
        assert_eq!(parse_resolution("Show.1920x1080.mkv"), Some(1080));
        assert_eq!(parse_resolution("Film.4K.UHD"), Some(2160));
        assert_eq!(parse_season_episode("Show.S02E09.1080p.mkv"), Some((2, 9)));
        assert_eq!(parse_season_episode("Show.1x04.mkv"), Some((1, 4)));
        assert_eq!(parse_season_episode("Season 3 Episode 7"), Some((3, 7)));
        assert_eq!(parse_episode_key_pair(Some("2:5")), (2, 5));
        assert_eq!(parse_episode_key_pair(None), (0, 0));
        assert_eq!(parse_size_bytes("1.5 GB"), Some(1_610_612_736));
        assert_eq!(parse_size_bytes("700MB"), Some(734_003_200));
        assert_eq!(format_size_label(1_610_612_736), "1.5 GB");
        assert_eq!(percent_decode_lossy("Dune%20Part%20Two.mkv"), "Dune Part Two.mkv");
        assert_eq!(extract_4digit_year("2024-05-17"), Some(2024));
    }

    #[test]
    fn ssrf_guard_blocks_loopback_private_userinfo_and_metadata_ips() {
        assert!(!is_public_https_or_http_url("http://127.0.0.1/file.mkv", false, false));
        assert!(!is_public_https_or_http_url("http://[::1]/file.mkv", false, false));
        assert!(!is_public_https_or_http_url("http://169.254.169.254/latest/meta-data/", false, false));
        assert!(!is_public_https_or_http_url("https://metadata.google.internal/", true, false));
        assert!(!is_public_https_or_http_url("https://user:pass@cdn.example.com/v.mp4", true, false));
        assert!(!is_public_https_or_http_url("https://localhost/file.mkv", true, false));
        assert!(!is_public_https_or_http_url("https://192.168.1.5/file.mkv", true, false));
        assert!(!is_public_https_or_http_url("file:///etc/passwd", false, false));
        assert!(is_public_https_or_http_url("https://cdn.example.com/file.mkv", true, false));
        assert!(is_public_https_or_http_url("http://127.0.0.1:8080/file.mkv", false, true));

        // BDIX validator permits RFC1918 LAN IPs & ISP hosts, blocks loopback/metadata/userinfo
        assert!(is_allowed_bdix_url("http://172.16.50.7/DHAKA-FLIX-7/", false));
        assert!(is_allowed_bdix_url("http://new.circleftp.net:5000/api/posts", false));
        assert!(!is_allowed_bdix_url("http://127.0.0.1:8080/api", false));
        assert!(!is_allowed_bdix_url("http://[::1]/api", false));
        assert!(!is_allowed_bdix_url("http://169.254.169.254/latest/meta-data/", false));
        assert!(!is_allowed_bdix_url("http://0.0.0.0:5000/", false));
        assert!(!is_allowed_bdix_url("http://localhost:5000/", false));
        assert!(!is_allowed_bdix_url("http://user:pass@new.circleftp.net:5000/", false));
        assert!(!is_allowed_bdix_url("ftp://172.16.50.7/file", false));

        // Path traversal detection (checked before URL dot-segment normalization)
        assert!(has_path_traversal("http://172.16.50.7/DHAKA-FLIX-7/../../etc/passwd"));
        assert!(has_path_traversal("http://172.16.50.7/DHAKA-FLIX-7/%2e%2e/secret"));
        assert!(has_path_traversal("http://172.16.50.7/DHAKA-FLIX-7/%252e%252e/secret"));
        assert!(has_path_traversal("/movies/..\\secret.mkv"));
        assert!(!has_path_traversal("http://172.16.50.7/DHAKA-FLIX-7/Movies/Dune.mkv"));
    }

    #[test]
    fn public_and_bdix_dns_validators_reject_ssrf_and_mixed_answers() {
        let sa = |s: &str| std::net::SocketAddr::new(s.parse::<IpAddr>().unwrap(), 80);

        // Public-only rejects private, loopback, metadata, mapped IPv4, and mixed answers
        assert!(validate_resolved_addrs("a.test", vec![sa("93.184.216.34")], false).is_ok());
        assert!(validate_resolved_addrs("a.test", vec![sa("127.0.0.1")], false).is_err());
        assert!(validate_resolved_addrs("a.test", vec![sa("169.254.169.254")], false).is_err());
        assert!(validate_resolved_addrs("a.test", vec![sa("10.0.0.1")], false).is_err());
        assert!(validate_resolved_addrs("a.test", vec![sa("::ffff:127.0.0.1")], false).is_err());
        assert!(
            validate_resolved_addrs("a.test", vec![sa("93.184.216.34"), sa("127.0.0.1")], false)
                .is_err()
        );
        assert!(validate_resolved_addrs("a.test", Vec::new(), false).is_err());

        // BDIX allows RFC1918 LAN IPs while still blocking loopback, metadata, and mixed answers
        assert!(validate_resolved_addrs("bdix.test", vec![sa("172.16.50.7")], true).is_ok());
        assert!(validate_resolved_addrs("bdix.test", vec![sa("127.0.0.1")], true).is_err());
        assert!(validate_resolved_addrs("bdix.test", vec![sa("169.254.169.254")], true).is_err());
        assert!(validate_resolved_addrs("bdix.test", vec![sa("::1")], true).is_err());
        assert!(validate_resolved_addrs("bdix.test", vec![sa("::ffff:127.0.0.1")], true).is_err());
        assert!(
            validate_resolved_addrs("bdix.test", vec![sa("172.16.50.7"), sa("169.254.169.254")], true)
                .is_err()
        );
    }

    #[tokio::test]
    async fn public_http_client_blocks_dns_rebinding_at_connect_time() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_bg = hits.clone();
        tokio::spawn(async move {
            if let Ok((_stream, _)) = listener.accept().await {
                hits_bg.fetch_add(1, Ordering::SeqCst);
            }
        });

        let rebind_to_loopback = Arc::new(AtomicBool::new(false));
        let lookup_calls = Arc::new(AtomicUsize::new(0));
        let flip = rebind_to_loopback.clone();
        let calls_bg = lookup_calls.clone();
        let port = addr.port();
        let resolver = SsrfSafeDnsResolver::with_lookup(
            false,
            Arc::new(move |_host| {
                calls_bg.fetch_add(1, Ordering::SeqCst);
                let to_loopback = flip.load(Ordering::SeqCst);
                Box::pin(async move {
                    if to_loopback {
                        Ok(vec![std::net::SocketAddr::new(
                            "127.0.0.1".parse().unwrap(),
                            port,
                        )])
                    } else {
                        Ok(vec![std::net::SocketAddr::new(
                            "93.184.216.34".parse().unwrap(),
                            port,
                        )])
                    }
                })
            }),
        );

        // First DNS lookup returns a public IP (passes validation).
        let first_ok = reqwest::dns::Resolve::resolve(
            resolver.as_ref(),
            "rebind.example.test".parse().unwrap(),
        )
        .await;
        assert!(first_ok.is_ok());

        // DNS then rebinds to 127.0.0.1:<port> before reqwest opens the TCP socket.
        rebind_to_loopback.store(true, Ordering::SeqCst);
        let client = build_native_http_client_inner(5, 2, None, false, false, Some(resolver));
        let err = client
            .get(format!("http://rebind.example.test:{port}/secret"))
            .send()
            .await
            .expect_err("dns rebinding to loopback must fail before connect");
        assert!(err.is_connect() || err.to_string().contains("disallowed IP") || err.to_string().contains("dns"));
        assert!(lookup_calls.load(Ordering::SeqCst) >= 2);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(hits.load(Ordering::SeqCst), 0, "loopback listener must never receive a connection");
    }

    #[test]
    fn parses_doh_json_a_and_aaaa_answers_with_clamped_ttl() {
        let a_low_ttl = serde_json::json!({
            "Status": 0,
            "Answer": [
                { "type": 5, "TTL": 5, "data": "alias.example.com." },
                { "type": 1, "TTL": 10, "data": "104.21.13.153" },
                { "type": 1, "TTL": 40, "data": "172.67.156.161" },
                { "type": 1, "TTL": 10, "data": "104.21.13.153" }
            ]
        });
        let (ips, ttl) = parse_doh_json_response(&a_low_ttl).unwrap();
        assert_eq!(
            ips,
            vec![
                "104.21.13.153".parse::<IpAddr>().unwrap(),
                "172.67.156.161".parse::<IpAddr>().unwrap()
            ]
        );
        assert_eq!(ttl, 60);

        let aaaa_high_ttl = serde_json::json!({
            "Status": 0,
            "Answer": [
                { "type": 28, "TTL": 9999, "data": "2606:4700:3030::6815:da1" }
            ]
        });
        let (v6_ips, v6_ttl) = parse_doh_json_response(&aaaa_high_ttl).unwrap();
        assert_eq!(v6_ips, vec!["2606:4700:3030::6815:da1".parse::<IpAddr>().unwrap()]);
        assert_eq!(v6_ttl, 300);

        let nxdomain = serde_json::json!({ "Status": 3 });
        let nx_err = parse_doh_json_response(&nxdomain).unwrap_err();
        assert_eq!(nx_err.kind(), std::io::ErrorKind::NotFound);

        let servfail = serde_json::json!({ "Status": 2 });
        assert!(parse_doh_json_response(&servfail).is_err());

        let nodata = serde_json::json!({ "Status": 0 });
        let (empty, default_ttl) = parse_doh_json_response(&nodata).unwrap();
        assert!(empty.is_empty());
        assert_eq!(default_ttl, 120);
    }

    #[test]
    fn doh_resolved_private_ips_remain_ssrf_blocked() {
        let poisoned = serde_json::json!({
            "Status": 0,
            "Answer": [
                { "type": 1, "TTL": 120, "data": "127.0.0.1" },
                { "type": 1, "TTL": 120, "data": "169.254.169.254" }
            ]
        });
        let (ips, _) = parse_doh_json_response(&poisoned).unwrap();
        let addrs: Vec<SocketAddr> = ips.into_iter().map(|ip| SocketAddr::new(ip, 443)).collect();
        let err = validate_resolved_addrs("evil.test", addrs, false).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
    }
}
