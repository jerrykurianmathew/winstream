import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import type {
  AppErrorPayload,
  AppSettings,
  AppSettingsPatch,
  BootstrapState,
  CatalogItem,
  CatalogPage,
  CategoryFilter,
  DnsMode,
  EmbeddedMpvCommand,
  EmbeddedMpvSnapshot,
  EmbeddedMpvStartPayload,
  ExternalIds,
  LanguageScanProgressEvent,
  LanguageScanSummary,
  LaunchResult,
  LibrarySnapshot,
  MediaCategory,
  MediaDetail,
  MpvEndedEvent,
  MpvProgressEvent,
  MpvStatus,
  PlayRequest,
  PlaybackProgressReport,
  RepositorySummary,
  ResolvedStreamsResult,
  SimklAuthPollResult,
  SimklPinChallenge,
  SimklStatus,
  SimklSyncStatusEvent,
  SimklSyncSummary,
  StreamSource,
  WatchHistoryEntry,
} from "../types/media";

export class WinStreamIpcError extends Error {
  readonly payload?: AppErrorPayload;

  constructor(message: string, payload?: AppErrorPayload) {
    super(message);
    this.name = "WinStreamIpcError";
    this.payload = payload;
  }
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null;
}

export function parseIpcError(err: unknown): WinStreamIpcError {
  if (err instanceof WinStreamIpcError) {
    return err;
  }
  if (isRecord(err) && typeof err.code === "string" && isRecord(err.details)) {
    const payload = err as unknown as AppErrorPayload;
    switch (payload.code) {
      case "MpvNotFound":
        return new WinStreamIpcError(
          `mpv player was not found. Install via: ${payload.details.installCommand}`,
          payload
        );
      case "InvalidStreamUrl":
        return new WinStreamIpcError(payload.details.reason, payload);
      case "MpvSpawnFailed":
        return new WinStreamIpcError(payload.details.message, payload);
      case "RepoFetchFailed":
        return new WinStreamIpcError(
          `Failed to fetch repository: ${payload.details.message}`,
          payload
        );
      case "RepoValidationFailed":
        return new WinStreamIpcError(payload.details.message, payload);
      case "RepoConflict":
        return new WinStreamIpcError(
          `Repository '${payload.details.repoId}' is already installed`,
          payload
        );
      case "StorageError":
        return new WinStreamIpcError(payload.details.message, payload);
      case "TrackerAuthFailed":
        return new WinStreamIpcError(payload.details.message, payload);
      case "TrackerNetworkError":
        return new WinStreamIpcError(payload.details.message, payload);
    }
  }
  if (err instanceof Error) {
    return new WinStreamIpcError(err.message);
  }
  if (typeof err === "string") {
    return new WinStreamIpcError(err);
  }
  return new WinStreamIpcError("Unexpected WinStream backend error");
}

async function callCommand<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(cmd, args);
  } catch (err) {
    throw parseIpcError(err);
  }
}

export function getBootstrapState(): Promise<BootstrapState> {
  return callCommand<BootstrapState>("get_bootstrap_state");
}

export function queryCatalog(
  query: string,
  category: CategoryFilter,
  limit = 500,
  offset = 0
): Promise<CatalogPage> {
  return callCommand<CatalogPage>("query_catalog", { query, category, limit, offset });
}

export function searchStremioCatalogs(
  query: string,
  category: CategoryFilter = "all",
  limit = 36
): Promise<CatalogItem[]> {
  return callCommand<CatalogItem[]>("search_stremio_catalogs", { query, category, limit });
}

export function getMediaDetail(pluginId: string, itemId: string): Promise<MediaDetail> {
  return callCommand<MediaDetail>("get_media_detail", { pluginId, itemId });
}

export function resolveMediaStreams(
  pluginId: string,
  itemId: string,
  category: MediaCategory,
  stremioVideoId?: string,
  stremioType?: string,
  options?: {
    forceRefresh?: boolean;
    excludeHosts?: string[];
    failedSourceLabels?: string[];
  }
): Promise<ResolvedStreamsResult> {
  return callCommand<ResolvedStreamsResult>("resolve_media_streams", {
    pluginId,
    itemId,
    category,
    stremioVideoId,
    stremioType,
    forceRefresh: options?.forceRefresh,
    excludeHosts: options?.excludeHosts,
    failedSourceLabels: options?.failedSourceLabels,
  });
}

export function addRepoFromUrl(url: string): Promise<RepositorySummary> {
  return callCommand<RepositorySummary>("add_repo_from_url", { url });
}

export function addRepoFromJson(rawJson: string): Promise<RepositorySummary> {
  return callCommand<RepositorySummary>("add_repo_from_json", { rawJson });
}

export function toggleRepo(repoId: string, enabled: boolean): Promise<void> {
  return callCommand<void>("toggle_repo", { repoId, enabled });
}

export function refreshRepo(repoId: string): Promise<RepositorySummary> {
  return callCommand<RepositorySummary>("refresh_repo", { repoId });
}

export function removeRepo(repoId: string): Promise<void> {
  return callCommand<void>("remove_repo", { repoId });
}

export function loadDefaultCatalog(): Promise<RepositorySummary> {
  return callCommand<RepositorySummary>("load_default_catalog");
}

export function checkMpvStatus(customPath?: string): Promise<MpvStatus> {
  return callCommand<MpvStatus>("check_mpv_status", { customPath });
}

export function launchMpv(request: PlayRequest): Promise<LaunchResult> {
  return callCommand<LaunchResult>("launch_mpv", { request });
}

export function toggleFavorite(pluginId: string, itemId: string): Promise<boolean> {
  return callCommand<boolean>("toggle_favorite", { pluginId, itemId });
}

export function listHistory(): Promise<WatchHistoryEntry[]> {
  return callCommand<WatchHistoryEntry[]>("list_history");
}

export function removeHistoryEntry(historyId: string): Promise<void> {
  return callCommand<void>("remove_history_entry", { historyId });
}

export function clearWatchHistory(): Promise<void> {
  return callCommand<void>("clear_watch_history");
}

export function updateSettings(patch: AppSettingsPatch): Promise<AppSettings> {
  return callCommand<AppSettings>("update_settings", { patch });
}

export function getLibrarySnapshot(): Promise<LibrarySnapshot> {
  return callCommand<LibrarySnapshot>("get_library_snapshot");
}

export function simklStartPinAuth(): Promise<SimklPinChallenge> {
  return callCommand<SimklPinChallenge>("simkl_start_pin_auth");
}

export function simklPollPinAuth(deviceCode: string): Promise<SimklAuthPollResult> {
  return callCommand<SimklAuthPollResult>("simkl_poll_pin_auth", { deviceCode });
}

export function simklDisconnect(): Promise<void> {
  return callCommand<void>("simkl_disconnect");
}

export function simklSyncNow(): Promise<SimklSyncSummary> {
  return callCommand<SimklSyncSummary>("simkl_sync_now");
}

export function simklUpdateListStatus(
  ids: ExternalIds,
  title: string,
  year: number | undefined,
  category: MediaCategory,
  status: SimklStatus
): Promise<void> {
  return callCommand<void>("simkl_update_list_status", {
    ids,
    title,
    year,
    category,
    status,
  });
}

export function exportReposBackup(): Promise<string> {
  return callCommand<string>("export_repos_backup");
}

export function createStreamProxy(
  url: string,
  headers?: Record<string, string>,
  convertSrt = false
): Promise<string> {
  return callCommand<string>("create_stream_proxy", {
    url,
    headers,
    convertSrt,
  });
}

export function recordPlaybackStart(request: PlayRequest): Promise<WatchHistoryEntry> {
  return callCommand<WatchHistoryEntry>("record_playback_start", { request });
}

export function reportPlaybackProgress(report: PlaybackProgressReport): Promise<boolean> {
  return callCommand<boolean>("report_playback_progress", { report }).then((completed) => {
    window.dispatchEvent(
      new CustomEvent("winstream:progress-changed", {
        detail: { immediate: Boolean(report.ended || completed || report.paused === true) },
      })
    );
    return completed;
  });
}

export async function openExternalUrl(url: string): Promise<void> {
  if (!/^https?:\/\//i.test(url)) {
    throw new WinStreamIpcError("Only http:// or https:// URLs can be opened externally");
  }
  await openUrl(url);
}

export function onMpvProgress(
  handler: (payload: MpvProgressEvent) => void
): Promise<UnlistenFn> {
  return listen<MpvProgressEvent>("mpv://progress", (event) => handler(event.payload));
}

export function onMpvEnded(handler: (payload: MpvEndedEvent) => void): Promise<UnlistenFn> {
  return listen<MpvEndedEvent>("mpv://ended", (event) => handler(event.payload));
}

export function onSimklSyncStatus(
  handler: (payload: SimklSyncStatusEvent) => void
): Promise<UnlistenFn> {
  return listen<SimklSyncStatusEvent>("simkl://sync-status", (event) => handler(event.payload));
}

export function startEmbeddedMpv(
  payload: EmbeddedMpvStartPayload
): Promise<EmbeddedMpvSnapshot> {
  return callCommand<EmbeddedMpvSnapshot>("embedded_mpv_start", { payload });
}

export function sendEmbeddedMpvCommand(command: EmbeddedMpvCommand): Promise<void> {
  return callCommand<void>("embedded_mpv_command", { command });
}

export function getEmbeddedMpvState(): Promise<EmbeddedMpvSnapshot | null> {
  return callCommand<EmbeddedMpvSnapshot | null>("embedded_mpv_get_state");
}

export function toggleEmbeddedMpvFullscreen(): Promise<boolean> {
  return callCommand<boolean>("embedded_mpv_toggle_fullscreen");
}

export function syncEmbeddedMpvBounds(): Promise<void> {
  return callCommand<void>("embedded_mpv_sync_bounds");
}

export function stopEmbeddedMpv(): Promise<number> {
  return callCommand<number>("embedded_mpv_stop");
}

export function handoffEmbeddedMpvExternal(): Promise<LaunchResult> {
  return callCommand<LaunchResult>("embedded_mpv_handoff_external");
}

export function onEmbeddedMpvState(
  handler: (payload: EmbeddedMpvSnapshot) => void
): Promise<UnlistenFn> {
  return listen<EmbeddedMpvSnapshot>("embedded-mpv://state", (event) => handler(event.payload));
}

export function onEmbeddedMpvClosed(
  handler: (payload: { positionSecs: number }) => void
): Promise<UnlistenFn> {
  return listen<{ positionSecs: number }>("embedded-mpv://closed", (event) =>
    handler(event.payload)
  );
}

export function enrichCatalogLanguages(): Promise<LanguageScanSummary> {
  return callCommand<LanguageScanSummary>("enrich_catalog_languages");
}

export function onLanguageScanProgress(
  handler: (payload: LanguageScanProgressEvent) => void
): Promise<UnlistenFn> {
  return listen<LanguageScanProgressEvent>("catalog://language-scan-progress", (event) =>
    handler(event.payload)
  );
}

export function onHistoryUpdated(handler: () => void): Promise<UnlistenFn> {
  return listen("winstream:history-updated", () => handler());
}

export function testDnsMode(dnsMode: DnsMode): Promise<string> {
  return callCommand<string>("test_dns_mode", { dnsMode });
}

export function resolveCrossSourceStreams(params: {
  excludePluginId: string;
  title: string;
  year?: number;
  category: MediaCategory;
  imdbId?: string;
  season?: number;
  episode?: number;
}): Promise<StreamSource[]> {
  return callCommand<StreamSource[]>("resolve_cross_source_streams", params);
}

export function onDefaultCatalogSeeded(handler: () => void): Promise<UnlistenFn> {
  return listen("winstream:catalog-seeded", () => handler());
}
