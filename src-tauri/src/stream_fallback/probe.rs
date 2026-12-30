use super::*;

const STREAM_PROBE_TIMEOUT_SECS: u64 = 3;
pub(super) const MAX_SUBTITLES_PER_SOURCE: usize = 15;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StreamProbeVerdict {
    Playable,
    Blocked,
    Uncertain,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct HostProbeOutcome {
    pub verdict: StreamProbeVerdict,
    pub strip_referer: bool,
    pub latency_ms: u64,
    pub status_code: Option<u16>,
}

pub(super) fn is_hls_source_hint(url: &str, stream_type: crate::models::StreamType) -> bool {
    stream_type == crate::models::StreamType::Hls
        || url.to_ascii_lowercase().contains(".m3u8")
}

#[cfg(test)]
pub(crate) fn classify_probe_response(
    status_code: u16,
    content_type: Option<&str>,
) -> StreamProbeVerdict {
    classify_probe_payload(status_code, content_type, false, &[])
}

pub(crate) fn classify_probe_payload(
    status_code: u16,
    content_type: Option<&str>,
    is_hls_hint: bool,
    first_bytes: &[u8],
) -> StreamProbeVerdict {
    if matches!(
        status_code,
        401 | 403 | 404 | 410 | 429 | 451 | 500..=599
    ) {
        return StreamProbeVerdict::Blocked;
    }
    if let Some(ct) = content_type.map(|s| s.trim().to_ascii_lowercase()) {
        if ct.starts_with("text/html") || ct.starts_with("application/xhtml+xml") {
            return StreamProbeVerdict::Blocked;
        }
    }
    if !first_bytes.is_empty() {
        let preview = String::from_utf8_lossy(&first_bytes[..first_bytes.len().min(256)]);
        let trimmed = preview.trim_start().to_ascii_lowercase();
        if !trimmed.is_empty() {
            const BAD_PREFIXES: &[&str] = &[
                "<!doctype",
                "<html",
                "<head",
                "<script",
                "<title",
                "<?xml",
                "{\"error\"",
                "{\"status\":4",
                "{\"status\":5",
                "{\"code\":4",
                "{\"code\":5",
                "{\"message\":\"",
            ];
            if BAD_PREFIXES.iter().any(|p| trimmed.starts_with(p)) {
                return StreamProbeVerdict::Blocked;
            }
            if is_hls_hint && !trimmed.starts_with("#extm3u") {
                return StreamProbeVerdict::Blocked;
            }
        }
    }
    if matches!(status_code, 200 | 206) {
        return StreamProbeVerdict::Playable;
    }
    StreamProbeVerdict::Uncertain
}

pub(crate) fn classify_probe_error_text(
    lower_err: &str,
    is_timeout: bool,
    is_connect_or_redirect: bool,
) -> StreamProbeVerdict {
    if is_timeout {
        return StreamProbeVerdict::Uncertain;
    }
    if is_connect_or_redirect {
        return StreamProbeVerdict::Blocked;
    }
    const HARD_FAIL_MARKERS: &[&str] = &[
        "dns",
        "nxdomain",
        "no such host",
        "failed to lookup",
        "lookup address",
        "connection refused",
        "connection reset",
        "10054",
        "certificate",
        "handshake",
        "invalid peer",
        "tls",
        "disallowed ip",
        "blocked",
    ];
    if HARD_FAIL_MARKERS.iter().any(|m| lower_err.contains(m)) {
        StreamProbeVerdict::Blocked
    } else {
        StreamProbeVerdict::Uncertain
    }
}

fn classify_probe_send_error(err: &reqwest::Error) -> StreamProbeVerdict {
    let mut text = err.to_string().to_ascii_lowercase();
    let mut cur: Option<&(dyn std::error::Error + 'static)> = std::error::Error::source(err);
    while let Some(src) = cur {
        text.push(' ');
        text.push_str(&src.to_string().to_ascii_lowercase());
        cur = src.source();
    }
    classify_probe_error_text(
        &text,
        err.is_timeout(),
        err.is_connect() || err.is_redirect() || err.is_builder(),
    )
}

pub(super) fn strip_referer_header(headers: &mut Option<HashMap<String, String>>) {
    if let Some(map) = headers.as_mut() {
        map.retain(|k, _| !k.eq_ignore_ascii_case("referer"));
        if map.is_empty() {
            *headers = None;
        }
    }
}

fn source_has_referer(headers: Option<&HashMap<String, String>>) -> bool {
    headers.is_some_and(|h| h.keys().any(|k| k.eq_ignore_ascii_case("referer")))
}

pub(super) fn extract_imdb_ids(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 9 <= bytes.len() {
        let prev_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
        if prev_ok
            && (bytes[i] == b't' || bytes[i] == b'T')
            && (bytes[i + 1] == b't' || bytes[i + 1] == b'T')
        {
            let mut j = i + 2;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            let digit_len = j - (i + 2);
            let next_ok = j == bytes.len() || !bytes[j].is_ascii_alphanumeric();
            if (7..=9).contains(&digit_len) && next_ok {
                out.push(text[i..j].to_ascii_lowercase());
                i = j;
                continue;
            }
        }
        i += 1;
    }
    out
}

pub(super) fn extract_url_tmdb_ids(url: &str) -> Vec<u64> {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (k, v) in parsed.query_pairs() {
        let kl = k.to_ascii_lowercase();
        if matches!(kl.as_str(), "tmdb" | "tmdb_id" | "tmdbid") {
            if let Ok(id) = v.trim().parse::<u64>() {
                if id > 0 {
                    out.push(id);
                }
            }
        }
    }
    let segs: Vec<&str> = parsed
        .path_segments()
        .map(|it| it.collect())
        .unwrap_or_default();
    for pair in segs.windows(2) {
        let prev = pair[0].to_ascii_lowercase();
        let cur = pair[1];
        if prev == "tmdb" {
            if let Ok(id) = cur.parse::<u64>() {
                if id > 0 {
                    out.push(id);
                }
            }
        } else if matches!(prev.as_str(), "movies" | "movie" | "tv" | "series") {
            if let Some((digits, slug)) = cur.split_once('-') {
                let is_year_prefix = digits.len() == 4
                    && digits
                        .parse::<i32>()
                        .is_ok_and(|y| (1920..=2035).contains(&y));
                let has_alpha = slug.bytes().any(|b| b.is_ascii_alphabetic());
                if !is_year_prefix
                    && (2..=8).contains(&digits.len())
                    && digits.bytes().all(|b| b.is_ascii_digit())
                    && (3..=12).contains(&slug.len())
                    && slug.bytes().all(|b| b.is_ascii_alphanumeric())
                    && has_alpha
                {
                    if let Ok(id) = digits.parse::<u64>() {
                        if id > 0 {
                            out.push(id);
                        }
                    }
                }
            }
        }
    }
    out
}

pub(super) fn extract_explicit_release_years(text: &str) -> Vec<i32> {
    let decoded = text.replace("%20", " ").replace("%28", "(").replace("%29", ")");
    let bytes = decoded.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 4 <= bytes.len() {
        if bytes[i..i + 4].iter().all(u8::is_ascii_digit) {
            let prev = if i > 0 { Some(bytes[i - 1]) } else { None };
            let next = bytes.get(i + 4).copied();
            let bracketed = (prev == Some(b'(') && next == Some(b')'))
                || (prev == Some(b'[') && next == Some(b']'));
            let dot_or_dash = matches!(prev, Some(b'.' | b'-' | b'_' | b' '))
                && matches!(next, Some(b'.' | b'-' | b'_' | b' ' | b'/' | b'?') | None);
            if bracketed || dot_or_dash {
                if let Ok(s) = std::str::from_utf8(&bytes[i..i + 4]) {
                    if let Ok(y) = s.parse::<i32>() {
                        if (1920..=2035).contains(&y) {
                            // Only treat non-bracketed years in filenames if bounded by separators and not likely resolution/bitrate
                            if bracketed || prev == Some(b'.') && next == Some(b'.') {
                                out.push(y);
                            }
                        }
                    }
                }
                i += 4;
                continue;
            }
        }
        i += 1;
    }
    out
}

pub(super) fn url_path_looks_like_tv_episode(url: &str) -> bool {
    let lower_path = reqwest::Url::parse(url)
        .ok()
        .map(|u| u.path().to_ascii_lowercase())
        .unwrap_or_else(|| url.to_ascii_lowercase());
    if !lower_path.contains("/tv/") {
        return false;
    }
    let segs: Vec<&str> = lower_path.split('/').filter(|s| !s.is_empty()).collect();
    let has_season = segs.iter().any(|s| {
        s.strip_prefix('s')
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
    });
    let has_episode = segs.iter().any(|s| {
        s.strip_prefix('e')
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
    });
    has_season && has_episode
}

pub(crate) fn extract_first_hls_entry_url(playlist_text: &str, base_url: &str) -> Option<String> {
    let base = reqwest::Url::parse(base_url).ok()?;
    for raw_line in playlist_text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let resolved = base.join(line).ok()?;
        if matches!(resolved.scheme(), "http" | "https") {
            return Some(resolved.to_string());
        }
    }
    None
}

pub(crate) fn stream_matches_requested_media(
    src: &StreamSource,
    expected_tmdb_id: Option<u64>,
    expected_imdb_id: Option<&str>,
    target_title: &str,
    target_year: Option<i32>,
    is_movie: bool,
) -> Result<(), String> {
    if is_movie && url_path_looks_like_tv_episode(&src.url) {
        return Err("TV episode URL returned for movie request".to_string());
    }
    if let Some(want_tt) = expected_imdb_id
        .map(str::trim)
        .filter(|s| s.to_ascii_lowercase().starts_with("tt"))
        .map(|s| s.split(':').next().unwrap_or(s).to_ascii_lowercase())
    {
        for hay in [src.url.as_str(), src.label.as_str()] {
            for got_tt in extract_imdb_ids(hay) {
                if got_tt != want_tt {
                    return Err(format!("IMDb mismatch: expected {want_tt}, got {got_tt}"));
                }
            }
        }
    }

    if let Some(want_tmdb) = expected_tmdb_id.filter(|&n| n > 0) {
        for got_tmdb in extract_url_tmdb_ids(&src.url) {
            if got_tmdb != want_tmdb {
                return Err(format!(
                    "TMDB mismatch: expected {want_tmdb}, got {got_tmdb}"
                ));
            }
        }
    }

    if let Some(want_year) = target_year.filter(|&y| (1900..=2099).contains(&y)) {
        let title_years = extract_explicit_release_years(target_title);
        let url_path = reqwest::Url::parse(&src.url)
            .ok()
            .map(|u| u.path().to_string())
            .unwrap_or_else(|| src.url.clone());
        let mut found_years: Vec<i32> = Vec::new();
        for y in extract_explicit_release_years(&src.label)
            .into_iter()
            .chain(extract_explicit_release_years(&url_path))
        {
            if title_years.contains(&y) || target_title.contains(&y.to_string()) {
                continue;
            }
            if !found_years.contains(&y) {
                found_years.push(y);
            }
        }
        if !found_years.is_empty() && found_years.iter().all(|&y| (y - want_year).abs() >= 2) {
            return Err(format!(
                "Year mismatch: expected {want_year}, got {:?}",
                found_years
            ));
        }
    }

    Ok(())
}

pub(crate) fn stream_host_probe_key(
    url: &str,
    headers: Option<&HashMap<String, String>>,
) -> Option<(String, String)> {
    let parsed = reqwest::Url::parse(url).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    let ref_host = headers
        .and_then(|h| {
            h.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("referer"))
                .map(|(_, v)| v.as_str())
        })
        .and_then(|r| reqwest::Url::parse(r.trim()).ok())
        .and_then(|u| u.host_str().map(|s| s.to_ascii_lowercase()))
        .unwrap_or_default();
    let key = format!("{host}|{ref_host}");
    Some((host, key))
}

pub(crate) fn is_shared_multi_file_host(host: &str) -> bool {
    let h = host.trim().to_ascii_lowercase();
    const EXACT_OR_SUFFIXES: &[&str] = &[
        "r2.cloudflarestorage.com",
        "r2.dev",
        "pixeldrain.dev",
        "pixeldrain.com",
        "pixeldrain.net",
        "googleusercontent.com",
        "workers.dev",
        "qzz.io",
        "wasabisys.com",
        "amazonaws.com",
        "backblazeb2.com",
    ];
    EXACT_OR_SUFFIXES
        .iter()
        .any(|dom| h == *dom || h.ends_with(&format!(".{dom}")))
}

pub(crate) fn stream_probe_target_key(
    url: &str,
    headers: Option<&HashMap<String, String>>,
) -> Option<(String, String, String)> {
    let (host, host_key) = stream_host_probe_key(url, headers)?;
    let target_key = if is_shared_multi_file_host(&host) {
        format!("{host_key}|{url}")
    } else {
        host_key.clone()
    };
    Some((host, host_key, target_key))
}

pub(crate) fn extract_plugin_prefix_from_source_label(label: &str) -> Option<&str> {
    let (prefix, _) = label.split_once(" · ")?;
    let trimmed = prefix.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

async fn send_single_stream_probe(
    client: &reqwest::Client,
    valid_url: &str,
    headers: Option<&HashMap<String, String>>,
    is_hls_hint: bool,
) -> (StreamProbeVerdict, Option<u16>, u64, bool) {
    let started = Instant::now();
    let mut req = client
        .get(valid_url)
        .header(reqwest::header::RANGE, "bytes=0-511")
        .header(reqwest::header::ACCEPT, "*/*");
    if let Some(raw_headers) = headers {
        if let Ok(clean) = crate::repo::sanitize_headers(raw_headers) {
            for (k, v) in clean {
                if let (Ok(name), Ok(val)) = (
                    reqwest::header::HeaderName::from_bytes(k.as_bytes()),
                    reqwest::header::HeaderValue::from_str(&v),
                ) {
                    req = req.header(name, val);
                }
            }
        }
    }

    let resp = tokio::time::timeout(
        Duration::from_secs(STREAM_PROBE_TIMEOUT_SECS),
        req.send(),
    )
    .await;

    match resp {
        Ok(Ok(mut r)) => {
            let code = r.status().as_u16();
            let ct = r
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .map(ToString::to_string);
            let mut first_bytes: Vec<u8> = Vec::new();
            if matches!(code, 200 | 206) {
                let ct_lower = ct.as_deref().unwrap_or("").to_ascii_lowercase();
                if !ct_lower.starts_with("text/html")
                    && !ct_lower.starts_with("application/xhtml+xml")
                {
                    let max_read = if is_hls_hint { 4096 } else { 512 };
                    let read_deadline = Instant::now() + Duration::from_secs(2);
                    while first_bytes.len() < max_read {
                        let rem = read_deadline.saturating_duration_since(Instant::now());
                        if rem.is_zero() {
                            break;
                        }
                        match tokio::time::timeout(rem, r.chunk()).await {
                            Ok(Ok(Some(chunk))) => {
                                let take = (max_read - first_bytes.len()).min(chunk.len());
                                first_bytes.extend_from_slice(&chunk[..take]);
                                if !is_hls_hint {
                                    break;
                                }
                            }
                            _ => break,
                        }
                    }
                }
            }
            drop(r);
            let mut verdict = classify_probe_payload(code, ct.as_deref(), is_hls_hint, &first_bytes);
            let mut final_code = code;

            if is_hls_hint && verdict == StreamProbeVerdict::Playable && !first_bytes.is_empty() {
                let text = String::from_utf8_lossy(&first_bytes);
                let Some(entry_url) = extract_first_hls_entry_url(&text, valid_url) else {
                    return (
                        StreamProbeVerdict::Blocked,
                        Some(code),
                        started.elapsed().as_millis() as u64,
                        false,
                    );
                };
                if let Ok(valid_entry) = validate_http_url(&entry_url, "hlsEntry") {
                    let mut entry_req = client
                        .get(&valid_entry)
                        .header(reqwest::header::RANGE, "bytes=0-63")
                        .header(reqwest::header::ACCEPT, "*/*");
                    if let Some(raw_headers) = headers {
                        if let Ok(clean) = crate::repo::sanitize_headers(raw_headers) {
                            for (k, v) in clean {
                                if let (Ok(name), Ok(val)) = (
                                    reqwest::header::HeaderName::from_bytes(k.as_bytes()),
                                    reqwest::header::HeaderValue::from_str(&v),
                                ) {
                                    entry_req = entry_req.header(name, val);
                                }
                            }
                        }
                    }
                    if let Ok(Ok(er)) =
                        tokio::time::timeout(Duration::from_secs(2), entry_req.send()).await
                    {
                        let e_code = er.status().as_u16();
                        let e_ct = er
                            .headers()
                            .get(reqwest::header::CONTENT_TYPE)
                            .and_then(|v| v.to_str().ok())
                            .map(|s| s.trim().to_ascii_lowercase());
                        drop(er);
                        if matches!(e_code, 401 | 403 | 404 | 410 | 429 | 451 | 500..=599)
                            || e_ct.as_deref().is_some_and(|c| {
                                c.starts_with("text/html")
                                    || c.starts_with("application/xhtml+xml")
                            })
                        {
                            verdict = StreamProbeVerdict::Blocked;
                            final_code = e_code;
                        }
                    }
                }
            }

            let latency_ms = started.elapsed().as_millis() as u64;
            let host_wide = verdict == StreamProbeVerdict::Blocked && final_code == 429;
            (verdict, Some(final_code), latency_ms, host_wide)
        }
        Ok(Err(e)) => {
            let verdict = classify_probe_send_error(&e);
            let host_wide = verdict == StreamProbeVerdict::Blocked;
            (verdict, None, started.elapsed().as_millis() as u64, host_wide)
        }
        Err(_elapsed) => (
            StreamProbeVerdict::Uncertain,
            None,
            started.elapsed().as_millis() as u64,
            false,
        ),
    }
}

const MAX_WAVE_PROBE_TARGETS: usize = 24;

pub(super) async fn probe_wave_host_verdicts(
    sources: &[StreamSource],
    extensions: &Arc<SharedExtensionManager>,
    excluded_hosts: &HashSet<String>,
    bypass_dead_cache: bool,
) -> HashMap<String, HostProbeOutcome> {
    let mut reps: HashMap<String, (String, String, StreamSource)> = HashMap::new();
    for src in sources {
        if let Some((host, host_key, target_key)) =
            stream_probe_target_key(&src.url, src.headers.as_ref())
        {
            if !reps.contains_key(&target_key) && reps.len() >= MAX_WAVE_PROBE_TARGETS {
                continue;
            }
            reps.entry(target_key)
                .or_insert_with(|| (host, host_key, src.clone()));
        }
    }
    if reps.is_empty() {
        return HashMap::new();
    }

    let mut verdicts = HashMap::with_capacity(reps.len());
    let mut join: JoinSet<(String, HostProbeOutcome)> = JoinSet::new();
    let client = extensions.probe_http_client();

    for (target_key, (host, host_key, src)) in reps {
        if excluded_hosts.contains(&host)
            || (!bypass_dead_cache && extensions.is_stream_host_blocked(&host_key))
        {
            verdicts.insert(
                target_key,
                HostProbeOutcome {
                    verdict: StreamProbeVerdict::Blocked,
                    strip_referer: false,
                    latency_ms: 0,
                    status_code: None,
                },
            );
            continue;
        }
        let client_clone = client.clone();
        let ext_clone = extensions.clone();
        join.spawn(async move {
            let Ok(valid_url) = validate_http_url(&src.url, "probeUrl") else {
                return (
                    target_key,
                    HostProbeOutcome {
                        verdict: StreamProbeVerdict::Blocked,
                        strip_referer: false,
                        latency_ms: 0,
                        status_code: None,
                    },
                );
            };
            let is_hls = is_hls_source_hint(&valid_url, src.stream_type);
            let (mut verdict, mut status_code, mut latency_ms, mut host_wide) =
                send_single_stream_probe(&client_clone, &valid_url, src.headers.as_ref(), is_hls)
                    .await;
            let mut strip_referer = false;

            if status_code == Some(403) && source_has_referer(src.headers.as_ref()) {
                let mut rescued_headers = src.headers.clone();
                strip_referer_header(&mut rescued_headers);
                let (retry_verdict, retry_code, retry_latency, retry_host_wide) =
                    send_single_stream_probe(
                        &client_clone,
                        &valid_url,
                        rescued_headers.as_ref(),
                        is_hls,
                    )
                    .await;
                if retry_verdict == StreamProbeVerdict::Playable {
                    verdict = StreamProbeVerdict::Playable;
                    status_code = retry_code;
                    latency_ms = retry_latency;
                    host_wide = retry_host_wide;
                    strip_referer = true;
                    diagnostics::log_info(
                        "nuvio",
                        format!("rescued stream host '{}' by stripping Referer header", host),
                    );
                }
            }

            if verdict == StreamProbeVerdict::Blocked
                && !bypass_dead_cache
                && (!is_shared_multi_file_host(&host) || host_wide)
            {
                ext_clone.mark_stream_host_blocked(&host_key);
                diagnostics::log_warn(
                    "nuvio",
                    format!(
                        "stream host '{}' blocked ({})",
                        host,
                        status_code
                            .map(|c| format!("HTTP {c}"))
                            .unwrap_or_else(|| "network/DNS/TLS failure".to_string())
                    ),
                );
            }

            (
                target_key,
                HostProbeOutcome {
                    verdict,
                    strip_referer,
                    latency_ms,
                    status_code,
                },
            )
        });
    }

    let _ = tokio::time::timeout(
        Duration::from_secs(STREAM_PROBE_TIMEOUT_SECS + 3),
        async {
            while let Some(res) = join.join_next().await {
                if let Ok((key, outcome)) = res {
                    verdicts.insert(key, outcome);
                }
            }
        },
    )
    .await;
    join.abort_all();

    verdicts
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn verify_and_rank_sources(
    sources: Vec<StreamSource>,
    extensions: &Arc<SharedExtensionManager>,
    excluded_hosts: &HashSet<String>,
    expected_tmdb_id: Option<u64>,
    expected_imdb_id: Option<&str>,
    target_title: &str,
    target_year: Option<i32>,
    is_movie: bool,
) -> Vec<StreamSource> {
    if sources.is_empty() {
        return Vec::new();
    }

    let matched: Vec<StreamSource> = sources
        .into_iter()
        .filter(|src| {
            match stream_matches_requested_media(
                src,
                expected_tmdb_id,
                expected_imdb_id,
                target_title,
                target_year,
                is_movie,
            ) {
                Ok(()) => true,
                Err(reason) => {
                    diagnostics::log_warn(
                        "preflight",
                        format!("dropped mismatched source '{}': {}", src.label, reason),
                    );
                    false
                }
            }
        })
        .collect();
    if matched.is_empty() {
        return Vec::new();
    }

    let outcomes = probe_wave_host_verdicts(&matched, extensions, excluded_hosts, false).await;
    let mut playable: Vec<(u64, usize, StreamSource)> = Vec::new();
    let mut uncertain: Vec<(usize, StreamSource)> = Vec::new();

    for (idx, mut src) in matched.into_iter().enumerate() {
        let probe_info = stream_probe_target_key(&src.url, src.headers.as_ref());
        let outcome = probe_info
            .as_ref()
            .and_then(|(_, _, target_key)| outcomes.get(target_key).copied())
            .unwrap_or(HostProbeOutcome {
                verdict: StreamProbeVerdict::Uncertain,
                strip_referer: false,
                latency_ms: u64::MAX,
                status_code: None,
            });
        if outcome.strip_referer {
            strip_referer_header(&mut src.headers);
        }
        match outcome.verdict {
            StreamProbeVerdict::Playable => playable.push((outcome.latency_ms, idx, src)),
            StreamProbeVerdict::Uncertain => uncertain.push((idx, src)),
            StreamProbeVerdict::Blocked => {}
        }
    }

    playable.sort_by_key(|(lat, idx, _)| (*lat, *idx));
    let mut out: Vec<StreamSource> = playable.into_iter().map(|(_, _, s)| s).collect();
    uncertain.sort_by_key(|(idx, _)| *idx);
    out.extend(uncertain.into_iter().map(|(_, s)| s));
    out
}

