import type { ExtHomeSection, ExtInstalledEntry } from "../types/extensions";
import type { ProviderInfo, ProviderMediaItem } from "./tauriApi";

export const HOME_PREFS_UPDATED_EVENT = "winstream:home-prefs-updated";

const KEY_HIDE_NSFW = "winstream:hide_nsfw";
const KEY_HOME_SOURCE = "winstream:home_source";
const KEY_COLLAPSED_SECTIONS = "winstream:home_collapsed_sections";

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
