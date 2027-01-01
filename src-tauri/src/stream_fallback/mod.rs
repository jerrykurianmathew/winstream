use crate::diagnostics;
use crate::extensions::manager::NuvioPluginHealth;
use crate::extensions::models::{
    ExtInstalledEntry, ExtSearchItem, ExtVideoSource, NuvioPluginTestResult,
};
use crate::extensions::SharedExtensionManager;
use crate::models::{MediaCategory, StreamSource, SubtitleTrack};
use crate::providers::{ProviderMediaItem, ProviderRegistry, ProviderStreamSource};
use crate::repo::{canonicalize_playback_header, validate_http_url};
use crate::stremio::{infer_stremio_quality, infer_stremio_stream_type};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::task::JoinSet;

const MAX_FALLBACK_PROVIDERS: usize = 4;
const MAX_FALLBACK_EXTENSIONS: usize = 4;
const NUVIO_WAVE_CONCURRENCY: usize = 8;
const MAX_NUVIO_WAVES: usize = 8;
const NUVIO_WAVE_TIMEOUT_SECS: u64 = 14;
const NUVIO_TEST_TIMEOUT_SECS: u64 = 20;

mod matching;
mod probe;
pub use matching::*;
pub(crate) use probe::*;
use probe::{probe_wave_host_verdicts, strip_referer_header, MAX_SUBTITLES_PER_SOURCE};

pub(crate) fn nuvio_supports_media_type(supported_types: &[String], media_type: &str) -> bool {
    if supported_types.is_empty() {
        return true;
    }
    supported_types.iter().any(|raw| {
        let t = raw.trim().to_ascii_lowercase();
        match media_type {
            "movie" => matches!(t.as_str(), "movie" | "movies" | "film"),
            "tv" => matches!(t.as_str(), "tv" | "series" | "show" | "anime"),
            _ => t == media_type,
        }
    })
}

pub(crate) fn is_likely_anime_nuvio_plugin(ext: &ExtInstalledEntry) -> bool {
    let has_anime_type = ext
        .supported_types
        .iter()
        .any(|t| t.trim().eq_ignore_ascii_case("anime"));
    let has_general_type = ext.supported_types.iter().any(|t| {
        matches!(
            t.trim().to_ascii_lowercase().as_str(),
            "movie" | "movies" | "tv" | "series"
        )
    });
    if has_anime_type && !has_general_type {
        return true;
    }

    let hay = format!("{} {} {}", ext.id, ext.name, ext.description).to_ascii_lowercase();
    const ANIME_MARKERS: [&str; 13] = [
        "anime",
        "anidb",
        "anikoto",
        "anizone",
        "anineko",
        "animetsu",
        "hianime",
        "gogoanime",
        "kaido",
        "tokyoinsider",
        "donghua",
        "hanime",
        "allwish",
    ];
    if ANIME_MARKERS.iter().any(|m| hay.contains(m)) {
        return true;
    }
    hay.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|tok| matches!(tok, "anilist" | "kitsu" | "mal"))
}

pub(crate) fn is_non_preferred_foreign_nuvio_plugin(
    ext: &ExtInstalledEntry,
    preferred_audio_lang: &str,
) -> bool {
    let pref = {
        let p = preferred_audio_lang.trim().to_ascii_lowercase();
        if p.is_empty() {
            "en".to_string()
        } else {
            p
        }
    };
    let pref_base = pref.split('-').next().unwrap_or(&pref);

    let name_desc = format!("{} {}", ext.name, ext.description).to_ascii_lowercase();
    let lang_tokens: Vec<String> = ext
        .lang
        .to_ascii_lowercase()
        .split(['/', ',', ' ', '|'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect();

    if lang_tokens.iter().any(|t| t == "all" || t == "multi") {
        return false;
    }

    // If user explicitly prefers this plugin's language, never demote it
    let matches_pref = |code: &str| -> bool {
        if code == pref_base {
            return true;
        }
        matches!(
            (pref_base, code),
            ("fr", "fra" | "fre")
                | ("de", "deu" | "ger")
                | ("es", "spa")
                | ("pt", "por" | "pob")
                | ("tr", "tur")
                | ("ar", "ara")
                | ("fa", "pe" | "per" | "fas")
                | ("hi", "hin")
                | ("ta", "tam")
                | ("te", "tel")
                | ("ml", "mal")
        )
    };
    if lang_tokens.iter().any(|t| matches_pref(t) && t != "en") {
        return false;
    }

    const FOREIGN_CODES: &[&str] = &[
        "fr", "fra", "fre", "de", "deu", "ger", "tr", "tur", "pt", "por", "pob", "es", "spa",
        "ar", "ara", "it", "ita", "ru", "rus", "pe", "fa", "per", "fas", "pl", "pol", "nl", "nld",
        "id", "ind", "vi", "vie", "th", "tha",
    ];
    if lang_tokens
        .iter()
        .any(|t| FOREIGN_CODES.contains(&t.as_str()) && !matches_pref(t))
    {
        return true;
    }

    const FOREIGN_MARKERS: &[(&str, &str)] = &[
        ("biavox", "fr"),
        ("movix", "fr"),
        ("purstream", "fr"),
        ("nakios", "fr"),
        ("vostfr", "fr"),
        ("french", "fr"),
        ("hdfilme", "de"),
        ("german", "de"),
        ("filmmodu", "tr"),
        ("turkish", "tr"),
        ("persian", "fa"),
        ("faselhd", "ar"),
        ("mycima", "ar"),
        ("arabic", "ar"),
        ("redeflix", "pt"),
        ("fshd", "pt"),
        ("peachify", "pt"),
        ("portuguese", "pt"),
        ("embed69", "es"),
        ("spanish", "es"),
        ("italian", "it"),
    ];
    for (marker, lang_code) in FOREIGN_MARKERS {
        if !matches_pref(lang_code) && name_desc.contains(marker) {
            return true;
        }
    }
    !matches_pref("fr")
        && name_desc
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|tok| tok == "vf")
}

pub(crate) fn rank_nuvio_candidates(
    installed: Vec<ExtInstalledEntry>,
    category: MediaCategory,
    media_type: &str,
    health: &HashMap<String, NuvioPluginHealth>,
    preferred_audio_lang: &str,
) -> Vec<ExtInstalledEntry> {
    let matching: Vec<ExtInstalledEntry> = installed
        .into_iter()
        .filter(|e| e.enabled && e.is_nuvio() && nuvio_supports_media_type(&e.supported_types, media_type))
        .collect();

    let mut pool = match category {
        MediaCategory::Movies | MediaCategory::Series => {
            let (anime_only, non_anime): (Vec<_>, Vec<_>) = matching
                .into_iter()
                .partition(is_likely_anime_nuvio_plugin);
            if non_anime.is_empty() {
                anime_only
            } else {
                non_anime
            }
        }
        MediaCategory::Anime => matching,
        MediaCategory::Live => return Vec::new(),
    };

    pool.sort_by(|a, b| {
        if category == MediaCategory::Anime {
            let a_anime = is_likely_anime_nuvio_plugin(a);
            let b_anime = is_likely_anime_nuvio_plugin(b);
            if a_anime != b_anime {
                return b_anime.cmp(&a_anime);
            }
        }
        let ha = health.get(&a.id).cloned().unwrap_or_default();
        let hb = health.get(&b.id).cloned().unwrap_or_default();
        let tier_of = |h: &NuvioPluginHealth| -> u8 {
            if h.successes > 0 && h.consecutive_failures == 0 {
                0
            } else if (h.consecutive_failures == 0 && h.attempts < 3)
                || (h.consecutive_failures == 1 && h.last_status.as_deref() == Some("timeout"))
            {
                1
            } else if (h.consecutive_failures == 0 && h.attempts >= 3)
                || (h.consecutive_failures == 1 && h.last_status.as_deref() != Some("timeout"))
            {
                2
            } else {
                3
            }
        };
        let a_tier = tier_of(&ha);
        let b_tier = tier_of(&hb);
        let a_foreign = is_non_preferred_foreign_nuvio_plugin(a, preferred_audio_lang);
        let b_foreign = is_non_preferred_foreign_nuvio_plugin(b, preferred_audio_lang);
        a_tier
            .cmp(&b_tier)
            .then_with(|| a_foreign.cmp(&b_foreign))
            .then_with(|| match a_tier {
                0 => hb
                    .successes
                    .cmp(&ha.successes)
                    .then_with(|| ha.attempts.cmp(&hb.attempts)),
                1 | 2 => ha.attempts.cmp(&hb.attempts),
                _ => ha
                    .consecutive_failures
                    .cmp(&hb.consecutive_failures)
                    .then_with(|| ha.attempts.cmp(&hb.attempts)),
            })
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });

    pool
}

pub(crate) fn append_dedup_sources(target: &mut Vec<StreamSource>, incoming: Vec<StreamSource>) {
    let mut seen: HashSet<String> = target.iter().map(|s| s.url.clone()).collect();
    for src in incoming {
        if seen.insert(src.url.clone()) {
            target.push(src);
        }
    }
}

type NuvioWaveResult = (
    String,
    String,
    Vec<StreamSource>,
    Option<&'static str>,
    usize,
    crate::extensions::runtime::ExtHttpTelemetry,
);

type NuvioTestWaveResult = (
    ExtInstalledEntry,
    NuvioTestFixture,
    Vec<StreamSource>,
    Option<String>,
    usize,
    crate::extensions::runtime::ExtHttpTelemetry,
    u64,
);

struct NuvioTestFixture {
    tmdb_id: u64,
    imdb_id: &'static str,
    title: &'static str,
    year: i32,
    media_type: &'static str,
    season: Option<u32>,
    episode: Option<u32>,
    is_movie: bool,
}

fn select_nuvio_test_fixture(ext: &ExtInstalledEntry) -> NuvioTestFixture {
    if is_likely_anime_nuvio_plugin(ext) {
        return NuvioTestFixture {
            tmdb_id: 85937,
            imdb_id: "tt9335498",
            title: "Demon Slayer",
            year: 2019,
            media_type: "tv",
            season: Some(1),
            episode: Some(1),
            is_movie: false,
        };
    }
    if !nuvio_supports_media_type(&ext.supported_types, "movie")
        && nuvio_supports_media_type(&ext.supported_types, "tv")
    {
        return NuvioTestFixture {
            tmdb_id: 1396,
            imdb_id: "tt0903747",
            title: "Breaking Bad",
            year: 2008,
            media_type: "tv",
            season: Some(1),
            episode: Some(1),
            is_movie: false,
        };
    }
    NuvioTestFixture {
        tmdb_id: 27205,
        imdb_id: "tt1375666",
        title: "Inception",
        year: 2010,
        media_type: "movie",
        season: None,
        episode: None,
        is_movie: true,
    }
}

pub(crate) fn classify_empty_nuvio_outcome(
    non_http_count: usize,
    telemetry: crate::extensions::runtime::ExtHttpTelemetry,
) -> (&'static str, bool, String) {
    if non_http_count > 0 {
        (
            "blocked",
            true,
            format!("P2P/magnet links only ({non_http_count} skipped)"),
        )
    } else if telemetry.upstream_2xx == 0 && telemetry.upstream_hard_fail > 0 {
        let msg = telemetry
            .last_fail_code
            .map(|c| format!("Upstream blocked (HTTP {c})"))
            .unwrap_or_else(|| "Upstream host unreachable or blocked".to_string());
        ("blocked", true, msg)
    } else {
        ("empty", false, "No streams returned".to_string())
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn resolve_nuvio_streams(
    db: &crate::storage::Database,
    secrets: &Arc<dyn crate::secrets::SecretStore>,
    extensions: &Arc<SharedExtensionManager>,
    existing_tmdb_id: Option<u64>,
    imdb_id: Option<&str>,
    item_id: &str,
    title: &str,
    year: Option<i32>,
    category: MediaCategory,
    stremio_video_id: Option<&str>,
    timeout_secs: u64,
    excluded_hosts: &HashSet<String>,
) -> Vec<StreamSource> {
    if category == MediaCategory::Live || !extensions.has_enabled_nuvio() {
        return Vec::new();
    }

    let (media_type, season, episode) = match category {
        MediaCategory::Movies => ("movie", None, None),
        MediaCategory::Series | MediaCategory::Anime => {
            match parse_stremio_episode_target(stremio_video_id) {
                Some((s_opt, ep)) => ("tv", Some(s_opt.unwrap_or(1)), Some(ep)),
                None => return Vec::new(),
            }
        }
        MediaCategory::Live => return Vec::new(),
    };

    let preferred_audio_lang = db
        .get_settings()
        .map(|s| s.preferred_audio_lang)
        .unwrap_or_else(|_| "en".to_string());
    let health = extensions.get_nuvio_health_snapshot();
    let candidates: Vec<_> = rank_nuvio_candidates(
        extensions.list_installed(),
        category,
        media_type,
        &health,
        &preferred_audio_lang,
    )
    .into_iter()
    .take(NUVIO_WAVE_CONCURRENCY * MAX_NUVIO_WAVES)
    .collect();

    if candidates.is_empty() {
        return Vec::new();
    }

    let tmdb_id = crate::enrichment::resolve_tmdb_id(
        db,
        Some(secrets),
        existing_tmdb_id,
        imdb_id,
        item_id,
        title,
        year,
        category,
    )
    .await;
    let tmdb_arg = tmdb_id
        .map(|id| id.to_string())
        .unwrap_or_else(|| title.trim().to_string());
    if tmdb_arg.is_empty() {
        return Vec::new();
    }

    let deadline = Instant::now() + Duration::from_secs(timeout_secs.max(6));
    let mut verified_ranked: Vec<(u64, StreamSource)> = Vec::new();
    let mut uncertain_sources = Vec::new();
    let mut verified_hosts: HashSet<String> = HashSet::new();

    for wave in candidates.chunks(NUVIO_WAVE_CONCURRENCY) {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining < Duration::from_secs(2) {
            break;
        }
        let wave_timeout = remaining.min(Duration::from_secs(NUVIO_WAVE_TIMEOUT_SECS));
        let mut join: JoinSet<NuvioWaveResult> = JoinSet::new();

        for ext in wave.iter().cloned() {
            let ext_mgr = extensions.clone();
            let tmdb_val = tmdb_arg.clone();
            let mtype = media_type.to_string();
            join.spawn(async move {
                let ext_id = ext.id.clone();
                let ext_name = ext.name.clone();
                let res = tokio::time::timeout(
                    wave_timeout,
                    ext_mgr.get_nuvio_streams_detailed(
                        ext_id.clone(),
                        tmdb_val,
                        mtype,
                        season,
                        episode,
                    ),
                )
                .await;
                match res {
                    Ok(Ok(outcome)) => {
                        let mapped: Vec<StreamSource> = outcome
                            .streams
                            .into_iter()
                            .filter_map(|v| map_extension_stream(&ext_name, v))
                            .collect();
                        if !mapped.is_empty() {
                            diagnostics::log_info(
                                "nuvio",
                                format!("plugin '{}' returned {} stream(s)", ext_name, mapped.len()),
                            );
                        }
                        (
                            ext_id,
                            ext_name,
                            mapped,
                            None,
                            outcome.non_http_count,
                            outcome.telemetry,
                        )
                    }
                    Ok(Err(err)) => {
                        diagnostics::log_warn(
                            "nuvio",
                            format!("plugin '{}' failed: {err}", ext_name),
                        );
                        (
                            ext_id,
                            ext_name,
                            Vec::new(),
                            Some("error"),
                            0,
                            crate::extensions::runtime::ExtHttpTelemetry::default(),
                        )
                    }
                    Err(_) => {
                        diagnostics::log_warn(
                            "nuvio",
                            format!("plugin '{}' timed out", ext_name),
                        );
                        (
                            ext_id,
                            ext_name,
                            Vec::new(),
                            Some("timeout"),
                            0,
                            crate::extensions::runtime::ExtHttpTelemetry::default(),
                        )
                    }
                }
            });
        }

        let mut wave_results = Vec::new();
        let _ = tokio::time::timeout(wave_timeout + Duration::from_millis(500), async {
            while let Some(res) = join.join_next().await {
                if let Ok(item) = res {
                    wave_results.push(item);
                }
            }
        })
        .await;
        join.abort_all();

        // Filter out wrong-movie/wrong-year streams BEFORE probing hosts
        let mut filtered_wave = Vec::with_capacity(wave_results.len());
        for (ext_id, ext_name, list, fail_kind, non_http_count, telemetry) in wave_results {
            let mut matched = Vec::with_capacity(list.len());
            let mut mismatch_count = 0usize;
            for src in list {
                match stream_matches_requested_media(
                    &src,
                    tmdb_id,
                    imdb_id,
                    title,
                    year,
                    category == MediaCategory::Movies,
                ) {
                    Ok(()) => matched.push(src),
                    Err(reason) => {
                        mismatch_count += 1;
                        diagnostics::log_warn(
                            "nuvio",
                            format!(
                                "dropped mismatched stream from '{}': {}",
                                ext_name, reason
                            ),
                        );
                    }
                }
            }
            filtered_wave.push((
                ext_id,
                ext_name,
                matched,
                fail_kind,
                mismatch_count,
                non_http_count,
                telemetry,
            ));
        }

        let all_wave_sources: Vec<StreamSource> = filtered_wave
            .iter()
            .flat_map(|(_, _, list, _, _, _, _)| list.iter().cloned())
            .collect();
        let host_outcomes =
            probe_wave_host_verdicts(&all_wave_sources, extensions, excluded_hosts, false).await;

        for (ext_id, _ext_name, list, fail_kind, mismatch_count, non_http_count, telemetry) in
            filtered_wave
        {
            let mut playable = Vec::new();
            let mut uncertain = Vec::new();
            let mut blocked_count = 0usize;

            for mut src in list {
                let probe_info = stream_probe_target_key(&src.url, src.headers.as_ref());
                let outcome = probe_info
                    .as_ref()
                    .and_then(|(_, _, target_key)| host_outcomes.get(target_key).copied())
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
                    StreamProbeVerdict::Playable => {
                        if let Some((host, _, _)) = probe_info {
                            verified_hosts.insert(host);
                        }
                        playable.push((outcome.latency_ms, src));
                    }
                    StreamProbeVerdict::Uncertain => uncertain.push(src),
                    StreamProbeVerdict::Blocked => blocked_count += 1,
                }
            }

            if !playable.is_empty() {
                extensions.record_nuvio_outcome_with_status(
                    &ext_id,
                    playable.len(),
                    false,
                    Some("working"),
                );
            } else if !uncertain.is_empty() {
                extensions.record_nuvio_outcome_with_status(&ext_id, 0, false, Some("empty"));
            } else if let Some(fk) = fail_kind {
                extensions.record_nuvio_outcome_with_status(&ext_id, 0, true, Some(fk));
            } else if blocked_count > 0 {
                extensions.record_nuvio_outcome_with_status(&ext_id, 0, true, Some("blocked"));
            } else if mismatch_count > 0 {
                extensions.record_nuvio_outcome_with_status(&ext_id, 0, true, Some("mismatch"));
            } else {
                let (status, failed, _detail) =
                    classify_empty_nuvio_outcome(non_http_count, telemetry);
                extensions.record_nuvio_outcome_with_status(&ext_id, 0, failed, Some(status));
            }

            verified_ranked.extend(playable);
            append_dedup_sources(&mut uncertain_sources, uncertain);
        }

        if verified_hosts.len() >= 2
            || (!verified_ranked.is_empty()
                && deadline.saturating_duration_since(Instant::now()) < Duration::from_secs(6))
        {
            break;
        }
    }

    fn stream_quality_rank(src: &StreamSource) -> u32 {
        let hay = format!("{} {}", src.label, src.quality.as_str()).to_ascii_lowercase();
        if hay.contains("2160") || hay.contains("4k") || hay.contains("uhd") {
            2160
        } else if hay.contains("1440") || hay.contains("2k") || hay.contains("qhd") {
            1440
        } else if hay.contains("1080") || hay.contains("fhd") {
            1080
        } else if hay.contains("720") || hay.contains("hd") {
            720
        } else if hay.contains("480") {
            480
        } else if hay.contains("360") {
            360
        } else {
            500
        }
    }

    verified_ranked.sort_by(|(lat_a, src_a), (lat_b, src_b)| {
        let slow_a = if *lat_a <= 2500 { 0u8 } else { 1u8 };
        let slow_b = if *lat_b <= 2500 { 0u8 } else { 1u8 };
        slow_a
            .cmp(&slow_b)
            .then_with(|| stream_quality_rank(src_b).cmp(&stream_quality_rank(src_a)))
            .then_with(|| lat_a.cmp(lat_b))
    });
    let mut verified_sources = Vec::new();
    let sorted_playable: Vec<StreamSource> = verified_ranked.into_iter().map(|(_, s)| s).collect();
    append_dedup_sources(&mut verified_sources, sorted_playable);
    append_dedup_sources(&mut verified_sources, uncertain_sources);
    verified_sources
}

pub async fn test_nuvio_plugins(
    extensions: &Arc<SharedExtensionManager>,
    extension_ids: Option<Vec<String>>,
) -> Vec<NuvioPluginTestResult> {
    let filter_set: Option<HashSet<String>> = extension_ids
        .map(|ids| ids.into_iter().filter(|s| !s.trim().is_empty()).collect());

    let targets: Vec<ExtInstalledEntry> = extensions
        .list_installed()
        .into_iter()
        .filter(|e| {
            if !e.is_nuvio() {
                return false;
            }
            if let Some(ref wanted) = filter_set {
                wanted.contains(&e.id)
            } else {
                e.enabled && !e.is_nsfw
            }
        })
        .collect();

    if targets.is_empty() {
        return Vec::new();
    }

    let empty_excluded = HashSet::new();
    let mut results = Vec::with_capacity(targets.len());

    for wave in targets.chunks(NUVIO_WAVE_CONCURRENCY) {
        let mut join: JoinSet<NuvioTestWaveResult> = JoinSet::new();
        for ext in wave.iter().cloned() {
            let ext_mgr = extensions.clone();
            let fixture = select_nuvio_test_fixture(&ext);
            join.spawn(async move {
                let started = Instant::now();
                let res = tokio::time::timeout(
                    Duration::from_secs(NUVIO_TEST_TIMEOUT_SECS),
                    ext_mgr.get_nuvio_streams_detailed(
                        ext.id.clone(),
                        fixture.tmdb_id.to_string(),
                        fixture.media_type.to_string(),
                        fixture.season,
                        fixture.episode,
                    ),
                )
                .await;
                let elapsed = started.elapsed().as_millis() as u64;
                match res {
                    Ok(Ok(outcome)) => {
                        let mapped = outcome
                            .streams
                            .into_iter()
                            .filter_map(|v| map_extension_stream(&ext.name, v))
                            .collect();
                        (
                            ext,
                            fixture,
                            mapped,
                            None,
                            outcome.non_http_count,
                            outcome.telemetry,
                            elapsed,
                        )
                    }
                    Ok(Err(err)) => (
                        ext,
                        fixture,
                        Vec::new(),
                        Some(format!("error:{err}")),
                        0,
                        crate::extensions::runtime::ExtHttpTelemetry::default(),
                        elapsed,
                    ),
                    Err(_) => (
                        ext,
                        fixture,
                        Vec::new(),
                        Some("timeout".to_string()),
                        0,
                        crate::extensions::runtime::ExtHttpTelemetry::default(),
                        elapsed,
                    ),
                }
            });
        }

        let mut wave_raw = Vec::new();
        while let Some(res) = join.join_next().await {
            if let Ok(item) = res {
                wave_raw.push(item);
            }
        }

        let all_wave_sources: Vec<StreamSource> = wave_raw
            .iter()
            .flat_map(|(_, _, list, _, _, _, _)| list.iter().cloned())
            .collect();
        let outcomes =
            probe_wave_host_verdicts(&all_wave_sources, extensions, &empty_excluded, true).await;

        for (ext, fixture, list, err_opt, non_http_count, telemetry, elapsed) in wave_raw {
            let mut playable_count = 0usize;
            let mut blocked_count = 0usize;
            let mut uncertain_count = 0usize;
            let mut mismatch_count = 0usize;
            let mut first_status_code: Option<u16> = None;

            for src in &list {
                if stream_matches_requested_media(
                    src,
                    Some(fixture.tmdb_id),
                    Some(fixture.imdb_id),
                    fixture.title,
                    Some(fixture.year),
                    fixture.is_movie,
                )
                .is_err()
                {
                    mismatch_count += 1;
                    continue;
                }
                if let Some((_, _, target_key)) =
                    stream_probe_target_key(&src.url, src.headers.as_ref())
                {
                    if let Some(outcome) = outcomes.get(&target_key) {
                        match outcome.verdict {
                            StreamProbeVerdict::Playable => playable_count += 1,
                            StreamProbeVerdict::Blocked => {
                                blocked_count += 1;
                                if first_status_code.is_none() {
                                    first_status_code = outcome.status_code;
                                }
                            }
                            StreamProbeVerdict::Uncertain => {
                                uncertain_count += 1;
                            }
                        }
                    }
                }
            }

            let (status, failed, detail) = if playable_count > 0 {
                (
                    "working",
                    false,
                    format!("{playable_count} playable stream(s)"),
                )
            } else if let Some(err_str) = err_opt {
                if err_str == "timeout" {
                    (
                        "timeout",
                        true,
                        format!("Timed out after {NUVIO_TEST_TIMEOUT_SECS}s"),
                    )
                } else {
                    let msg = err_str.strip_prefix("error:").unwrap_or(&err_str);
                    (
                        "error",
                        true,
                        msg.chars().take(80).collect::<String>(),
                    )
                }
            } else if blocked_count > 0 {
                (
                    "blocked",
                    true,
                    first_status_code
                        .map(|c| format!("{blocked_count} blocked (HTTP {c})"))
                        .unwrap_or_else(|| format!("{blocked_count} blocked")),
                )
            } else if mismatch_count > 0 {
                (
                    "mismatch",
                    true,
                    format!("{mismatch_count} wrong-title stream(s)"),
                )
            } else if uncertain_count > 0 {
                (
                    "timeout",
                    true,
                    format!("{uncertain_count} stream(s) timed out during probe"),
                )
            } else {
                classify_empty_nuvio_outcome(non_http_count, telemetry)
            };

            extensions.record_nuvio_outcome_with_status(
                &ext.id,
                playable_count,
                failed,
                Some(status),
            );
            results.push(NuvioPluginTestResult {
                id: ext.id,
                name: ext.name,
                status: status.to_string(),
                playable_count,
                blocked_count,
                latency_ms: elapsed,
                detail,
            });
        }
    }

    results.sort_by(|a, b| {
        let rank = |s: &str| match s {
            "working" => 0u8,
            "empty" => 1u8,
            "mismatch" => 2u8,
            "blocked" => 3u8,
            "timeout" => 4u8,
            _ => 5u8,
        };
        rank(&a.status)
            .cmp(&rank(&b.status))
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });
    results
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
        .filter(|e| {
            should_use_mangayomi_extension_fallback(e, category)
                && format!("ext:{}", e.id) != exclude_plugin_id
        })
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

    #[test]
    fn nuvio_filters_supported_types_and_dedups_sources() {
        assert!(nuvio_supports_media_type(&[], "movie"));
        assert!(nuvio_supports_media_type(&["movie".to_string()], "movie"));
        assert!(!nuvio_supports_media_type(&["movie".to_string()], "tv"));
        assert!(nuvio_supports_media_type(&["series".to_string()], "tv"));
        assert!(nuvio_supports_media_type(&["anime".to_string()], "tv"));

        let s1 = StreamSource {
            label: "A".to_string(),
            url: "https://cdn.example.com/1.m3u8".to_string(),
            stream_type: crate::models::StreamType::Hls,
            quality: crate::models::QualityBadge::Fhd1080p,
            headers: None,
            subtitles: None,
        };
        let s1_dup = s1.clone();
        let s2 = StreamSource {
            label: "B".to_string(),
            url: "https://cdn.example.com/2.mp4".to_string(),
            stream_type: crate::models::StreamType::Mp4,
            quality: crate::models::QualityBadge::Hd720p,
            headers: None,
            subtitles: None,
        };
        let mut target = vec![s1];
        append_dedup_sources(&mut target, vec![s1_dup, s2]);
        assert_eq!(target.len(), 2);
        assert_eq!(target[1].label, "B");
    }

    fn nuvio_entry(id: &str, name: &str, desc: &str, types: &[&str]) -> ExtInstalledEntry {
        ExtInstalledEntry {
            id: id.to_string(),
            name: name.to_string(),
            version: "1.0.0".to_string(),
            lang: "en".to_string(),
            icon_url: String::new(),
            source_code_url: "https://example.com/p.js".to_string(),
            base_url: String::new(),
            is_nsfw: false,
            has_cloudflare: false,
            repo_url: "https://example.com/manifest.json".to_string(),
            installed_at: 0,
            enabled: true,
            sha256: None,
            has_backup: false,
            kind: "nuvio".to_string(),
            description: desc.to_string(),
            supported_types: types.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn ranks_nuvio_candidates_by_category_and_health() {
        let installed = vec![
            nuvio_entry("nuvio-allanime", "AllAnime", "Anime streaming", &["movie", "tv"]),
            nuvio_entry("nuvio-anidb", "AniDB", "MAL tracker anime", &["movie", "tv"]),
            nuvio_entry("nuvio-vixsrc", "Vixsrc", "Movies and TV", &["movie", "tv"]),
            nuvio_entry("nuvio-4khdhub", "4KHDHub", "4K HD movies", &["movie", "tv"]),
            nuvio_entry("nuvio-airflix", "Airflix", "Fast streaming", &["movie", "tv"]),
            nuvio_entry("nuvio-moviesdrive", "MoviesDrive", "Movies", &["movie", "tv"]),
        ];

        assert!(is_likely_anime_nuvio_plugin(&installed[0]));
        assert!(is_likely_anime_nuvio_plugin(&installed[1]));
        assert!(!is_likely_anime_nuvio_plugin(&installed[2]));

        let mut health = HashMap::new();
        health.insert(
            "nuvio-vixsrc".to_string(),
            NuvioPluginHealth {
                successes: 2,
                consecutive_failures: 0,
                attempts: 2,
                last_status: Some("working".to_string()),
                updated_at: 0,
            },
        );
        health.insert(
            "nuvio-4khdhub".to_string(),
            NuvioPluginHealth {
                successes: 0,
                consecutive_failures: 1,
                attempts: 1,
                last_status: Some("blocked".to_string()),
                updated_at: 0,
            },
        );
        health.insert(
            "nuvio-airflix".to_string(),
            NuvioPluginHealth {
                successes: 0,
                consecutive_failures: 0,
                attempts: 1,
                last_status: Some("empty".to_string()),
                updated_at: 0,
            },
        );

        let movie_ranked =
            rank_nuvio_candidates(installed.clone(), MediaCategory::Movies, "movie", &health, "en");
        let movie_ids: Vec<&str> = movie_ranked.iter().map(|e| e.id.as_str()).collect();
        // Anime-only plugins excluded for Movies; Vixsrc (proven) first, MoviesDrive (untried) before Airflix (tried 0 streams), 4KHDHub (failing) last
        assert_eq!(
            movie_ids,
            vec!["nuvio-vixsrc", "nuvio-moviesdrive", "nuvio-airflix", "nuvio-4khdhub"]
        );

        let anime_ranked =
            rank_nuvio_candidates(installed, MediaCategory::Anime, "tv", &HashMap::new(), "en");
        assert!(is_likely_anime_nuvio_plugin(&anime_ranked[0]));
        assert!(is_likely_anime_nuvio_plugin(&anime_ranked[1]));
    }

    #[test]
    fn classifies_stream_probe_responses_accurately() {
        assert_eq!(
            classify_probe_response(200, Some("video/mp4")),
            StreamProbeVerdict::Playable
        );
        assert_eq!(
            classify_probe_response(206, Some("video/x-matroska")),
            StreamProbeVerdict::Playable
        );
        assert_eq!(
            classify_probe_response(200, Some("application/vnd.apple.mpegurl")),
            StreamProbeVerdict::Playable
        );
        assert_eq!(
            classify_probe_response(200, Some("text/html; charset=UTF-8")),
            StreamProbeVerdict::Blocked
        );
        assert_eq!(
            classify_probe_response(200, Some("application/xhtml+xml")),
            StreamProbeVerdict::Blocked
        );
        for code in [401, 403, 404, 410, 429, 451, 500, 502, 503] {
            assert_eq!(
                classify_probe_response(code, Some("video/mp4")),
                StreamProbeVerdict::Blocked,
                "expected Blocked for HTTP {code}"
            );
        }
        assert_eq!(
            classify_probe_response(405, Some("text/plain")),
            StreamProbeVerdict::Uncertain
        );
        assert_eq!(
            classify_probe_response(416, None),
            StreamProbeVerdict::Uncertain
        );
    }

    #[test]
    fn classifies_probe_payload_html_json_and_hls_headers() {
        assert_eq!(
            classify_probe_payload(200, Some("text/plain"), false, b"<!DOCTYPE html><html>"),
            StreamProbeVerdict::Blocked
        );
        assert_eq!(
            classify_probe_payload(200, Some("application/octet-stream"), false, b"{\"error\":\"expired\"}"),
            StreamProbeVerdict::Blocked
        );
        assert_eq!(
            classify_probe_payload(200, Some("text/plain"), true, b"not a playlist at all"),
            StreamProbeVerdict::Blocked
        );
        assert_eq!(
            classify_probe_payload(200, Some("application/vnd.apple.mpegurl"), true, b"#EXTM3U\n#EXT-X-VERSION:3\n"),
            StreamProbeVerdict::Playable
        );
        assert_eq!(
            classify_probe_payload(206, Some("video/x-matroska"), false, &[0x1a, 0x45, 0xdf, 0xa3]),
            StreamProbeVerdict::Playable
        );
    }

    #[test]
    fn rejects_wrong_movie_tmdb_imdb_and_year_mismatches() {
        let make_src = |label: &str, url: &str| StreamSource {
            label: label.to_string(),
            url: url.to_string(),
            stream_type: crate::models::StreamType::Hls,
            quality: crate::models::QualityBadge::Fhd1080p,
            headers: None,
            subtitles: None,
        };

        // Real Premalu (1149791) vs Culpa Mia (1010581) bug case
        assert!(stream_matches_requested_media(
            &make_src("BiaVox · 1080p", "https://free.finepulfe.xyz/movies/1010581-olgo6/master.m3u8"),
            Some(1149791),
            Some("tt28288786"),
            "Premalu",
            Some(2024),
            true,
        )
        .is_err());

        // Real Dune (438631) vs Dune 1984 (841) 3-digit TMDB path mismatch
        assert!(stream_matches_requested_media(
            &make_src("Server · 1080p", "https://free.finepulfe.xyz/movies/841-jnx5k/master.m3u8"),
            Some(438631),
            Some("tt1160419"),
            "Dune",
            Some(2021),
            true,
        )
        .is_err());

        // Real Aavesham movie vs TV episode /tv/48866-lezrn/S01/E12/ mismatch
        assert!(stream_matches_requested_media(
            &make_src("Server · 720p", "https://free.finepulfe.xyz/tv/48866-lezrn/S01/E12/master.m3u8"),
            Some(1084812),
            Some("tt26660021"),
            "Aavesham",
            Some(2024),
            true,
        )
        .is_err());

        // Matching TMDB path passes
        assert!(stream_matches_requested_media(
            &make_src("Server · 1080p", "https://cdn.example/movies/1149791-abc12/master.m3u8"),
            Some(1149791),
            Some("tt28288786"),
            "Premalu",
            Some(2024),
            true,
        )
        .is_ok());

        // Query param TMDB mismatch rejected
        assert!(stream_matches_requested_media(
            &make_src("API · 1080p", "https://cdn.example/play.m3u8?tmdb=999999"),
            Some(1149791),
            None,
            "Premalu",
            Some(2024),
            true,
        )
        .is_err());

        // IMDb mismatch rejected
        assert!(stream_matches_requested_media(
            &make_src("Stream · tt0111161", "https://cdn.example/video.mp4"),
            None,
            Some("tt28288786"),
            "Premalu",
            Some(2024),
            true,
        )
        .is_err());

        // Year mismatch (1984 vs 2021) rejected
        assert!(stream_matches_requested_media(
            &make_src("Dune (1984) 1080p", "https://cdn.example/Dune.1984.1080p.mkv"),
            None,
            None,
            "Dune",
            Some(2021),
            true,
        )
        .is_err());

        // Year inside target title ("Blade Runner 2049", released 2017) is allowed
        assert!(stream_matches_requested_media(
            &make_src("Blade Runner 2049 (2017)", "https://cdn.example/Blade.Runner.2049.2017.1080p.mkv"),
            None,
            None,
            "Blade Runner 2049",
            Some(2017),
            true,
        )
        .is_ok());

        // Generic label without IDs/years always passes
        assert!(stream_matches_requested_media(
            &make_src("Vixsrc · Auto", "https://cdn.example/stream/master.m3u8"),
            Some(1149791),
            Some("tt28288786"),
            "Premalu",
            Some(2024),
            true,
        )
        .is_ok());

        // HLS first-entry URI extraction
        let playlist = "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-STREAM-INF:BANDWIDTH=1000\n720p/playlist.m3u8\n";
        assert_eq!(
            extract_first_hls_entry_url(playlist, "https://cdn.example/movies/1/master.m3u8")
                .as_deref(),
            Some("https://cdn.example/movies/1/720p/playlist.m3u8")
        );
        assert_eq!(
            extract_first_hls_entry_url("#EXTM3U\n#EXT-X-ENDLIST\n", "https://cdn.example/m.m3u8"),
            None
        );
    }

    #[test]
    fn chronically_empty_plugins_sink_below_fresh_and_single_timeout_plugins() {
        let mut installed = vec![
            nuvio_entry("nuvio-4khdhub", "4KHDHub", "4K movies", &["movie"]),
            nuvio_entry("nuvio-fresh", "FreshPlugin", "Movies", &["movie"]),
        ];
        let mut health = HashMap::new();
        health.insert(
            "nuvio-4khdhub".to_string(),
            NuvioPluginHealth {
                successes: 0,
                consecutive_failures: 1,
                attempts: 1,
                last_status: Some("timeout".to_string()),
                updated_at: 0,
            },
        );
        for i in 0..40 {
            let id = format!("nuvio-empty-{i:02}");
            installed.push(nuvio_entry(&id, &format!("Empty{i:02}"), "Movies", &["movie"]));
            health.insert(
                id,
                NuvioPluginHealth {
                    successes: 0,
                    consecutive_failures: 0,
                    attempts: 10,
                    last_status: Some("empty".to_string()),
                    updated_at: 0,
                },
            );
        }

        let ranked =
            rank_nuvio_candidates(installed, MediaCategory::Movies, "movie", &health, "en");
        let top2: Vec<&str> = ranked.iter().take(2).map(|e| e.id.as_str()).collect();
        assert_eq!(top2, vec!["nuvio-fresh", "nuvio-4khdhub"]);
    }

    #[test]
    fn skips_anime_mangayomi_extensions_for_non_anime_movies_and_series() {
        let mut one_anime = nuvio_entry("1anime", "1Anime", "Subbed anime", &[]);
        one_anime.kind = "mangayomi".to_string();
        one_anime.repo_url = "https://example.com/anime_index.json".to_string();

        let mut all_wish = nuvio_entry("allwish", "AllWish", "Watch anime", &[]);
        all_wish.kind = "mangayomi".to_string();
        all_wish.repo_url = "https://example.com/index.json".to_string();

        let mut anichi = nuvio_entry("anichi", "Anichi", "Streaming", &[]);
        anichi.kind = "mangayomi".to_string();
        anichi.repo_url = "https://example.com/index.json".to_string();

        let mut general = nuvio_entry("flix-ext", "FlixSource", "Movies and TV", &[]);
        general.kind = "mangayomi".to_string();
        general.repo_url = "https://example.com/movies_index.json".to_string();

        for anime_ext in [&one_anime, &all_wish, &anichi] {
            assert!(!should_use_mangayomi_extension_fallback(anime_ext, MediaCategory::Movies));
            assert!(!should_use_mangayomi_extension_fallback(anime_ext, MediaCategory::Series));
            assert!(should_use_mangayomi_extension_fallback(anime_ext, MediaCategory::Anime));
            assert!(!should_use_mangayomi_extension_fallback(anime_ext, MediaCategory::Live));
        }

        assert!(should_use_mangayomi_extension_fallback(&general, MediaCategory::Movies));
        assert!(should_use_mangayomi_extension_fallback(&general, MediaCategory::Series));
        assert!(should_use_mangayomi_extension_fallback(&general, MediaCategory::Anime));
        assert!(!should_use_mangayomi_extension_fallback(&general, MediaCategory::Live));
    }

    #[test]
    fn ranks_preferred_language_plugins_ahead_of_foreign_dub_plugins() {
        let mut biavox = nuvio_entry("nuvio-biavox", "BiaVox", "Multi-lang movies", &["movie"]);
        biavox.lang = "en/fr".to_string();
        let mut movix = nuvio_entry("nuvio-movix", "Movix VF", "French dubbed movies", &["movie"]);
        movix.lang = "en/fr".to_string();
        let mut hdfilme = nuvio_entry("nuvio-hdfilme", "HDFilme", "German movies", &["movie"]);
        hdfilme.lang = "de".to_string();
        let mut filmmodu = nuvio_entry("nuvio-filmmodu", "FilmModu", "Turkish dub", &["movie"]);
        filmmodu.lang = "tr".to_string();
        let hub = nuvio_entry("nuvio-4khdhub", "4KHDHub", "4K movies", &["movie"]);
        let shows = nuvio_entry("nuvio-1shows", "1Shows", "Movies and TV", &["movie"]);
        let drive = nuvio_entry("nuvio-moviesdrive", "MoviesDrive", "Hindi movies", &["movie"]);

        let pool = vec![biavox, movix, hdfilme, filmmodu, hub, shows, drive];
        let en_ranked =
            rank_nuvio_candidates(pool.clone(), MediaCategory::Movies, "movie", &HashMap::new(), "en");
        let en_ids: Vec<&str> = en_ranked.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(&en_ids[..3], &["nuvio-1shows", "nuvio-4khdhub", "nuvio-moviesdrive"]);

        let fr_ranked =
            rank_nuvio_candidates(pool, MediaCategory::Movies, "movie", &HashMap::new(), "fr");
        let fr_ids: Vec<&str> = fr_ranked.iter().map(|e| e.id.as_str()).collect();
        assert!(fr_ids[..5].contains(&"nuvio-biavox"));
        assert!(fr_ids[..5].contains(&"nuvio-movix"));
    }

    #[test]
    fn extracts_stream_host_probe_key_with_referer_isolation() {
        let headers_a = HashMap::from([("Referer".to_string(), "https://DesiFlix.app/watch/1".to_string())]);
        let headers_b = HashMap::from([("referer".to_string(), "https://other.site/embed".to_string())]);

        let (host_a, key_a) =
            stream_host_probe_key("https://CDN.Example.com/video.mkv", Some(&headers_a)).unwrap();
        let (host_b, key_b) =
            stream_host_probe_key("https://cdn.example.com/other.mkv", Some(&headers_b)).unwrap();
        let (host_c, key_c) =
            stream_host_probe_key("https://cdn.example.com/plain.mp4", None).unwrap();

        assert_eq!(host_a, "cdn.example.com");
        assert_eq!(host_b, "cdn.example.com");
        assert_eq!(host_c, "cdn.example.com");
        assert_eq!(key_a, "cdn.example.com|desiflix.app");
        assert_eq!(key_b, "cdn.example.com|other.site");
        assert_eq!(key_c, "cdn.example.com|");
        assert_ne!(key_a, key_b);
        assert_ne!(key_a, key_c);
        assert_eq!(stream_host_probe_key("not-a-url", None), None);

        assert_eq!(
            extract_plugin_prefix_from_source_label("DesiFlix · 1080p Dual Audio"),
            Some("DesiFlix")
        );
        assert_eq!(extract_plugin_prefix_from_source_label("1080p Direct"), None);
        assert_eq!(extract_plugin_prefix_from_source_label("  · 1080p"), None);
    }

    #[test]
    fn demoted_blocked_plugins_drop_behind_healthy_and_untried_candidates() {
        let installed = vec![
            nuvio_entry("nuvio-desiflix", "DesiFlix", "Movies", &["movie"]),
            nuvio_entry("nuvio-dahmer", "Dahmermovies-TV", "Movies", &["movie"]),
            nuvio_entry("nuvio-4khdhub", "4KHDHub", "Movies", &["movie"]),
            nuvio_entry("nuvio-cineby", "Cineby", "Movies", &["movie"]),
        ];
        let health = HashMap::from([
            (
                "nuvio-desiflix".to_string(),
                NuvioPluginHealth {
                    successes: 3,
                    consecutive_failures: 1,
                    attempts: 4,
                    last_status: Some("blocked".to_string()),
                    updated_at: 0,
                },
            ),
            (
                "nuvio-dahmer".to_string(),
                NuvioPluginHealth {
                    successes: 2,
                    consecutive_failures: 1,
                    attempts: 3,
                    last_status: Some("blocked".to_string()),
                    updated_at: 0,
                },
            ),
            (
                "nuvio-4khdhub".to_string(),
                NuvioPluginHealth {
                    successes: 1,
                    consecutive_failures: 0,
                    attempts: 1,
                    last_status: Some("working".to_string()),
                    updated_at: 0,
                },
            ),
        ]);
        let ranked =
            rank_nuvio_candidates(installed, MediaCategory::Movies, "movie", &health, "en");
        let ids: Vec<&str> = ranked.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids[0], "nuvio-4khdhub");
        assert_eq!(ids[1], "nuvio-cineby");
        assert!(ids[2..].contains(&"nuvio-desiflix"));
        assert!(ids[2..].contains(&"nuvio-dahmer"));
    }

    #[test]
    fn classifies_dns_connect_and_tls_probe_errors_as_blocked_but_timeouts_uncertain() {
        assert_eq!(
            classify_probe_error_text("dns resolution failed: nxdomain", false, false),
            StreamProbeVerdict::Blocked
        );
        assert_eq!(
            classify_probe_error_text("winerror 10054 connection reset by peer", false, false),
            StreamProbeVerdict::Blocked
        );
        assert_eq!(
            classify_probe_error_text("tls handshake invalid peer certificate", false, false),
            StreamProbeVerdict::Blocked
        );
        assert_eq!(
            classify_probe_error_text("connect error", false, true),
            StreamProbeVerdict::Blocked
        );
        assert_eq!(
            classify_probe_error_text("operation timed out", true, false),
            StreamProbeVerdict::Uncertain
        );
        assert_eq!(
            classify_probe_error_text("unexpected eof while reading body", false, false),
            StreamProbeVerdict::Uncertain
        );
    }

    #[test]
    fn isolates_shared_multi_file_hosts_per_url_while_deduping_single_hosts() {
        let (_, _, r2_a) = stream_probe_target_key(
            "https://dd2c5fa7.r2.cloudflarestorage.com/hub/file-a.mkv",
            None,
        )
        .unwrap();
        let (_, _, r2_b) = stream_probe_target_key(
            "https://dd2c5fa7.r2.cloudflarestorage.com/hub/file-b.mkv",
            None,
        )
        .unwrap();
        assert_ne!(r2_a, r2_b);

        let (_, _, pd_a) =
            stream_probe_target_key("https://pixeldrain.dev/api/file/aaa?download", None).unwrap();
        let (_, _, pd_b) =
            stream_probe_target_key("https://pixeldrain.dev/api/file/bbb?download", None).unwrap();
        assert_ne!(pd_a, pd_b);

        let (_, _, qzz_a) =
            stream_probe_target_key("https://hdhub.thevolecitor.qzz.io/stream/1080.m3u8", None)
                .unwrap();
        let (_, _, qzz_b) =
            stream_probe_target_key("https://hdhub.thevolecitor.qzz.io/stream/720.m3u8", None)
                .unwrap();
        assert_ne!(qzz_a, qzz_b);

        let (_, _, single_a) =
            stream_probe_target_key("https://a.111477.xyz/movies/one.mkv", None).unwrap();
        let (_, _, single_b) =
            stream_probe_target_key("https://a.111477.xyz/movies/two.mkv", None).unwrap();
        assert_eq!(single_a, single_b);
    }

    #[test]
    fn classifies_empty_nuvio_results_using_telemetry_and_non_http_counts() {
        use crate::extensions::runtime::ExtHttpTelemetry;

        let (st, failed, detail) = classify_empty_nuvio_outcome(
            12,
            ExtHttpTelemetry {
                upstream_2xx: 1,
                upstream_hard_fail: 0,
                last_fail_code: None,
            },
        );
        assert_eq!(st, "blocked");
        assert!(failed);
        assert!(detail.contains("P2P/magnet"));

        let (st, failed, detail) = classify_empty_nuvio_outcome(
            0,
            ExtHttpTelemetry {
                upstream_2xx: 0,
                upstream_hard_fail: 2,
                last_fail_code: Some(403),
            },
        );
        assert_eq!(st, "blocked");
        assert!(failed);
        assert!(detail.contains("403"));

        let (st, failed, detail) = classify_empty_nuvio_outcome(
            0,
            ExtHttpTelemetry {
                upstream_2xx: 0,
                upstream_hard_fail: 1,
                last_fail_code: None,
            },
        );
        assert_eq!(st, "blocked");
        assert!(failed);
        assert!(detail.contains("unreachable"));

        let (st, failed, _) = classify_empty_nuvio_outcome(
            0,
            ExtHttpTelemetry {
                upstream_2xx: 2,
                upstream_hard_fail: 1,
                last_fail_code: Some(404),
            },
        );
        assert_eq!(st, "empty");
        assert!(!failed);
    }

    #[test]
    fn selects_appropriate_nuvio_test_fixture_for_anime_tv_and_movie() {
        let mk_ext = |id: &str, name: &str, types: &[&str]| ExtInstalledEntry {
            id: id.to_string(),
            name: name.to_string(),
            version: "1.0.0".to_string(),
            lang: "en".to_string(),
            icon_url: String::new(),
            source_code_url: "https://example.invalid/a.js".to_string(),
            base_url: String::new(),
            is_nsfw: false,
            has_cloudflare: false,
            repo_url: "https://example.invalid/manifest.json".to_string(),
            installed_at: 0,
            enabled: true,
            sha256: None,
            has_backup: false,
            kind: "nuvio".to_string(),
            description: String::new(),
            supported_types: types.iter().map(|s| s.to_string()).collect(),
        };
        let anime = mk_ext("nuvio-hianime", "HiAnime", &["movie", "tv"]);
        assert_eq!(select_nuvio_test_fixture(&anime).tmdb_id, 85937);
        assert_eq!(select_nuvio_test_fixture(&anime).media_type, "tv");

        let tv_only = mk_ext("nuvio-show-only", "ShowOnly", &["tv"]);
        assert_eq!(select_nuvio_test_fixture(&tv_only).tmdb_id, 1396);
        assert_eq!(select_nuvio_test_fixture(&tv_only).media_type, "tv");

        let movie = mk_ext("nuvio-castle", "Castle", &["movie", "tv"]);
        assert_eq!(select_nuvio_test_fixture(&movie).tmdb_id, 27205);
        assert_eq!(select_nuvio_test_fixture(&movie).media_type, "movie");
    }
}
