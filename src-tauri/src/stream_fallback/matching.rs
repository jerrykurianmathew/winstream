use super::*;

pub fn extract_embedded_year(raw: &str) -> Option<i32> {
    let bytes = raw.as_bytes();
    let mut i = 0usize;
    while i + 5 < bytes.len() {
        let open = bytes[i];
        let close = match open {
            b'(' => b')',
            b'[' => b']',
            _ => {
                i += 1;
                continue;
            }
        };
        if bytes[i + 5] == close && bytes[i + 1..i + 5].iter().all(u8::is_ascii_digit) {
            if let Ok(s) = std::str::from_utf8(&bytes[i + 1..i + 5]) {
                if let Ok(y) = s.parse::<i32>() {
                    if (1900..=2099).contains(&y) {
                        return Some(y);
                    }
                }
            }
        }
        i += 1;
    }
    None
}

fn strip_bracketed_years(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if (c == '(' || c == '[') && i + 5 < chars.len() {
            let close = if c == '(' { ')' } else { ']' };
            if chars[i + 5] == close
                && chars[i + 1..i + 5].iter().all(|ch| ch.is_ascii_digit())
            {
                let year_str: String = chars[i + 1..i + 5].iter().collect();
                if year_str
                    .parse::<i32>()
                    .is_ok_and(|y| (1900..=2099).contains(&y))
                {
                    out.push(' ');
                    i += 6;
                    continue;
                }
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

pub fn normalize_match_title(raw: &str) -> String {
    let stripped = strip_bracketed_years(raw);
    let mut tokens: Vec<String> = Vec::new();
    let mut cur = String::new();
    for ch in stripped.chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                cur.push(lc);
            }
        } else if !cur.is_empty() {
            tokens.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    if tokens.len() >= 2 {
        if let Some(last) = tokens.last() {
            if last.len() == 4
                && last.bytes().all(|b| b.is_ascii_digit())
                && last
                    .parse::<i32>()
                    .is_ok_and(|y| (1900..=2099).contains(&y))
            {
                tokens.pop();
            }
        }
    }
    tokens.join(" ")
}

fn year_score(target: Option<i32>, candidate: Option<i32>) -> Option<i32> {
    match (target, candidate) {
        (Some(t), Some(c)) => {
            let diff = (t - c).abs();
            if diff == 0 {
                Some(3)
            } else if diff == 1 {
                Some(2)
            } else {
                None
            }
        }
        _ => Some(1),
    }
}

fn media_type_score(category: MediaCategory, raw_type: &str) -> Option<i32> {
    let lower = raw_type.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return Some(0);
    }
    match category {
        MediaCategory::Movies => {
            if matches!(lower.as_str(), "series" | "tv" | "show" | "tvshow") {
                None
            } else if matches!(lower.as_str(), "movie" | "film") {
                Some(2)
            } else {
                Some(0)
            }
        }
        MediaCategory::Series | MediaCategory::Anime => {
            if matches!(lower.as_str(), "movie" | "film") {
                None
            } else if matches!(lower.as_str(), "series" | "tv" | "show" | "tvshow" | "anime") {
                Some(2)
            } else {
                Some(0)
            }
        }
        MediaCategory::Live => None,
    }
}

pub fn best_provider_match<'a>(
    items: &'a [ProviderMediaItem],
    target_title: &str,
    target_year: Option<i32>,
    category: MediaCategory,
) -> Option<&'a ProviderMediaItem> {
    let target_norm = normalize_match_title(target_title);
    if target_norm.is_empty() {
        return None;
    }

    let mut best: Option<(i32, &'a ProviderMediaItem)> = None;
    for item in items {
        if normalize_match_title(&item.title) != target_norm {
            continue;
        }
        let Some(t_score) = media_type_score(category, &item.media_type) else {
            continue;
        };
        let cand_year = item.year.or_else(|| extract_embedded_year(&item.title));
        let Some(y_score) = year_score(target_year, cand_year) else {
            continue;
        };
        let total = y_score * 10 + t_score;
        if best.is_none_or(|(best_score, _)| total > best_score) {
            best = Some((total, item));
        }
    }
    best.map(|(_, item)| item)
}

pub fn best_extension_match<'a>(
    items: &'a [ExtSearchItem],
    target_title: &str,
    target_year: Option<i32>,
) -> Option<&'a ExtSearchItem> {
    let target_norm = normalize_match_title(target_title);
    if target_norm.is_empty() {
        return None;
    }

    let mut best: Option<(i32, &'a ExtSearchItem)> = None;
    for item in items {
        if normalize_match_title(&item.name) != target_norm {
            continue;
        }
        let cand_year = extract_embedded_year(&item.name);
        let Some(y_score) = year_score(target_year, cand_year) else {
            continue;
        };
        if best.is_none_or(|(best_score, _)| y_score > best_score) {
            best = Some((y_score, item));
        }
    }
    best.map(|(_, item)| item)
}

pub fn parse_stremio_episode_target(stremio_video_id: Option<&str>) -> Option<(Option<u32>, u32)> {
    let raw = stremio_video_id?.trim();
    if raw.is_empty() {
        return None;
    }
    let parts: Vec<&str> = raw.split(':').collect();
    if parts.len() < 3 {
        return None;
    }
    let ep = parts[parts.len() - 1].trim().parse::<u32>().ok()?;
    let prefix_lower = parts[0].trim().to_ascii_lowercase();
    if parts.len() == 3 && matches!(prefix_lower.as_str(), "kitsu" | "mal" | "anilist") {
        return Some((None, ep));
    }
    let season = parts[parts.len() - 2].trim().parse::<u32>().ok()?;
    Some((Some(season), ep))
}

fn read_leading_uint(s: &str) -> Option<(u32, usize)> {
    let digits_len = s.bytes().take_while(u8::is_ascii_digit).count();
    if digits_len == 0 {
        return None;
    }
    let num = s[..digits_len].parse::<u32>().ok()?;
    Some((num, digits_len))
}

pub fn parse_episode_numbers_from_name(name: &str) -> (Option<u32>, Option<u32>) {
    let lower = name.trim().to_ascii_lowercase();
    let bytes = lower.as_bytes();

    // S01E05 / s1 e5
    for i in 0..bytes.len() {
        if bytes[i] == b's' && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric()) {
            let after_s = &lower[i + 1..];
            let trimmed_s = after_s.trim_start();
            if let Some((season, s_len)) = read_leading_uint(trimmed_s) {
                let after_season = trimmed_s[s_len..].trim_start();
                if let Some(after_e) = after_season
                    .strip_prefix('e')
                    .or_else(|| after_season.strip_prefix("ep"))
                {
                    let trimmed_e = after_e.trim_start_matches(['.', ' ', '-']);
                    if let Some((ep, _)) = read_leading_uint(trimmed_e) {
                        return (Some(season), Some(ep));
                    }
                }
            }
        }
    }

    // 1x05
    for i in 0..bytes.len() {
        if bytes[i] == b'x' && i > 0 && i + 1 < bytes.len() {
            let left_digits = lower[..i]
                .bytes()
                .rev()
                .take_while(u8::is_ascii_digit)
                .count();
            if left_digits > 0 && bytes[i + 1].is_ascii_digit() {
                let season = lower[i - left_digits..i].parse::<u32>().ok();
                let ep = read_leading_uint(&lower[i + 1..]).map(|(n, _)| n);
                if season.is_some() && ep.is_some() {
                    return (season, ep);
                }
            }
        }
    }

    // "season 2 ... episode 3"
    let mut parsed_season: Option<u32> = None;
    if let Some(pos) = lower.find("season") {
        let rest = lower[pos + 6..].trim_start_matches([' ', '.', ':', '-']);
        parsed_season = read_leading_uint(rest).map(|(n, _)| n);
    }
    for kw in ["episode", "ep"] {
        let mut start = 0usize;
        while let Some(rel) = lower[start..].find(kw) {
            let idx = start + rel;
            let before_ok = idx == 0 || !bytes[idx - 1].is_ascii_alphanumeric();
            let after_idx = idx + kw.len();
            let after_char = lower[after_idx..].chars().next();
            let after_ok = after_char.is_some_and(|c| !c.is_ascii_alphabetic());
            if before_ok && after_ok {
                let rest = lower[after_idx..].trim_start_matches([' ', '.', ':', '-']);
                if let Some((ep, _)) = read_leading_uint(rest) {
                    return (parsed_season, Some(ep));
                }
            }
            start = after_idx;
        }
    }

    // Bare numeric episode label (e.g. "5" or "05")
    if !lower.is_empty() && bytes.iter().all(|b| b.is_ascii_digit() || *b == b' ') {
        if let Ok(ep) = lower.trim().parse::<u32>() {
            return (None, Some(ep));
        }
    }

    (parsed_season, None)
}

pub(super) fn match_provider_episode_id(
    episodes: &[crate::providers::ProviderEpisode],
    target: Option<(Option<u32>, u32)>,
) -> Option<String> {
    match target {
        None => {
            if episodes.len() == 1 {
                Some(episodes[0].id.clone())
            } else {
                None
            }
        }
        Some((Some(season), ep_num)) => episodes
            .iter()
            .find(|e| e.season == season && e.episode == ep_num)
            .map(|e| e.id.clone()),
        Some((None, ep_num)) => {
            let matches: Vec<_> = episodes
                .iter()
                .filter(|e| e.episode == ep_num && e.season <= 1)
                .collect();
            if matches.len() == 1 {
                return Some(matches[0].id.clone());
            }
            let any_matches: Vec<_> = episodes.iter().filter(|e| e.episode == ep_num).collect();
            if any_matches.len() == 1 {
                Some(any_matches[0].id.clone())
            } else {
                None
            }
        }
    }
}

pub(super) fn match_extension_episode_url(
    episodes: &[crate::extensions::models::ExtEpisode],
    target: Option<(Option<u32>, u32)>,
) -> Option<String> {
    if episodes.is_empty() {
        return None;
    }
    match target {
        None => {
            if episodes.len() == 1 {
                return Some(episodes[0].url.clone());
            }
            episodes
                .iter()
                .find(|ep| {
                    let lower = ep.name.to_ascii_lowercase();
                    lower.contains("movie") || lower.contains("full")
                })
                .map(|ep| ep.url.clone())
        }
        Some((Some(season), ep_num)) => {
            let parsed: Vec<_> = episodes
                .iter()
                .map(|ep| (ep, parse_episode_numbers_from_name(&ep.name)))
                .collect();
            if let Some((ep, _)) = parsed
                .iter()
                .find(|(_, (s, e))| *s == Some(season) && *e == Some(ep_num))
            {
                return Some(ep.url.clone());
            }
            let any_has_season = parsed.iter().any(|(_, (s, _))| s.is_some());
            if !any_has_season && season == 1 {
                return parsed
                    .iter()
                    .find(|(_, (_, e))| *e == Some(ep_num))
                    .map(|(ep, _)| ep.url.clone());
            }
            None
        }
        Some((None, ep_num)) => {
            let parsed: Vec<_> = episodes
                .iter()
                .map(|ep| (ep, parse_episode_numbers_from_name(&ep.name)))
                .collect();
            let season_ok: Vec<_> = parsed
                .iter()
                .filter(|(_, (s, e))| *e == Some(ep_num) && s.is_none_or(|sn| sn <= 1))
                .collect();
            if season_ok.len() == 1 {
                return Some(season_ok[0].0.url.clone());
            }
            let any_match: Vec<_> = parsed
                .iter()
                .filter(|(_, (_, e))| *e == Some(ep_num))
                .collect();
            if any_match.len() == 1 {
                Some(any_match[0].0.url.clone())
            } else {
                None
            }
        }
    }
}

pub(super) fn canonicalize_headers_map(
    raw_headers: &HashMap<String, String>,
    referer: Option<&str>,
    user_agent: Option<&str>,
) -> Option<HashMap<String, String>> {
    let mut out = HashMap::new();
    for (k, v) in raw_headers {
        if let Ok((ck, cv)) = canonicalize_playback_header(k, v) {
            out.insert(ck, cv);
        }
    }
    if let Some(r) = referer.filter(|s| !s.trim().is_empty()) {
        if !out.contains_key("Referer") {
            if let Ok((ck, cv)) = canonicalize_playback_header("Referer", r) {
                out.insert(ck, cv);
            }
        }
    }
    if let Some(ua) = user_agent.filter(|s| !s.trim().is_empty()) {
        if !out.contains_key("User-Agent") {
            if let Ok((ck, cv)) = canonicalize_playback_header("User-Agent", ua) {
                out.insert(ck, cv);
            }
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

pub(super) fn map_provider_stream(provider_name: &str, src: ProviderStreamSource) -> Option<StreamSource> {
    let valid_url = validate_http_url(&src.url, "provider.stream.url").ok()?;
    let quality_raw = src.quality.trim();
    let label = if quality_raw.is_empty() {
        provider_name.to_string()
    } else {
        format!("{provider_name} · {quality_raw}")
    };
    let stream_type = infer_stremio_stream_type(&valid_url);
    let quality = infer_stremio_quality(&label, &valid_url, stream_type);
    let headers = canonicalize_headers_map(
        &src.headers,
        src.referer.as_deref(),
        src.user_agent.as_deref(),
    );

    let mut subs: Vec<SubtitleTrack> = Vec::new();
    let mut seen_sub_urls: HashSet<String> = HashSet::new();
    for s in src.subtitles {
        if subs.len() >= MAX_SUBTITLES_PER_SOURCE {
            break;
        }
        let Ok(sub_url) = validate_http_url(&s.url, "provider.sub.url") else {
            continue;
        };
        if !seen_sub_urls.insert(sub_url.clone()) {
            continue;
        }
        let clean_lang = s.lang.trim();
        let sub_label = if clean_lang.is_empty() {
            format!("Subtitle {}", subs.len() + 1)
        } else {
            clean_lang.to_string()
        };
        subs.push(SubtitleTrack {
            label: sub_label,
            lang: (!clean_lang.is_empty()).then(|| clean_lang.to_string()),
            url: sub_url,
        });
    }

    Some(StreamSource {
        label,
        url: valid_url,
        stream_type,
        quality,
        headers,
        subtitles: (!subs.is_empty()).then_some(subs),
    })
}

pub(super) fn map_extension_stream(ext_name: &str, src: ExtVideoSource) -> Option<StreamSource> {
    let valid_url = validate_http_url(&src.url, "ext.stream.url").ok()?;
    let quality_raw = src.quality.trim();
    let label = if quality_raw.is_empty() {
        ext_name.to_string()
    } else {
        format!("{ext_name} · {quality_raw}")
    };
    let stream_type = infer_stremio_stream_type(&valid_url);
    let quality = infer_stremio_quality(&label, &valid_url, stream_type);
    let headers = canonicalize_headers_map(&src.headers, None, None);

    let mut subs: Vec<SubtitleTrack> = Vec::new();
    let mut seen_sub_urls: HashSet<String> = HashSet::new();
    for s in src.subtitles {
        if subs.len() >= MAX_SUBTITLES_PER_SOURCE {
            break;
        }
        let Ok(sub_url) = validate_http_url(&s.url, "ext.sub.url") else {
            continue;
        };
        if !seen_sub_urls.insert(sub_url.clone()) {
            continue;
        }
        let clean_label = s.label.trim();
        let clean_lang = s.lang.trim();
        let sub_label = if !clean_label.is_empty() {
            clean_label.to_string()
        } else if !clean_lang.is_empty() {
            clean_lang.to_string()
        } else {
            format!("Subtitle {}", subs.len() + 1)
        };
        subs.push(SubtitleTrack {
            label: sub_label,
            lang: (!clean_lang.is_empty()).then(|| clean_lang.to_string()),
            url: sub_url,
        });
    }

    Some(StreamSource {
        label,
        url: valid_url,
        stream_type,
        quality,
        headers,
        subtitles: (!subs.is_empty()).then_some(subs),
    })
}

pub(crate) fn is_likely_anime_extension(ext: &ExtInstalledEntry) -> bool {
    if is_likely_anime_nuvio_plugin(ext) || ext.repo_url.to_ascii_lowercase().contains("anime") {
        return true;
    }
    let hay = format!("{} {} {} {}", ext.id, ext.name, ext.base_url, ext.description)
        .to_ascii_lowercase();
    const MANGAYOMI_ANIME_MARKERS: [&str; 7] = [
        "anichi",
        "anidap",
        "anikage",
        "animegg",
        "animeheaven",
        "allwish",
        "1anime",
    ];
    MANGAYOMI_ANIME_MARKERS.iter().any(|m| hay.contains(m))
}

pub(crate) fn should_use_mangayomi_extension_fallback(
    ext: &ExtInstalledEntry,
    category: MediaCategory,
) -> bool {
    if !ext.enabled || ext.is_nuvio() {
        return false;
    }
    match category {
        MediaCategory::Anime => true,
        MediaCategory::Movies | MediaCategory::Series => !is_likely_anime_extension(ext),
        MediaCategory::Live => false,
    }
}

