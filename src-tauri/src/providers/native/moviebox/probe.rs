use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ProbeOutcome {
    Playable,
    Unreachable,
    Rejected(u16),
}

impl ProbeOutcome {
    pub(super) fn rank(self) -> u8 {
        match self {
            ProbeOutcome::Playable => 2,
            ProbeOutcome::Unreachable => 1,
            ProbeOutcome::Rejected(_) => 0,
        }
    }
}

async fn probe_single_request(
    client: &Client,
    start_url: &str,
    user_agent: Option<&str>,
    referer: Option<&str>,
    cookie: Option<&str>,
    allow_private: bool,
) -> ProbeOutcome {
    let mut current = start_url.to_string();
    for hop in 0..4 {
        if !is_public_https_or_http_url(&current, false, allow_private) {
            return ProbeOutcome::Unreachable;
        }
        if !allow_private && verify_public_dns_host(&current).await.is_err() {
            return ProbeOutcome::Unreachable;
        }

        let mut head = client.head(&current);
        if let Some(ua) = user_agent.filter(|s| !s.trim().is_empty()) {
            head = head.header(USER_AGENT, ua);
        }
        if let Some(ref_val) = referer.filter(|s| !s.trim().is_empty()) {
            head = head.header(reqwest::header::REFERER, ref_val);
        }
        if let Some(ck) = cookie.filter(|s| !s.trim().is_empty()) {
            head = head.header(reqwest::header::COOKIE, ck);
        }

        let mut resp = match head.send().await {
            Ok(r) => r,
            Err(_) => return ProbeOutcome::Unreachable,
        };

        let mut code = resp.status().as_u16();
        if matches!(code, 405 | 501) {
            let mut get = client.get(&current).header(reqwest::header::RANGE, "bytes=0-0");
            if let Some(ua) = user_agent.filter(|s| !s.trim().is_empty()) {
                get = get.header(USER_AGENT, ua);
            }
            if let Some(ref_val) = referer.filter(|s| !s.trim().is_empty()) {
                get = get.header(reqwest::header::REFERER, ref_val);
            }
            if let Some(ck) = cookie.filter(|s| !s.trim().is_empty()) {
                get = get.header(reqwest::header::COOKIE, ck);
            }
            resp = match get.send().await {
                Ok(r) => r,
                Err(_) => return ProbeOutcome::Unreachable,
            };
            code = resp.status().as_u16();
        }

        if matches!(code, 301 | 302 | 303 | 307 | 308) {
            if hop == 3 {
                return ProbeOutcome::Unreachable;
            }
            let Some(loc) = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                return ProbeOutcome::Unreachable;
            };
            let Ok(base) = url::Url::parse(&current) else {
                return ProbeOutcome::Unreachable;
            };
            let Ok(next) = base.join(loc) else {
                return ProbeOutcome::Unreachable;
            };
            current = next.to_string();
            continue;
        }

        return match code {
            200 | 206 => ProbeOutcome::Playable,
            401 | 403 | 404 | 410 | 428 | 429 | 451 => ProbeOutcome::Rejected(code),
            _ => ProbeOutcome::Unreachable,
        };
    }
    ProbeOutcome::Unreachable
}

async fn probe_and_heal_entry(
    client: Client,
    mut entry: ParsedStreamEntry,
    allow_private: bool,
    auth_token: Option<String>,
) -> (ParsedStreamEntry, ProbeOutcome) {
    let url = entry.source.url.clone();
    let ua = entry.source.user_agent.clone();
    let orig_referer = entry.source.referer.clone();
    let orig_cookie = entry
        .source
        .headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("cookie"))
        .map(|(_, v)| v.clone());

    let mut outcome = probe_single_request(
        &client,
        &url,
        ua.as_deref(),
        orig_referer.as_deref(),
        orig_cookie.as_deref(),
        allow_private,
    )
    .await;

    if matches!(outcome, ProbeOutcome::Rejected(401 | 403 | 429)) {
        if orig_referer.is_some() {
            let retry = probe_single_request(
                &client,
                &url,
                ua.as_deref(),
                None,
                orig_cookie.as_deref(),
                allow_private,
            )
            .await;
            if retry == ProbeOutcome::Playable {
                entry.source.referer = None;
                return (entry, ProbeOutcome::Playable);
            }
            outcome = retry;
        }

        if orig_cookie.is_some() {
            let retry = probe_single_request(
                &client,
                &url,
                ua.as_deref(),
                orig_referer.as_deref(),
                None,
                allow_private,
            )
            .await;
            if retry == ProbeOutcome::Playable {
                entry.source.headers.retain(|k, _| !k.eq_ignore_ascii_case("cookie"));
                return (entry, ProbeOutcome::Playable);
            }
            outcome = retry;
        }

        if orig_referer.is_some() && orig_cookie.is_some() {
            let retry =
                probe_single_request(&client, &url, ua.as_deref(), None, None, allow_private).await;
            if retry == ProbeOutcome::Playable {
                entry.source.referer = None;
                entry.source.headers.retain(|k, _| !k.eq_ignore_ascii_case("cookie"));
                return (entry, ProbeOutcome::Playable);
            }
            outcome = retry;
        }

        if orig_cookie.is_none() && !url_has_sign_param(&url) {
            if let Some(tok) = auth_token.as_deref().filter(|t| !t.trim().is_empty()) {
                let candidate_cookie = format!("signCookie={tok}");
                let retry = probe_single_request(
                    &client,
                    &url,
                    ua.as_deref(),
                    orig_referer.as_deref(),
                    Some(&candidate_cookie),
                    allow_private,
                )
                .await;
                if retry == ProbeOutcome::Playable {
                    entry
                        .source
                        .headers
                        .insert("Cookie".to_string(), candidate_cookie);
                    return (entry, ProbeOutcome::Playable);
                }
                if orig_referer.is_some() {
                    let retry_no_ref = probe_single_request(
                        &client,
                        &url,
                        ua.as_deref(),
                        None,
                        Some(&candidate_cookie),
                        allow_private,
                    )
                    .await;
                    if retry_no_ref == ProbeOutcome::Playable {
                        entry.source.referer = None;
                        entry
                            .source
                            .headers
                            .insert("Cookie".to_string(), candidate_cookie);
                        return (entry, ProbeOutcome::Playable);
                    }
                }
            }
        }
    }

    (entry, outcome)
}

fn probe_http_client(allow_private: bool) -> &'static Client {
    static PROBE_CLIENT_PUBLIC: OnceLock<Client> = OnceLock::new();
    static PROBE_CLIENT_PRIVATE: OnceLock<Client> = OnceLock::new();
    if allow_private {
        PROBE_CLIENT_PRIVATE.get_or_init(|| build_no_redirect_http_client(4, 3, None, true))
    } else {
        PROBE_CLIENT_PUBLIC.get_or_init(|| build_no_redirect_http_client(4, 3, None, false))
    }
}

pub(super) async fn probe_stream_entries(
    entries: Vec<ParsedStreamEntry>,
    allow_private: bool,
    auth_token: Option<&str>,
) -> Vec<(ParsedStreamEntry, ProbeOutcome)> {
    let client = probe_http_client(allow_private).clone();
    let mut results = Vec::with_capacity(entries.len());
    let mut join_set = tokio::task::JoinSet::new();
    let mut iter = entries.into_iter().enumerate();
    let mut in_flight = 0usize;

    loop {
        while in_flight < 10 {
            if let Some((idx, entry)) = iter.next() {
                let c = client.clone();
                let tok = auth_token.map(ToString::to_string);
                join_set.spawn(async move {
                    let (healed, outcome) = probe_and_heal_entry(c, entry, allow_private, tok).await;
                    (idx, healed, outcome)
                });
                in_flight += 1;
            } else {
                break;
            }
        }
        if in_flight == 0 {
            break;
        }
        if let Some(Ok((idx, healed, outcome))) = join_set.join_next().await {
            results.push((idx, healed, outcome));
        }
        in_flight -= 1;
    }

    results.sort_by_key(|(idx, _, _)| *idx);
    results.into_iter().map(|(_, e, o)| (e, o)).collect()
}

pub(super) fn push_unique_entry(
    entries: &mut Vec<ParsedStreamEntry>,
    seen_base_urls: &mut HashSet<String>,
    candidate: ParsedStreamEntry,
) {
    let base = candidate
        .source
        .url
        .split('?')
        .next()
        .unwrap_or(&candidate.source.url)
        .to_string();
    let cand_has_cookie = candidate
        .source
        .headers
        .keys()
        .any(|k| k.eq_ignore_ascii_case("cookie"));
    if !seen_base_urls.insert(base.clone()) {
        if cand_has_cookie {
            if let Some(existing) = entries.iter_mut().find(|e| {
                !e.source
                    .headers
                    .keys()
                    .any(|k| k.eq_ignore_ascii_case("cookie"))
                    && e.source.url.split('?').next().unwrap_or(&e.source.url) == base
            }) {
                *existing = candidate;
            }
        }
        return;
    }
    entries.push(candidate);
}

