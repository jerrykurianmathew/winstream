import { invoke } from "@tauri-apps/api/core";
import {
  cs3Invoke,
  dedupeExtRepos,
  hasNativeCloudStreamHost,
  isCloudStreamExtension,
  isCloudStreamExtensionId,
  isMisplacedCloudStreamRepo,
  looksLikeCloudStreamRepoUrl,
  type Cs3RepoTestTryResult,
  type Cs3RepoTryAddResult,
} from "../lib/cloudstreamAndroid";

export {
  hasNativeCloudStreamHost,
  isCloudStreamExtension,
  isCloudStreamExtensionId,
};

export interface ExtRepo {
  url: string;
  name: string;
  addedAt: number;
  lastFetchedAt?: number | null;
  lastError?: string | null;
  extensionCount?: number;
  enabled?: boolean;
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
  kind?: "mangayomi" | "nuvio" | "cloudstream" | string;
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
  kind?: "mangayomi" | "nuvio" | "cloudstream" | string;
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

export async function extGetDomainOverrides(): Promise<ExtDomainOverrides> {
  const res = await invoke<ExtDomainOverrides>("ext_get_domain_overrides");
  if (hasNativeCloudStreamHost()) {
    void cs3Invoke("setDomainOverrides", {
      domainsJson: JSON.stringify(res.domains ?? {}),
    }).catch(() => {});
  }
  return res;
}

export async function extSaveDomainOverrides(
  rawText: string,
  sourceUrl?: string | null
): Promise<ExtDomainOverrides> {
  const res = await invoke<ExtDomainOverrides>("ext_save_domain_overrides", {
    rawText,
    sourceUrl: sourceUrl ?? null,
  });
  if (hasNativeCloudStreamHost()) {
    void cs3Invoke("setDomainOverrides", {
      domainsJson: JSON.stringify(res.domains ?? {}),
    }).catch(() => {});
  }
  return res;
}

export async function extImportDomainOverridesUrl(url: string): Promise<ExtDomainOverrides> {
  const res = await invoke<ExtDomainOverrides>("ext_import_domain_overrides_url", { url });
  if (hasNativeCloudStreamHost()) {
    void cs3Invoke("setDomainOverrides", {
      domainsJson: JSON.stringify(res.domains ?? {}),
    }).catch(() => {});
  }
  return res;
}

export async function extClearDomainOverrides(): Promise<ExtDomainOverrides> {
  const res = await invoke<ExtDomainOverrides>("ext_clear_domain_overrides");
  if (hasNativeCloudStreamHost()) {
    void cs3Invoke("setDomainOverrides", { domainsJson: "{}" }).catch(() => {});
  }
  return res;
}

export interface Cs3BackupPayload {
  repos: ExtRepo[];
  installed: ExtInstalledEntry[];
}

export async function extExportCs3Backup(): Promise<Cs3BackupPayload | null> {
  if (!hasNativeCloudStreamHost()) return null;
  return cs3Invoke<Cs3BackupPayload>("exportBackup").catch(() => null);
}

export async function extImportCs3Backup(
  payload: Cs3BackupPayload
): Promise<{ reposRestored: number; pluginsRestored: number }> {
  if (!hasNativeCloudStreamHost()) {
    return { reposRestored: 0, pluginsRestored: 0 };
  }
  return cs3Invoke<{ reposRestored: number; pluginsRestored: number }>(
    "importBackup",
    { backupJson: JSON.stringify(payload) },
    { timeoutMs: 45_000 }
  ).catch(() => ({ reposRestored: 0, pluginsRestored: 0 }));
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

export interface ExtHomeItem {
  name: string;
  url: string;
  posterUrl: string;
  mediaType?: "movie" | "series" | "anime" | "live" | string;
  isNsfw?: boolean;
}

export interface ExtHomeSection {
  name: string;
  items: ExtHomeItem[];
}

export interface ExtSearchPage {
  items: ExtSearchItem[];
  hasNextPage: boolean;
}

export interface ExtEpisode {
  name: string;
  url: string;
  season?: number;
  episode?: number;
  dubStatus?: "sub" | "dub" | string;
}

export interface ExtDetail {
  name: string;
  posterUrl: string;
  description: string;
  genres: string[];
  status: number | null;
  url: string;
  mediaType?: "movie" | "series" | "anime" | "live" | string;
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
  streamType?: "hls" | "dash" | "mp4" | string;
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

const attemptedCs3Migrations = new Set<string>();

async function migrateMisplacedCs3Repos(
  rustRepos: ExtRepo[],
  cs3Repos: ExtRepo[]
): Promise<{ rustRepos: ExtRepo[]; cs3Repos: ExtRepo[] }> {
  if (!hasNativeCloudStreamHost()) {
    return { rustRepos, cs3Repos };
  }
  const cs3ByUrl = new Set(cs3Repos.map((r) => r.url.trim().toLowerCase()));
  const keptRust: ExtRepo[] = [];
  const nextCs3: ExtRepo[] = [...cs3Repos];

  for (const repo of rustRepos) {
    const key = repo.url.trim().toLowerCase();
    if (cs3ByUrl.has(key)) {
      await invoke<void>("ext_remove_repo", { url: repo.url }).catch(() => {});
      continue;
    }
    if (isMisplacedCloudStreamRepo(repo) && !attemptedCs3Migrations.has(key)) {
      attemptedCs3Migrations.add(key);
      const res = await cs3Invoke<Cs3RepoTryAddResult>("tryAddRepo", {
        url: repo.url,
      }).catch(() => ({ matched: false }) as Cs3RepoTryAddResult);
      if (res.matched && res.repo) {
        nextCs3.push(res.repo);
        cs3ByUrl.add(key);
        await invoke<void>("ext_remove_repo", { url: repo.url }).catch(() => {});
        continue;
      }
    }
    keptRust.push(repo);
  }

  return { rustRepos: keptRust, cs3Repos: nextCs3 };
}

export async function extAddRepo(url: string): Promise<ExtRepo> {
  if (hasNativeCloudStreamHost()) {
    const res = await cs3Invoke<Cs3RepoTryAddResult>("tryAddRepo", { url });
    if (res.matched && res.repo) {
      await invoke<void>("ext_remove_repo", { url: url.trim() }).catch(() => {});
      return res.repo;
    }
  }
  try {
    return await invoke<ExtRepo>("ext_add_repo", { url });
  } catch (err) {
    if (!hasNativeCloudStreamHost() && looksLikeCloudStreamRepoUrl(url)) {
      throw new Error("CloudStream (.cs3) repositories are only supported on Android.", {
        cause: err,
      });
    }
    throw err;
  }
}

export async function extListRepos(): Promise<ExtRepo[]> {
  const rustRepos = await invoke<ExtRepo[]>("ext_list_repos");
  if (!hasNativeCloudStreamHost()) return rustRepos;
  const cs3Repos = await cs3Invoke<ExtRepo[]>("listRepos").catch(() => [] as ExtRepo[]);
  const migrated = await migrateMisplacedCs3Repos(rustRepos, cs3Repos);
  return dedupeExtRepos(migrated.rustRepos, migrated.cs3Repos);
}

export async function extToggleRepo(url: string, enabled: boolean): Promise<ExtRepo> {
  if (hasNativeCloudStreamHost()) {
    try {
      return await cs3Invoke<ExtRepo>("toggleRepo", { url, enabled });
    } catch {
      return invoke<ExtRepo>("ext_toggle_repo", { url, enabled });
    }
  }
  return invoke<ExtRepo>("ext_toggle_repo", { url, enabled });
}

export async function extRemoveRepo(url: string): Promise<void> {
  if (hasNativeCloudStreamHost()) {
    await Promise.all([
      cs3Invoke<{ removed: boolean }>("removeRepo", { url }).catch(() => ({
        removed: false,
      })),
      invoke<void>("ext_remove_repo", { url }).catch(() => {}),
    ]);
    return;
  }
  return invoke<void>("ext_remove_repo", { url });
}

export async function extListInstalled(): Promise<ExtInstalledEntry[]> {
  const rustList = await invoke<ExtInstalledEntry[]>("ext_list_installed");
  if (!hasNativeCloudStreamHost()) return rustList;
  const cs3List = await cs3Invoke<ExtInstalledEntry[]>("listInstalled").catch(
    () => [] as ExtInstalledEntry[]
  );
  return [...rustList, ...cs3List];
}

export async function extFetchCatalog(): Promise<ExtCatalogEntry[]> {
  if (!hasNativeCloudStreamHost()) {
    return invoke<ExtCatalogEntry[]>("ext_fetch_catalog").catch(
      () => [] as ExtCatalogEntry[]
    );
  }
  // Ensure any misplaced CS3 repos synced into Rust are migrated before fetching
  await extListRepos().catch(() => [] as ExtRepo[]);
  const [rustCatalog, cs3Catalog] = await Promise.all([
    invoke<ExtCatalogEntry[]>("ext_fetch_catalog").catch(() => [] as ExtCatalogEntry[]),
    cs3Invoke<ExtCatalogEntry[]>("fetchCatalog", {}, { timeoutMs: 45_000 }).catch(
      () => [] as ExtCatalogEntry[]
    ),
  ]);
  return [...rustCatalog, ...cs3Catalog];
}

export function extInstall(extensionId: string): Promise<ExtInstalledEntry> {
  if (isCloudStreamExtensionId(extensionId)) {
    return cs3Invoke<ExtInstalledEntry>("install", { extensionId }, { timeoutMs: 45_000 });
  }
  return invoke<ExtInstalledEntry>("ext_install", { extensionId });
}

export async function extUninstall(extensionId: string): Promise<void> {
  if (isCloudStreamExtensionId(extensionId)) {
    await cs3Invoke("uninstall", { extensionId });
    return;
  }
  return invoke<void>("ext_uninstall", { extensionId });
}

export function extSearch(
  extensionId: string,
  query: string,
  page = 1
): Promise<ExtSearchPage> {
  if (isCloudStreamExtensionId(extensionId)) {
    return cs3Invoke<ExtSearchPage>("search", { extensionId, query, page });
  }
  return invoke<ExtSearchPage>("ext_search", { extensionId, query, page });
}

export function extLatest(extensionId: string, page = 1): Promise<ExtSearchPage> {
  if (isCloudStreamExtensionId(extensionId)) {
    return cs3Invoke<ExtSearchPage>("latest", { extensionId, page });
  }
  return invoke<ExtSearchPage>("ext_latest", { extensionId, page });
}

export async function extGetHomeSections(extensionId: string): Promise<ExtHomeSection[]> {
  if (isCloudStreamExtensionId(extensionId)) {
    return cs3Invoke<ExtHomeSection[]>("getHomeSections", { extensionId });
  }
  const res = await extLatest(extensionId, 1);
  return res.items.length > 0 ? [{ name: "Latest", items: res.items }] : [];
}

export function extGetPreferences(extensionId: string): Promise<ExtPrefEntry[]> {
  if (isCloudStreamExtensionId(extensionId)) {
    return Promise.resolve([]);
  }
  return invoke<ExtPrefEntry[]>("ext_get_preferences", { extensionId });
}

export function extSetPreference(
  extensionId: string,
  key: string,
  value: boolean | string | string[]
): Promise<void> {
  if (isCloudStreamExtensionId(extensionId)) {
    return Promise.resolve();
  }
  return invoke<void>("ext_set_preference", { extensionId, key, value });
}

export function extGetDetail(extensionId: string, url: string): Promise<ExtDetail> {
  if (isCloudStreamExtensionId(extensionId)) {
    return cs3Invoke<ExtDetail>("getDetail", { extensionId, url });
  }
  return invoke<ExtDetail>("ext_get_detail", { extensionId, url });
}

export function extGetVideoList(
  extensionId: string,
  episodeUrl: string,
  onProgress?: (videos: ExtVideoSource[]) => void
): Promise<ExtVideoSource[]> {
  if (isCloudStreamExtensionId(extensionId)) {
    return cs3Invoke<ExtVideoSource[]>(
      "getVideoList",
      { extensionId, episodeUrl },
      { onProgress }
    );
  }
  return invoke<ExtVideoSource[]>("ext_get_video_list", { extensionId, episodeUrl });
}

export async function extTestRepo(url: string): Promise<ExtRepoTestResult> {
  if (hasNativeCloudStreamHost()) {
    const res = await cs3Invoke<Cs3RepoTestTryResult>("testRepo", { url });
    if (res.matched && res.result) return res.result;
  }
  return invoke<ExtRepoTestResult>("ext_test_repo", { url });
}

export function extToggleEnabled(
  extensionId: string,
  enabled: boolean
): Promise<ExtInstalledEntry> {
  if (isCloudStreamExtensionId(extensionId)) {
    return cs3Invoke<ExtInstalledEntry>("toggleEnabled", { extensionId, enabled });
  }
  return invoke<ExtInstalledEntry>("ext_toggle_enabled", { extensionId, enabled });
}

export function extRollback(extensionId: string): Promise<ExtInstalledEntry> {
  if (isCloudStreamExtensionId(extensionId)) {
    return Promise.reject(new Error("Rollback is not available for CloudStream (.cs3) plugins."));
  }
  return invoke<ExtInstalledEntry>("ext_rollback", { extensionId });
}

export function extGetNetworkOverrides(
  extensionId: string
): Promise<ExtNetworkOverrides> {
  if (isCloudStreamExtensionId(extensionId)) {
    return Promise.resolve({ cookie: "", userAgent: "" });
  }
  return invoke<ExtNetworkOverrides>("ext_get_network_overrides", { extensionId });
}

export function extSetNetworkOverrides(
  extensionId: string,
  cookie: string | null,
  userAgent: string | null
): Promise<void> {
  if (isCloudStreamExtensionId(extensionId)) {
    return Promise.resolve();
  }
  return invoke<void>("ext_set_network_overrides", {
    extensionId,
    cookie,
    userAgent,
  });
}

export async function extMergeSyncRepos(repoUrls: string[]): Promise<ExtRepo[]> {
  const dedupedUrls: string[] = [];
  const seenKeys = new Set<string>();
  for (const raw of repoUrls) {
    const trimmed = raw.trim();
    const key = trimmed.toLowerCase();
    if (!trimmed || seenKeys.has(key)) continue;
    seenKeys.add(key);
    dedupedUrls.push(trimmed);
  }

  if (!hasNativeCloudStreamHost()) {
    const nonCs3 = dedupedUrls.filter((u) => !looksLikeCloudStreamRepoUrl(u));
    if (nonCs3.length === 0) {
      return extListRepos();
    }
    return invoke<ExtRepo[]>("ext_merge_sync_repos", { repoUrls: nonCs3 });
  }

  const [rustRepos, cs3Repos] = await Promise.all([
    invoke<ExtRepo[]>("ext_list_repos").catch(() => [] as ExtRepo[]),
    cs3Invoke<ExtRepo[]>("listRepos").catch(() => [] as ExtRepo[]),
  ]);
  const cs3UrlKeys = new Set(cs3Repos.map((r) => r.url.trim().toLowerCase()));
  const rustUrlKeys = new Set(rustRepos.map((r) => r.url.trim().toLowerCase()));
  const rustCandidates: string[] = [];

  for (const url of dedupedUrls) {
    const key = url.toLowerCase();
    if (looksLikeCloudStreamRepoUrl(url)) {
      if (cs3UrlKeys.has(key)) {
        if (rustUrlKeys.has(key)) {
          await invoke<void>("ext_remove_repo", { url }).catch(() => {});
        }
        continue;
      }
      const res = await cs3Invoke<Cs3RepoTryAddResult>("tryAddRepo", { url }).catch(
        () => ({ matched: false }) as Cs3RepoTryAddResult
      );
      if (res.matched && res.repo) {
        cs3UrlKeys.add(key);
        if (rustUrlKeys.has(key)) {
          await invoke<void>("ext_remove_repo", { url }).catch(() => {});
        }
        continue;
      }
    }
    if (!cs3UrlKeys.has(key)) {
      rustCandidates.push(url);
    }
  }

  if (rustCandidates.length > 0) {
    await invoke<ExtRepo[]>("ext_merge_sync_repos", { repoUrls: rustCandidates }).catch(
      () => [] as ExtRepo[]
    );
  }
  return extListRepos();
}
