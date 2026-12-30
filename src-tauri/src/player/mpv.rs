#![cfg_attr(not(windows), allow(dead_code, unused_imports))]

use crate::error::AppError;
use crate::models::{
    AppSettings, AudioPreference, LaunchResult, MediaCategory, MpvEndedEvent, MpvProgressEvent,
    MpvStatus, PlayRequest, SubtitleTrack,
};
use crate::player::PlayerBackend;
use crate::repo::{sanitize_headers, sanitize_title, validate_http_url};
use crate::storage::Database;
use crate::tracker::{ScrobbleAction, ScrobbleEvent, TrackerProvider};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use uuid::Uuid;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const DETACHED_PROCESS: u32 = 0x0000_0008;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(windows)]
pub const INSTALL_COMMAND: &str = "winget install --id shinchiro.mpv -e";
#[cfg(target_os = "macos")]
pub const INSTALL_COMMAND: &str = "brew install mpv";
#[cfg(all(not(windows), not(target_os = "macos")))]
pub const INSTALL_COMMAND: &str = "mpv";

pub struct WindowsMpvPlayer;

impl PlayerBackend for WindowsMpvPlayer {
    fn check_status(&self, custom_path: Option<&str>) -> MpvStatus {
        detect_mpv(custom_path)
    }

    fn launch(
        &self,
        request: PlayRequest,
        db: Database,
        tracker: Arc<dyn TrackerProvider>,
        app: Option<AppHandle>,
    ) -> Result<LaunchResult, AppError> {
        let settings = db.get_settings()?;
        let custom_opt = if settings.custom_mpv_path.trim().is_empty() {
            None
        } else {
            Some(settings.custom_mpv_path.as_str())
        };
        let status = detect_mpv(custom_opt);
        let exe_path = status.executable_path.ok_or_else(|| AppError::MpvNotFound {
            install_command: INSTALL_COMMAND.to_string(),
            searched_path: custom_opt.map(ToString::to_string),
        })?;

        let session_id = Uuid::new_v4().simple().to_string();
        let pipe_name = format!(r"\\.\pipe\winstream-mpv-{session_id}");
        let (args, temp_files) =
            prepare_mpv_spawn_args(&exe_path, &request, &pipe_name, &session_id, &settings)?;
        let resume_secs = request.resume_secs.filter(|&s| s >= 10.0).unwrap_or(0.0);

        let mut cmd = Command::new(&exe_path);
        cmd.args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        #[cfg(windows)]
        cmd.creation_flags(DETACHED_PROCESS | CREATE_NO_WINDOW);

        if let Err(e) = cmd.spawn() {
            cleanup_temp_files(&temp_files);
            return Err(AppError::MpvSpawnFailed {
                message: format!("Failed to spawn mpv at '{exe_path}': {e}"),
            });
        }

        let display_title = if let Some(ep_title) = &request.episode_title {
            format!("{} — {}", request.title, ep_title)
        } else {
            request.title.clone()
        };

        db.record_history_launch(
            &request.plugin_id,
            &request.item_id,
            request.episode_key.as_deref(),
            &request.title,
            request.episode_title.as_deref(),
            &request.stream_url,
            request.stream_type,
            &request.quality,
            request.category,
            request.poster_url.as_deref(),
            resume_secs,
        )?;
        let _ = db.set_history_episode_numbers(
            &request.plugin_id,
            &request.item_id,
            request.episode_key.as_deref(),
            request.season_number,
            request.episode_number,
        );

        let threshold = settings.scrobble_threshold as f64;
        let session_clone = session_id.clone();
        let req_clone = request.clone();
        let tracker_clone = tracker.clone();
        let db_clone = db.clone();

        tauri::async_runtime::spawn(async move {
            let _ = tracker_clone
                .scrobble(ScrobbleEvent {
                    action: ScrobbleAction::Start,
                    title: req_clone.title.clone(),
                    category: req_clone.category,
                    season_number: req_clone.season_number,
                    episode_number: req_clone.episode_number,
                    progress_pct: 0.0,
                    external_ids: req_clone.external_ids.clone(),
                    completed: false,
                })
                .await;

            run_named_pipe_session(
                pipe_name,
                session_clone,
                display_title,
                req_clone,
                threshold,
                db_clone,
                tracker_clone,
                app,
            )
            .await;

            cleanup_temp_files(&temp_files);
        });

        Ok(LaunchResult {
            session_id,
            executable_path: exe_path,
            started_from_secs: resume_secs,
        })
    }
}

pub fn detect_mpv(custom_path: Option<&str>) -> MpvStatus {
    if let Some(raw_custom) = custom_path.map(str::trim).filter(|s| !s.is_empty()) {
        let p = Path::new(raw_custom);
        if p.is_file() {
            return MpvStatus {
                found: true,
                executable_path: Some(p.to_string_lossy().to_string()),
                custom_path_invalid: false,
                install_command: INSTALL_COMMAND.to_string(),
            };
        }
        return MpvStatus {
            found: false,
            executable_path: None,
            custom_path_invalid: true,
            install_command: INSTALL_COMMAND.to_string(),
        };
    }

    if let Some(path_os) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_os) {
            #[cfg(windows)]
            let candidates: &[&str] = &["mpv.exe", "mpv.com"];
            #[cfg(not(windows))]
            let candidates: &[&str] = &["mpv"];
            for candidate in candidates {
                let full = dir.join(candidate);
                if full.is_file() {
                    return MpvStatus {
                        found: true,
                        executable_path: Some(full.to_string_lossy().to_string()),
                        custom_path_invalid: false,
                        install_command: INSTALL_COMMAND.to_string(),
                    };
                }
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        for mac_path in [
            "/opt/homebrew/bin/mpv",
            "/usr/local/bin/mpv",
            "/Applications/mpv.app/Contents/MacOS/mpv",
        ] {
            let p = Path::new(mac_path);
            if p.is_file() {
                return MpvStatus {
                    found: true,
                    executable_path: Some(mac_path.to_string()),
                    custom_path_invalid: false,
                    install_command: INSTALL_COMMAND.to_string(),
                };
            }
        }
    }

    // Probe standard Windows & WinGet mpv install paths (shinchiro.mpv installs to Program Files\MPV Player without modifying PATH)
    let mut fallback_candidates: Vec<std::path::PathBuf> = Vec::new();
    if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") {
        let base = Path::new(&local_app_data);
        fallback_candidates.push(base.join("Microsoft").join("WinGet").join("Links").join("mpv.exe"));
        fallback_candidates.push(base.join("Programs").join("MPV Player").join("mpv.exe"));
        fallback_candidates.push(base.join("Programs").join("mpv").join("mpv.exe"));

        let winget_pkgs = base.join("Microsoft").join("WinGet").join("Packages");
        if let Ok(entries) = std::fs::read_dir(winget_pkgs) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                if name.to_string_lossy().to_ascii_lowercase().contains("mpv") {
                    fallback_candidates.push(entry.path().join("mpv.exe"));
                }
            }
        }
    }
    for env_key in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(pf) = std::env::var_os(env_key) {
            let base = Path::new(&pf);
            fallback_candidates.push(base.join("MPV Player").join("mpv.exe"));
            fallback_candidates.push(base.join("mpv").join("mpv.exe"));
        }
    }

    for candidate in fallback_candidates {
        if candidate.is_file() {
            return MpvStatus {
                found: true,
                executable_path: Some(candidate.to_string_lossy().to_string()),
                custom_path_invalid: false,
                install_command: INSTALL_COMMAND.to_string(),
            };
        }
    }

    MpvStatus {
        found: false,
        executable_path: None,
        custom_path_invalid: false,
        install_command: INSTALL_COMMAND.to_string(),
    }
}

pub(crate) fn expand_mpv_lang_codes(code: &str) -> String {
    let clean: String = code
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    match clean.as_str() {
        "" | "en" | "eng" => "en,eng,english".to_string(),
        "hi" | "hin" => "hi,hin,hindi".to_string(),
        "ta" | "tam" => "ta,tam,tamil".to_string(),
        "te" | "tel" => "te,tel,telugu".to_string(),
        "ml" | "mal" => "ml,mal,malayalam".to_string(),
        "kn" | "kan" => "kn,kan,kannada".to_string(),
        "bn" | "ben" => "bn,ben,bengali,bangla".to_string(),
        "pa" | "pan" => "pa,pan,punjabi".to_string(),
        "ko" | "kor" => "ko,kor,korean".to_string(),
        "ja" | "jp" | "jpn" => "ja,jpn,japanese".to_string(),
        "es" | "spa" => "es,spa,spanish".to_string(),
        "fr" | "fra" | "fre" => "fr,fra,fre,french".to_string(),
        "de" | "deu" | "ger" => "de,deu,ger,german".to_string(),
        "pt" | "por" | "pob" => "pt,por,pob,portuguese".to_string(),
        "zh" | "zho" | "chi" => "zh,zho,chi,chinese".to_string(),
        "ar" | "ara" => "ar,ara,arabic".to_string(),
        "ru" | "rus" => "ru,rus,russian".to_string(),
        "it" | "ita" => "it,ita,italian".to_string(),
        "tr" | "tur" => "tr,tur,turkish".to_string(),
        "id" | "ind" => "id,ind,indonesian".to_string(),
        other => other.to_string(),
    }
}

pub(crate) fn lang_matches_code(candidate: &str, code: &str) -> bool {
    let trimmed = candidate.trim();
    if trimmed.is_empty() {
        return false;
    }
    let cand_lower = trimmed.to_ascii_lowercase();
    let expanded = expand_mpv_lang_codes(code);
    for tok in expanded.split(',').filter(|t| !t.is_empty()) {
        if cand_lower == tok {
            return true;
        }
        if cand_lower
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|word| word == tok)
        {
            return true;
        }
    }
    false
}

pub(crate) fn build_language_preference_args(
    settings: &AppSettings,
    category: MediaCategory,
) -> Vec<String> {
    let mut args = Vec::new();
    match settings.audio_preference {
        AudioPreference::Dub => {
            args.push(format!(
                "--alang={}",
                expand_mpv_lang_codes(&settings.preferred_audio_lang)
            ));
            args.push("--sid=no".to_string());
        }
        AudioPreference::Sub => {
            if category == MediaCategory::Anime {
                args.push(format!("--alang={}", expand_mpv_lang_codes("ja")));
            }
            if settings.preferred_subtitle_lang.eq_ignore_ascii_case("off") {
                args.push("--sid=no".to_string());
            } else {
                args.push(format!(
                    "--slang={}",
                    expand_mpv_lang_codes(&settings.preferred_subtitle_lang)
                ));
            }
        }
    }
    args
}

pub(crate) fn prioritize_subtitles_for_pref<'a>(
    subs: &'a [SubtitleTrack],
    preferred_sub_lang: &str,
) -> Vec<&'a SubtitleTrack> {
    if preferred_sub_lang.trim().is_empty() || preferred_sub_lang.eq_ignore_ascii_case("off") {
        return subs.iter().take(15).collect();
    }
    let mut preferred = Vec::new();
    let mut others = Vec::new();
    for sub in subs {
        let matches = sub
            .lang
            .as_deref()
            .is_some_and(|l| lang_matches_code(l, preferred_sub_lang))
            || lang_matches_code(&sub.label, preferred_sub_lang);
        if matches {
            preferred.push(sub);
        } else {
            others.push(sub);
        }
    }
    preferred.extend(others);
    preferred.into_iter().take(15).collect()
}

fn stream_url_path_lower(stream_url: &str) -> String {
    let no_query = stream_url.split('?').next().unwrap_or(stream_url);
    no_query.split('#').next().unwrap_or(no_query).to_ascii_lowercase()
}

pub(crate) fn append_mpv_header_args(
    args: &mut Vec<String>,
    clean_headers: &[(String, String)],
    stream_url: &str,
) {
    let path_lower = stream_url_path_lower(stream_url);
    let is_direct_media = path_lower.ends_with(".mp4")
        || path_lower.ends_with(".mkv")
        || path_lower.ends_with(".mpd")
        || path_lower.ends_with(".m4v");
    if is_direct_media {
        args.push("--ytdl=no".to_string());
    }
    let is_mpd = path_lower.contains(".mpd");
    for (k, v) in clean_headers {
        match k.as_str() {
            "User-Agent" => args.push(format!("--user-agent={v}")),
            "Referer" => args.push(format!("--referrer={v}")),
            _ => {
                args.push(format!("--http-header-fields-append={k}: {v}"));
                if is_mpd && k == "Cookie" {
                    let hdr = format!("Cookie: {v}");
                    args.push(format!("--demuxer-lavf-o-append=headers=%{}%{hdr}", hdr.len()));
                }
            }
        }
    }
}

pub(crate) fn append_mpv_conf_headers(
    conf_body: &mut String,
    clean_headers: &[(String, String)],
    stream_url: &str,
) {
    let path_lower = stream_url_path_lower(stream_url);
    let is_direct_media = path_lower.ends_with(".mp4")
        || path_lower.ends_with(".mkv")
        || path_lower.ends_with(".mpd")
        || path_lower.ends_with(".m4v");
    if is_direct_media {
        conf_body.push_str("ytdl=no\n");
    }
    let is_mpd = path_lower.contains(".mpd");
    for (k, v) in clean_headers {
        match k.as_str() {
            "User-Agent" => conf_body.push_str(&format_mpv_conf_line("user-agent", v)),
            "Referer" => conf_body.push_str(&format_mpv_conf_line("referrer", v)),
            _ => {
                let field = format!("{k}: {v}");
                conf_body.push_str(&format_mpv_conf_line("http-header-fields-append", &field));
                if is_mpd && k == "Cookie" {
                    let lavf_hdr = format!("headers=%{}%{field}", field.len());
                    conf_body.push_str(&format_mpv_conf_line("demuxer-lavf-o-append", &lavf_hdr));
                }
            }
        }
    }
}

pub fn build_mpv_args(
    request: &PlayRequest,
    pipe_name: &str,
    settings: &AppSettings,
) -> Result<Vec<String>, AppError> {
    let valid_url = validate_http_url(&request.stream_url, "streamUrl")
        .map_err(|reason| AppError::InvalidStreamUrl { reason })?;

    let display_title = if let Some(ep_title) = &request.episode_title {
        format!("{} - {}", request.title, ep_title)
    } else {
        request.title.clone()
    };
    let safe_title = sanitize_title(&display_title);

    let mut args = vec![
        "--hwdec=auto-safe".to_string(),
        "--cache=yes".to_string(),
        "--demuxer-max-bytes=50MiB".to_string(),
        "--force-window=immediate".to_string(),
        format!("--input-ipc-server={pipe_name}"),
        format!("--title={safe_title}"),
    ];
    args.extend(build_language_preference_args(settings, request.category));

    if let Some(resume) = request.resume_secs {
        if resume >= 10.0 && resume.is_finite() {
            args.push(format!("--start={}", resume.floor() as u64));
        }
    }

    if let Some(headers) = &request.headers {
        let clean_headers = sanitize_headers(headers)
            .map_err(|reason| AppError::InvalidStreamUrl { reason })?;
        append_mpv_header_args(&mut args, &clean_headers, &valid_url);
    } else {
        append_mpv_header_args(&mut args, &[], &valid_url);
    }

    if let Some(subtitles) = &request.subtitles {
        for sub in prioritize_subtitles_for_pref(subtitles, &settings.preferred_subtitle_lang) {
            let valid_sub = validate_http_url(&sub.url, "subtitle.url")
                .map_err(|reason| AppError::InvalidStreamUrl { reason })?;
            args.push(format!("--sub-file={valid_sub}"));
        }
    }

    args.push("--".to_string());
    args.push(valid_url);
    Ok(args)
}

pub(crate) const WINDOWS_SAFE_CMD_LIMIT: usize = 16_000;

pub(crate) fn estimate_cmd_length(exe_path: &str, args: &[String]) -> usize {
    exe_path.len() + args.iter().map(|a| a.len() + 3).sum::<usize>()
}

pub(crate) fn format_mpv_conf_line(key: &str, value: &str) -> String {
    format!("{key}=%{}%{value}\n", value.len())
}

pub(crate) fn cleanup_temp_files(paths: &[PathBuf]) {
    for p in paths {
        let _ = std::fs::remove_file(p);
    }
}

pub fn prepare_mpv_spawn_args(
    exe_path: &str,
    request: &PlayRequest,
    pipe_name: &str,
    session_id: &str,
    settings: &AppSettings,
) -> Result<(Vec<String>, Vec<PathBuf>), AppError> {
    let args = build_mpv_args(request, pipe_name, settings)?;
    if estimate_cmd_length(exe_path, &args) <= WINDOWS_SAFE_CMD_LIMIT {
        return Ok((args, Vec::new()));
    }

    let valid_url = validate_http_url(&request.stream_url, "streamUrl")
        .map_err(|reason| AppError::InvalidStreamUrl { reason })?;

    let display_title = if let Some(ep_title) = &request.episode_title {
        format!("{} - {}", request.title, ep_title)
    } else {
        request.title.clone()
    };
    let safe_title = sanitize_title(&display_title);

    let mut conf_body = String::new();
    if let Some(headers) = &request.headers {
        let clean_headers = sanitize_headers(headers)
            .map_err(|reason| AppError::InvalidStreamUrl { reason })?;
        append_mpv_conf_headers(&mut conf_body, &clean_headers, &valid_url);
    } else {
        append_mpv_conf_headers(&mut conf_body, &[], &valid_url);
    }

    if let Some(subtitles) = &request.subtitles {
        for sub in prioritize_subtitles_for_pref(subtitles, &settings.preferred_subtitle_lang) {
            let valid_sub = validate_http_url(&sub.url, "subtitle.url")
                .map_err(|reason| AppError::InvalidStreamUrl { reason })?;
            conf_body.push_str(&format_mpv_conf_line("sub-file", &valid_sub));
        }
    }

    let tmp_dir = std::env::temp_dir();
    let conf_path = tmp_dir.join(format!("winstream-mpv-{session_id}.conf"));
    let m3u_path = tmp_dir.join(format!("winstream-mpv-{session_id}.m3u"));

    std::fs::write(&conf_path, conf_body.as_bytes()).map_err(|e| AppError::MpvSpawnFailed {
        message: format!("Failed to write temporary mpv config: {e}"),
    })?;

    let playlist_body = format!("#EXTM3U\n{valid_url}\n");
    if let Err(e) = std::fs::write(&m3u_path, playlist_body.as_bytes()) {
        let _ = std::fs::remove_file(&conf_path);
        return Err(AppError::MpvSpawnFailed {
            message: format!("Failed to write temporary mpv playlist: {e}"),
        });
    }

    let mut compact_args = vec![
        "--hwdec=auto-safe".to_string(),
        "--cache=yes".to_string(),
        "--demuxer-max-bytes=50MiB".to_string(),
        "--force-window=immediate".to_string(),
        format!("--input-ipc-server={pipe_name}"),
        format!("--title={safe_title}"),
    ];
    compact_args.extend(build_language_preference_args(settings, request.category));
    if let Some(resume) = request.resume_secs {
        if resume >= 10.0 && resume.is_finite() {
            compact_args.push(format!("--start={}", resume.floor() as u64));
        }
    }
    compact_args.push(format!("--include={}", conf_path.to_string_lossy()));
    compact_args.push(format!("--playlist={}", m3u_path.to_string_lossy()));

    Ok((compact_args, vec![conf_path, m3u_path]))
}

#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
async fn run_named_pipe_session(
    pipe_name: String,
    session_id: String,
    _display_title: String,
    request: PlayRequest,
    threshold_pct: f64,
    db: Database,
    tracker: Arc<dyn TrackerProvider>,
    app: Option<AppHandle>,
) {
    use tokio::net::windows::named_pipe::ClientOptions;

    let mut client = None;
    for _ in 0..40 {
        match ClientOptions::new().open(&pipe_name) {
            Ok(c) => {
                client = Some(c);
                break;
            }
            Err(_) => {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }

    let Some(pipe) = client else {
        return;
    };

    let (reader, mut writer) = tokio::io::split(pipe);
    let observe_cmds = concat!(
        r#"{"command":["observe_property",1,"time-pos"]}"#,
        "\n",
        r#"{"command":["observe_property",2,"duration"]}"#,
        "\n",
        r#"{"command":["observe_property",3,"pause"]}"#,
        "\n",
        r#"{"command":["observe_property",4,"eof-reached"]}"#,
        "\n"
    );
    if writer.write_all(observe_cmds.as_bytes()).await.is_err() {
        return;
    }

    let mut lines = BufReader::new(reader).lines();
    let mut position_secs = request.resume_secs.unwrap_or(0.0);
    let mut duration_secs = 0.0_f64;
    let mut paused = false;
    let mut completed = false;
    let mut last_flush = Instant::now();

    while let Ok(Some(line)) = lines.next_line().await {
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if msg.get("event").and_then(Value::as_str) != Some("property-change") {
            continue;
        }
        let prop = msg.get("name").and_then(Value::as_str).unwrap_or("");
        let data = msg.get("data");
        let mut significant_change = false;

        match prop {
            "time-pos" => {
                if let Some(pos) = data.and_then(Value::as_f64) {
                    position_secs = pos.max(0.0);
                }
            }
            "duration" => {
                if let Some(dur) = data.and_then(Value::as_f64) {
                    duration_secs = dur.max(0.0);
                }
            }
            "pause" => {
                if let Some(p) = data.and_then(Value::as_bool) {
                    if p != paused {
                        paused = p;
                        significant_change = true;
                        let pct = compute_pct(position_secs, duration_secs);
                        let action = if paused {
                            ScrobbleAction::Pause
                        } else {
                            ScrobbleAction::Start
                        };
                        let _ = tracker
                            .scrobble(ScrobbleEvent {
                                action,
                                title: request.title.clone(),
                                category: request.category,
                                season_number: request.season_number,
                                episode_number: request.episode_number,
                                progress_pct: pct,
                                external_ids: request.external_ids.clone(),
                                completed,
                            })
                            .await;
                    }
                }
            }
            "eof-reached" if data.and_then(Value::as_bool) == Some(true) => {
                if duration_secs > 0.0 {
                    position_secs = duration_secs;
                }
                completed = true;
                significant_change = true;
            }
            _ => {}
        }

        let pct = compute_pct(position_secs, duration_secs);
        if duration_secs > 0.0 && pct >= threshold_pct {
            completed = true;
        }

        if significant_change || last_flush.elapsed() >= Duration::from_secs(5) {
            last_flush = Instant::now();
            let _ = db.update_watch_progress(
                &request.plugin_id,
                &request.item_id,
                request.episode_key.as_deref(),
                position_secs,
                duration_secs,
                completed,
            );
            if let Some(app_handle) = &app {
                let _ = app_handle.emit(
                    "mpv://progress",
                    MpvProgressEvent {
                        session_id: session_id.clone(),
                        plugin_id: request.plugin_id.clone(),
                        item_id: request.item_id.clone(),
                        episode_key: request.episode_key.clone(),
                        position_secs,
                        duration_secs,
                        paused,
                        completed,
                    },
                );
            }
        }
    }

    let final_pct = compute_pct(position_secs, duration_secs);
    if duration_secs > 0.0 && final_pct >= threshold_pct {
        completed = true;
    }

    let _ = db.update_watch_progress(
        &request.plugin_id,
        &request.item_id,
        request.episode_key.as_deref(),
        position_secs,
        duration_secs,
        completed,
    );

    if let Some(app_handle) = &app {
        let _ = app_handle.emit(
            "mpv://ended",
            MpvEndedEvent {
                session_id,
                plugin_id: request.plugin_id,
                item_id: request.item_id,
                episode_key: request.episode_key,
                final_position_secs: position_secs,
                duration_secs,
                completed,
            },
        );
    }

    let _ = tracker
        .scrobble(ScrobbleEvent {
            action: ScrobbleAction::Stop,
            title: request.title,
            category: request.category,
            season_number: request.season_number,
            episode_number: request.episode_number,
            progress_pct: final_pct,
            external_ids: request.external_ids,
            completed,
        })
        .await;
}

#[cfg(not(windows))]
#[allow(clippy::too_many_arguments)]
async fn run_named_pipe_session(
    _pipe_name: String,
    _session_id: String,
    _display_title: String,
    _request: PlayRequest,
    _threshold_pct: f64,
    _db: Database,
    _tracker: Arc<dyn TrackerProvider>,
    _app: Option<AppHandle>,
) {
}

pub(crate) fn compute_pct(pos: f64, dur: f64) -> f64 {
    if dur <= 0.0 {
        0.0
    } else {
        ((pos / dur) * 100.0).clamp(0.0, 100.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{MediaCategory, QualityBadge, StreamType, SubtitleTrack};
    use std::collections::HashMap;

    #[test]
    fn detects_missing_custom_mpv_gracefully() {
        let status = detect_mpv(Some(r"C:\nonexistent-winstream-dir\mpv.exe"));
        assert!(!status.found);
        assert!(status.custom_path_invalid);
        assert_eq!(status.install_command, INSTALL_COMMAND);
    }

    #[test]
    fn builds_secure_hwdec_mpv_args() {
        let mut headers = HashMap::new();
        headers.insert("User-Agent".to_string(), "WinStream/0.1".to_string());
        headers.insert("Referer".to_string(), "https://example.com/watch".to_string());

        let req = PlayRequest {
            plugin_id: "winstream-demo".to_string(),
            plugin_name: "Demo".to_string(),
            item_id: "bbb".to_string(),
            title: "Big Buck\nBunny".to_string(),
            episode_key: None,
            episode_title: None,
            season_number: None,
            episode_number: None,
            category: MediaCategory::Movies,
            stream_url: "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8".to_string(),
            stream_type: StreamType::Hls,
            quality: QualityBadge::Fhd1080p,
            poster_url: None,
            headers: Some(headers),
            subtitles: Some(vec![SubtitleTrack {
                label: "English".to_string(),
                lang: Some("en".to_string()),
                url: "https://example.com/subs/en.vtt".to_string(),
            }]),
            resume_secs: Some(125.4),
            external_ids: None,
        };

        let args = build_mpv_args(&req, r"\\.\pipe\winstream-mpv-test", &AppSettings::default())
            .expect("valid args");
        assert!(args.contains(&"--hwdec=auto-safe".to_string()));
        assert!(args.contains(&"--cache=yes".to_string()));
        assert!(args.contains(&"--demuxer-max-bytes=50MiB".to_string()));
        assert!(args.contains(&"--force-window=immediate".to_string()));
        assert!(args.contains(&"--input-ipc-server=\\\\.\\pipe\\winstream-mpv-test".to_string()));
        assert!(args.contains(&"--title=Big BuckBunny".to_string()));
        assert!(args.contains(&"--start=125".to_string()));
        assert!(args.contains(&"--user-agent=WinStream/0.1".to_string()));
        assert!(args.contains(&"--referrer=https://example.com/watch".to_string()));
        assert!(args.contains(&"--sub-file=https://example.com/subs/en.vtt".to_string()));
        let len = args.len();
        assert_eq!(args[len - 2], "--");
        assert_eq!(
            args[len - 1],
            "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8"
        );
    }

    #[test]
    fn rejects_invalid_scheme_in_launch_args() {
        let req = PlayRequest {
            plugin_id: "demo".to_string(),
            plugin_name: "Demo".to_string(),
            item_id: "bad".to_string(),
            title: "Bad".to_string(),
            episode_key: None,
            episode_title: None,
            season_number: None,
            episode_number: None,
            category: MediaCategory::Movies,
            stream_url: "file:///C:/Windows/System32/calc.exe".to_string(),
            stream_type: StreamType::Mp4,
            quality: QualityBadge::Sd,
            poster_url: None,
            headers: None,
            subtitles: None,
            resume_secs: None,
            external_ids: None,
        };
        assert!(matches!(
            build_mpv_args(&req, r"\\.\pipe\test", &AppSettings::default()),
            Err(AppError::InvalidStreamUrl { .. })
        ));
    }

    #[test]
    fn compacts_oversized_mpv_args_into_temp_files() {
        let mut headers = std::collections::HashMap::new();
        headers.insert(
            "Cookie".to_string(),
            format!("session={}", "a".repeat(3800)),
        );
        let subs: Vec<SubtitleTrack> = (0..18)
            .map(|i| SubtitleTrack {
                label: format!("Track {i}"),
                lang: Some("en".to_string()),
                url: format!("https://cdn.example.com/subtitles/{i}/{}", "x".repeat(1200)),
            })
            .collect();

        let req = PlayRequest {
            plugin_id: "demo".to_string(),
            plugin_name: "Demo".to_string(),
            item_id: "long-args".to_string(),
            title: "Oversized Launch Test".to_string(),
            episode_key: None,
            episode_title: None,
            season_number: None,
            episode_number: None,
            category: MediaCategory::Movies,
            stream_url: format!("https://cdn.example.com/stream.mkv?sig={}", "z".repeat(3000)),
            stream_type: StreamType::Mp4,
            quality: QualityBadge::Fhd1080p,
            poster_url: None,
            headers: Some(headers),
            subtitles: Some(subs),
            resume_secs: Some(90.0),
            external_ids: None,
        };

        let exe = r"C:\Program Files\MPV Player\mpv.exe";
        let (compact, temp_files) = prepare_mpv_spawn_args(
            exe,
            &req,
            r"\\.\pipe\winstream-mpv-test-compact",
            "test-compact",
            &AppSettings::default(),
        )
        .expect("compaction succeeds");

        assert_eq!(temp_files.len(), 2);
        assert!(estimate_cmd_length(exe, &compact) < 1000);
        assert!(compact.iter().any(|a| a.starts_with("--include=")));
        assert!(compact.iter().any(|a| a.starts_with("--playlist=")));

        let conf_text = std::fs::read_to_string(&temp_files[0]).expect("conf written");
        assert!(conf_text.contains("http-header-fields-append=%"));
        assert!(conf_text.contains("sub-file=%"));

        let m3u_text = std::fs::read_to_string(&temp_files[1]).expect("m3u written");
        assert!(m3u_text.starts_with("#EXTM3U\nhttps://cdn.example.com/stream.mkv?sig="));

        cleanup_temp_files(&temp_files);
    }

    #[test]
    fn builds_sub_and_dub_mpv_preference_flags() {
        let mut sub_settings = AppSettings {
            audio_preference: AudioPreference::Sub,
            preferred_subtitle_lang: "en".to_string(),
            ..Default::default()
        };

        let anime_sub = build_language_preference_args(&sub_settings, MediaCategory::Anime);
        assert_eq!(
            anime_sub,
            vec![
                "--alang=ja,jpn,japanese".to_string(),
                "--slang=en,eng,english".to_string(),
            ]
        );

        let movie_sub = build_language_preference_args(&sub_settings, MediaCategory::Movies);
        assert_eq!(movie_sub, vec!["--slang=en,eng,english".to_string()]);

        sub_settings.preferred_subtitle_lang = "off".to_string();
        assert_eq!(
            build_language_preference_args(&sub_settings, MediaCategory::Movies),
            vec!["--sid=no".to_string()]
        );

        let dub_settings = AppSettings {
            audio_preference: AudioPreference::Dub,
            preferred_audio_lang: "hi".to_string(),
            ..Default::default()
        };
        assert_eq!(
            build_language_preference_args(&dub_settings, MediaCategory::Anime),
            vec!["--alang=hi,hin,hindi".to_string(), "--sid=no".to_string()]
        );
    }

    #[test]
    fn forwards_dash_cookie_to_lavf_demuxer_and_disables_ytdl_for_direct_media() {
        let mut headers = HashMap::new();
        headers.insert(
            "Cookie".to_string(),
            "CloudFront-Policy=abc; Signature=x,y=z".to_string(),
        );
        let req = PlayRequest {
            plugin_id: "demo".to_string(),
            plugin_name: "Demo".to_string(),
            item_id: "dash-1".to_string(),
            title: "DASH Movie".to_string(),
            episode_key: None,
            episode_title: None,
            season_number: None,
            episode_number: None,
            category: MediaCategory::Movies,
            stream_url: "https://cdn.example.com/media/1/index.mpd".to_string(),
            stream_type: StreamType::Mp4,
            quality: QualityBadge::Fhd1080p,
            poster_url: None,
            headers: Some(headers),
            subtitles: None,
            resume_secs: None,
            external_ids: None,
        };
        let args = build_mpv_args(&req, r"\\.\pipe\winstream-mpv-dash", &AppSettings::default())
            .expect("valid dash args");
        assert!(args.contains(&"--ytdl=no".to_string()));
        let expected_hdr = "Cookie: CloudFront-Policy=abc; Signature=x,y=z";
        assert!(args.contains(&format!(
            "--demuxer-lavf-o-append=headers=%{}%{expected_hdr}",
            expected_hdr.len()
        )));
    }
}
