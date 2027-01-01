export type NavView =
  | "browse"
  | "search"
  | "library"
  | "history"
  | "extensions"
  | "plugins"
  | "settings";

export type CategoryFilter = "all" | "movies" | "series" | "anime" | "live";
export type MediaCategory = "movies" | "series" | "anime" | "live";
export type StreamType = "hls" | "mp4";
export type QualityBadge = "4K" | "1080p" | "720p" | "SD" | "HLS";
export type AspectRatio = "16:9" | "2:3";
export type PlayerMode = "builtin" | "mpv";
export type AudioPreference = "sub" | "dub";
export type DnsMode = "system" | "cloudflare" | "google";
export type SimklStatus = "watching" | "plantowatch" | "completed" | "hold" | "dropped";

export interface ExternalIds {
  simklId?: number;
  imdbId?: string;
  tmdbId?: number;
  malId?: number;
}

export interface SubtitleTrack {
  label: string;
  lang?: string;
  url: string;
}

export interface StreamSource {
  label: string;
  url: string;
  streamType: StreamType;
  quality: QualityBadge;
  headers?: Record<string, string>;
  subtitles?: SubtitleTrack[];
}

export interface EpisodeItem {
  episodeNumber: number;
  title: string;
  durationLabel?: string;
  streamUrl?: string;
  streamType?: StreamType;
  quality?: QualityBadge;
  sources?: StreamSource[];
}

export interface SeasonGroup {
  seasonNumber: number;
  title?: string;
  episodes: EpisodeItem[];
}

export interface MediaItem {
  id: string;
  title: string;
  category: MediaCategory;
  streamUrl?: string;
  streamType?: StreamType;
  quality: QualityBadge;
  sources?: StreamSource[];
  seasons?: SeasonGroup[];
  posterUrl?: string;
  aspectRatio: AspectRatio;
  description?: string;
  year?: number;
  durationLabel?: string;
  externalIds?: ExternalIds;
  section?: string;
  backdropUrl?: string;
  rating?: string;
  genres?: string[];
  audioLanguages?: string[];
  stremioType?: string;
}

export interface PluginRepository {
  repoVersion: 1;
  id: string;
  name: string;
  description: string;
  author?: string;
  updatedAt?: string;
  items: MediaItem[];
}

export interface RepositorySummary {
  id: string;
  name: string;
  description: string;
  author?: string;
  sourceType: string;
  sourceUrl?: string;
  enabled: boolean;
  itemCount: number;
  updatedAt?: string;
  lastSyncedAt?: string;
}

export interface CatalogItem {
  pluginId: string;
  pluginName: string;
  itemId: string;
  title: string;
  category: MediaCategory;
  description?: string;
  posterUrl?: string;
  aspectRatio: AspectRatio;
  quality: QualityBadge;
  streamType: StreamType;
  streamUrl?: string;
  year?: number;
  durationLabel?: string;
  externalIds: ExternalIds;
  isFavorite: boolean;
  progressSecs?: number;
  durationSecs?: number;
  completed: boolean;
  episodeKey?: string;
  section?: string;
  backdropUrl?: string;
  rating?: string;
  genres?: string[];
  audioLanguages?: string[];
  stremioType?: string;
}

export interface CatalogPage {
  items: CatalogItem[];
  total: number;
}

export interface EpisodeDetail {
  seasonNumber: number;
  episodeNumber: number;
  episodeKey: string;
  title: string;
  durationLabel?: string;
  sources: StreamSource[];
  positionSecs: number;
  durationSecs: number;
  completed: boolean;
  stremioVideoId?: string;
}

export interface ResolvedStreamsResult {
  sources: StreamSource[];
  skippedP2pCount: number;
  noStreamAddonsInstalled?: boolean;
}

export interface SeasonDetail {
  seasonNumber: number;
  title?: string;
  episodes: EpisodeDetail[];
}

export interface MediaDetail {
  item: CatalogItem;
  sources: StreamSource[];
  seasons: SeasonDetail[];
  simklStatus?: SimklStatus;
  stremioType?: string;
  skippedP2pCount?: number;
  noStreamAddonsInstalled?: boolean;
}

export interface WatchHistoryEntry {
  id: string;
  pluginId: string;
  pluginName: string;
  itemId: string;
  episodeKey?: string;
  title: string;
  episodeTitle?: string;
  seasonNumber?: number;
  episodeNumber?: number;
  streamUrl: string;
  streamType: StreamType;
  quality: QualityBadge;
  category: MediaCategory;
  posterUrl?: string;
  positionSecs: number;
  durationSecs: number;
  completed: boolean;
  playedAt: string;
}

export interface SimklListItem {
  simklId: number;
  mediaType: string;
  status: SimklStatus;
  title: string;
  year?: number;
  posterUrl?: string;
  imdbId?: string;
  tmdbId?: number;
  malId?: number;
  watchedEpisodes: number;
  totalEpisodes?: number;
  updatedAt?: string;
  matchedItem?: CatalogItem;
}

export interface LibrarySnapshot {
  favorites: CatalogItem[];
  simklItems: SimklListItem[];
}

export interface AppSettings {
  customMpvPath: string;
  preferredAspectRatio: AspectRatio;
  scrobbleThreshold: number;
  autoSyncSimkl: boolean;
  simklClientId: string;
  defaultPlayer: PlayerMode;
  audioPreference: AudioPreference;
  preferredAudioLang: string;
  preferredSubtitleLang: string;
  preferredQuality: string;
  autoSkipIntro: boolean;
  manualSkipSecs: number;
  dnsMode: DnsMode;
}

export type AppSettingsPatch = Partial<AppSettings>;

export interface MpvStatus {
  found: boolean;
  executablePath?: string;
  customPathInvalid: boolean;
  installCommand: string;
}

export interface SimklAccountStatus {
  connected: boolean;
  username?: string;
  lastSyncedAt?: string;
  queuedCount: number;
  hasClientId: boolean;
}

export interface StorageDiagnostics {
  dbPath: string;
  portableMode: boolean;
  repoCount: number;
  catalogCount: number;
  historyCount: number;
}

export interface BootstrapState {
  repositories: RepositorySummary[];
  catalog: CatalogItem[];
  history: WatchHistoryEntry[];
  library: LibrarySnapshot;
  settings: AppSettings;
  mpvStatus: MpvStatus;
  simklStatus: SimklAccountStatus;
  diagnostics: StorageDiagnostics;
}

export interface PlayRequest {
  pluginId: string;
  pluginName: string;
  itemId: string;
  title: string;
  episodeKey?: string;
  episodeTitle?: string;
  seasonNumber?: number;
  episodeNumber?: number;
  category: MediaCategory;
  streamUrl: string;
  streamType: StreamType;
  quality: QualityBadge;
  posterUrl?: string;
  headers?: Record<string, string>;
  subtitles?: SubtitleTrack[];
  resumeSecs?: number;
  externalIds?: ExternalIds;
}

export interface LaunchResult {
  sessionId: string;
  executablePath: string;
  startedFromSecs: number;
}

export interface PlaybackProgressReport {
  pluginId: string;
  itemId: string;
  episodeKey?: string;
  title: string;
  category: MediaCategory;
  seasonNumber?: number;
  episodeNumber?: number;
  positionSecs: number;
  durationSecs: number;
  paused?: boolean;
  ended: boolean;
  externalIds?: ExternalIds;
}

export interface ActivePlaybackSession {
  request: PlayRequest;
  sources: StreamSource[];
  episodes: EpisodeDetail[];
  stremioType?: string;
}

export interface MpvProgressEvent {
  sessionId: string;
  pluginId: string;
  itemId: string;
  episodeKey?: string;
  positionSecs: number;
  durationSecs: number;
  paused: boolean;
  completed: boolean;
}

export interface MpvEndedEvent {
  sessionId: string;
  pluginId: string;
  itemId: string;
  episodeKey?: string;
  finalPositionSecs: number;
  durationSecs: number;
  completed: boolean;
}

export interface SimklPinChallenge {
  deviceCode: string;
  userCode: string;
  verificationUrl: string;
  expiresIn: number;
  interval: number;
}

export interface SimklAuthPollResult {
  status: "pending" | "authorized" | "error";
  username?: string;
  message?: string;
}

export interface SimklSyncSummary {
  itemCount: number;
  flushedQueueCount: number;
  syncedAt: string;
  remainingQueued: number;
}

export interface SimklSyncStatusEvent {
  state: "idle" | "syncing" | "error" | "offline";
  lastSyncedAt?: string;
  queuedCount: number;
  message?: string;
}

export type AppErrorPayload =
  | { code: "MpvNotFound"; details: { installCommand: string; searchedPath?: string } }
  | { code: "InvalidStreamUrl"; details: { reason: string } }
  | { code: "MpvSpawnFailed"; details: { message: string } }
  | { code: "RepoFetchFailed"; details: { url: string; message: string } }
  | { code: "RepoValidationFailed"; details: { message: string } }
  | { code: "RepoConflict"; details: { repoId: string } }
  | { code: "StorageError"; details: { message: string } }
  | { code: "TrackerAuthFailed"; details: { provider: string; message: string } }
  | {
      code: "TrackerNetworkError";
      details: { provider: string; message: string; queued: boolean };
    };

export interface ToastAction {
  label: string;
  onClick: () => void;
}

export interface ToastItem {
  id: string;
  variant: "success" | "info" | "error";
  title: string;
  detail?: string;
  action?: ToastAction;
}

export interface MpvTrackInfo {
  id: number;
  trackType: string;
  title?: string;
  lang?: string;
  selected: boolean;
  external: boolean;
}

export interface MpvChapterInfo {
  title: string;
  timeSecs: number;
}

export interface EmbeddedMpvStartPayload {
  request: PlayRequest;
  sources: StreamSource[];
  episodes: EpisodeDetail[];
  stremioType?: string;
}

export interface EmbeddedMpvSnapshot {
  active: boolean;
  sessionId: string;
  request: PlayRequest;
  sources: StreamSource[];
  episodes: EpisodeDetail[];
  stremioType?: string;
  playing: boolean;
  buffering: boolean;
  currentTime: number;
  duration: number;
  bufferedEnd: number;
  volume: number;
  muted: boolean;
  speed: number;
  isFullscreen: boolean;
  audioTracks: MpvTrackInfo[];
  subtitleTracks: MpvTrackInfo[];
  chapters?: MpvChapterInfo[];
  subtitleDelay?: number;
  subtitleScale?: number;
  autoSkipIntro?: boolean;
  manualSkipSecs?: number;
  audioPreference: AudioPreference;
  preferredAudioLang: string;
  preferredSubtitleLang: string;
  errorMsg?: string;
}

export type EmbeddedMpvCommand =
  | { type: "togglePause" }
  | { type: "seekRelative"; deltaSecs: number }
  | { type: "seekAbsolute"; positionSecs: number }
  | { type: "setVolume"; volume: number }
  | { type: "toggleMute" }
  | { type: "setSpeed"; rate: number }
  | { type: "setAudioTrack"; id: number }
  | { type: "setSubtitleTrack"; id: number | null }
  | { type: "setSubtitleDelay"; delaySecs: number }
  | { type: "setSubtitleScale"; scale: number }
  | {
      type: "setSubtitleStyle";
      scale: number;
      pos: number;
      color: string;
      backColor: string;
      borderSize: number;
      shadowOffset: number;
      bold: boolean;
      overrideAss: boolean;
    }
  | { type: "addSubtitleFile"; path: string };

export interface LanguageScanProgressEvent {
  scanned: number;
  total: number;
  enriched: number;
  done: boolean;
}

export interface LanguageScanSummary {
  scanned: number;
  enriched: number;
  remainingUntagged: number;
}
