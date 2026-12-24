import { invoke } from "@tauri-apps/api/core";

export interface ExtRepo {
  url: string;
  name: string;
  addedAt: number;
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
