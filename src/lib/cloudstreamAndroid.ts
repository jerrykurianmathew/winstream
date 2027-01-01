import { cleanSearchTitle, normalizeDedupTitleKey } from "./contentFilter";
import { parseSeasonEpisodeKey } from "./historyDetail";
import type {
  CategoryFilter,
  MediaCategory,
  QualityBadge,
  StreamSource,
  StreamType,
} from "../types/media";

export interface Cs3RepoTryAddResult {
  matched: boolean;
  repo?: {
    url: string;
    name: string;
    addedAt: number;
    lastFetchedAt?: number | null;
    lastError?: string | null;
    extensionCount?: number;
  };
}

export interface Cs3RepoTestTryResult {
  matched: boolean;
  result?: {
    ok: boolean;
    url: string;
    extensionCount: number;
    latencyMs: number;
    message: string;
  };
}

interface WinStreamCloudStreamBridge {
  isAvailable: () => boolean;
  invoke: (callId: string, method: string, argsJson: string) => void;
}

declare global {
  interface Window {
    WinStreamCloudStream?: WinStreamCloudStreamBridge;
    __onCs3Result?: (callId: string, ok: boolean, payload: string) => void;
    __onCs3Progress?: (callId: string, payload: string) => void;
  }
}

export const CLOUDSTREAM_ID_PREFIX = "cs3:";
export const PHISHER_CS3_REPO_URL =
  "https://raw.githubusercontent.com/phisher98/cloudstream-extensions-phisher/refs/heads/builds/repo.json";

const CS3_CALL_TIMEOUT_MS = 28_000;
const CS3_FALLBACK_PLUGIN_TIMEOUT_MS = 16_000;
const MAX_CS3_FALLBACK_PLUGINS = 4;

interface PendingCs3Call {
  resolve: (value: unknown) => void;
  reject: (reason: Error) => void;
  onProgress?: (value: unknown) => void;
  timer: number;
}

const pendingCalls = new Map<string, PendingCs3Call>();
let nextCallSeq = 1;
let handlerInstalled = false;

function ensureCallbackInstalled(): void {
  if (handlerInstalled || typeof window === "undefined") return;
  handlerInstalled = true;
  window.__onCs3Progress = (callId: string, payload: string) => {
    const pending = pendingCalls.get(callId);
    if (!pending?.onProgress) return;
    try {
      pending.onProgress(JSON.parse(payload));
    } catch {
      // Ignore malformed incremental payloads; final result will reconcile state
    }
  };
  window.__onCs3Result = (callId: string, ok: boolean, payload: string) => {
    const pending = pendingCalls.get(callId);
    if (!pending) return;
    pendingCalls.delete(callId);
    window.clearTimeout(pending.timer);
    if (!ok) {
      pending.reject(new Error(payload || "CloudStream host error"));
      return;
    }
    try {
      pending.resolve(JSON.parse(payload));
    } catch (err) {
      pending.reject(
        err instanceof Error ? err : new Error("Invalid JSON returned by CloudStream host")
      );
    }
  };
}

export function hasNativeCloudStreamHost(): boolean {
  if (typeof window === "undefined") return false;
  try {
    return Boolean(window.WinStreamCloudStream?.isAvailable());
  } catch {
    return false;
  }
}

export function isCloudStreamExtensionId(id: string): boolean {
  return id.startsWith(CLOUDSTREAM_ID_PREFIX);
}

export function isCloudStreamExtension(ext: { id?: string; kind?: string }): boolean {
  return (
    ext.kind?.toLowerCase() === "cloudstream" ||
    Boolean(ext.id && isCloudStreamExtensionId(ext.id))
  );
}

export function looksLikeCloudStreamRepoUrl(url: string): boolean {
  const lower = url.trim().toLowerCase();
  return (
    lower.includes("cloudstream") ||
    lower.endsWith("/repo.json") ||
    lower.includes("/builds/repo.json") ||
    lower.includes("plugins.json")
  );
}

export function isMisplacedCloudStreamRepo(repo: {
  url: string;
  lastError?: string | null;
}): boolean {
  return (
    looksLikeCloudStreamRepoUrl(repo.url) ||
    (repo.lastError ?? "").toLowerCase().includes("cloudstream")
  );
}

export function dedupeExtRepos<T extends { url: string }>(
  rustRepos: T[],
  cs3Repos: T[]
): T[] {
  const seen = new Set<string>();
  const out: T[] = [];
  for (const repo of cs3Repos) {
    const key = repo.url.trim().toLowerCase();
    if (!key || seen.has(key)) continue;
    seen.add(key);
    out.push(repo);
  }
  for (const repo of rustRepos) {
    const key = repo.url.trim().toLowerCase();
    if (!key || seen.has(key)) continue;
    seen.add(key);
    out.push(repo);
  }
  return out;
}

export function cs3MatchesCategory(
  supportedTypes: string[] | undefined,
  category: CategoryFilter | MediaCategory
): boolean {
  if (category === "all" || !supportedTypes || supportedTypes.length === 0) {
    return true;
  }
  const normalized = supportedTypes.map((t) => t.trim().toLowerCase());
  if (category === "movies") {
    return normalized.some((t) => t === "movie" || t === "animemovie");
  }
  if (category === "series") {
    return normalized.some(
      (t) => t === "tvseries" || t === "asiandrama" || t === "cartoon" || t === "anime"
    );
  }
  if (category === "anime") {
    return normalized.some((t) => t === "anime" || t === "animemovie" || t === "ova");
  }
  if (category === "live") {
    return normalized.some((t) => t === "live");
  }
  return true;
}

interface MinimalCs3SearchItem {
  name: string;
  url: string;
  posterUrl: string;
}

interface MinimalCs3Episode {
  name: string;
  url: string;
}

interface MinimalCs3Detail {
  episodes: MinimalCs3Episode[];
}

interface MinimalCs3Video {
  url: string;
  quality: string;
  streamType?: string;
  headers: Record<string, string>;
  subtitles: Array<{ url: string; label: string; lang: string }>;
}

interface MinimalCs3Installed {
  id: string;
  name: string;
  enabled?: boolean;
  supportedTypes?: string[];
}

export function pickBestCs3SearchMatch<T extends MinimalCs3SearchItem>(
  items: T[],
  title: string,
  year?: number
): T | null {
  if (items.length === 0) return null;
  const cleanedQuery = cleanSearchTitle(title).trim();
  if (!cleanedQuery) return null;
  const targetKey = normalizeDedupTitleKey(cleanedQuery);
  const yearStr = year ? String(year) : null;

  let best: T | null = null;
  let bestScore = -1;

  for (const item of items) {
    const itemClean = cleanSearchTitle(item.name).trim();
    if (!itemClean) continue;
    const itemKey = normalizeDedupTitleKey(itemClean);
    let score = -1;
    if (itemKey === targetKey) {
      score = 100;
    } else if (cleanedQuery.length >= 3) {
      if (itemKey.startsWith(targetKey) || targetKey.startsWith(itemKey)) {
        score = 65;
      } else if (itemKey.includes(targetKey) || targetKey.includes(itemKey)) {
        score = 45;
      }
    }
    if (score < 0) continue;
    if (yearStr && item.name.includes(yearStr)) {
      score += 20;
    }
    if (score > bestScore) {
      bestScore = score;
      best = item;
    }
  }
  return best;
}

function parseSimpleEpisodeNumber(name: string, fallbackIdx: number): number {
  const seMatch = /s\d+\s*e(\d+(?:\.\d+)?)/i.exec(name);
  if (seMatch?.[1]) {
    const parsed = Math.floor(Number(seMatch[1]));
    if (Number.isFinite(parsed) && parsed > 0) return parsed;
  }
  const epMatch = /\b(?:ep(?:isode)?\.?\s*|e|#)[\s.:_-]*(\d+(?:\.\d+)?)\b/i.exec(name);
  if (epMatch?.[1]) {
    const parsed = Math.floor(Number(epMatch[1]));
    if (Number.isFinite(parsed) && parsed > 0) return parsed;
  }
  const trailing = /(\d+)\s*$/.exec(name.trim());
  if (trailing?.[1]) {
    const parsed = Number(trailing[1]);
    if (Number.isFinite(parsed) && parsed > 0 && parsed < 5000) return parsed;
  }
  return fallbackIdx + 1;
}

export function pickCs3EpisodeForTarget<T extends MinimalCs3Episode>(
  episodes: T[],
  category: MediaCategory,
  season?: number,
  episode?: number
): T | null {
  if (episodes.length === 0) return null;
  if (category === "movies" || (season == null && episode == null)) {
    return episodes[0] ?? null;
  }
  if (season != null && episode != null) {
    const exactMatch = episodes.find((ep) => {
      const parsed = parseSeasonEpisodeKey(ep.name);
      if (parsed?.season === season && parsed?.episode === episode) return true;
      const seMatch = /\bs0*(\d+)\s*[ex]0*(\d+)\b/i.exec(ep.name);
      if (seMatch?.[1] && seMatch[2]) {
        return Number(seMatch[1]) === season && Number(seMatch[2]) === episode;
      }
      return false;
    });
    if (exactMatch) return exactMatch;
    const altRegex = new RegExp(`season\\s*0*${season}\\D+ep(?:isode)?\\s*0*${episode}\\b`, "i");
    const altMatch = episodes.find((ep) => altRegex.test(ep.name));
    if (altMatch) return altMatch;
  }
  if (episode != null && (season == null || season === 1)) {
    const epOnlyMatch = episodes.find(
      (ep, idx) => parseSimpleEpisodeNumber(ep.name, idx) === episode
    );
    if (epOnlyMatch) return epOnlyMatch;
  }
  return null;
}

function inferCs3StreamType(url: string, explicitType?: string): StreamType {
  if (explicitType?.toLowerCase() === "hls") return "hls";
  return url.toLowerCase().includes(".m3u8") ? "hls" : "mp4";
}

function inferCs3QualityBadge(quality: string): QualityBadge {
  const lower = quality.toLowerCase();
  if (lower.includes("2160") || lower.includes("4k") || lower.includes("uhd") || lower.includes("8k")) {
    return "4K";
  }
  if (
    lower.includes("1440") ||
    lower.includes("2k") ||
    lower.includes("qhd") ||
    lower.includes("1080") ||
    lower.includes("fhd")
  ) {
    return "1080p";
  }
  if (lower.includes("720") || /\bhd\b/.test(lower)) return "720p";
  if (
    lower.includes("480") ||
    lower.includes("360") ||
    lower.includes("240") ||
    lower.includes("sd")
  ) {
    return "SD";
  }
  return "HLS";
}

function cs3QualityRank(label: string): number {
  const lower = label.toLowerCase();
  if (lower.includes("2160") || lower.includes("4k") || lower.includes("uhd") || lower.includes("8k")) {
    return 2160;
  }
  if (lower.includes("1440") || lower.includes("2k") || lower.includes("qhd")) return 1440;
  if (lower.includes("1080") || lower.includes("fhd")) return 1080;
  if (lower.includes("720") || /\bhd\b/.test(lower)) return 720;
  if (lower.includes("480")) return 480;
  if (lower.includes("360")) return 360;
  return 500;
}

export async function resolveCs3StreamsForTitle(opts: {
  excludePluginId?: string;
  title: string;
  year?: number;
  category: MediaCategory;
  season?: number;
  episode?: number;
}): Promise<StreamSource[]> {
  if (!hasNativeCloudStreamHost()) return [];
  const cleaned = cleanSearchTitle(opts.title).trim();
  if (!cleaned) return [];

  let installed: MinimalCs3Installed[];
  try {
    installed = await cs3Invoke<MinimalCs3Installed[]>("listInstalled");
  } catch {
    return [];
  }

  const targets = installed
    .filter(
      (e) =>
        e.enabled !== false &&
        `ext:${e.id}` !== opts.excludePluginId &&
        cs3MatchesCategory(e.supportedTypes, opts.category)
    )
    .slice(0, MAX_CS3_FALLBACK_PLUGINS);

  if (targets.length === 0) return [];

  const settled = await Promise.allSettled(
    targets.map(async (ext): Promise<StreamSource[]> => {
      let timerId: ReturnType<typeof setTimeout> | undefined;
      const work = async (): Promise<StreamSource[]> => {
        const searchRes = await cs3Invoke<{ items: MinimalCs3SearchItem[] }>("search", {
          extensionId: ext.id,
          query: cleaned,
          page: 1,
        });
        const match = pickBestCs3SearchMatch(searchRes.items ?? [], opts.title, opts.year);
        if (!match) return [];

        const detail = await cs3Invoke<MinimalCs3Detail>("getDetail", {
          extensionId: ext.id,
          url: match.url,
        });
        const ep = pickCs3EpisodeForTarget(
          detail.episodes ?? [],
          opts.category,
          opts.season,
          opts.episode
        );
        if (!ep) return [];

        const videos = await cs3Invoke<MinimalCs3Video[]>("getVideoList", {
          extensionId: ext.id,
          episodeUrl: ep.url,
          maxWaitMs: 11_000,
          idleCutoffMs: 3_500,
        });
        return (videos ?? []).map((v) => ({
          label: v.quality ? `${ext.name} · ${v.quality}` : ext.name,
          url: v.url,
          streamType: inferCs3StreamType(v.url, v.streamType),
          quality: inferCs3QualityBadge(v.quality),
          headers: Object.keys(v.headers ?? {}).length > 0 ? v.headers : undefined,
          subtitles: (v.subtitles ?? []).map((s) => ({
            label: s.label,
            lang: s.lang || undefined,
            url: s.url,
          })),
        }));
      };
      const timeoutPromise = new Promise<StreamSource[]>((resolve) => {
        timerId = setTimeout(() => resolve([]), CS3_FALLBACK_PLUGIN_TIMEOUT_MS);
      });
      try {
        return await Promise.race([work(), timeoutPromise]);
      } finally {
        if (timerId !== undefined) clearTimeout(timerId);
      }
    })
  );

  const seenUrls = new Set<string>();
  const out: StreamSource[] = [];
  for (const res of settled) {
    if (res.status !== "fulfilled") continue;
    for (const src of res.value) {
      if (!src.url || seenUrls.has(src.url)) continue;
      seenUrls.add(src.url);
      out.push(src);
    }
  }
  return out.sort((a, b) => cs3QualityRank(b.label) - cs3QualityRank(a.label));
}

export interface Cs3InvokeOptions<T> {
  timeoutMs?: number;
  onProgress?: (partial: T) => void;
}

export function cs3SetDnsMode(dnsMode: string): Promise<void> {
  if (!hasNativeCloudStreamHost()) return Promise.resolve();
  return cs3Invoke("setDnsMode", { dnsMode })
    .then(() => undefined)
    .catch(() => undefined);
}

export function cs3Invoke<T>(
  method: string,
  args: Record<string, unknown> = {},
  opts?: Cs3InvokeOptions<T>
): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    if (typeof window === "undefined" || !window.WinStreamCloudStream) {
      reject(new Error("CloudStream (.cs3) runtime is only available on Android."));
      return;
    }
    ensureCallbackInstalled();
    const callId = `cs3_${nextCallSeq++}_${Date.now()}`;
    const timeoutMs = opts?.timeoutMs ?? CS3_CALL_TIMEOUT_MS;
    const timer = window.setTimeout(() => {
      if (pendingCalls.delete(callId)) {
        reject(new Error(`CloudStream host timed out calling ${method}`));
      }
    }, timeoutMs);

    pendingCalls.set(callId, {
      resolve: (value) => resolve(value as T),
      reject,
      onProgress: opts?.onProgress
        ? (partial) => opts.onProgress?.(partial as T)
        : undefined,
      timer,
    });

    try {
      window.WinStreamCloudStream.invoke(callId, method, JSON.stringify(args));
    } catch (err) {
      pendingCalls.delete(callId);
      window.clearTimeout(timer);
      reject(
        err instanceof Error ? err : new Error(`Failed to invoke CloudStream ${method}`)
      );
    }
  });
}
