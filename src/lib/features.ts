import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { MediaCategory, StreamSource, SubtitleTrack } from "../types/media";

export interface EnrichedMetadata {
  imdbId?: string | null;
  rating?: string | null;
  runtime?: string | null;
  backdropUrl?: string | null;
  description?: string | null;
  year?: number | null;
  genres: string[];
  cast: string[];
  directors: string[];
  trailerUrl?: string | null;
}

export interface SkipInterval {
  kind: string;
  label: string;
  startSecs: number;
  endSecs: number;
}

export interface StreamHealthProbeInput {
  url: string;
  headers?: Record<string, string>;
}

export interface StreamHealthProbeResult {
  url: string;
  alive: boolean;
  statusCode?: number | null;
  latencyMs: number;
  error?: string | null;
}

export interface DownloadItem {
  id: string;
  pluginId: string;
  pluginName: string;
  itemId: string;
  episodeKey?: string | null;
  title: string;
  episodeTitle?: string | null;
  category: string;
  posterUrl?: string | null;
  sourceUrl: string;
  filePath: string;
  totalBytes: number;
  downloadedBytes: number;
  status: "queued" | "downloading" | "paused" | "completed" | "failed" | string;
  errorMsg?: string | null;
  headersJson?: string | null;
  createdAt: number;
}

export interface StartDownloadPayload {
  pluginId: string;
  pluginName: string;
  itemId: string;
  episodeKey?: string;
  title: string;
  episodeTitle?: string;
  category: string;
  posterUrl?: string;
  sourceUrl: string;
  headers?: Record<string, string>;
}

export interface LogEntry {
  timestamp: string;
  level: string;
  scope: string;
  message: string;
}

export interface EndpointHealthResult {
  endpoint: string;
  ok: boolean;
  latencyMs: number;
  itemCount: number;
  error?: string | null;
}

export interface ProviderHealthReport {
  providerId: string;
  providerName: string;
  checkedAt: string;
  results: EndpointHealthResult[];
}

export interface UpdateCheckResult {
  currentVersion: string;
  latestVersion?: string | null;
  updateAvailable: boolean;
  releaseUrl?: string | null;
  releaseNotes?: string | null;
  publishedAt?: string | null;
  error?: string | null;
}

export interface TmdbConfigStatus {
  configured: boolean;
  source: "secretStore" | "env" | "none" | string;
  authKind: "v3_key" | "v4_bearer" | "none" | string;
  maskedKey?: string | null;
}

export interface TmdbTestResult {
  ok: boolean;
  latencyMs: number;
  message: string;
}

export function getTmdbConfigStatus(): Promise<TmdbConfigStatus> {
  return invoke<TmdbConfigStatus>("get_tmdb_config_status");
}

export function saveTmdbApiKey(apiKey: string): Promise<TmdbConfigStatus> {
  return invoke<TmdbConfigStatus>("save_tmdb_api_key", { apiKey });
}

export function clearTmdbApiKey(): Promise<TmdbConfigStatus> {
  return invoke<TmdbConfigStatus>("clear_tmdb_api_key");
}

export function testTmdbApiKey(apiKey?: string): Promise<TmdbTestResult> {
  return invoke<TmdbTestResult>("test_tmdb_api_key", { apiKey: apiKey ?? null });
}

export function enrichTitleMetadata(
  title: string,
  year: number | null | undefined,
  mediaType: string
): Promise<EnrichedMetadata | null> {
  return invoke<EnrichedMetadata | null>("enrich_title_metadata", {
    title,
    year: year ?? null,
    mediaType,
  });
}

export function fetchSkipTimes(
  malId: number,
  episodeNumber: number,
  durationSecs?: number
): Promise<SkipInterval[]> {
  return invoke<SkipInterval[]>("fetch_skip_times", {
    malId,
    episodeNumber,
    durationSecs: durationSecs ?? null,
  });
}

export interface ResolveSkipIntervalsInput {
  malId?: number;
  imdbId?: string;
  tmdbId?: number;
  title?: string;
  category?: MediaCategory;
  seasonNumber?: number;
  episodeNumber?: number;
  durationSecs?: number;
}

export function resolveSkipIntervals(
  input: ResolveSkipIntervalsInput
): Promise<SkipInterval[]> {
  return invoke<SkipInterval[]>("resolve_skip_intervals", { input });
}

export interface FetchOnlineSubtitlesInput {
  imdbId?: string;
  title?: string;
  year?: number;
  category?: MediaCategory;
  seasonNumber?: number;
  episodeNumber?: number;
  preferredLang?: string;
}

export function fetchOnlineSubtitles(
  input: FetchOnlineSubtitlesInput
): Promise<SubtitleTrack[]> {
  return invoke<SubtitleTrack[]>("fetch_online_subtitles", {
    imdbId: input.imdbId ?? null,
    title: input.title ?? null,
    year: input.year ?? null,
    category: input.category ?? null,
    seasonNumber: input.seasonNumber ?? null,
    episodeNumber: input.episodeNumber ?? null,
    preferredLang: input.preferredLang ?? null,
  });
}

export interface ClearCacheSummary {
  removedDbRows: number;
}

export function clearMetadataCache(): Promise<ClearCacheSummary> {
  return invoke<ClearCacheSummary>("clear_metadata_cache");
}

export function probeStreamHealth(
  items: StreamHealthProbeInput[]
): Promise<StreamHealthProbeResult[]> {
  return invoke<StreamHealthProbeResult[]>("probe_stream_health", { items });
}

export function listDownloads(): Promise<DownloadItem[]> {
  return invoke<DownloadItem[]>("list_downloads");
}

export function startDownload(payload: StartDownloadPayload): Promise<DownloadItem> {
  return invoke<DownloadItem>("start_download", { payload });
}

export function pauseDownload(downloadId: string): Promise<void> {
  return invoke<void>("pause_download", { downloadId });
}

export function resumeDownload(downloadId: string): Promise<DownloadItem> {
  return invoke<DownloadItem>("resume_download", { downloadId });
}

export function deleteDownload(downloadId: string): Promise<void> {
  return invoke<void>("delete_download", { downloadId });
}

export function getLocalStreamUrl(downloadId: string): Promise<string> {
  return invoke<string>("get_local_stream_url", { downloadId });
}

export function onDownloadProgress(
  handler: (item: DownloadItem) => void
): Promise<UnlistenFn> {
  return listen<DownloadItem>("winstream:download-progress", (evt) => handler(evt.payload));
}

export function saveTempSubtitleFile(filename: string, content: string): Promise<string> {
  return invoke<string>("save_temp_subtitle_file", { filename, content });
}

export interface ImportBackupSummary {
  repositoriesRestored: number;
  repositoriesSkipped: number;
  historyRestored: number;
  playlistsRestored: number;
  settingsRestored: boolean;
  providersRestored?: number;
  extensionReposRestored?: number;
}

export function exportFullBackup(): Promise<string> {
  return invoke<string>("export_full_backup");
}

export function importFullBackup(rawJson: string): Promise<ImportBackupSummary> {
  return invoke<ImportBackupSummary>("import_full_backup", { rawJson });
}

export function markEpisodeWatched(payload: {
  pluginId: string;
  itemId: string;
  episodeKey?: string;
  title: string;
  episodeTitle?: string;
  category: string;
  seasonNumber?: number;
  episodeNumber?: number;
  posterUrl?: string;
  externalIds?: { simklId?: number; imdbId?: string; tmdbId?: number; malId?: number };
}): Promise<boolean> {
  return invoke<boolean>("mark_episode_watched", { payload }).then((synced) => {
    window.dispatchEvent(
      new CustomEvent("winstream:progress-changed", { detail: { immediate: true } })
    );
    return synced;
  });
}

export function getRecentLogs(): Promise<LogEntry[]> {
  return invoke<LogEntry[]>("get_recent_logs");
}

export function clearRecentLogs(): Promise<void> {
  return invoke<void>("clear_recent_logs");
}

export function exportDiagnosticsReport(): Promise<string> {
  return invoke<string>("export_diagnostics_report");
}

export function testProviderHealth(providerId: string): Promise<ProviderHealthReport> {
  return invoke<ProviderHealthReport>("test_provider_health", { providerId });
}

export function checkForUpdates(): Promise<UpdateCheckResult> {
  return invoke<UpdateCheckResult>("check_for_updates");
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB"];
  let val = bytes;
  let idx = 0;
  while (val >= 1024 && idx < units.length - 1) {
    val /= 1024;
    idx += 1;
  }
  return `${val >= 10 || idx === 0 ? val.toFixed(0) : val.toFixed(1)} ${units[idx]}`;
}

export function qualityMatchesPreference(
  qualityLabel: string,
  pref: string
): boolean {
  const lower = qualityLabel.toLowerCase();
  switch (pref) {
    case "4k":
      return lower.includes("2160") || lower.includes("4k") || lower.includes("uhd");
    case "1080p":
      return (
        lower.includes("1080") ||
        lower.includes("1440") ||
        lower.includes("2k") ||
        lower.includes("qhd") ||
        lower.includes("fhd")
      );
    case "720p":
      return lower.includes("720") || /\bhd\b/.test(lower);
    case "sd":
      return lower.includes("480") || lower.includes("360") || lower.includes("sd");
    default:
      return false;
  }
}

export function streamSourceQualityRank(
  src: Pick<StreamSource, "quality" | "label">
): number {
  const hay = `${src.label ?? ""} ${src.quality ?? ""}`.toLowerCase();
  if (hay.includes("2160") || hay.includes("4k") || hay.includes("uhd") || hay.includes("8k")) {
    return 2160;
  }
  if (hay.includes("1440") || hay.includes("2k") || hay.includes("qhd")) {
    return 1440;
  }
  if (hay.includes("1080") || hay.includes("fhd")) {
    return 1080;
  }
  if (hay.includes("720") || /\bhd\b/.test(hay)) {
    return 720;
  }
  if (hay.includes("480")) {
    return 480;
  }
  if (hay.includes("360")) {
    return 360;
  }
  return 500;
}

export function pickPreferredQualityUrl<T extends { url: string; quality: string }>(
  items: T[],
  preferredQuality: string
): string {
  if (items.length === 0) return "";
  if (preferredQuality && preferredQuality !== "auto") {
    const exact = items.find((item) => qualityMatchesPreference(item.quality, preferredQuality));
    if (exact) return exact.url;
  }
  return items[0]?.url ?? "";
}

export function sortStreamSourcesByPreferredQuality(
  sources: StreamSource[],
  preferredQuality: string
): StreamSource[] {
  if (sources.length <= 1) {
    return sources;
  }
  const hasPref = Boolean(preferredQuality && preferredQuality !== "auto");
  return sources
    .map((src, idx) => {
      const matchesPref =
        hasPref &&
        (qualityMatchesPreference(src.quality, preferredQuality) ||
          qualityMatchesPreference(src.label ?? "", preferredQuality));
      return {
        src,
        idx,
        prefRank: hasPref ? (matchesPref ? 0 : 1) : 0,
        qualRank: streamSourceQualityRank(src),
      };
    })
    .sort((a, b) => a.prefRank - b.prefRank || b.qualRank - a.qualRank || a.idx - b.idx)
    .map((entry) => entry.src);
}
