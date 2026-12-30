use super::*;

pub fn normalize_domain_override_key(raw: &str) -> Option<String> {
    let key: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if (2..=64).contains(&key.len()) {
        Some(key)
    } else {
        None
    }
}

fn insert_domain_override_entry(
    out: &mut HashMap<String, String>,
    raw_key: &str,
    raw_url: &str,
) -> Result<(), String> {
    if out.len() >= MAX_DOMAIN_OVERRIDES {
        return Err(format!(
            "Too many domain overrides (maximum {MAX_DOMAIN_OVERRIDES})"
        ));
    }
    let Some(key) = normalize_domain_override_key(raw_key) else {
        return Err(format!("Invalid domain override key '{raw_key}'"));
    };
    let clean_url = raw_url.trim().trim_end_matches('/');
    let valid = validate_public_http_url(clean_url, "domain override")?;
    let parsed = reqwest::Url::parse(&valid)
        .map_err(|e| format!("Invalid domain override URL '{clean_url}': {e}"))?;
    let Some(host) = parsed.host_str() else {
        return Err(format!("Domain override URL '{clean_url}' is missing a host"));
    };
    let origin = if let Some(port) = parsed.port() {
        format!("{}://{}:{port}", parsed.scheme(), host)
    } else {
        format!("{}://{}", parsed.scheme(), host)
    };
    out.insert(key, origin);
    Ok(())
}

fn try_parse_json_object_overrides(trimmed: &str) -> Option<Result<HashMap<String, String>, String>> {
    if !trimmed.starts_with('{') || !trimmed.ends_with('}') {
        return None;
    }
    let normalized = if let Some(pos) = trimmed.rfind('}') {
        let before = trimmed[..pos].trim_end();
        if let Some(stripped) = before.strip_suffix(',') {
            format!("{stripped}\n}}")
        } else {
            trimmed.to_string()
        }
    } else {
        trimmed.to_string()
    };
    let val: Value = serde_json::from_str(&normalized).ok()?;
    let Value::Object(obj) = val else {
        return Some(Err("Domain overrides JSON must be an object".to_string()));
    };
    let mut out = HashMap::new();
    for (k, v) in obj {
        if let Some(url_str) = v.as_str() {
            if let Err(e) = insert_domain_override_entry(&mut out, &k, url_str) {
                return Some(Err(e));
            }
        }
    }
    Some(Ok(out))
}

fn split_lenient_override_items(trimmed: &str) -> Vec<&str> {
    let mut items = Vec::new();
    for line in trimmed.lines() {
        let l = line.trim();
        if l.is_empty() || l == "{" || l == "}" {
            continue;
        }
        // Also handle multiple `"key": "https://...", "key2": "https://..."` pairs on one line
        let mut start = 0usize;
        let bytes = l.as_bytes();
        let mut in_quotes = false;
        let mut i = 0usize;
        while i < bytes.len() {
            let b = bytes[i];
            if b == b'"' && (i == 0 || bytes[i - 1] != b'\\') {
                in_quotes = !in_quotes;
            } else if b == b',' && !in_quotes {
                let seg = l[start..i].trim();
                if !seg.is_empty() {
                    items.push(seg);
                }
                start = i + 1;
            }
            i += 1;
        }
        let tail = l[start..].trim();
        if !tail.is_empty() {
            items.push(tail);
        }
    }
    items
}

pub fn parse_domain_overrides_input(raw: &str) -> Result<HashMap<String, String>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(HashMap::new());
    }
    if let Some(parsed) = try_parse_json_object_overrides(trimmed) {
        return parsed;
    }

    let mut out = HashMap::new();
    for item in split_lenient_override_items(trimmed) {
        let entry = item.trim().trim_end_matches(',').trim();
        if entry.is_empty() || entry == "{" || entry == "}" {
            continue;
        }
        let url_pos = entry
            .find("\"https://")
            .or_else(|| entry.find("\"http://"))
            .or_else(|| entry.find("'https://"))
            .or_else(|| entry.find("'http://"))
            .or_else(|| entry.find("https://"))
            .or_else(|| entry.find("http://"));
        let Some(pos) = url_pos else {
            continue;
        };
        let left = entry[..pos].trim().trim_end_matches(':').trim();
        let right = entry[pos..].trim();
        let key = left.trim_matches(|c: char| c == '"' || c == '\'' || c.is_whitespace());
        let url = right.trim_matches(|c: char| c == '"' || c == '\'' || c == ',' || c.is_whitespace());
        if key.is_empty() || url.is_empty() {
            continue;
        }
        insert_domain_override_entry(&mut out, key, url)?;
    }

    if out.is_empty() {
        return Err("No valid \"name\": \"https://...\" domain entries found".to_string());
    }
    Ok(out)
}

fn is_protected_override_host(lower_host: &str) -> bool {
    const PROTECTED: &[&str] = &[
        "themoviedb.org",
        "github.com",
        "githubusercontent.com",
        "r2.cloudflarestorage.com",
        "r2.dev",
        "pixeldrain.dev",
        "pixeldrain.com",
        "pixeldrain.net",
        "googleusercontent.com",
        "strem.io",
        "simkl.com",
        "wyzie.ru",
        "wyzie.io",
        "enc-dec.app",
        "cloudflare.com",
        "google.com",
        "wasabisys.com",
        "amazonaws.com",
        "backblazeb2.com",
    ];
    PROTECTED
        .iter()
        .any(|dom| lower_host == *dom || lower_host.ends_with(&format!(".{dom}")))
}

fn is_mirror_subdomain_label(label: &str) -> bool {
    let l = label.to_ascii_lowercase();
    if l == "www" {
        return true;
    }
    if l.bytes().all(|b| b.is_ascii_digit()) && !l.is_empty() {
        return true;
    }
    if let Some(rest) = l.strip_prefix("www") {
        return !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit());
    }
    if let Some(rest) = l.strip_prefix("ww") {
        return !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit());
    }
    for prefix in ["new", "hd", "old", "m"] {
        if let Some(rest) = l.strip_prefix(prefix) {
            if rest.is_empty() || rest.bytes().all(|b| b.is_ascii_digit()) {
                return true;
            }
        }
    }
    for prefix in ["v", "s", "w"] {
        if let Some(rest) = l.strip_prefix(prefix) {
            if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) {
                return true;
            }
        }
    }
    false
}

fn extract_brand_norm(host: &str) -> Option<String> {
    let labels: Vec<&str> = host.split('.').filter(|s| !s.is_empty()).collect();
    if labels.len() < 2 {
        return None;
    }
    let norm: String = labels[labels.len() - 2]
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if norm.len() >= 4 {
        Some(norm)
    } else {
        None
    }
}

fn override_brand_matches(brand_norm: &str, key: &str, target_base: &str) -> bool {
    if key.len() < 4 {
        return false;
    }
    if brand_norm == key {
        return true;
    }
    if key.len() >= 5
        && (brand_norm == format!("{key}s")
            || brand_norm == format!("{key}z")
            || key == format!("{brand_norm}s")
            || key == format!("{brand_norm}z")
            || brand_norm.trim_start_matches(|c: char| c.is_ascii_digit()) == key)
    {
        return true;
    }
    if let Ok(target_url) = reqwest::Url::parse(target_base) {
        if let Some(target_host) = target_url.host_str() {
            if let Some(target_brand) = extract_brand_norm(&target_host.to_ascii_lowercase()) {
                if target_brand.len() >= 5 && target_brand == brand_norm {
                    return true;
                }
            }
        }
    }
    false
}

pub fn rewrite_url_with_domain_overrides(
    raw_url: &str,
    overrides: &HashMap<String, String>,
) -> String {
    if overrides.is_empty() {
        return raw_url.to_string();
    }
    let Ok(parsed) = reqwest::Url::parse(raw_url.trim()) else {
        return raw_url.to_string();
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return raw_url.to_string();
    }
    let Some(host_raw) = parsed.host_str() else {
        return raw_url.to_string();
    };
    let host = host_raw.trim_matches(['[', ']']).trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() || host.parse::<std::net::IpAddr>().is_ok() {
        return raw_url.to_string();
    }
    if is_protected_override_host(&host) {
        return raw_url.to_string();
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 {
        return raw_url.to_string();
    }
    if labels.len() >= 3
        && !labels[..labels.len() - 2]
            .iter()
            .all(|lbl| is_mirror_subdomain_label(lbl))
    {
        return raw_url.to_string();
    }
    let Some(brand_norm) = extract_brand_norm(&host) else {
        return raw_url.to_string();
    };
    let matched_target = overrides
        .iter()
        .find(|(key, target_base)| override_brand_matches(&brand_norm, key, target_base))
        .map(|(_, target_base)| target_base.as_str());
    let Some(target_base) = matched_target else {
        return raw_url.to_string();
    };
    let Ok(target) = reqwest::Url::parse(target_base) else {
        return raw_url.to_string();
    };
    let Some(target_host) = target.host_str() else {
        return raw_url.to_string();
    };
    let same_host = target_host.eq_ignore_ascii_case(host_raw);
    let same_scheme = target.scheme().eq_ignore_ascii_case(parsed.scheme());
    let same_port = target.port() == parsed.port();
    if same_host && same_scheme && same_port {
        return raw_url.to_string();
    }
    let mut rewritten = parsed.clone();
    if rewritten.set_scheme(target.scheme()).is_err() {
        return raw_url.to_string();
    }
    if rewritten.set_host(Some(target_host)).is_err() {
        return raw_url.to_string();
    }
    if rewritten.set_port(target.port()).is_err() {
        return raw_url.to_string();
    }
    rewritten.to_string()
}

