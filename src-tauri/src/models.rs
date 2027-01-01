use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaCategory {
    Movies,
    Series,
    Anime,
    Live,
}

impl MediaCategory {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Movies => "movies",
            Self::Series => "series",
            Self::Anime => "anime",
            Self::Live => "live",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "series" => Self::Series,
            "anime" => Self::Anime,
            "live" => Self::Live,
            _ => Self::Movies,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StreamType {
    Hls,
    Mp4,
}

impl StreamType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Hls => "hls",
            Self::Mp4 => "mp4",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "mp4" => Self::Mp4,
            _ => Self::Hls,
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum QualityBadge {
    #[serde(rename = "4K")]
    Uhd4k,
    #[serde(rename = "1080p")]
    Fhd1080p,
    #[serde(rename = "720p")]
    Hd720p,
    #[serde(rename = "SD")]
    Sd,
    #[default]
    #[serde(rename = "HLS")]
    Hls,
}

impl QualityBadge {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Uhd4k => "4K",
            Self::Fhd1080p => "1080p",
            Self::Hd720p => "720p",
            Self::Sd => "SD",
            Self::Hls => "HLS",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "4K" => Self::Uhd4k,
            "1080p" => Self::Fhd1080p,
            "720p" => Self::Hd720p,
            "SD" => Self::Sd,
            _ => Self::Hls,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AspectRatio {
    #[default]
    #[serde(rename = "16:9")]
    Landscape,
    #[serde(rename = "2:3")]
    Poster,
}

impl AspectRatio {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Landscape => "16:9",
            Self::Poster => "2:3",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "2:3" => Self::Poster,
            _ => Self::Landscape,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalIds {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub simkl_id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub imdb_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tmdb_id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mal_id: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleTrack {
    pub label: String,
    pub lang: Option<String>,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamSource {
    pub label: String,
    pub url: String,
    pub stream_type: StreamType,
    pub quality: QualityBadge,
    pub headers: Option<HashMap<String, String>>,
    pub subtitles: Option<Vec<SubtitleTrack>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpisodeItem {
    pub episode_number: u32,
    pub title: String,
    pub duration_label: Option<String>,
    pub stream_url: Option<String>,
    pub stream_type: Option<StreamType>,
    pub quality: Option<QualityBadge>,
    pub sources: Option<Vec<StreamSource>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeasonGroup {
    pub season_number: u32,
    pub title: Option<String>,
    pub episodes: Vec<EpisodeItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaItem {
    pub id: String,
    pub title: String,
    pub category: MediaCategory,
    pub stream_url: Option<String>,
    pub stream_type: Option<StreamType>,
    #[serde(default)]
    pub quality: QualityBadge,
    pub sources: Option<Vec<StreamSource>>,
    pub seasons: Option<Vec<SeasonGroup>>,
    pub poster_url: Option<String>,
    #[serde(default)]
    pub aspect_ratio: AspectRatio,
    pub description: Option<String>,
    pub year: Option<i32>,
    pub duration_label: Option<String>,
    pub external_ids: Option<ExternalIds>,
    #[serde(default)]
    pub section: Option<String>,
    #[serde(default)]
    pub backdrop_url: Option<String>,
    #[serde(default)]
    pub rating: Option<String>,
    #[serde(default)]
    pub genres: Vec<String>,
    #[serde(default)]
    pub audio_languages: Vec<String>,
    #[serde(default)]
    pub stremio_type: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginRepository {
    pub repo_version: u32,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub author: Option<String>,
    pub updated_at: Option<String>,
    pub items: Vec<MediaItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepositorySummary {
    pub id: String,
    pub name: String,
    pub description: String,
    pub author: Option<String>,
    pub source_type: String,
    pub source_url: Option<String>,
    pub enabled: bool,
    pub item_count: usize,
    pub updated_at: Option<String>,
    pub last_synced_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogItem {
    pub plugin_id: String,
    pub plugin_name: String,
    pub item_id: String,
    pub title: String,
    pub category: MediaCategory,
    pub description: Option<String>,
    pub poster_url: Option<String>,
    pub aspect_ratio: AspectRatio,
    pub quality: QualityBadge,
    pub stream_type: StreamType,
    pub stream_url: Option<String>,
    pub year: Option<i32>,
    pub duration_label: Option<String>,
    pub external_ids: ExternalIds,
    pub is_favorite: bool,
    pub progress_secs: Option<f64>,
    pub duration_secs: Option<f64>,
    pub completed: bool,
    pub episode_key: Option<String>,
    pub section: Option<String>,
    pub backdrop_url: Option<String>,
    pub rating: Option<String>,
    pub genres: Vec<String>,
    #[serde(default)]
    pub audio_languages: Vec<String>,
    #[serde(default)]
    pub stremio_type: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogPage {
    pub items: Vec<CatalogItem>,
    pub total: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpisodeDetail {
    pub season_number: u32,
    pub episode_number: u32,
    pub episode_key: String,
    pub title: String,
    pub duration_label: Option<String>,
    pub sources: Vec<StreamSource>,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub completed: bool,
    pub stremio_video_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedStreamsResult {
    pub sources: Vec<StreamSource>,
    pub skipped_p2p_count: usize,
    #[serde(default)]
    pub no_stream_addons_installed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeasonDetail {
    pub season_number: u32,
    pub title: Option<String>,
    pub episodes: Vec<EpisodeDetail>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaDetail {
    pub item: CatalogItem,
    pub sources: Vec<StreamSource>,
    pub seasons: Vec<SeasonDetail>,
    pub simkl_status: Option<SimklStatus>,
    pub stremio_type: Option<String>,
    #[serde(default)]
    pub skipped_p2p_count: usize,
    #[serde(default)]
    pub no_stream_addons_installed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchHistoryEntry {
    pub id: String,
    pub plugin_id: String,
    pub plugin_name: String,
    pub item_id: String,
    pub episode_key: Option<String>,
    pub title: String,
    pub episode_title: Option<String>,
    #[serde(default)]
    pub season_number: Option<u32>,
    #[serde(default)]
    pub episode_number: Option<u32>,
    pub stream_url: String,
    pub stream_type: StreamType,
    pub quality: QualityBadge,
    pub category: MediaCategory,
    pub poster_url: Option<String>,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub completed: bool,
    pub played_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SyncProgressItem {
    pub id: String,
    pub profile_id: String,
    pub plugin_id: String,
    pub item_id: String,
    pub episode_key: String,
    pub title: String,
    pub episode_title: Option<String>,
    pub season_number: Option<u32>,
    pub episode_number: Option<u32>,
    pub stream_type: String,
    pub quality: String,
    pub category: String,
    pub poster_url: Option<String>,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub completed: bool,
    pub updated_at: i64,
    pub deleted_at: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SimklStatus {
    Watching,
    #[serde(rename = "plantowatch")]
    PlanToWatch,
    Completed,
    Hold,
    Dropped,
}

impl SimklStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Watching => "watching",
            Self::PlanToWatch => "plantowatch",
            Self::Completed => "completed",
            Self::Hold => "hold",
            Self::Dropped => "dropped",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "watching" => Some(Self::Watching),
            "plantowatch" | "plan_to_watch" => Some(Self::PlanToWatch),
            "completed" => Some(Self::Completed),
            "hold" | "onhold" => Some(Self::Hold),
            "dropped" => Some(Self::Dropped),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SimklListItem {
    pub simkl_id: u64,
    pub media_type: String,
    pub status: SimklStatus,
    pub title: String,
    pub year: Option<i32>,
    pub poster_url: Option<String>,
    pub imdb_id: Option<String>,
    pub tmdb_id: Option<u64>,
    pub mal_id: Option<u64>,
    pub watched_episodes: u32,
    pub total_episodes: Option<u32>,
    pub updated_at: Option<String>,
    pub matched_item: Option<CatalogItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySnapshot {
    pub favorites: Vec<CatalogItem>,
    pub simkl_items: Vec<SimklListItem>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlayerMode {
    #[default]
    Builtin,
    Mpv,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AudioPreference {
    #[default]
    Sub,
    Dub,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DnsMode {
    #[default]
    System,
    Cloudflare,
    Google,
}

fn default_lang_en() -> String {
    "en".to_string()
}

fn default_quality_auto() -> String {
    "auto".to_string()
}

fn default_manual_skip_secs() -> u32 {
    85
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub custom_mpv_path: String,
    pub preferred_aspect_ratio: AspectRatio,
    pub scrobble_threshold: u8,
    pub auto_sync_simkl: bool,
    pub simkl_client_id: String,
    #[serde(default)]
    pub default_player: PlayerMode,
    #[serde(default)]
    pub audio_preference: AudioPreference,
    #[serde(default = "default_lang_en")]
    pub preferred_audio_lang: String,
    #[serde(default = "default_lang_en")]
    pub preferred_subtitle_lang: String,
    #[serde(default = "default_quality_auto")]
    pub preferred_quality: String,
    #[serde(default)]
    pub auto_skip_intro: bool,
    #[serde(default = "default_manual_skip_secs")]
    pub manual_skip_secs: u32,
    #[serde(default)]
    pub dns_mode: DnsMode,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            custom_mpv_path: String::new(),
            preferred_aspect_ratio: AspectRatio::Landscape,
            scrobble_threshold: 85,
            auto_sync_simkl: true,
            simkl_client_id: String::new(),
            default_player: PlayerMode::Builtin,
            audio_preference: AudioPreference::Sub,
            preferred_audio_lang: default_lang_en(),
            preferred_subtitle_lang: default_lang_en(),
            preferred_quality: default_quality_auto(),
            auto_skip_intro: false,
            manual_skip_secs: default_manual_skip_secs(),
            dns_mode: DnsMode::System,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettingsPatch {
    pub custom_mpv_path: Option<String>,
    pub preferred_aspect_ratio: Option<AspectRatio>,
    pub scrobble_threshold: Option<u8>,
    pub auto_sync_simkl: Option<bool>,
    pub simkl_client_id: Option<String>,
    pub default_player: Option<PlayerMode>,
    pub audio_preference: Option<AudioPreference>,
    pub preferred_audio_lang: Option<String>,
    pub preferred_subtitle_lang: Option<String>,
    pub preferred_quality: Option<String>,
    pub auto_skip_intro: Option<bool>,
    pub manual_skip_secs: Option<u32>,
    pub dns_mode: Option<DnsMode>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MpvStatus {
    pub found: bool,
    pub executable_path: Option<String>,
    pub custom_path_invalid: bool,
    pub install_command: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SimklAccountStatus {
    pub connected: bool,
    pub username: Option<String>,
    pub last_synced_at: Option<String>,
    pub queued_count: usize,
    pub has_client_id: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageDiagnostics {
    pub db_path: String,
    pub portable_mode: bool,
    pub repo_count: usize,
    pub catalog_count: usize,
    pub history_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BootstrapState {
    pub repositories: Vec<RepositorySummary>,
    pub catalog: Vec<CatalogItem>,
    pub history: Vec<WatchHistoryEntry>,
    pub library: LibrarySnapshot,
    pub settings: AppSettings,
    pub mpv_status: MpvStatus,
    pub simkl_status: SimklAccountStatus,
    pub diagnostics: StorageDiagnostics,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayRequest {
    pub plugin_id: String,
    pub plugin_name: String,
    pub item_id: String,
    pub title: String,
    pub episode_key: Option<String>,
    pub episode_title: Option<String>,
    pub season_number: Option<u32>,
    pub episode_number: Option<u32>,
    pub category: MediaCategory,
    pub stream_url: String,
    pub stream_type: StreamType,
    pub quality: QualityBadge,
    pub poster_url: Option<String>,
    pub headers: Option<HashMap<String, String>>,
    pub subtitles: Option<Vec<SubtitleTrack>>,
    pub resume_secs: Option<f64>,
    pub external_ids: Option<ExternalIds>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchResult {
    pub session_id: String,
    pub executable_path: String,
    pub started_from_secs: f64,
}

#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MpvProgressEvent {
    pub session_id: String,
    pub plugin_id: String,
    pub item_id: String,
    pub episode_key: Option<String>,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub paused: bool,
    pub completed: bool,
}

#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MpvEndedEvent {
    pub session_id: String,
    pub plugin_id: String,
    pub item_id: String,
    pub episode_key: Option<String>,
    pub final_position_secs: f64,
    pub duration_secs: f64,
    pub completed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SimklPinChallenge {
    pub device_code: String,
    pub user_code: String,
    pub verification_url: String,
    pub expires_in: u64,
    pub interval: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SimklAuthPollResult {
    pub status: String,
    pub username: Option<String>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SimklSyncSummary {
    pub item_count: usize,
    pub flushed_queue_count: usize,
    pub synced_at: String,
    pub remaining_queued: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SimklSyncStatusEvent {
    pub state: String,
    pub last_synced_at: Option<String>,
    pub queued_count: usize,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackProgressReport {
    pub plugin_id: String,
    pub item_id: String,
    pub episode_key: Option<String>,
    pub title: String,
    pub category: MediaCategory,
    pub season_number: Option<u32>,
    pub episode_number: Option<u32>,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub paused: Option<bool>,
    pub ended: bool,
    pub external_ids: Option<ExternalIds>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MpvTrackInfo {
    pub id: i64,
    pub track_type: String,
    pub title: Option<String>,
    pub lang: Option<String>,
    pub selected: bool,
    pub external: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MpvChapterInfo {
    pub title: String,
    pub time_secs: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbeddedMpvStartPayload {
    pub request: PlayRequest,
    pub sources: Vec<StreamSource>,
    pub episodes: Vec<EpisodeDetail>,
    pub stremio_type: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbeddedMpvSnapshot {
    pub active: bool,
    pub session_id: String,
    pub request: PlayRequest,
    pub sources: Vec<StreamSource>,
    pub episodes: Vec<EpisodeDetail>,
    pub stremio_type: Option<String>,
    pub playing: bool,
    pub buffering: bool,
    pub current_time: f64,
    pub duration: f64,
    pub buffered_end: f64,
    pub volume: f64,
    pub muted: bool,
    pub speed: f64,
    pub is_fullscreen: bool,
    pub audio_tracks: Vec<MpvTrackInfo>,
    pub subtitle_tracks: Vec<MpvTrackInfo>,
    #[serde(default)]
    pub chapters: Vec<MpvChapterInfo>,
    #[serde(default)]
    pub subtitle_delay: f64,
    #[serde(default = "default_sub_scale")]
    pub subtitle_scale: f64,
    #[serde(default)]
    pub auto_skip_intro: bool,
    #[serde(default = "default_manual_skip_secs")]
    pub manual_skip_secs: u32,
    pub audio_preference: AudioPreference,
    pub preferred_audio_lang: String,
    pub preferred_subtitle_lang: String,
    pub error_msg: Option<String>,
}

fn default_sub_scale() -> f64 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum EmbeddedMpvCommand {
    TogglePause,
    SeekRelative { delta_secs: f64 },
    SeekAbsolute { position_secs: f64 },
    SetVolume { volume: f64 },
    ToggleMute,
    SetSpeed { rate: f64 },
    SetAudioTrack { id: i64 },
    SetSubtitleTrack { id: Option<i64> },
    SetSubtitleDelay { delay_secs: f64 },
    SetSubtitleScale { scale: f64 },
    SetSubtitleStyle {
        scale: f64,
        pos: i64,
        color: String,
        back_color: String,
        border_size: f64,
        shadow_offset: i64,
        bold: bool,
        override_ass: bool,
    },
    AddSubtitleFile { path: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LanguageScanProgressEvent {
    pub scanned: usize,
    pub total: usize,
    pub enriched: usize,
    pub done: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LanguageScanSummary {
    pub scanned: usize,
    pub enriched: usize,
    pub remaining_untagged: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClearCacheSummary {
    pub removed_db_rows: usize,
}
