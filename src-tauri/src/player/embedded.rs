#![cfg_attr(not(windows), allow(dead_code, unused_imports))]

use crate::error::AppError;
use crate::models::{
    AppSettings, AudioPreference, EmbeddedMpvCommand, EmbeddedMpvSnapshot, EmbeddedMpvStartPayload,
    LaunchResult, MpvChapterInfo, MpvProgressEvent, MpvTrackInfo, PlayRequest, SubtitleTrack,
};
use crate::player::mpv::{
    build_language_preference_args, cleanup_temp_files, compute_pct, detect_mpv,
    estimate_cmd_length, format_mpv_conf_line, lang_matches_code, prioritize_subtitles_for_pref,
    WindowsMpvPlayer, INSTALL_COMMAND, WINDOWS_SAFE_CMD_LIMIT,
};
use crate::player::PlayerBackend;
use crate::repo::{sanitize_headers, sanitize_title, validate_http_url};
use crate::storage::Database;
use crate::tracker::{ScrobbleAction, ScrobbleEvent, TrackerProvider};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
#[cfg(desktop)]
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};
#[cfg(not(desktop))]
use tauri::AppHandle;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;
use uuid::Uuid;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const DETACHED_PROCESS: u32 = 0x0000_0008;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub const PLAYER_HUD_LABEL: &str = "player-hud";
pub const EVENT_EMBEDDED_STATE: &str = "embedded-mpv://state";
pub const EVENT_EMBEDDED_CLOSED: &str = "embedded-mpv://closed";

#[derive(Default)]
struct EmbeddedInner {
    generation: u64,
    snapshot: Option<EmbeddedMpvSnapshot>,
    child: Option<Child>,
    cmd_tx: Option<mpsc::UnboundedSender<String>>,
    temp_files: Vec<PathBuf>,
    host_hwnd: Option<isize>,
}

pub struct EmbeddedMpvManager {
    inner: Arc<Mutex<EmbeddedInner>>,
}

#[cfg(desktop)]
impl EmbeddedMpvManager {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(EmbeddedInner::default())),
        }
    }

    pub fn get_state(&self) -> Option<EmbeddedMpvSnapshot> {
        let guard = self.inner.lock().ok()?;
        guard.snapshot.clone()
    }

    pub fn send_command(&self, command: EmbeddedMpvCommand) -> Result<(), AppError> {
        let payload = serialize_ipc_command(&command);
        let guard = self.inner.lock().map_err(|e| AppError::StorageError {
            message: format!("Embedded player state lock poisoned: {e}"),
        })?;
        let Some(tx) = guard.cmd_tx.as_ref() else {
            return Err(AppError::MpvSpawnFailed {
                message: "No active embedded mpv session".to_string(),
            });
        };
        tx.send(payload).map_err(|e| AppError::MpvSpawnFailed {
            message: format!("Failed to send command to embedded mpv: {e}"),
        })?;
        Ok(())
    }

    pub async fn start(
        &self,
        app: AppHandle,
        payload: EmbeddedMpvStartPayload,
        db: Database,
        tracker: Arc<dyn TrackerProvider>,
        mpv_stream_url_override: Option<String>,
    ) -> Result<EmbeddedMpvSnapshot, AppError> {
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

        // Clean up any prior mpv process & temp files while reusing valid host HWND
        let (existing_host, prev_snapshot) = {
            let mut guard = self.inner.lock().map_err(|e| AppError::StorageError {
                message: format!("Embedded player lock poisoned: {e}"),
            })?;
            guard.generation = guard.generation.saturating_add(1);
            if let Some(tx) = guard.cmd_tx.take() {
                let _ = tx.send("{\"command\":[\"quit\"]}\n".to_string());
            }
            if let Some(mut child) = guard.child.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
            let old_tmp = std::mem::take(&mut guard.temp_files);
            cleanup_temp_files(&old_tmp);
            let prev = guard.snapshot.take();
            (guard.host_hwnd.filter(|&h| is_valid_hwnd(h)), prev)
        };

        if let Some(prev) = prev_snapshot {
            let pct = compute_pct(prev.current_time, prev.duration);
            let completed = prev.duration > 0.0 && pct >= (settings.scrobble_threshold as f64);
            let _ = db.update_watch_progress(
                &prev.request.plugin_id,
                &prev.request.item_id,
                prev.request.episode_key.as_deref(),
                prev.current_time,
                prev.duration,
                completed,
            );
            let _ = app.emit(
                "mpv://progress",
                MpvProgressEvent {
                    session_id: prev.session_id,
                    plugin_id: prev.request.plugin_id.clone(),
                    item_id: prev.request.item_id.clone(),
                    episode_key: prev.request.episode_key.clone(),
                    position_secs: prev.current_time,
                    duration_secs: prev.duration,
                    paused: true,
                    completed,
                },
            );
            if prev.current_time > 1.0 || completed {
                let tracker_stop = tracker.clone();
                let db_enrich = db.clone();
                let prev_req = prev.request;
                tauri::async_runtime::spawn(async move {
                    let resolved_ids = crate::commands::ensure_external_ids(
                        &db_enrich,
                        &prev_req.title,
                        prev_req.category,
                        prev_req.external_ids,
                    )
                    .await;
                    let _ = tracker_stop
                        .scrobble(ScrobbleEvent {
                            action: ScrobbleAction::Stop,
                            title: prev_req.title,
                            category: prev_req.category,
                            season_number: prev_req.season_number,
                            episode_number: prev_req.episode_number,
                            progress_pct: if completed { pct.max(100.0) } else { pct },
                            external_ids: resolved_ids,
                            completed,
                        })
                        .await;
                });
            }
        }

        let host_hwnd = match existing_host {
            Some(h) => h,
            None => create_host_window_async(&app).await?,
        };

        ensure_hud_window(&app).await?;

        let session_id = Uuid::new_v4().simple().to_string();
        let pipe_name = format!(r"\\.\pipe\winstream-embedded-{session_id}");
        let mut spawn_request = payload.request.clone();
        if let Some(proxy_url) = mpv_stream_url_override {
            spawn_request.stream_url = proxy_url;
            spawn_request.headers = None;
        }
        let (args, temp_files) = prepare_embedded_spawn_args(
            &exe_path,
            host_hwnd,
            &spawn_request,
            &pipe_name,
            &session_id,
            &settings,
        )?;

        let mut cmd = Command::new(&exe_path);
        cmd.args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        #[cfg(windows)]
        cmd.creation_flags(DETACHED_PROCESS | CREATE_NO_WINDOW);

        let child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                cleanup_temp_files(&temp_files);
                return Err(AppError::MpvSpawnFailed {
                    message: format!("Failed to spawn embedded mpv at '{exe_path}': {e}"),
                });
            }
        };

        let mut episodes = payload.episodes;
        if !episodes.is_empty() {
            if let Ok(progress_map) =
                db.get_episode_progress_map(&payload.request.plugin_id, &payload.request.item_id)
            {
                for ep in &mut episodes {
                    if let Some(&(pos, dur, comp)) = progress_map.get(&ep.episode_key) {
                        ep.position_secs = pos;
                        ep.duration_secs = dur;
                        ep.completed = comp;
                    }
                }
            }
        }

        let resume_secs = payload.request.resume_secs.filter(|&s| s >= 10.0).unwrap_or(0.0);
        let is_fullscreen = app
            .get_webview_window("main")
            .and_then(|w| w.is_fullscreen().ok())
            .unwrap_or(false);

        let initial_snapshot = EmbeddedMpvSnapshot {
            active: true,
            session_id: session_id.clone(),
            request: payload.request.clone(),
            sources: payload.sources,
            episodes,
            stremio_type: payload.stremio_type,
            playing: true,
            buffering: true,
            current_time: resume_secs,
            duration: 0.0,
            buffered_end: 0.0,
            volume: 1.0,
            muted: false,
            speed: 1.0,
            is_fullscreen,
            audio_tracks: Vec::new(),
            subtitle_tracks: Vec::new(),
            chapters: Vec::new(),
            subtitle_delay: 0.0,
            subtitle_scale: 1.0,
            auto_skip_intro: settings.auto_skip_intro,
            audio_preference: settings.audio_preference,
            preferred_audio_lang: settings.preferred_audio_lang.clone(),
            preferred_subtitle_lang: settings.preferred_subtitle_lang.clone(),
            error_msg: None,
        };

        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let my_generation = {
            let mut guard = self.inner.lock().map_err(|e| AppError::StorageError {
                message: format!("Embedded player lock poisoned: {e}"),
            })?;
            guard.host_hwnd = Some(host_hwnd);
            guard.child = Some(child);
            guard.cmd_tx = Some(cmd_tx);
            guard.temp_files = temp_files;
            guard.snapshot = Some(initial_snapshot.clone());
            guard.generation
        };

        self.sync_bounds(&app);
        if let Some(hud) = app.get_webview_window(PLAYER_HUD_LABEL) {
            let _ = hud.set_focus();
        }
        emit_state(&app, &initial_snapshot);

        db.record_history_launch(
            &payload.request.plugin_id,
            &payload.request.item_id,
            payload.request.episode_key.as_deref(),
            &payload.request.title,
            payload.request.episode_title.as_deref(),
            &payload.request.stream_url,
            payload.request.stream_type,
            &payload.request.quality,
            payload.request.category,
            payload.request.poster_url.as_deref(),
            resume_secs,
        )?;
        let _ = db.set_history_episode_numbers(
            &payload.request.plugin_id,
            &payload.request.item_id,
            payload.request.episode_key.as_deref(),
            payload.request.season_number,
            payload.request.episode_number,
        );

        let threshold = settings.scrobble_threshold as f64;
        let settings_clone = settings.clone();
        let inner_clone = self.inner.clone();
        let req_clone = payload.request.clone();
        let app_clone = app.clone();
        let db_clone = db.clone();
        let tracker_clone = tracker.clone();

        let req_scrobble = req_clone.clone();
        let tracker_scrobble = tracker_clone.clone();
        let db_start_enrich = db_clone.clone();
        tauri::async_runtime::spawn(async move {
            let resolved_ids = crate::commands::ensure_external_ids(
                &db_start_enrich,
                &req_scrobble.title,
                req_scrobble.category,
                req_scrobble.external_ids,
            )
            .await;
            let _ = tracker_scrobble
                .scrobble(ScrobbleEvent {
                    action: ScrobbleAction::Start,
                    title: req_scrobble.title,
                    category: req_scrobble.category,
                    season_number: req_scrobble.season_number,
                    episode_number: req_scrobble.episode_number,
                    progress_pct: 0.0,
                    external_ids: resolved_ids,
                    completed: false,
                })
                .await;
        });

        tauri::async_runtime::spawn(async move {
            run_embedded_pipe_loop(
                app_clone,
                inner_clone,
                my_generation,
                pipe_name,
                req_clone,
                settings_clone,
                threshold,
                db_clone,
                tracker_clone,
                cmd_rx,
            )
            .await;
        });

        Ok(initial_snapshot)
    }

    pub fn sync_bounds(&self, app: &AppHandle) {
        let host_hwnd = match self.inner.lock() {
            Ok(g) => g.host_hwnd,
            Err(_) => return,
        };
        let Some(host_hwnd) = host_hwnd else {
            return;
        };
        sync_windows_geometry(app, host_hwnd);
    }

    pub fn toggle_fullscreen(&self, app: &AppHandle) -> Result<bool, AppError> {
        let Some(main_win) = app.get_webview_window("main") else {
            return Err(AppError::StorageError {
                message: "Main window not available".to_string(),
            });
        };
        let next = !main_win.is_fullscreen().unwrap_or(false);
        main_win
            .set_fullscreen(next)
            .map_err(|e| AppError::MpvSpawnFailed {
                message: format!("Failed to toggle fullscreen: {e}"),
            })?;
        self.sync_bounds(app);

        if let Ok(mut guard) = self.inner.lock() {
            if let Some(snap) = guard.snapshot.as_mut() {
                snap.is_fullscreen = next;
                emit_state(app, snap);
            }
        }
        Ok(next)
    }

    pub async fn stop(
        &self,
        app: &AppHandle,
        db: &Database,
        tracker: &Arc<dyn TrackerProvider>,
    ) -> Result<f64, AppError> {
        let (final_pos, duration, session_id_opt, request_opt) = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.generation = guard.generation.saturating_add(1);
            if let Some(tx) = guard.cmd_tx.take() {
                let _ = tx.send("{\"command\":[\"quit\"]}\n".to_string());
            }
            if let Some(mut child) = guard.child.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
            let tmp = std::mem::take(&mut guard.temp_files);
            cleanup_temp_files(&tmp);
            let snap = guard.snapshot.take();
            let host = guard.host_hwnd.take();
            if let Some(h) = host {
                destroy_host_window(app, h);
            }
            let pos = snap.as_ref().map(|s| s.current_time).unwrap_or(0.0);
            let dur = snap.as_ref().map(|s| s.duration).unwrap_or(0.0);
            let sid = snap.as_ref().map(|s| s.session_id.clone());
            let req = snap.map(|s| s.request);
            (pos, dur, sid, req)
        };

        teardown_hud_and_restore_main(app);

        if let Some(req) = request_opt {
            let threshold = db
                .get_settings()
                .map(|s| s.scrobble_threshold as f64)
                .unwrap_or(85.0);
            let pct = compute_pct(final_pos, duration);
            let completed = duration > 0.0 && pct >= threshold;
            let _ = db.update_watch_progress(
                &req.plugin_id,
                &req.item_id,
                req.episode_key.as_deref(),
                final_pos,
                duration,
                completed,
            );
            let _ = app.emit(
                "mpv://progress",
                MpvProgressEvent {
                    session_id: session_id_opt.unwrap_or_default(),
                    plugin_id: req.plugin_id.clone(),
                    item_id: req.item_id.clone(),
                    episode_key: req.episode_key.clone(),
                    position_secs: final_pos,
                    duration_secs: duration,
                    paused: true,
                    completed,
                },
            );
            let resolved_ids = crate::commands::ensure_external_ids(
                db,
                &req.title,
                req.category,
                req.external_ids,
            )
            .await;
            let _ = tracker
                .scrobble(ScrobbleEvent {
                    action: ScrobbleAction::Stop,
                    title: req.title,
                    category: req.category,
                    season_number: req.season_number,
                    episode_number: req.episode_number,
                    progress_pct: if completed { pct.max(100.0) } else { pct },
                    external_ids: resolved_ids,
                    completed,
                })
                .await;
        }

        let _ = app.emit(EVENT_EMBEDDED_CLOSED, json!({ "positionSecs": final_pos }));
        Ok(final_pos)
    }

    pub fn stop_sync(&self, app: &AppHandle) {
        {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.generation = guard.generation.saturating_add(1);
            if let Some(tx) = guard.cmd_tx.take() {
                let _ = tx.send("{\"command\":[\"quit\"]}\n".to_string());
            }
            if let Some(mut child) = guard.child.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
            let tmp = std::mem::take(&mut guard.temp_files);
            cleanup_temp_files(&tmp);
            guard.snapshot = None;
            if let Some(h) = guard.host_hwnd.take() {
                destroy_host_window(app, h);
            }
        }
        teardown_hud_and_restore_main(app);
        let _ = app.emit(EVENT_EMBEDDED_CLOSED, json!({ "positionSecs": 0.0 }));
    }

    pub async fn handoff_external(
        &self,
        app: &AppHandle,
        db: &Database,
        tracker: &Arc<dyn TrackerProvider>,
    ) -> Result<LaunchResult, AppError> {
        let req_opt = {
            let guard = self.inner.lock().map_err(|e| AppError::StorageError {
                message: format!("Embedded player lock poisoned: {e}"),
            })?;
            guard.snapshot.as_ref().map(|s| {
                let mut r = s.request.clone();
                if s.current_time >= 10.0 {
                    r.resume_secs = Some(s.current_time);
                }
                r
            })
        };

        let Some(req) = req_opt else {
            return Err(AppError::MpvSpawnFailed {
                message: "No active embedded playback session to hand off".to_string(),
            });
        };

        let _ = self.stop(app, db, tracker).await?;
        let player = WindowsMpvPlayer;
        player.launch(req, db.clone(), tracker.clone(), Some(app.clone()))
    }
}

#[cfg(not(desktop))]
impl EmbeddedMpvManager {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(EmbeddedInner::default())),
        }
    }

    pub fn get_state(&self) -> Option<EmbeddedMpvSnapshot> {
        None
    }

    pub fn send_command(&self, _command: EmbeddedMpvCommand) -> Result<(), AppError> {
        Err(AppError::MpvNotFound {
            install_command: INSTALL_COMMAND.to_string(),
            searched_path: None,
        })
    }

    pub async fn start(
        &self,
        _app: AppHandle,
        _payload: EmbeddedMpvStartPayload,
        _db: Database,
        _tracker: Arc<dyn TrackerProvider>,
        _mpv_stream_url_override: Option<String>,
    ) -> Result<EmbeddedMpvSnapshot, AppError> {
        Err(AppError::MpvNotFound {
            install_command: INSTALL_COMMAND.to_string(),
            searched_path: None,
        })
    }

    pub fn sync_bounds(&self, _app: &AppHandle) {}

    pub fn toggle_fullscreen(&self, _app: &AppHandle) -> Result<bool, AppError> {
        Err(AppError::MpvNotFound {
            install_command: INSTALL_COMMAND.to_string(),
            searched_path: None,
        })
    }

    pub async fn stop(
        &self,
        _app: &AppHandle,
        _db: &Database,
        _tracker: &Arc<dyn TrackerProvider>,
    ) -> Result<f64, AppError> {
        Ok(0.0)
    }

    pub fn stop_sync(&self, _app: &AppHandle) {}

    pub async fn handoff_external(
        &self,
        _app: &AppHandle,
        _db: &Database,
        _tracker: &Arc<dyn TrackerProvider>,
    ) -> Result<LaunchResult, AppError> {
        Err(AppError::MpvNotFound {
            install_command: INSTALL_COMMAND.to_string(),
            searched_path: None,
        })
    }
}

fn sanitize_mpv_hex_color<'a>(raw: &'a str, fallback: &'a str) -> &'a str {
    let trimmed = raw.trim();
    if let Some(hex) = trimmed.strip_prefix('#') {
        if (hex.len() == 6 || hex.len() == 8) && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return trimmed;
        }
    }
    fallback
}

fn serialize_ipc_command(cmd: &EmbeddedMpvCommand) -> String {
    let val = match cmd {
        EmbeddedMpvCommand::TogglePause => json!({ "command": ["cycle", "pause"] }),
        EmbeddedMpvCommand::SeekRelative { delta_secs } => {
            json!({ "command": ["seek", delta_secs, "relative"] })
        }
        EmbeddedMpvCommand::SeekAbsolute { position_secs } => {
            json!({ "command": ["seek", position_secs.max(0.0), "absolute"] })
        }
        EmbeddedMpvCommand::SetVolume { volume } => {
            json!({ "command": ["set_property", "volume", volume.clamp(0.0, 1.0) * 100.0] })
        }
        EmbeddedMpvCommand::ToggleMute => json!({ "command": ["cycle", "mute"] }),
        EmbeddedMpvCommand::SetSpeed { rate } => {
            json!({ "command": ["set_property", "speed", rate.clamp(0.25, 4.0)] })
        }
        EmbeddedMpvCommand::SetAudioTrack { id } => {
            json!({ "command": ["set_property", "aid", id] })
        }
        EmbeddedMpvCommand::SetSubtitleTrack { id } => match id {
            Some(sid) => json!({ "command": ["set_property", "sid", sid] }),
            None => json!({ "command": ["set_property", "sid", "no"] }),
        },
        EmbeddedMpvCommand::SetSubtitleDelay { delay_secs } => {
            json!({ "command": ["set_property", "sub-delay", delay_secs.clamp(-60.0, 60.0)] })
        }
        EmbeddedMpvCommand::SetSubtitleScale { scale } => {
            json!({ "command": ["set_property", "sub-scale", scale.clamp(0.5, 2.5)] })
        }
        EmbeddedMpvCommand::SetSubtitleStyle {
            scale,
            pos,
            color,
            back_color,
            border_size,
            shadow_offset,
            bold,
            override_ass,
        } => {
            let safe_color = sanitize_mpv_hex_color(color, "#FFFFFF");
            let safe_bg = sanitize_mpv_hex_color(back_color, "#00000000");
            let ass_mode = if *override_ass { "force" } else { "no" };
            let lines = [
                json!({ "command": ["set_property", "sub-ass-override", ass_mode] }),
                json!({ "command": ["set_property", "sub-scale", scale.clamp(0.5, 2.5)] }),
                json!({ "command": ["set_property", "sub-pos", (*pos).clamp(0, 100)] }),
                json!({ "command": ["set_property", "sub-color", safe_color] }),
                json!({ "command": ["set_property", "sub-back-color", safe_bg] }),
                json!({ "command": ["set_property", "sub-border-size", border_size.clamp(0.0, 8.0)] }),
                json!({ "command": ["set_property", "sub-shadow-offset", (*shadow_offset).clamp(0, 8)] }),
                json!({ "command": ["set_property", "sub-bold", bold] }),
            ];
            let mut out = String::new();
            for line in lines {
                out.push_str(&line.to_string());
                out.push('\n');
            }
            return out;
        }
        EmbeddedMpvCommand::AddSubtitleFile { path } => {
            json!({ "command": ["sub-add", path, "select"] })
        }
    };
    format!("{val}\n")
}

pub fn build_embedded_mpv_args(
    host_hwnd: isize,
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
        format!("--wid={host_hwnd}"),
        "--hwdec=auto-safe".to_string(),
        "--vo=gpu".to_string(),
        "--osc=no".to_string(),
        "--osd-level=0".to_string(),
        "--no-border".to_string(),
        "--keep-open=yes".to_string(),
        "--input-default-bindings=no".to_string(),
        "--input-vo-keyboard=no".to_string(),
        "--input-cursor=no".to_string(),
        "--cursor-autohide=no".to_string(),
        "--cache=yes".to_string(),
        "--demuxer-max-bytes=50MiB".to_string(),
        "--sub-back-color=#00000000".to_string(),
        "--sub-ass-override=force".to_string(),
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
        for (k, v) in clean_headers {
            match k.as_str() {
                "User-Agent" => args.push(format!("--user-agent={v}")),
                "Referer" => args.push(format!("--referrer={v}")),
                _ => args.push(format!("--http-header-fields-append={k}: {v}")),
            }
        }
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

fn prepare_embedded_spawn_args(
    exe_path: &str,
    host_hwnd: isize,
    request: &PlayRequest,
    pipe_name: &str,
    session_id: &str,
    settings: &AppSettings,
) -> Result<(Vec<String>, Vec<PathBuf>), AppError> {
    let args = build_embedded_mpv_args(host_hwnd, request, pipe_name, settings)?;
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
        for (k, v) in clean_headers {
            match k.as_str() {
                "User-Agent" => conf_body.push_str(&format_mpv_conf_line("user-agent", &v)),
                "Referer" => conf_body.push_str(&format_mpv_conf_line("referrer", &v)),
                _ => {
                    let field = format!("{k}: {v}");
                    conf_body.push_str(&format_mpv_conf_line("http-header-fields-append", &field));
                }
            }
        }
    }

    if let Some(subtitles) = &request.subtitles {
        for sub in prioritize_subtitles_for_pref(subtitles, &settings.preferred_subtitle_lang) {
            let valid_sub = validate_http_url(&sub.url, "subtitle.url")
                .map_err(|reason| AppError::InvalidStreamUrl { reason })?;
            conf_body.push_str(&format_mpv_conf_line("sub-file", &valid_sub));
        }
    }

    let tmp_dir = std::env::temp_dir();
    let conf_path = tmp_dir.join(format!("winstream-embedded-{session_id}.conf"));
    let m3u_path = tmp_dir.join(format!("winstream-embedded-{session_id}.m3u"));

    std::fs::write(&conf_path, conf_body.as_bytes()).map_err(|e| AppError::MpvSpawnFailed {
        message: format!("Failed to write temporary embedded mpv config: {e}"),
    })?;

    let playlist_body = format!("#EXTM3U\n{valid_url}\n");
    if let Err(e) = std::fs::write(&m3u_path, playlist_body.as_bytes()) {
        let _ = std::fs::remove_file(&conf_path);
        return Err(AppError::MpvSpawnFailed {
            message: format!("Failed to write temporary embedded mpv playlist: {e}"),
        });
    }

    let mut compact_args = vec![
        format!("--wid={host_hwnd}"),
        "--hwdec=auto-safe".to_string(),
        "--vo=gpu".to_string(),
        "--osc=no".to_string(),
        "--osd-level=0".to_string(),
        "--no-border".to_string(),
        "--keep-open=yes".to_string(),
        "--input-default-bindings=no".to_string(),
        "--input-vo-keyboard=no".to_string(),
        "--input-cursor=no".to_string(),
        "--cursor-autohide=no".to_string(),
        "--cache=yes".to_string(),
        "--demuxer-max-bytes=50MiB".to_string(),
        "--sub-back-color=#00000000".to_string(),
        "--sub-ass-override=force".to_string(),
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

pub fn is_opaque_track_title(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return true;
    }

    let mut stem = trimmed;
    for ext in [".vtt", ".srt", ".ass", ".ssa", ".sub", ".m3u8", ".txt", ".sup"] {
        if stem.len() > ext.len() {
            let split_at = stem.len() - ext.len();
            if stem.is_char_boundary(split_at) && stem[split_at..].eq_ignore_ascii_case(ext) {
                stem = &stem[..split_at];
                break;
            }
        }
    }

    if stem.chars().any(char::is_whitespace) {
        return false;
    }

    if stem.len() >= 12
        && stem
            .chars()
            .all(|c| c.is_ascii_hexdigit() || c == '-' || c == '_')
    {
        return true;
    }

    if stem.len() >= 20 {
        let digits = stem.chars().filter(char::is_ascii_digit).count();
        let letters = stem.chars().filter(char::is_ascii_alphabetic).count();
        if digits >= 4 && letters >= 4 {
            return true;
        }
    }

    false
}

fn strip_url_query(raw: &str) -> &str {
    let no_query = raw.split('?').next().unwrap_or(raw);
    no_query.split('#').next().unwrap_or(no_query)
}

fn url_basename(raw: &str) -> Option<&str> {
    let base = strip_url_query(raw).trim_end_matches(['/', '\\']);
    base.rsplit(['/', '\\']).next().filter(|seg| !seg.is_empty())
}

fn match_external_subtitle<'a>(
    external_filename: Option<&str>,
    external_subs: &'a [SubtitleTrack],
    ordinal: usize,
) -> Option<&'a SubtitleTrack> {
    if let Some(ext_path) = external_filename.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(found) = external_subs.iter().find(|sub| sub.url == ext_path) {
            return Some(found);
        }
        let ext_no_query = strip_url_query(ext_path);
        if let Some(found) = external_subs
            .iter()
            .find(|sub| strip_url_query(&sub.url) == ext_no_query)
        {
            return Some(found);
        }
        if let Some(ext_name) = url_basename(ext_path) {
            if let Some(found) = external_subs
                .iter()
                .find(|sub| url_basename(&sub.url) == Some(ext_name))
            {
                return Some(found);
            }
        }
    }
    external_subs.get(ordinal)
}

pub fn parse_mpv_tracks(
    data: Option<&Value>,
    external_subs: Option<&[SubtitleTrack]>,
) -> (Vec<MpvTrackInfo>, Vec<MpvTrackInfo>) {
    let mut audio = Vec::new();
    let mut subs = Vec::new();
    let Some(arr) = data.and_then(Value::as_array) else {
        return (audio, subs);
    };
    let ext_list = external_subs.unwrap_or(&[]);
    let mut external_sub_idx = 0usize;

    for entry in arr {
        let Some(id) = entry.get("id").and_then(Value::as_i64) else {
            continue;
        };
        let t_type = entry
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let mut title = entry
            .get("title")
            .and_then(Value::as_str)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let mut lang = entry
            .get("lang")
            .and_then(Value::as_str)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let selected = entry
            .get("selected")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let external = entry
            .get("external")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let external_filename = entry.get("external-filename").and_then(Value::as_str);

        if t_type == "sub" && external {
            if let Some(matched) =
                match_external_subtitle(external_filename, ext_list, external_sub_idx)
            {
                if lang.is_none() {
                    lang = matched
                        .lang
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty() && !is_opaque_track_title(s))
                        .map(ToString::to_string);
                }
                if title.as_deref().is_none_or(is_opaque_track_title) {
                    let candidate = matched.label.trim();
                    if !candidate.is_empty() && !is_opaque_track_title(candidate) {
                        title = Some(candidate.to_string());
                    }
                }
            }
            external_sub_idx += 1;
        }

        if title.as_deref().is_some_and(is_opaque_track_title) {
            title = None;
        }

        let info = MpvTrackInfo {
            id,
            track_type: t_type.clone(),
            title,
            lang,
            selected,
            external,
        };
        match t_type.as_str() {
            "audio" => audio.push(info),
            "sub" => subs.push(info),
            _ => {}
        }
    }
    (audio, subs)
}

fn redact_http_urls(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        let http_pos = rest.find("http://");
        let https_pos = rest.find("https://");
        let next = match (http_pos, https_pos) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };
        let Some(start) = next else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..start]);
        let after = &rest[start..];
        let end = after
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ')' | ']'))
            .unwrap_or(after.len());
        rest = &after[end..];
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn truncate_utf8(s: &str, max_chars: usize) -> String {
    match s.char_indices().nth(max_chars) {
        Some((idx, _)) => format!("{}…", s[..idx].trim_end()),
        None => s.to_string(),
    }
}

fn extract_http_status_detail(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    for marker in ["http error ", "server returned "] {
        if let Some(pos) = lower.find(marker) {
            let tail = text[pos + marker.len()..].trim();
            let mut parts = tail.split_whitespace();
            let code_tok = parts.next().unwrap_or("");
            let code_digits: String = code_tok.chars().take_while(char::is_ascii_digit).collect();
            if code_digits.len() == 3 {
                if let Ok(code) = code_digits.parse::<u16>() {
                    if (400..=599).contains(&code) {
                        let reason_tokens: Vec<&str> = parts
                            .take(4)
                            .take_while(|t| !t.starts_with("http://") && !t.starts_with("https://"))
                            .map(|t| t.trim_matches(|c: char| matches!(c, ',' | '.' | ':' | ';')))
                            .filter(|t| !t.is_empty())
                            .collect();
                        if reason_tokens.is_empty() {
                            return Some(format!("HTTP {code}"));
                        }
                        return Some(truncate_utf8(
                            &format!("HTTP {code} {}", reason_tokens.join(" ")),
                            120,
                        ));
                    }
                }
            }
        }
    }
    None
}

pub(crate) fn extract_mpv_error_detail(prefix: &str, level: &str, text: &str) -> Option<String> {
    let norm_level = level.trim().to_ascii_lowercase();
    let norm_prefix = prefix.trim().to_ascii_lowercase();
    let is_severe = matches!(norm_level.as_str(), "error" | "fatal");
    let is_media_warn = norm_level == "warn"
        && matches!(
            norm_prefix.as_str(),
            "ffmpeg" | "lavf" | "stream" | "demux" | "cplayer" | "ytdl_hook"
        );
    if !is_severe && !is_media_warn {
        return None;
    }

    let cleaned = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.is_empty() {
        return None;
    }

    if let Some(http_detail) = extract_http_status_detail(&cleaned) {
        return Some(http_detail);
    }

    let redacted = redact_http_urls(&cleaned);
    let redacted = redacted
        .trim_matches(|c: char| matches!(c, ':' | '-' | ' '))
        .trim();
    if redacted.is_empty() {
        return None;
    }

    let lower = redacted.to_ascii_lowercase();
    if lower == "failed to open" || lower == "failed to open." || lower == "loading failed" {
        return None;
    }

    const RECOGNIZED_PATTERNS: &[&str] = &[
        "timed out",
        "name or service not known",
        "failed to resolve",
        "connection refused",
        "connection reset",
        "tls",
        "ssl",
        "failed to recognize file format",
        "invalid data found",
        "end of file",
    ];
    if RECOGNIZED_PATTERNS.iter().any(|p| lower.contains(p)) {
        return Some(truncate_utf8(redacted, 120));
    }

    None
}

pub(crate) fn is_premature_eof(
    duration: f64,
    max_observed_pos: f64,
    initial_pos: f64,
    had_playback_restart: bool,
) -> bool {
    if duration <= 15.0 || !duration.is_finite() {
        return false;
    }
    if !had_playback_restart {
        return true;
    }
    let advanced = (max_observed_pos - initial_pos).max(0.0);
    advanced < 2.0 && max_observed_pos < duration - 15.0
}

pub(crate) fn is_hard_stream_http_error(detail: &str) -> bool {
    let Some(rest) = detail.trim().strip_prefix("HTTP ") else {
        return false;
    };
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    if digits.len() != 3 {
        return false;
    }
    digits
        .parse::<u16>()
        .is_ok_and(|code| matches!(code, 401 | 403 | 404 | 410 | 429 | 451 | 500..=599))
}

pub(crate) fn format_embedded_mpv_error(file_error: &str, last_detail: Option<&str>) -> String {
    let chosen = last_detail
        .map(str::trim)
        .filter(|d| !d.is_empty() && !d.eq_ignore_ascii_case(file_error))
        .unwrap_or_else(|| file_error.trim());
    let chosen = if chosen.is_empty() {
        "stream failed to load"
    } else {
        chosen
    };
    format!("mpv failed to open stream ({chosen}). Try another source or Pop-out to external mpv.")
}

#[cfg(desktop)]
fn emit_state(app: &AppHandle, snapshot: &EmbeddedMpvSnapshot) {
    let _ = app.emit(EVENT_EMBEDDED_STATE, snapshot);
}

#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
async fn run_embedded_pipe_loop(
    app: AppHandle,
    inner: Arc<Mutex<EmbeddedInner>>,
    my_generation: u64,
    pipe_name: String,
    request: PlayRequest,
    settings: AppSettings,
    threshold_pct: f64,
    db: Database,
    tracker: Arc<dyn TrackerProvider>,
    mut cmd_rx: mpsc::UnboundedReceiver<String>,
) {
    use tokio::net::windows::named_pipe::ClientOptions;

    let mut client = None;
    for _ in 0..100 {
        {
            if let Ok(g) = inner.lock() {
                if g.generation != my_generation {
                    return;
                }
            }
        }
        match ClientOptions::new().open(&pipe_name) {
            Ok(c) => {
                client = Some(c);
                break;
            }
            Err(_) => {
                tokio::time::sleep(Duration::from_millis(80)).await;
            }
        }
    }

    let Some(pipe) = client else {
        eprintln!("[WinStream embedded-mpv] Failed to connect to IPC pipe '{pipe_name}' after 8s");
        let should_emit = inner
            .lock()
            .ok()
            .and_then(|mut g| {
                if g.generation != my_generation {
                    return None;
                }
                if let Some(snap) = g.snapshot.as_mut() {
                    snap.buffering = false;
                    snap.playing = false;
                    snap.error_msg = Some(
                        "Embedded mpv IPC pipe did not respond in time. Try Pop-out to external mpv."
                            .to_string(),
                    );
                }
                g.snapshot.clone()
            });
        if let Some(snap) = should_emit {
            emit_state(&app, &snap);
        }
        return;
    };

    let (reader, mut writer) = tokio::io::split(pipe);
    let observe_cmds = concat!(
        r#"{"command":["request_log_messages","warn"]}"#,
        "\n",
        r#"{"command":["observe_property",1,"time-pos"]}"#,
        "\n",
        r#"{"command":["observe_property",2,"duration"]}"#,
        "\n",
        r#"{"command":["observe_property",3,"pause"]}"#,
        "\n",
        r#"{"command":["observe_property",4,"paused-for-cache"]}"#,
        "\n",
        r#"{"command":["observe_property",5,"core-idle"]}"#,
        "\n",
        r#"{"command":["observe_property",6,"volume"]}"#,
        "\n",
        r#"{"command":["observe_property",7,"mute"]}"#,
        "\n",
        r#"{"command":["observe_property",8,"speed"]}"#,
        "\n",
        r#"{"command":["observe_property",9,"demuxer-cache-time"]}"#,
        "\n",
        r#"{"command":["observe_property",10,"track-list"]}"#,
        "\n",
        r#"{"command":["observe_property",11,"eof-reached"]}"#,
        "\n",
        r#"{"command":["observe_property",12,"chapter-list"]}"#,
        "\n",
        r#"{"command":["observe_property",13,"sub-delay"]}"#,
        "\n",
        r#"{"command":["observe_property",14,"sub-scale"]}"#,
        "\n"
    );
    if let Err(e) = writer.write_all(observe_cmds.as_bytes()).await {
        eprintln!("[WinStream embedded-mpv] Failed to write observe_property commands: {e}");
        return;
    }
    let _ = writer.flush().await;

    let mut buf_reader = BufReader::new(reader);
    let mut raw_line = Vec::<u8>::with_capacity(4096);
    let mut last_flush = Instant::now();
    let mut last_emit = Instant::now();
    let mut last_paused = false;
    let mut completed = inner
        .lock()
        .ok()
        .and_then(|g| {
            g.snapshot.as_ref().and_then(|s| {
                request.episode_key.as_ref().and_then(|key| {
                    s.episodes
                        .iter()
                        .find(|e| e.episode_key == *key)
                        .map(|e| e.completed)
                })
            })
        })
        .unwrap_or(false);
    let mut paused_for_cache = false;
    let mut core_idle = true;
    let mut eof_reached = false;
    let mut force_time_emit = false;
    let mut saved_audio_langs: Vec<String> = Vec::new();
    let mut applied_initial_sub_pref = false;
    let mut scrobbled_completed = false;
    let mut last_error_detail: Option<String> = None;
    let initial_start_pos = request.resume_secs.filter(|&s| s >= 10.0).unwrap_or(0.0);
    let mut max_observed_time_pos = initial_start_pos;
    let mut had_playback_restart = false;

    loop {
        tokio::select! {
            maybe_cmd = cmd_rx.recv() => {
                let Some(cmd_line) = maybe_cmd else {
                    break;
                };
                if let Err(e) = writer.write_all(cmd_line.as_bytes()).await {
                    eprintln!("[WinStream embedded-mpv] Failed to write command to IPC pipe: {e}");
                    break;
                }
                let _ = writer.flush().await;
            }
            read_res = buf_reader.read_until(b'\n', &mut raw_line) => {
                match read_res {
                    Ok(0) => {
                        eprintln!("[WinStream embedded-mpv] IPC pipe EOF");
                        break;
                    }
                    Err(e) => {
                        eprintln!("[WinStream embedded-mpv] IPC pipe read error: {e}");
                        break;
                    }
                    Ok(_) => {}
                }
                let line = String::from_utf8_lossy(&raw_line);
                let parsed = serde_json::from_str::<Value>(line.trim_end());
                raw_line.clear();
                let Ok(msg) = parsed else {
                    continue;
                };
                let event = msg.get("event").and_then(Value::as_str).unwrap_or("");
                if event == "seek" {
                    force_time_emit = true;
                    continue;
                }
                if event == "start-file" {
                    last_error_detail = None;
                    continue;
                }
                if event == "log-message" {
                    let prefix = msg.get("prefix").and_then(Value::as_str).unwrap_or("");
                    let level = msg.get("level").and_then(Value::as_str).unwrap_or("");
                    let text = msg.get("text").and_then(Value::as_str).unwrap_or("");
                    if let Some(detail) = extract_mpv_error_detail(prefix, level, text) {
                        let keep_existing_http = last_error_detail
                            .as_deref()
                            .is_some_and(|prev| prev.starts_with("HTTP "))
                            && !detail.starts_with("HTTP ");
                        if !keep_existing_http {
                            last_error_detail = Some(detail);
                        }
                    }
                    continue;
                }
                if event == "playback-restart" {
                    force_time_emit = true;
                    core_idle = false;
                    had_playback_restart = true;
                    last_error_detail = None;
                    let snap_opt = inner.lock().ok().and_then(|mut g| {
                        if g.generation != my_generation {
                            return None;
                        }
                        let snap = g.snapshot.as_mut()?;
                        let next_buffering = !eof_reached && paused_for_cache;
                        if snap.buffering && !next_buffering {
                            snap.buffering = false;
                            return Some(snap.clone());
                        }
                        None
                    });
                    if let Some(snap) = snap_opt {
                        last_emit = Instant::now();
                        emit_state(&app, &snap);
                    }
                    continue;
                }
                if event == "end-file" {
                    let reason = msg.get("reason").and_then(Value::as_str).unwrap_or("");
                    if reason == "error" {
                        let file_err = msg
                            .get("file_error")
                            .and_then(Value::as_str)
                            .unwrap_or("stream failed to load");
                        let formatted_err =
                            format_embedded_mpv_error(file_err, last_error_detail.as_deref());
                        let is_hard_http = last_error_detail
                            .as_deref()
                            .is_some_and(is_hard_stream_http_error);
                        let mut matched_source_label: Option<String> = None;
                        let snap_opt = inner.lock().ok().and_then(|mut g| {
                            if g.generation != my_generation {
                                return None;
                            }
                            if let Some(snap) = g.snapshot.as_mut() {
                                matched_source_label = snap
                                    .sources
                                    .iter()
                                    .find(|s| s.url == request.stream_url)
                                    .map(|s| s.label.clone());
                                snap.buffering = false;
                                snap.playing = false;
                                snap.error_msg = Some(formatted_err.clone());
                            }
                            g.snapshot.clone()
                        });
                        if is_hard_http {
                            let state = app.state::<crate::commands::AppState>();
                            state.record_stream_playback_failure(
                                &request.plugin_id,
                                &request.item_id,
                                &request.stream_url,
                                request.headers.as_ref(),
                                matched_source_label.as_deref(),
                            );
                        }
                        if let Some(snap) = snap_opt {
                            emit_state(&app, &snap);
                        }
                    }
                    continue;
                }
                if event != "property-change" {
                    continue;
                }

                let prop = msg.get("name").and_then(Value::as_str).unwrap_or("");
                let data = msg.get("data");
                let mut immediate_emit = false;
                let mut significant_flush = false;
                let mut pause_scrobble: Option<(bool, f64, f64)> = None;
                let mut pending_audio_langs: Option<Vec<String>> = None;
                let mut pending_initial_sub_id: Option<i64> = None;
                let mut premature_eof_failure: Option<Option<String>> = None;

                let updated_snapshot = inner.lock().ok().and_then(|mut g| {
                    if g.generation != my_generation {
                        return None;
                    }
                    let snap = g.snapshot.as_mut()?;

                    let prev_buffering = snap.buffering;

                    match prop {
                        "time-pos" => {
                            if let Some(pos) = data.and_then(Value::as_f64) {
                                let clamped = pos.max(0.0);
                                if clamped > max_observed_time_pos {
                                    max_observed_time_pos = clamped;
                                }
                                if clamped > snap.current_time && snap.playing && !paused_for_cache && !eof_reached {
                                    core_idle = false;
                                }
                                snap.current_time = clamped;
                                if force_time_emit {
                                    immediate_emit = true;
                                    force_time_emit = false;
                                }
                            }
                        }
                        "duration" => {
                            if let Some(dur) = data.and_then(Value::as_f64) {
                                snap.duration = dur.max(0.0);
                                immediate_emit = true;
                            }
                        }
                        "pause" => {
                            if let Some(p) = data.and_then(Value::as_bool) {
                                snap.playing = !p;
                                if p != last_paused {
                                    last_paused = p;
                                    immediate_emit = true;
                                    significant_flush = true;
                                    pause_scrobble = Some((p, snap.current_time, snap.duration));
                                }
                            }
                        }
                        "paused-for-cache" => {
                            paused_for_cache = data.and_then(Value::as_bool).unwrap_or(false);
                            immediate_emit = true;
                        }
                        "core-idle" => {
                            core_idle = data.and_then(Value::as_bool).unwrap_or(false);
                            immediate_emit = true;
                        }
                        "volume" => {
                            if let Some(v) = data.and_then(Value::as_f64) {
                                snap.volume = (v / 100.0).clamp(0.0, 1.0);
                                immediate_emit = true;
                            }
                        }
                        "mute" => {
                            if let Some(m) = data.and_then(Value::as_bool) {
                                snap.muted = m;
                                immediate_emit = true;
                            }
                        }
                        "speed" => {
                            if let Some(spd) = data.and_then(Value::as_f64) {
                                snap.speed = spd;
                                immediate_emit = true;
                            }
                        }
                        "demuxer-cache-time" => {
                            if let Some(ahead) = data.and_then(Value::as_f64) {
                                snap.buffered_end = (snap.current_time + ahead.max(0.0)).max(snap.current_time);
                            }
                        }
                        "track-list" => {
                            let (audio, subs) =
                                parse_mpv_tracks(data, request.subtitles.as_deref());
                            let mut detected: Vec<String> = Vec::new();
                            for trk in &audio {
                                if let Some(ref lang_raw) = trk.lang {
                                    if let Some(norm) =
                                        crate::stremio::normalize_audio_language_token(lang_raw)
                                    {
                                        if !detected
                                            .iter()
                                            .any(|d| d.eq_ignore_ascii_case(&norm))
                                        {
                                            detected.push(norm);
                                        }
                                        continue;
                                    }
                                }
                                if let Some(ref title_raw) = trk.title {
                                    for norm in crate::stremio::extract_audio_languages_from_source_label(title_raw) {
                                        if !detected
                                            .iter()
                                            .any(|d| d.eq_ignore_ascii_case(&norm))
                                        {
                                            detected.push(norm);
                                        }
                                    }
                                }
                            }
                            if !detected.is_empty() && detected != saved_audio_langs {
                                saved_audio_langs = detected.clone();
                                pending_audio_langs = Some(detected);
                            }
                            if !applied_initial_sub_pref && !subs.is_empty() {
                                applied_initial_sub_pref = true;
                                if settings.audio_preference == AudioPreference::Sub
                                    && !settings.preferred_subtitle_lang.eq_ignore_ascii_case("off")
                                {
                                    let pref = &settings.preferred_subtitle_lang;
                                    let has_matching_selected = subs.iter().any(|t| {
                                        t.selected
                                            && (t
                                                .lang
                                                .as_deref()
                                                .is_some_and(|l| lang_matches_code(l, pref))
                                                || t.title
                                                    .as_deref()
                                                    .is_some_and(|tl| lang_matches_code(tl, pref)))
                                    });
                                    if !has_matching_selected {
                                        if let Some(matched_sub) = subs.iter().find(|t| {
                                            t.lang
                                                .as_deref()
                                                .is_some_and(|l| lang_matches_code(l, pref))
                                                || t.title
                                                    .as_deref()
                                                    .is_some_and(|tl| lang_matches_code(tl, pref))
                                        }) {
                                            pending_initial_sub_id = Some(matched_sub.id);
                                        }
                                    }
                                }
                            }
                            snap.audio_tracks = audio;
                            snap.subtitle_tracks = subs;
                            immediate_emit = true;
                        }
                        "eof-reached" => {
                            if data.and_then(Value::as_bool) == Some(true) {
                                if is_premature_eof(
                                    snap.duration,
                                    max_observed_time_pos,
                                    initial_start_pos,
                                    had_playback_restart,
                                ) {
                                    eof_reached = true;
                                    snap.buffering = false;
                                    snap.playing = false;
                                    snap.error_msg = Some(format_embedded_mpv_error(
                                        "stream ended before playback started",
                                        last_error_detail.as_deref(),
                                    ));
                                    premature_eof_failure = Some(
                                        snap.sources
                                            .iter()
                                            .find(|s| s.url == request.stream_url)
                                            .map(|s| s.label.clone()),
                                    );
                                    immediate_emit = true;
                                } else {
                                    eof_reached = true;
                                    if snap.duration > 0.0 {
                                        snap.current_time = snap.duration;
                                    }
                                    snap.playing = false;
                                    completed = true;
                                    immediate_emit = true;
                                    significant_flush = true;
                                }
                            } else {
                                eof_reached = false;
                            }
                        }
                        "chapter-list" => {
                            let mut chapters = Vec::new();
                            if let Some(arr) = data.and_then(Value::as_array) {
                                for entry in arr {
                                    let title = entry
                                        .get("title")
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .trim()
                                        .to_string();
                                    let time_secs = entry
                                        .get("time")
                                        .and_then(Value::as_f64)
                                        .unwrap_or(-1.0);
                                    if time_secs >= 0.0 && time_secs.is_finite() {
                                        chapters.push(MpvChapterInfo { title, time_secs });
                                    }
                                }
                            }
                            snap.chapters = chapters;
                            immediate_emit = true;
                        }
                        "sub-delay" => {
                            if let Some(d) = data.and_then(Value::as_f64) {
                                snap.subtitle_delay = d;
                                immediate_emit = true;
                            }
                        }
                        "sub-scale" => {
                            if let Some(sc) = data.and_then(Value::as_f64) {
                                snap.subtitle_scale = sc;
                                immediate_emit = true;
                            }
                        }
                        _ => {}
                    }

                    let prev_completed = completed;
                    snap.buffering = !eof_reached && (paused_for_cache || (core_idle && snap.playing));
                    if snap.buffering != prev_buffering {
                        immediate_emit = true;
                    }
                    if snap.duration > 0.0 && compute_pct(snap.current_time, snap.duration) >= threshold_pct {
                        completed = true;
                    }
                    if !prev_completed && completed {
                        immediate_emit = true;
                        significant_flush = true;
                        if !scrobbled_completed {
                            scrobbled_completed = true;
                            pause_scrobble = Some((true, snap.current_time, snap.duration));
                        }
                    }
                    if let Some(ref active_ep_key) = request.episode_key {
                        if let Some(ep) = snap
                            .episodes
                            .iter_mut()
                            .find(|e| e.episode_key == *active_ep_key)
                        {
                            ep.position_secs = snap.current_time;
                            if snap.duration > 0.0 {
                                ep.duration_secs = snap.duration;
                            }
                            if completed {
                                ep.completed = true;
                            }
                        }
                    }
                    if snap.error_msg.is_some() && !snap.buffering && snap.playing {
                        snap.error_msg = None;
                    }

                    Some(snap.clone())
                });

                if let Some(matched_label) = premature_eof_failure {
                    let state = app.state::<crate::commands::AppState>();
                    state.record_stream_playback_failure(
                        &request.plugin_id,
                        &request.item_id,
                        &request.stream_url,
                        request.headers.as_ref(),
                        matched_label.as_deref(),
                    );
                }

                if let Some(sub_id) = pending_initial_sub_id {
                    let cmd_line =
                        format!("{}\n", json!({ "command": ["set_property", "sid", sub_id] }));
                    if writer.write_all(cmd_line.as_bytes()).await.is_ok() {
                        let _ = writer.flush().await;
                    }
                }

                if let Some(langs) = pending_audio_langs {
                    let _ = db.update_media_audio_languages(
                        &request.plugin_id,
                        &request.item_id,
                        &langs,
                    );
                }

                if let Some((is_paused, pos, dur)) = pause_scrobble {
                    let pct = compute_pct(pos, dur);
                    let action = if scrobbled_completed && completed {
                        ScrobbleAction::Stop
                    } else if is_paused {
                        ScrobbleAction::Pause
                    } else {
                        ScrobbleAction::Start
                    };
                    let tracker_evt = tracker.clone();
                    let db_evt = db.clone();
                    let req_title = request.title.clone();
                    let req_cat = request.category;
                    let req_se = request.season_number;
                    let req_ep = request.episode_number;
                    let req_ids = request.external_ids.clone();
                    tauri::async_runtime::spawn(async move {
                        let resolved_ids = crate::commands::ensure_external_ids(
                            &db_evt,
                            &req_title,
                            req_cat,
                            req_ids,
                        )
                        .await;
                        let _ = tracker_evt
                            .scrobble(ScrobbleEvent {
                                action,
                                title: req_title,
                                category: req_cat,
                                season_number: req_se,
                                episode_number: req_ep,
                                progress_pct: if completed { pct.max(100.0) } else { pct },
                                external_ids: resolved_ids,
                                completed,
                            })
                            .await;
                    });
                }

                if let Some(snap) = updated_snapshot {
                    if immediate_emit || last_emit.elapsed() >= Duration::from_millis(250) {
                        last_emit = Instant::now();
                        emit_state(&app, &snap);
                    }
                    if significant_flush || last_flush.elapsed() >= Duration::from_secs(5) {
                        last_flush = Instant::now();
                        let _ = db.update_watch_progress(
                            &request.plugin_id,
                            &request.item_id,
                            request.episode_key.as_deref(),
                            snap.current_time,
                            snap.duration,
                            completed,
                        );
                        let _ = app.emit(
                            "mpv://progress",
                            MpvProgressEvent {
                                session_id: snap.session_id.clone(),
                                plugin_id: request.plugin_id.clone(),
                                item_id: request.item_id.clone(),
                                episode_key: request.episode_key.clone(),
                                position_secs: snap.current_time,
                                duration_secs: snap.duration,
                                paused: !snap.playing,
                                completed,
                            },
                        );
                    }
                }
            }
        }
    }
}

#[cfg(all(desktop, not(windows)))]
#[allow(clippy::too_many_arguments)]
async fn run_embedded_pipe_loop(
    _app: AppHandle,
    _inner: Arc<Mutex<EmbeddedInner>>,
    _my_generation: u64,
    _pipe_name: String,
    _request: PlayRequest,
    _settings: AppSettings,
    _threshold_pct: f64,
    _db: Database,
    _tracker: Arc<dyn TrackerProvider>,
    _cmd_rx: mpsc::UnboundedReceiver<String>,
) {
}

#[cfg(desktop)]
async fn ensure_hud_window(app: &AppHandle) -> Result<(), AppError> {
    if let Some(existing) = app.get_webview_window(PLAYER_HUD_LABEL) {
        let _ = existing.show();
        return Ok(());
    }

    let Some(main_win) = app.get_webview_window("main") else {
        return Err(AppError::StorageError {
            message: "Main window not available".to_string(),
        });
    };

    let hud_builder = WebviewWindowBuilder::new(
        app,
        PLAYER_HUD_LABEL,
        WebviewUrl::App("index.html?mode=player-hud".into()),
    )
    .title("WinStream Player HUD")
    .decorations(false)
    .transparent(true)
    .shadow(false)
    .skip_taskbar(true)
    .resizable(false)
    .visible(false)
    .parent(&main_win)
    .map_err(|e| AppError::MpvSpawnFailed {
        message: format!("Failed to attach HUD window to main window: {e}"),
    })?;

    #[cfg(windows)]
    let hud_builder = hud_builder.no_redirection_bitmap(true);

    let hud = hud_builder.build().map_err(|e| AppError::MpvSpawnFailed {
        message: format!("Failed to create player HUD overlay window: {e}"),
    })?;

    let app_close = app.clone();
    hud.on_window_event(move |event| {
        if let tauri::WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            let state = app_close.state::<crate::commands::AppState>();
            state.embedded.stop_sync(&app_close);
        }
    });

    Ok(())
}

#[cfg(desktop)]
fn teardown_hud_and_restore_main(app: &AppHandle) {
    if let Some(hud) = app.get_webview_window(PLAYER_HUD_LABEL) {
        let _ = hud.destroy();
    }
    if let Some(main_win) = app.get_webview_window("main") {
        if main_win.is_fullscreen().unwrap_or(false) {
            let _ = main_win.set_fullscreen(false);
        }
        let _ = main_win.set_focus();
    }
}

#[cfg(windows)]
async fn create_host_window_async(app: &AppHandle) -> Result<isize, AppError> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let app_ui = app.clone();
    app.run_on_main_thread(move || {
        let _ = tx.send(create_host_child_on_main_thread(&app_ui));
    })
    .map_err(|e| AppError::MpvSpawnFailed {
        message: format!("Failed to schedule Win32 video host creation: {e}"),
    })?;

    rx.await
        .map_err(|_| AppError::MpvSpawnFailed {
            message: "UI thread dropped before creating video host".to_string(),
        })?
        .map_err(|msg| AppError::MpvSpawnFailed { message: msg })
}

#[cfg(not(windows))]
async fn create_host_window_async(_app: &AppHandle) -> Result<isize, AppError> {
    Err(AppError::MpvSpawnFailed {
        message: "Embedded mpv --wid is only implemented on Windows".to_string(),
    })
}

#[cfg(windows)]
fn is_valid_hwnd(raw: isize) -> bool {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::IsWindow;
    if raw == 0 {
        return false;
    }
    unsafe { IsWindow(raw as HWND) != 0 }
}

#[cfg(not(windows))]
fn is_valid_hwnd(_raw: isize) -> bool {
    false
}

#[cfg(windows)]
fn destroy_host_window(app: &AppHandle, raw_hwnd: isize) {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::DestroyWindow;
    let _ = app.run_on_main_thread(move || unsafe {
        if raw_hwnd != 0 {
            let _ = DestroyWindow(raw_hwnd as HWND);
        }
    });
}

#[cfg(not(windows))]
fn destroy_host_window(_app: &AppHandle, _raw_hwnd: isize) {}

#[cfg(windows)]
unsafe extern "system" fn host_wnd_proc(
    hwnd: windows_sys::Win32::Foundation::HWND,
    msg: u32,
    wparam: windows_sys::Win32::Foundation::WPARAM,
    lparam: windows_sys::Win32::Foundation::LPARAM,
) -> windows_sys::Win32::Foundation::LRESULT {
    windows_sys::Win32::UI::WindowsAndMessaging::DefWindowProcW(hwnd, msg, wparam, lparam)
}

#[cfg(windows)]
fn create_host_child_on_main_thread(app: &AppHandle) -> Result<isize, String> {
    use std::sync::Once;
    use windows_sys::Win32::Foundation::{HWND, RECT};
    use windows_sys::Win32::Graphics::Gdi::{GetStockObject, BLACK_BRUSH};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, GetClientRect, RegisterClassW, SetWindowPos, HWND_TOP, SWP_NOACTIVATE,
        SWP_SHOWWINDOW, WNDCLASSW, WS_CHILD, WS_CLIPSIBLINGS, WS_VISIBLE,
    };

    static REGISTER_ONCE: Once = Once::new();
    let class_name: Vec<u16> = "WinStreamMpvHost\0".encode_utf16().collect();

    let main_win = app
        .get_webview_window("main")
        .ok_or_else(|| "Main window not found".to_string())?;
    let raw_parent = main_win
        .hwnd()
        .map_err(|e| format!("Failed to obtain main HWND: {e}"))?;
    let parent_hwnd = raw_parent.0 as HWND;

    unsafe {
        let hinstance = GetModuleHandleW(std::ptr::null());
        REGISTER_ONCE.call_once(|| {
            let wc = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(host_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinstance,
                hIcon: std::ptr::null_mut(),
                hCursor: std::ptr::null_mut(),
                hbrBackground: GetStockObject(BLACK_BRUSH),
                lpszMenuName: std::ptr::null(),
                lpszClassName: class_name.as_ptr(),
            };
            RegisterClassW(&wc);
        });

        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 1280,
            bottom: 800,
        };
        let _ = GetClientRect(parent_hwnd, &mut rect);
        let width = (rect.right - rect.left).max(1);
        let height = (rect.bottom - rect.top).max(1);

        let host = CreateWindowExW(
            0,
            class_name.as_ptr(),
            std::ptr::null(),
            WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS,
            0,
            0,
            width,
            height,
            parent_hwnd,
            std::ptr::null_mut(),
            hinstance,
            std::ptr::null(),
        );
        if host.is_null() {
            return Err("CreateWindowExW failed for mpv host window".to_string());
        }
        SetWindowPos(
            host,
            HWND_TOP,
            0,
            0,
            width,
            height,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        Ok(host as isize)
    }
}

#[cfg(windows)]
fn sync_windows_geometry(app: &AppHandle, raw_host: isize) {
    use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetClientRect, IsIconic, MoveWindow, SetWindowPos, ShowWindow, HWND_TOP, SWP_FRAMECHANGED,
        SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE,
    };

    let app_ui = app.clone();
    let _ = app.run_on_main_thread(move || {
        let Some(main_win) = app_ui.get_webview_window("main") else {
            return;
        };
        let Ok(raw_main) = main_win.hwnd() else {
            return;
        };
        let main_hwnd = raw_main.0 as HWND;
        let host_hwnd = raw_host as HWND;

        unsafe {
            let minimized = IsIconic(main_hwnd) != 0 || !main_win.is_visible().unwrap_or(true);
            let hud_hwnd = app_ui
                .get_webview_window(PLAYER_HUD_LABEL)
                .and_then(|w| w.hwnd().ok())
                .map(|h| h.0 as HWND);

            if minimized {
                if let Some(hud) = hud_hwnd {
                    ShowWindow(hud, SW_HIDE);
                }
                return;
            }

            let mut rect = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if GetClientRect(main_hwnd, &mut rect) == 0 {
                return;
            }
            let width = (rect.right - rect.left).max(1);
            let height = (rect.bottom - rect.top).max(1);

            let _ = MoveWindow(host_hwnd, 0, 0, width, height, 1);
            SetWindowPos(
                host_hwnd,
                HWND_TOP,
                0,
                0,
                width,
                height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );

            if let Some(hud) = hud_hwnd {
                let mut pt = POINT { x: 0, y: 0 };
                let _ = ClientToScreen(main_hwnd, &mut pt);
                SetWindowPos(
                    hud,
                    HWND_TOP,
                    pt.x,
                    pt.y,
                    width,
                    height,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_FRAMECHANGED,
                );
            }
        }
    });
}

#[cfg(not(windows))]
fn sync_windows_geometry(_app: &AppHandle, _raw_host: isize) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{MediaCategory, QualityBadge, StreamType};

    #[test]
    fn parses_mpv_track_list_and_builds_embedded_args() {
        let track_json = json!([
            { "id": 1, "type": "video", "selected": true },
            { "id": 1, "type": "audio", "title": "Hindi DDP 5.1", "lang": "hi", "selected": true, "external": false },
            { "id": 2, "type": "audio", "title": "English AAC", "lang": "en", "selected": false, "external": false },
            { "id": 1, "type": "sub", "title": "English", "lang": "en", "selected": true, "external": true }
        ]);
        let (audio, subs) = parse_mpv_tracks(Some(&track_json), None);
        assert_eq!(audio.len(), 2);
        assert_eq!(audio[0].lang.as_deref(), Some("hi"));
        assert!(audio[0].selected);
        assert_eq!(subs.len(), 1);
        assert!(subs[0].external);

        let req = PlayRequest {
            plugin_id: "demo".to_string(),
            plugin_name: "Demo".to_string(),
            item_id: "vid1".to_string(),
            title: "Panchayat".to_string(),
            episode_key: Some("S01E01".to_string()),
            episode_title: Some("Gram Panchayat".to_string()),
            season_number: Some(1),
            episode_number: Some(1),
            category: MediaCategory::Series,
            stream_url: "https://cdn.example.com/video.mkv".to_string(),
            stream_type: StreamType::Mp4,
            quality: QualityBadge::Fhd1080p,
            poster_url: None,
            headers: None,
            subtitles: None,
            resume_secs: Some(42.0),
            external_ids: None,
        };
        let args = build_embedded_mpv_args(
            123456,
            &req,
            r"\\.\pipe\winstream-embedded-test",
            &AppSettings::default(),
        )
        .unwrap();
        assert!(args.contains(&"--wid=123456".to_string()));
        assert!(args.contains(&"--hwdec=auto-safe".to_string()));
        assert!(args.contains(&"--osc=no".to_string()));
        assert!(args.contains(&"--input-default-bindings=no".to_string()));
        assert!(args.contains(&"--start=42".to_string()));
    }

    #[test]
    fn deserializes_camel_case_embedded_mpv_commands_and_serializes_seek_ipc() {
        let seek_rel: EmbeddedMpvCommand =
            serde_json::from_str(r#"{"type":"seekRelative","deltaSecs":-10.0}"#).unwrap();
        let seek_abs: EmbeddedMpvCommand =
            serde_json::from_str(r#"{"type":"seekAbsolute","positionSecs":145.5}"#).unwrap();
        let set_vol: EmbeddedMpvCommand =
            serde_json::from_str(r#"{"type":"setVolume","volume":0.5}"#).unwrap();
        let sub_off: EmbeddedMpvCommand =
            serde_json::from_str(r#"{"type":"setSubtitleTrack","id":null}"#).unwrap();

        let rel_ipc: Value = serde_json::from_str(serialize_ipc_command(&seek_rel).trim()).unwrap();
        assert_eq!(rel_ipc["command"], json!(["seek", -10.0, "relative"]));

        let abs_ipc: Value = serde_json::from_str(serialize_ipc_command(&seek_abs).trim()).unwrap();
        assert_eq!(abs_ipc["command"], json!(["seek", 145.5, "absolute"]));

        let vol_ipc: Value = serde_json::from_str(serialize_ipc_command(&set_vol).trim()).unwrap();
        assert_eq!(vol_ipc["command"], json!(["set_property", "volume", 50.0]));

        let sub_ipc: Value = serde_json::from_str(serialize_ipc_command(&sub_off).trim()).unwrap();
        assert_eq!(sub_ipc["command"], json!(["set_property", "sid", "no"]));

        let style_cmd: EmbeddedMpvCommand = serde_json::from_str(
            r##"{"type":"setSubtitleStyle","scale":4.0,"pos":120,"color":"invalid","backColor":"#00000000","borderSize":2.6,"shadowOffset":1,"bold":true,"overrideAss":true}"##,
        )
        .unwrap();
        let style_ipc = serialize_ipc_command(&style_cmd);
        let parsed_lines: Vec<Value> = style_ipc
            .lines()
            .map(|l| serde_json::from_str::<Value>(l).expect("valid JSON IPC line"))
            .collect();
        assert_eq!(parsed_lines.len(), 8);
        assert_eq!(parsed_lines[0]["command"], json!(["set_property", "sub-ass-override", "force"]));
        assert_eq!(parsed_lines[1]["command"], json!(["set_property", "sub-scale", 2.5]));
        assert_eq!(parsed_lines[2]["command"], json!(["set_property", "sub-pos", 100]));
        assert_eq!(parsed_lines[3]["command"], json!(["set_property", "sub-color", "#FFFFFF"]));
        assert_eq!(parsed_lines[4]["command"], json!(["set_property", "sub-back-color", "#00000000"]));
        assert_eq!(parsed_lines[7]["command"], json!(["set_property", "sub-bold", true]));
    }

    #[test]
    fn maps_external_subtitle_hashes_to_language_labels_and_strips_opaque_titles() {
        let external_subs = vec![
            SubtitleTrack {
                label: "English".to_string(),
                lang: Some("eng".to_string()),
                url: "https://subs.example.com/4fd3d3e1dd6444858e8a5c6abcdef012.vtt?v=1"
                    .to_string(),
            },
            SubtitleTrack {
                label: "Indonesian".to_string(),
                lang: Some("ind".to_string()),
                url: "https://subs.example.com/7df4d42b837bc035af1070937ef99881.srt".to_string(),
            },
        ];

        let track_json = json!([
            {
                "id": 1,
                "type": "sub",
                "title": "4fd3d3e1dd6444858e8a5c6abcdef012",
                "lang": null,
                "selected": true,
                "external": true,
                "external-filename": "https://subs.example.com/4fd3d3e1dd6444858e8a5c6abcdef012.vtt?v=1"
            },
            {
                "id": 2,
                "type": "sub",
                "title": "56d2f16911bf4ac713d7257680499999",
                "lang": null,
                "selected": false,
                "external": true,
                "external-filename": "https://cdn-redirect.example.com/sub-redirect"
            },
            {
                "id": 3,
                "type": "sub",
                "title": "b3765c42a58a8f736098956b65001122",
                "lang": "eng",
                "selected": false,
                "external": false
            }
        ]);

        let (_, subs) = parse_mpv_tracks(Some(&track_json), Some(&external_subs));
        assert_eq!(subs.len(), 3);

        // Matched by exact external-filename URL -> resolved clean title & lang
        assert_eq!(subs[0].title.as_deref(), Some("English"));
        assert_eq!(subs[0].lang.as_deref(), Some("eng"));

        // Redirected URL -> ordinal fallback -> resolved second external sub
        assert_eq!(subs[1].title.as_deref(), Some("Indonesian"));
        assert_eq!(subs[1].lang.as_deref(), Some("ind"));

        // Embedded subtitle with hex hash title -> stripped hash title while preserving lang
        assert_eq!(subs[2].title, None);
        assert_eq!(subs[2].lang.as_deref(), Some("eng"));
    }

    #[test]
    fn handles_multibyte_utf8_track_titles_without_panicking() {
        let titles = [
            "Español",
            "日本語",
            "العربية",
            "한국어",
            "中文",
            "Français",
            "café.srt",
        ];

        for title in titles {
            assert!(!is_opaque_track_title(title), "unexpected opaque for {title}");
        }

        let track_json = json!(titles
            .iter()
            .enumerate()
            .map(|(i, title)| {
                json!({
                    "id": (i + 1) as i64,
                    "type": "sub",
                    "title": title,
                    "lang": "und",
                    "selected": i == 0,
                    "external": false
                })
            })
            .collect::<Vec<_>>());

        let (_, subs) = parse_mpv_tracks(Some(&track_json), None);
        assert_eq!(subs.len(), titles.len());
        for (sub, expected) in subs.iter().zip(titles.iter()) {
            assert_eq!(sub.title.as_deref(), Some(*expected));
        }
    }

    #[test]
    fn extracts_http_error_and_redacts_urls_from_mpv_logs() {
        assert_eq!(
            extract_mpv_error_detail("ffmpeg", "error", "https: HTTP error 403 Forbidden\n").as_deref(),
            Some("HTTP 403 Forbidden")
        );
        assert_eq!(
            extract_mpv_error_detail("ffmpeg", "warn", "Server returned 404 Not Found").as_deref(),
            Some("HTTP 404 Not Found")
        );
        assert_eq!(
            extract_mpv_error_detail("ffmpeg", "error", "HTTP error 503").as_deref(),
            Some("HTTP 503")
        );
        assert_eq!(
            extract_mpv_error_detail(
                "stream",
                "error",
                "Connection timed out reading https://cdn.example.com/secret?token=xyz"
            )
            .as_deref(),
            Some("Connection timed out reading")
        );
        assert_eq!(
            extract_mpv_error_detail(
                "cplayer",
                "error",
                "Failed to open https://cdn.example.com/secret?token=xyz"
            ),
            None
        );
        assert_eq!(
            extract_mpv_error_detail("osc", "warn", "Some unrelated UI warning"),
            None
        );
        assert_eq!(
            extract_mpv_error_detail("ffmpeg", "info", "HTTP error 403 Forbidden"),
            None
        );
        assert_eq!(
            extract_mpv_error_detail("demux", "error", "Failed to recognize file format.").as_deref(),
            Some("Failed to recognize file format.")
        );

        assert_eq!(
            format_embedded_mpv_error("loading failed", Some("HTTP 403 Forbidden")),
            "mpv failed to open stream (HTTP 403 Forbidden). Try another source or Pop-out to external mpv."
        );
        assert_eq!(
            format_embedded_mpv_error("loading failed", None),
            "mpv failed to open stream (loading failed). Try another source or Pop-out to external mpv."
        );
        assert_eq!(
            format_embedded_mpv_error("loading failed", Some("loading failed")),
            "mpv failed to open stream (loading failed). Try another source or Pop-out to external mpv."
        );

        assert!(is_hard_stream_http_error("HTTP 403 Forbidden"));
        assert!(is_hard_stream_http_error("HTTP 429 Too Many Requests"));
        assert!(is_hard_stream_http_error("HTTP 404 Not Found"));
        assert!(is_hard_stream_http_error("HTTP 503"));
        assert!(!is_hard_stream_http_error("HTTP 405 Method Not Allowed"));
        assert!(!is_hard_stream_http_error("HTTP 416 Range Not Satisfiable"));
        assert!(!is_hard_stream_http_error("Connection timed out"));
    }

    #[test]
    fn detects_premature_eof_without_marking_watched() {
        // Breaking Bad S00E01 (58:20 = 3500s) ended before playback started
        assert!(is_premature_eof(3500.0, 0.0, 0.0, false));
        // Resumed at 120s and barely moved before EOF
        assert!(is_premature_eof(3500.0, 120.5, 120.0, true));
        // Normal playback reached the end
        assert!(!is_premature_eof(3500.0, 3498.0, 0.0, true));
        // Resumed near the end (95%+) and finished naturally
        assert!(!is_premature_eof(3500.0, 3490.5, 3490.0, true));
        // Short clip <= 15s is never treated as premature EOF
        assert!(!is_premature_eof(10.0, 0.0, 0.0, false));
    }
}
