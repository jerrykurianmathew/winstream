use crate::diagnostics;
use crate::extensions::models::{ExtSearchItem, ExtVideoSource};
use crate::extensions::SharedExtensionManager;
use crate::models::{MediaCategory, StreamSource, SubtitleTrack};
use crate::providers::{ProviderMediaItem, ProviderRegistry, ProviderStreamSource};
use crate::repo::{canonicalize_playback_header, validate_http_url};
use crate::stremio::{infer_stremio_quality, infer_stremio_stream_type};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;
use tokio::task::JoinSet;

const MAX_FALLBACK_PROVIDERS: usize = 4;
const MAX_FALLBACK_EXTENSIONS: usize = 4;
const MAX_SUBTITLES_PER_SOURCE: usize = 15;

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

fn match_provider_episode_id(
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

fn match_extension_episode_url(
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

fn canonicalize_headers_map(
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

fn map_provider_stream(provider_name: &str, src: ProviderStreamSource) -> Option<StreamSource> {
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

fn map_extension_stream(ext_name: &str, src: ExtVideoSource) -> Option<StreamSource> {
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

#[allow(clippy::too_many_arguments)]
pub async fn fallback_resolve_streams(
    providers: &Arc<ProviderRegistry>,
    extensions: &Arc<SharedExtensionManager>,
    exclude_plugin_id: &str,
    title: &str,
    year: Option<i32>,
    category: MediaCategory,
    stremio_video_id: Option<&str>,
    timeout_secs: u64,
) -> Vec<StreamSource> {
    if category == MediaCategory::Live || title.trim().is_empty() {
        return Vec::new();
    }

    let episode_target = if stremio_video_id.is_some() {
        match parse_stremio_episode_target(stremio_video_id) {
            Some(parsed) => Some(parsed),
            None => return Vec::new(),
        }
    } else {
        None
    };

    let active_providers: Vec<_> = providers
        .list_arcs()
        .into_iter()
        .filter(|p| format!("provider:{}", p.id()) != exclude_plugin_id)
        .take(MAX_FALLBACK_PROVIDERS)
        .collect();

    let active_extensions: Vec<_> = extensions
        .list_installed()
        .into_iter()
        .filter(|e| e.enabled && format!("ext:{}", e.id) != exclude_plugin_id)
        .take(MAX_FALLBACK_EXTENSIONS)
        .collect();

    if active_providers.is_empty() && active_extensions.is_empty() {
        return Vec::new();
    }

    let title_owned = title.trim().to_string();
    let per_source_timeout = Duration::from_secs(timeout_secs.clamp(2, 10));
    let mut join: JoinSet<Vec<StreamSource>> = JoinSet::new();

    for provider in active_providers {
        let q = title_owned.clone();
        join.spawn(async move {
            let pname = provider.name().to_string();
            let res = tokio::time::timeout(per_source_timeout, async {
                let items = provider.search(&q).await?;
                let Some(matched) = best_provider_match(&items, &q, year, category) else {
                    return Ok::<Vec<StreamSource>, String>(Vec::new());
                };
                if episode_target.is_none() {
                    if let Ok(raw_streams) = provider.get_streams(&matched.id, None).await {
                        let mapped: Vec<StreamSource> = raw_streams
                            .into_iter()
                            .filter_map(|s| map_provider_stream(&pname, s))
                            .collect();
                        if !mapped.is_empty() {
                            return Ok(mapped);
                        }
                    }
                }
                let details = provider.get_details(&matched.id).await?;
                let Some(ep_id) = match_provider_episode_id(&details.episodes, episode_target)
                else {
                    return Ok(Vec::new());
                };
                let raw_streams = provider.get_streams(&matched.id, Some(&ep_id)).await?;
                Ok(raw_streams
                    .into_iter()
                    .filter_map(|s| map_provider_stream(&pname, s))
                    .collect())
            })
            .await;

            match res {
                Ok(Ok(list)) => {
                    if !list.is_empty() {
                        diagnostics::log_info(
                            "fallback",
                            format!("provider '{}' returned {} stream(s)", provider.name(), list.len()),
                        );
                    }
                    list
                }
                Ok(Err(err)) => {
                    diagnostics::log_warn(
                        "fallback",
                        format!("provider '{}' fallback failed: {err}", provider.name()),
                    );
                    Vec::new()
                }
                Err(_) => {
                    diagnostics::log_warn(
                        "fallback",
                        format!("provider '{}' fallback timed out", provider.name()),
                    );
                    Vec::new()
                }
            }
        });
    }

    for ext in active_extensions {
        let ext_mgr = extensions.clone();
        let q = title_owned.clone();
        join.spawn(async move {
            let ext_id = ext.id.clone();
            let ext_name = ext.name.clone();
            let res = tokio::time::timeout(per_source_timeout, async {
                let page = ext_mgr.search(ext_id.clone(), q.clone(), 1).await?;
                let Some(matched) = best_extension_match(&page.items, &q, year) else {
                    return Ok::<Vec<StreamSource>, String>(Vec::new());
                };
                let detail = ext_mgr.get_detail(ext_id.clone(), matched.url.clone()).await?;
                let Some(ep_url) = match_extension_episode_url(&detail.episodes, episode_target)
                else {
                    return Ok(Vec::new());
                };
                let videos = ext_mgr.get_video_list(ext_id, ep_url).await?;
                Ok(videos
                    .into_iter()
                    .filter_map(|v| map_extension_stream(&ext_name, v))
                    .collect())
            })
            .await;

            match res {
                Ok(Ok(list)) => {
                    if !list.is_empty() {
                        diagnostics::log_info(
                            "fallback",
                            format!("extension '{}' returned {} stream(s)", ext.name, list.len()),
                        );
                    }
                    list
                }
                Ok(Err(err)) => {
                    diagnostics::log_warn(
                        "fallback",
                        format!("extension '{}' fallback failed: {err}", ext.name),
                    );
                    Vec::new()
                }
                Err(_) => {
                    diagnostics::log_warn(
                        "fallback",
                        format!("extension '{}' fallback timed out", ext.name),
                    );
                    Vec::new()
                }
            }
        });
    }

    let mut combined = Vec::new();
    let mut seen_urls = HashSet::new();
    let overall_deadline = Duration::from_secs(timeout_secs.max(2));
    let _ = tokio::time::timeout(overall_deadline, async {
        while let Some(res) = join.join_next().await {
            if let Ok(list) = res {
                for src in list {
                    if seen_urls.insert(src.url.clone()) {
                        combined.push(src);
                    }
                }
            }
        }
    })
    .await;
    join.abort_all();

    combined
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p_item(id: &str, title: &str, media_type: &str, year: Option<i32>) -> ProviderMediaItem {
        ProviderMediaItem {
            id: id.to_string(),
            title: title.to_string(),
            poster: String::new(),
            media_type: media_type.to_string(),
            year,
            genres: Vec::new(),
            section: None,
            language: None,
        }
    }

    #[test]
    fn normalizes_titles_and_preserves_numeric_movie_names() {
        assert_eq!(normalize_match_title("The Polar Express (2004)"), "the polar express");
        assert_eq!(normalize_match_title("The Polar Express [2004]"), "the polar express");
        assert_eq!(normalize_match_title("Dune: Part Two 2024"), "dune part two");
        assert_eq!(normalize_match_title("1917"), "1917");
        assert_eq!(normalize_match_title("2012 (2009)"), "2012");
        assert_eq!(extract_embedded_year("The Polar Express (2004)"), Some(2004));
        assert_eq!(extract_embedded_year("No Year Here"), None);
    }

    #[test]
    fn provider_match_rejects_wrong_year_and_wrong_media_type() {
        let items = vec![
            p_item("old", "Dune", "movie", Some(1984)),
            p_item("series", "Dune", "series", Some(2021)),
            p_item("new", "Dune", "movie", Some(2021)),
        ];
        assert_eq!(
            best_provider_match(&items, "Dune", Some(2021), MediaCategory::Movies)
                .map(|i| i.id.as_str()),
            Some("new")
        );
        assert!(best_provider_match(&items, "Dune", Some(2000), MediaCategory::Movies).is_none());
        assert_eq!(
            best_provider_match(&items, "Dune", Some(2021), MediaCategory::Series)
                .map(|i| i.id.as_str()),
            Some("series")
        );
    }

    #[test]
    fn parses_stremio_episode_ids_and_extension_episode_names() {
        assert_eq!(parse_stremio_episode_target(Some("tt0944947:1:5")), Some((Some(1), 5)));
        assert_eq!(parse_stremio_episode_target(Some("kitsu:12:1080")), Some((None, 1080)));
        assert_eq!(parse_stremio_episode_target(Some("mal:21:4")), Some((None, 4)));
        assert_eq!(parse_stremio_episode_target(Some("tmdb:1399:2:3")), Some((Some(2), 3)));
        assert_eq!(parse_stremio_episode_target(Some("tt0338348")), None);
        assert_eq!(parse_stremio_episode_target(None), None);

        assert_eq!(parse_episode_numbers_from_name("S01E05"), (Some(1), Some(5)));
        assert_eq!(parse_episode_numbers_from_name("2x03 - Pilot"), (Some(2), Some(3)));
        assert_eq!(parse_episode_numbers_from_name("Season 2 Episode 7"), (Some(2), Some(7)));
        assert_eq!(parse_episode_numbers_from_name("Episode 12"), (None, Some(12)));
        assert_eq!(parse_episode_numbers_from_name("Ep. 4"), (None, Some(4)));
        assert_eq!(parse_episode_numbers_from_name("08"), (None, Some(8)));
    }

    #[test]
    fn extension_match_checks_embedded_year_when_present() {
        let items = vec![
            ExtSearchItem {
                name: "The Polar Express (2004)".to_string(),
                url: "https://example.com/polar-2004".to_string(),
                poster_url: String::new(),
            },
            ExtSearchItem {
                name: "The Polar Express (1990)".to_string(),
                url: "https://example.com/polar-1990".to_string(),
                poster_url: String::new(),
            },
        ];
        assert_eq!(
            best_extension_match(&items, "The Polar Express", Some(2004))
                .map(|i| i.url.as_str()),
            Some("https://example.com/polar-2004")
        );
        assert!(best_extension_match(&items, "The Polar Express", Some(2020)).is_none());
    }

    #[test]
    fn map_provider_stream_filters_invalid_urls_and_keeps_safe_headers() {
        let bad = ProviderStreamSource {
            url: "magnet:?xt=urn:btih:123".to_string(),
            quality: "1080p".to_string(),
            referer: None,
            user_agent: None,
            headers: HashMap::new(),
            subtitles: Vec::new(),
        };
        assert!(map_provider_stream("JStream", bad).is_none());

        let mut headers = HashMap::new();
        headers.insert("Origin".to_string(), "https://player.example.com".to_string());
        let good = ProviderStreamSource {
            url: "https://cdn.example.com/polar/master.m3u8".to_string(),
            quality: "1080p".to_string(),
            referer: Some("https://player.example.com/".to_string()),
            user_agent: Some("WinStreamTest/1.0".to_string()),
            headers,
            subtitles: vec![],
        };
        let mapped = map_provider_stream("JStream API", good).expect("valid stream");
        assert_eq!(mapped.label, "JStream API · 1080p");
        let h = mapped.headers.expect("headers preserved");
        assert_eq!(h.get("Referer").map(String::as_str), Some("https://player.example.com/"));
        assert_eq!(h.get("User-Agent").map(String::as_str), Some("WinStreamTest/1.0"));
        assert_eq!(h.get("Origin").map(String::as_str), Some("https://player.example.com"));
    }

    #[test]
    fn matches_provider_and_extension_episodes_without_cross_season_mistakes() {
        let p_eps = vec![
            crate::providers::ProviderEpisode {
                id: "s1e5".to_string(),
                season: 1,
                episode: 5,
                title: "Ep 5".to_string(),
            },
            crate::providers::ProviderEpisode {
                id: "s2e5".to_string(),
                season: 2,
                episode: 5,
                title: "S2 Ep 5".to_string(),
            },
        ];
        assert_eq!(
            match_provider_episode_id(&p_eps, Some((Some(2), 5))).as_deref(),
            Some("s2e5")
        );
        assert_eq!(
            match_provider_episode_id(&p_eps, Some((None, 5))).as_deref(),
            Some("s1e5")
        );
        assert_eq!(match_provider_episode_id(&p_eps, None), None);

        let e_eps = vec![
            crate::extensions::models::ExtEpisode {
                name: "Episode 1".to_string(),
                url: "https://ext.example/ep1".to_string(),
            },
            crate::extensions::models::ExtEpisode {
                name: "Episode 5".to_string(),
                url: "https://ext.example/ep5".to_string(),
            },
        ];
        assert_eq!(
            match_extension_episode_url(&e_eps, Some((Some(1), 5))).as_deref(),
            Some("https://ext.example/ep5")
        );
        assert_eq!(
            match_extension_episode_url(&e_eps, Some((Some(2), 5))),
            None
        );
        assert_eq!(match_extension_episode_url(&e_eps, None), None);

        let movie_eps = vec![crate::extensions::models::ExtEpisode {
            name: "Full Movie".to_string(),
            url: "https://ext.example/movie".to_string(),
        }];
        assert_eq!(
            match_extension_episode_url(&movie_eps, None).as_deref(),
            Some("https://ext.example/movie")
        );
    }

    #[test]
    fn map_extension_stream_validates_url_and_subtitles() {
        let valid = ExtVideoSource {
            url: "https://cdn.example.com/stream.m3u8".to_string(),
            quality: "720p".to_string(),
            headers: HashMap::from([("Referer".to_string(), "https://site.example/".to_string())]),
            subtitles: vec![
                crate::extensions::models::ExtSubtitle {
                    url: "javascript:alert(1)".to_string(),
                    label: "Bad".to_string(),
                    lang: "en".to_string(),
                },
                crate::extensions::models::ExtSubtitle {
                    url: "https://cdn.example.com/en.vtt".to_string(),
                    label: "English".to_string(),
                    lang: "en".to_string(),
                },
            ],
        };
        let mapped = map_extension_stream("AnimeExt", valid).expect("valid ext stream");
        assert_eq!(mapped.label, "AnimeExt · 720p");
        assert_eq!(mapped.subtitles.as_ref().map(Vec::len), Some(1));
        assert_eq!(
            mapped.subtitles.as_ref().unwrap()[0].url,
            "https://cdn.example.com/en.vtt"
        );
    }
}
