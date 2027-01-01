import type { ExtHomeSection, ExtInstalledEntry } from "../types/extensions";
import type { ProviderInfo, ProviderMediaItem } from "./tauriApi";

export const HOME_PREFS_UPDATED_EVENT = "winstream:home-prefs-updated";

const KEY_HIDE_NSFW = "winstream:hide_nsfw";
const KEY_HOME_SOURCE = "winstream:home_source";
const KEY_COLLAPSED_SECTIONS = "winstream:home_collapsed_sections";
const KEY_PINNED_HOME_EXTS = "winstream:pinned_home_exts";
const KEY_RECENT_SEARCHES = "winstream:recent_searches";
const KEY_EXT_UPDATE_COUNT = "winstream:ext_update_count";

export const EXT_UPDATE_COUNT_EVENT = "winstream:ext-update-count";
export const FEED_CACHE_TTL_MS = 3 * 60 * 1000;

export interface ProviderFeedBundle {
  provider: ProviderInfo;
  home: ProviderMediaItem[];
  movies: ProviderMediaItem[];
  series: ProviderMediaItem[];
}

export interface CachedApiFeedSnapshot {
  bundles: ProviderFeedBundle[];
  hasFeedProviders: boolean;
  fetchedAt: number;
}

export interface ExtHomeFeedBundle {
  ext: ExtInstalledEntry;
  sections: ExtHomeSection[];
}

export interface CachedExtHomeFeedSnapshot {
  bundles: ExtHomeFeedBundle[];
  hasExtFeeds: boolean;
  fetchedAt: number;
}

function emitHomePrefsUpdated(): void {
  if (typeof window !== "undefined") {
    window.dispatchEvent(new CustomEvent(HOME_PREFS_UPDATED_EVENT));
  }
}

function readStorage(key: string): string | null {
  try {
    if (typeof window === "undefined" || !window.localStorage) return null;
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

function writeStorage(key: string, value: string): void {
  try {
    if (typeof window === "undefined" || !window.localStorage) return;
    window.localStorage.setItem(key, value);
  } catch {
    // Ignore storage quota or private-mode errors
  }
}

export function getHideNsfw(): boolean {
  const raw = readStorage(KEY_HIDE_NSFW);
  if (raw === null) return true;
  return raw !== "false" && raw !== "0";
}

export function setHideNsfw(hide: boolean): void {
  writeStorage(KEY_HIDE_NSFW, hide ? "true" : "false");
  emitHomePrefsUpdated();
}

export function getHomeSourceFilter(): string {
  const raw = readStorage(KEY_HOME_SOURCE)?.trim();
  return raw || "all";
}

export function setHomeSourceFilter(source: string): void {
  writeStorage(KEY_HOME_SOURCE, source.trim() || "all");
  emitHomePrefsUpdated();
}

export function getCollapsedHomeSections(): Record<string, boolean> {
  const raw = readStorage(KEY_COLLAPSED_SECTIONS);
  if (!raw) return {};
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
      return {};
    }
    const out: Record<string, boolean> = {};
    for (const [key, val] of Object.entries(parsed)) {
      if (val === true) out[key] = true;
    }
    return out;
  } catch {
    return {};
  }
}

export function setCollapsedHomeSections(map: Record<string, boolean>): void {
  const compact: Record<string, boolean> = {};
  for (const [key, val] of Object.entries(map)) {
    if (val) compact[key] = true;
  }
  writeStorage(KEY_COLLAPSED_SECTIONS, JSON.stringify(compact));
  emitHomePrefsUpdated();
}

let cachedHomeFeeds: CachedApiFeedSnapshot | null = null;

export function getCachedHomeFeeds(): CachedApiFeedSnapshot | null {
  return cachedHomeFeeds;
}

export function setCachedHomeFeeds(snapshot: CachedApiFeedSnapshot): void {
  cachedHomeFeeds = snapshot;
}

export function clearCachedHomeFeeds(): void {
  cachedHomeFeeds = null;
}

export function isHomeFeedCacheStale(snapshot: CachedApiFeedSnapshot | null): boolean {
  if (!snapshot) return true;
  return Date.now() - snapshot.fetchedAt >= FEED_CACHE_TTL_MS;
}

let cachedExtHomeFeeds: CachedExtHomeFeedSnapshot | null = null;

export function getCachedExtHomeFeeds(): CachedExtHomeFeedSnapshot | null {
  return cachedExtHomeFeeds;
}

export function setCachedExtHomeFeeds(snapshot: CachedExtHomeFeedSnapshot): void {
  cachedExtHomeFeeds = snapshot;
}

export function clearCachedExtHomeFeeds(): void {
  cachedExtHomeFeeds = null;
}

export function isExtHomeFeedCacheStale(snapshot: CachedExtHomeFeedSnapshot | null): boolean {
  if (!snapshot) return true;
  return Date.now() - snapshot.fetchedAt >= FEED_CACHE_TTL_MS;
}

export function getPinnedHomeExtIds(): string[] {
  const raw = readStorage(KEY_PINNED_HOME_EXTS);
  if (!raw) return [];
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed.filter((id): id is string => typeof id === "string" && id.trim().length > 0);
  } catch {
    return [];
  }
}

export function togglePinnedHomeExtId(extId: string): boolean {
  const trimmed = extId.trim();
  if (!trimmed) return false;
  const current = getPinnedHomeExtIds();
  const exists = current.includes(trimmed);
  const next = exists ? current.filter((id) => id !== trimmed) : [trimmed, ...current];
  writeStorage(KEY_PINNED_HOME_EXTS, JSON.stringify(next));
  clearCachedExtHomeFeeds();
  emitHomePrefsUpdated();
  return !exists;
}

export function getRecentSearchQueries(): string[] {
  const raw = readStorage(KEY_RECENT_SEARCHES);
  if (!raw) return [];
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed
      .filter((q): q is string => typeof q === "string" && q.trim().length >= 2)
      .slice(0, 12);
  } catch {
    return [];
  }
}

export function addRecentSearchQuery(query: string): string[] {
  const trimmed = query.trim();
  if (trimmed.length < 2) return getRecentSearchQueries();
  const prev = getRecentSearchQueries().filter(
    (q) => q.toLowerCase() !== trimmed.toLowerCase()
  );
  const next = [trimmed, ...prev].slice(0, 10);
  writeStorage(KEY_RECENT_SEARCHES, JSON.stringify(next));
  return next;
}

export function removeRecentSearchQuery(query: string): string[] {
  const target = query.trim().toLowerCase();
  const next = getRecentSearchQueries().filter((q) => q.toLowerCase() !== target);
  writeStorage(KEY_RECENT_SEARCHES, JSON.stringify(next));
  return next;
}

export function clearRecentSearchQueries(): void {
  writeStorage(KEY_RECENT_SEARCHES, "[]");
}

export function getExtensionUpdateCount(): number {
  const raw = readStorage(KEY_EXT_UPDATE_COUNT);
  const n = Number(raw || "0");
  return Number.isFinite(n) && n > 0 ? Math.floor(n) : 0;
}

export function setExtensionUpdateCount(count: number): void {
  const safe = Math.max(0, Math.floor(count));
  writeStorage(KEY_EXT_UPDATE_COUNT, String(safe));
  if (typeof window !== "undefined") {
    window.dispatchEvent(new CustomEvent(EXT_UPDATE_COUNT_EVENT));
  }
}
