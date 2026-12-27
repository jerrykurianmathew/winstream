import { invoke } from "@tauri-apps/api/core";

export interface ExtRepo {
  url: string;
  name: string;
  addedAt: number;
  lastFetchedAt?: number | null;
  lastError?: string | null;
  extensionCount?: number;
}

export interface ExtCatalogEntry {
  id: string;
  name: string;
  version: string;
  lang: string;
  iconUrl: string;
  sourceCodeUrl: string;
  baseUrl: string;
  isNsfw: boolean;
  hasCloudflare: boolean;
  repoUrl: string;
  installed: boolean;
  installedVersion: string | null;
  updateAvailable: boolean;
  kind?: "mangayomi" | "nuvio" | string;
  description?: string;
  supportedTypes?: string[];
}

export interface ExtInstalledEntry {
  id: string;
  name: string;
  version: string;
  lang: string;
  iconUrl: string;
  sourceCodeUrl: string;
  baseUrl: string;
  isNsfw: boolean;
  hasCloudflare: boolean;
  repoUrl: string;
  installedAt: number;
  enabled?: boolean;
  sha256?: string | null;
  hasBackup?: boolean;
  kind?: "mangayomi" | "nuvio" | string;
  description?: string;
  supportedTypes?: string[];
}

export function isNuvioExtension(ext: { kind?: string }): boolean {
  return ext.kind?.toLowerCase() === "nuvio";
}

export interface ExtRepoTestResult {
  ok: boolean;
  url: string;
  extensionCount: number;
  latencyMs: number;
  message: string;
}

export interface ExtNetworkOverrides {
  cookie: string;
  userAgent: string;
}

export interface ExtDomainOverrides {
  sourceUrl?: string | null;
  domains: Record<string, string>;
  updatedAt?: number | null;
}

export function extGetDomainOverrides(): Promise<ExtDomainOverrides> {
  return invoke<ExtDomainOverrides>("ext_get_domain_overrides");
}

export function extSaveDomainOverrides(
  rawText: string,
  sourceUrl?: string | null
): Promise<ExtDomainOverrides> {
  return invoke<ExtDomainOverrides>("ext_save_domain_overrides", {
    rawText,
    sourceUrl: sourceUrl ?? null,
  });
}

export function extImportDomainOverridesUrl(url: string): Promise<ExtDomainOverrides> {
  return invoke<ExtDomainOverrides>("ext_import_domain_overrides_url", { url });
}

export function extClearDomainOverrides(): Promise<ExtDomainOverrides> {
  return invoke<ExtDomainOverrides>("ext_clear_domain_overrides");
}

export interface NuvioPluginHealthEntry {
  id: string;
  successes: number;
  consecutiveFailures: number;
  attempts: number;
  lastStatus?: string | null;
  updatedAt: number;
}

export interface NuvioPluginTestResult {
  id: string;
  name: string;
  status: "working" | "empty" | "blocked" | "mismatch" | "timeout" | "error" | string;
  playableCount: number;
  blockedCount: number;
  latencyMs: number;
  detail: string;
}

export function extListNuvioHealth(): Promise<NuvioPluginHealthEntry[]> {
  return invoke<NuvioPluginHealthEntry[]>("ext_list_nuvio_health");
}

export function extResetNuvioHealth(): Promise<void> {
  return invoke<void>("ext_reset_nuvio_health");
}

export function extTestNuvioPlugins(
  extensionIds?: string[]
): Promise<NuvioPluginTestResult[]> {
  return invoke<NuvioPluginTestResult[]>("ext_test_nuvio_plugins", { extensionIds });
}

export interface ExtSearchItem {
  name: string;
  url: string;
  posterUrl: string;
}

export interface ExtSearchPage {
  items: ExtSearchItem[];
  hasNextPage: boolean;
}

export interface ExtEpisode {
  name: string;
  url: string;
}

export interface ExtDetail {
  name: string;
  posterUrl: string;
  description: string;
  genres: string[];
  status: number | null;
  url: string;
  episodes: ExtEpisode[];
}

export interface ExtSubtitle {
  url: string;
  label: string;
  lang: string;
}

export interface ExtVideoSource {
  url: string;
  quality: string;
  headers: Record<string, string>;
  subtitles: ExtSubtitle[];
}

export interface ExtPrefEntry {
  key: string;
  kind: "switch" | "list" | "multiSelect" | "text";
  title: string;
  summary: string;
  value: boolean | string | string[];
  entries: string[];
  entryValues: string[];
}

export const EXTENSIONS_UPDATED_EVENT = "winstream:extensions-updated";

export function notifyExtensionsUpdated(): void {
  window.dispatchEvent(new CustomEvent(EXTENSIONS_UPDATED_EVENT));
}

export function extAddRepo(url: string): Promise<ExtRepo> {
  return invoke<ExtRepo>("ext_add_repo", { url });
}

export function extListRepos(): Promise<ExtRepo[]> {
  return invoke<ExtRepo[]>("ext_list_repos");
}

export function extRemoveRepo(url: string): Promise<void> {
  return invoke<void>("ext_remove_repo", { url });
}

export function extListInstalled(): Promise<ExtInstalledEntry[]> {
  return invoke<ExtInstalledEntry[]>("ext_list_installed");
}

export function extFetchCatalog(): Promise<ExtCatalogEntry[]> {
  return invoke<ExtCatalogEntry[]>("ext_fetch_catalog");
}

export function extInstall(extensionId: string): Promise<ExtInstalledEntry> {
  return invoke<ExtInstalledEntry>("ext_install", { extensionId });
}

export function extUninstall(extensionId: string): Promise<void> {
  return invoke<void>("ext_uninstall", { extensionId });
}

export function extSearch(
  extensionId: string,
  query: string,
  page = 1
): Promise<ExtSearchPage> {
  return invoke<ExtSearchPage>("ext_search", { extensionId, query, page });
}

export function extLatest(extensionId: string, page = 1): Promise<ExtSearchPage> {
  return invoke<ExtSearchPage>("ext_latest", { extensionId, page });
}

export function extGetPreferences(extensionId: string): Promise<ExtPrefEntry[]> {
  return invoke<ExtPrefEntry[]>("ext_get_preferences", { extensionId });
}

export function extSetPreference(
  extensionId: string,
  key: string,
  value: boolean | string | string[]
): Promise<void> {
  return invoke<void>("ext_set_preference", { extensionId, key, value });
}

export function extGetDetail(extensionId: string, url: string): Promise<ExtDetail> {
  return invoke<ExtDetail>("ext_get_detail", { extensionId, url });
}

export function extGetVideoList(
  extensionId: string,
  episodeUrl: string
): Promise<ExtVideoSource[]> {
  return invoke<ExtVideoSource[]>("ext_get_video_list", { extensionId, episodeUrl });
}

export function extTestRepo(url: string): Promise<ExtRepoTestResult> {
  return invoke<ExtRepoTestResult>("ext_test_repo", { url });
}

export function extToggleEnabled(
  extensionId: string,
  enabled: boolean
): Promise<ExtInstalledEntry> {
  return invoke<ExtInstalledEntry>("ext_toggle_enabled", { extensionId, enabled });
}

export function extRollback(extensionId: string): Promise<ExtInstalledEntry> {
  return invoke<ExtInstalledEntry>("ext_rollback", { extensionId });
}

export function extGetNetworkOverrides(
  extensionId: string
): Promise<ExtNetworkOverrides> {
  return invoke<ExtNetworkOverrides>("ext_get_network_overrides", { extensionId });
}

export function extSetNetworkOverrides(
  extensionId: string,
  cookie: string | null,
  userAgent: string | null
): Promise<void> {
  return invoke<void>("ext_set_network_overrides", {
    extensionId,
    cookie,
    userAgent,
  });
}

export function extMergeSyncRepos(repoUrls: string[]): Promise<ExtRepo[]> {
  return invoke<ExtRepo[]>("ext_merge_sync_repos", { repoUrls });
}
