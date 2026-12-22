use crate::commands::AppState;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::State;

const MAX_LOG_ENTRIES: usize = 300;
const GITHUB_RELEASE_URL: &str =
    "https://api.github.com/repos/jerrykurianmathew/winstream/releases/latest";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    pub timestamp: String,
    pub level: String,
    pub scope: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EndpointHealthResult {
    pub endpoint: String,
    pub ok: bool,
    pub latency_ms: u64,
    pub item_count: usize,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderHealthReport {
    pub provider_id: String,
    pub provider_name: String,
    pub checked_at: String,
    pub results: Vec<EndpointHealthResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub release_url: Option<String>,
    pub release_notes: Option<String>,
    pub published_at: Option<String>,
    pub error: Option<String>,
}

fn log_ring() -> &'static Mutex<VecDeque<LogEntry>> {
    static RING: OnceLock<Mutex<VecDeque<LogEntry>>> = OnceLock::new();
    RING.get_or_init(|| Mutex::new(VecDeque::with_capacity(MAX_LOG_ENTRIES)))
}

pub fn redact_secrets(input: &str) -> String {
    let mut out = input.to_string();

    // Redact Bearer tokens
    let mut lower = out.to_ascii_lowercase();
    let mut search_from = 0usize;
    while let Some(rel) = lower[search_from..].find("bearer ") {
        let start = search_from + rel + 7;
        if start >= out.len() {
            break;
        }
        let end = out[start..]
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';' | ')'))
            .map(|i| start + i)
            .unwrap_or(out.len());
        if end > start {
            out.replace_range(start..end, "[REDACTED]");
            lower = out.to_ascii_lowercase();
            search_from = start + 10;
        } else {
            search_from = start;
        }
    }

    // Redact sensitive query/JSON key values
    for key in ["x-api-key=", "api_key=", "apikey=", "token=", "sign=", "password="] {
        let mut idx = 0usize;
        loop {
            lower = out.to_ascii_lowercase();
            let Some(rel) = lower[idx..].find(key) else {
                break;
            };
            let val_start = idx + rel + key.len();
            if val_start >= out.len() {
                break;
            }
            let val_end = out[val_start..]
                .find(['&', ' ', '"', '\'', '\n', '\r', ')'])
                .map(|i| val_start + i)
                .unwrap_or(out.len());
            if val_end > val_start && &out[val_start..val_end] != "[REDACTED]" {
                out.replace_range(val_start..val_end, "[REDACTED]");
                idx = val_start + 10;
            } else {
                idx = val_end.max(val_start + 1);
            }
        }
    }

    out
}

pub fn record_log(level: &str, scope: &str, message: impl AsRef<str>) {
    let clean = redact_secrets(message.as_ref());
    let truncated: String = clean.chars().take(600).collect();
    let entry = LogEntry {
        timestamp: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        level: level.to_string(),
        scope: scope.to_string(),
        message: truncated,
    };
    if let Ok(mut guard) = log_ring().lock() {
        if guard.len() >= MAX_LOG_ENTRIES {
            guard.pop_front();
        }
        guard.push_back(entry);
    }
}

#[allow(dead_code)]
pub fn log_info(scope: &str, message: impl AsRef<str>) {
    record_log("info", scope, message);
}

#[allow(dead_code)]
pub fn log_warn(scope: &str, message: impl AsRef<str>) {
    record_log("warn", scope, message);
}

#[allow(dead_code)]
pub fn log_error(scope: &str, message: impl AsRef<str>) {
    record_log("error", scope, message);
}

pub fn compare_semver(current: &str, latest: &str) -> bool {
    let parse = |v: &str| -> Option<(u64, u64, u64)> {
        let stripped = v.trim().trim_start_matches(['v', 'V']);
        let core = stripped.split(['-', '+']).next()?;
        let mut parts = core.split('.');
        let major = parts.next()?.parse::<u64>().ok()?;
        let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
        let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
        Some((major, minor, patch))
    };
    match (parse(current), parse(latest)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    }
}

#[tauri::command]
pub fn get_recent_logs() -> Vec<LogEntry> {
    log_ring()
        .lock()
        .map(|g| g.iter().rev().cloned().collect())
        .unwrap_or_default()
}

#[tauri::command]
pub fn clear_recent_logs() {
    if let Ok(mut guard) = log_ring().lock() {
        guard.clear();
    }
}

#[tauri::command]
pub fn export_diagnostics_report(state: State<'_, AppState>) -> Result<String, String> {
    let settings = state.db.get_settings().map_err(|e| e.to_string())?;
    let custom_opt = if settings.custom_mpv_path.trim().is_empty() {
        None
    } else {
        Some(settings.custom_mpv_path.as_str())
    };
    let mpv = state.player.check_status(custom_opt);
    let diag = state.db.get_diagnostics().map_err(|e| e.to_string())?;
    let providers = state.providers.list();
    let logs = get_recent_logs();

    let mut report = String::new();
    report.push_str("WinStream Diagnostics Report\n");
    report.push_str(&format!("Version: {}\n", env!("CARGO_PKG_VERSION")));
    report.push_str(&format!("OS: {} ({})\n", std::env::consts::OS, std::env::consts::ARCH));
    report.push_str(&format!("Storage Mode: {}\n", if diag.portable_mode { "Portable" } else { "AppData" }));
    report.push_str(&format!("DB Path: {}\n", diag.db_path));
    report.push_str(&format!("Repositories: {} | Catalog: {} | History: {}\n", diag.repo_count, diag.catalog_count, diag.history_count));
    report.push_str(&format!("Native Providers: {} ({})\n", providers.len(), providers.iter().map(|p| p.id.as_str()).collect::<Vec<_>>().join(", ")));
    report.push_str(&format!("mpv Found: {} | Path: {}\n", mpv.found, mpv.executable_path.unwrap_or_else(|| "none".to_string())));
    report.push_str(&format!("Default Player: {:?} | Preferred Quality: {}\n", settings.default_player, settings.preferred_quality));
    report.push_str("\n--- Recent Redacted Logs ---\n");
    if logs.is_empty() {
        report.push_str("(no log entries recorded in this session)\n");
    } else {
        for entry in logs.iter().take(100) {
            report.push_str(&format!(
                "[{}] [{}] [{}] {}\n",
                entry.timestamp,
                entry.level.to_ascii_uppercase(),
                entry.scope,
                entry.message
            ));
        }
    }
    Ok(redact_secrets(&report))
}

#[tauri::command]
pub async fn test_provider_health(
    state: State<'_, AppState>,
    provider_id: String,
) -> Result<ProviderHealthReport, String> {
    let provider = state.providers.get(&provider_id)?;
    let (has_home, has_movies, has_series) = provider.supported_feeds();
    let mut results = Vec::new();

    if has_home {
        let started = Instant::now();
        match provider.get_feed("home").await {
            Ok(items) => results.push(EndpointHealthResult {
                endpoint: "home".to_string(),
                ok: !items.is_empty(),
                latency_ms: started.elapsed().as_millis() as u64,
                item_count: items.len(),
                error: if items.is_empty() {
                    Some("Returned 0 items".to_string())
                } else {
                    None
                },
            }),
            Err(err) => {
                log_warn("provider-health", format!("{provider_id} home failed: {err}"));
                results.push(EndpointHealthResult {
                    endpoint: "home".to_string(),
                    ok: false,
                    latency_ms: started.elapsed().as_millis() as u64,
                    item_count: 0,
                    error: Some(redact_secrets(&err)),
                });
            }
        }
    }

    if has_movies {
        let started = Instant::now();
        match provider.get_feed("movies").await {
            Ok(items) => results.push(EndpointHealthResult {
                endpoint: "movies".to_string(),
                ok: !items.is_empty(),
                latency_ms: started.elapsed().as_millis() as u64,
                item_count: items.len(),
                error: if items.is_empty() {
                    Some("Returned 0 items".to_string())
                } else {
                    None
                },
            }),
            Err(err) => results.push(EndpointHealthResult {
                endpoint: "movies".to_string(),
                ok: false,
                latency_ms: started.elapsed().as_millis() as u64,
                item_count: 0,
                error: Some(redact_secrets(&err)),
            }),
        }
    }

    if has_series {
        let started = Instant::now();
        match provider.get_feed("series").await {
            Ok(items) => results.push(EndpointHealthResult {
                endpoint: "series".to_string(),
                ok: !items.is_empty(),
                latency_ms: started.elapsed().as_millis() as u64,
                item_count: items.len(),
                error: if items.is_empty() {
                    Some("Returned 0 items".to_string())
                } else {
                    None
                },
            }),
            Err(err) => results.push(EndpointHealthResult {
                endpoint: "series".to_string(),
                ok: false,
                latency_ms: started.elapsed().as_millis() as u64,
                item_count: 0,
                error: Some(redact_secrets(&err)),
            }),
        }
    }

    let search_started = Instant::now();
    match provider.search("interstellar").await {
        Ok(items) => results.push(EndpointHealthResult {
            endpoint: "search".to_string(),
            ok: !items.is_empty(),
            latency_ms: search_started.elapsed().as_millis() as u64,
            item_count: items.len(),
            error: if items.is_empty() {
                Some("Returned 0 items".to_string())
            } else {
                None
            },
        }),
        Err(err) => {
            log_warn("provider-health", format!("{provider_id} search failed: {err}"));
            results.push(EndpointHealthResult {
                endpoint: "search".to_string(),
                ok: false,
                latency_ms: search_started.elapsed().as_millis() as u64,
                item_count: 0,
                error: Some(redact_secrets(&err)),
            });
        }
    }

    Ok(ProviderHealthReport {
        provider_id: provider.id().to_string(),
        provider_name: provider.name().to_string(),
        checked_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        results,
    })
}

#[derive(Debug, Deserialize)]
struct GithubReleaseResponse {
    tag_name: Option<String>,
    html_url: Option<String>,
    body: Option<String>,
    published_at: Option<String>,
}

#[tauri::command]
pub async fn check_for_updates() -> UpdateCheckResult {
    let current = env!("CARGO_PKG_VERSION").to_string();
    let client = match Client::builder()
        .timeout(Duration::from_secs(10))
        .user_agent(format!("WinStream/{current}"))
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            return UpdateCheckResult {
                current_version: current,
                latest_version: None,
                update_available: false,
                release_url: None,
                release_notes: None,
                published_at: None,
                error: Some(format!("HTTP client error: {e}")),
            };
        }
    };

    let resp = match client.get(GITHUB_RELEASE_URL).send().await {
        Ok(r) => r,
        Err(e) => {
            return UpdateCheckResult {
                current_version: current,
                latest_version: None,
                update_available: false,
                release_url: None,
                release_notes: None,
                published_at: None,
                error: Some(format!("Unable to reach GitHub Releases: {e}")),
            };
        }
    };

    if resp.status().as_u16() == 404 {
        return UpdateCheckResult {
            current_version: current,
            latest_version: None,
            update_available: false,
            release_url: Some(
                "https://github.com/jerrykurianmathew/winstream/releases".to_string(),
            ),
            release_notes: None,
            published_at: None,
            error: Some("No published GitHub releases yet.".to_string()),
        };
    }

    if !resp.status().is_success() {
        return UpdateCheckResult {
            current_version: current,
            latest_version: None,
            update_available: false,
            release_url: None,
            release_notes: None,
            published_at: None,
            error: Some(format!("GitHub API returned HTTP {}", resp.status().as_u16())),
        };
    }

    match resp.json::<GithubReleaseResponse>().await {
        Ok(rel) => {
            let latest = rel.tag_name.map(|t| t.trim().to_string());
            let available = latest
                .as_deref()
                .is_some_and(|tag| compare_semver(&current, tag));
            UpdateCheckResult {
                current_version: current,
                latest_version: latest,
                update_available: available,
                release_url: rel.html_url,
                release_notes: rel.body.map(|b| b.chars().take(1500).collect()),
                published_at: rel.published_at,
                error: None,
            }
        }
        Err(e) => UpdateCheckResult {
            current_version: current,
            latest_version: None,
            update_available: false,
            release_url: None,
            release_notes: None,
            published_at: None,
            error: Some(format!("Failed to parse release metadata: {e}")),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_tokens_and_query_secrets() {
        let raw = "Authorization: Bearer abc123def456 X-API-Key=secret_99 https://cdn.test/v.mp4?sign=deadbeef&t=123";
        let scrubbed = redact_secrets(raw);
        assert!(!scrubbed.contains("abc123def456"));
        assert!(!scrubbed.contains("secret_99"));
        assert!(!scrubbed.contains("deadbeef"));
        assert!(scrubbed.contains("[REDACTED]"));
        assert!(scrubbed.contains("t=123"));
    }

    #[test]
    fn compares_semver_versions_accurately() {
        assert!(compare_semver("0.1.0", "v0.2.0"));
        assert!(compare_semver("0.1.0", "0.1.1"));
        assert!(compare_semver("1.9.9", "2.0.0"));
        assert!(!compare_semver("0.2.0", "0.2.0"));
        assert!(!compare_semver("0.2.1", "v0.2.0"));
        assert!(!compare_semver("0.1.0", "invalid"));
    }
}
