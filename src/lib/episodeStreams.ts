import {
  extGetVideoList,
  type ExtVideoSource,
} from "../types/extensions";
import type {
  EpisodeDetail,
  MediaCategory,
  QualityBadge,
  StreamSource,
  StreamType,
} from "../types/media";
import { resolveMediaStreams } from "./tauri";
import { getStreams, mapProviderStreamToStreamSource } from "./tauriApi";

export function inferExtStreamType(url: string, explicitType?: string): StreamType {
  if (explicitType?.toLowerCase() === "hls") return "hls";
  const lower = url.toLowerCase();
  if (lower.includes(".m3u8")) return "hls";
  return "mp4";
}

export function inferAndroidExtStreamType(
  url: string,
  explicitType?: string
): StreamType | "dash" {
  const exp = explicitType?.toLowerCase();
  if (exp === "hls") return "hls";
  if (exp === "dash") return "dash";
  const lower = url.toLowerCase();
  if (lower.includes(".m3u8")) return "hls";
  if (lower.includes(".mpd")) return "dash";
  return "mp4";
}

export function inferExtQualityBadge(quality: string): QualityBadge {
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

export function parseExtSeasonEpisode(
  name: string,
  fallbackIdx: number
): { season?: number; episode: number } {
  const seMatch = /\bs0*(\d+)\s*[ex]0*(\d+(?:\.\d+)?)\b/i.exec(name);
  if (seMatch?.[1] && seMatch[2]) {
    const season = Number(seMatch[1]);
    const episode = Math.floor(Number(seMatch[2]));
    if (Number.isFinite(season) && season > 0 && Number.isFinite(episode) && episode > 0) {
      return { season, episode };
    }
  }
  const verboseMatch = /\bseason\s*0*(\d+)\D+ep(?:isode)?\.?\s*0*(\d+(?:\.\d+)?)\b/i.exec(name);
  if (verboseMatch?.[1] && verboseMatch[2]) {
    const season = Number(verboseMatch[1]);
    const episode = Math.floor(Number(verboseMatch[2]));
    if (Number.isFinite(season) && season > 0 && Number.isFinite(episode) && episode > 0) {
      return { season, episode };
    }
  }
  return { episode: parseExtEpisodeNumber(name, fallbackIdx) };
}

export function parseExtEpisodeNumber(name: string, fallbackIdx: number): number {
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

export function mapExtVideoToStreamSource(v: ExtVideoSource): StreamSource {
  return {
    label: v.quality || "Stream",
    url: v.url,
    streamType: inferExtStreamType(v.url, v.streamType),
    quality: inferExtQualityBadge(v.quality),
    headers: Object.keys(v.headers).length > 0 ? v.headers : undefined,
    subtitles: v.subtitles.map((s) => ({
      label: s.label,
      lang: s.lang || undefined,
      url: s.url,
    })),
  };
}

export function providerQualityRank(q: string): number {
  const lower = q.toLowerCase();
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

export function normalizeEpisodeOrder(episodes: EpisodeDetail[]): EpisodeDetail[] {
  if (episodes.length < 2) return [...episodes];
  let asc = 0;
  let desc = 0;
  for (let i = 0; i < episodes.length - 1; i++) {
    const a = episodes[i];
    const b = episodes[i + 1];
    if (!a || !b) continue;
    const diff =
      a.seasonNumber !== b.seasonNumber
        ? a.seasonNumber - b.seasonNumber
        : a.episodeNumber - b.episodeNumber;
    if (diff < 0) asc += 1;
    else if (diff > 0) desc += 1;
  }
  return desc > asc ? [...episodes].reverse() : [...episodes];
}

export function findNextEpisode(
  episodes: EpisodeDetail[],
  currentEpisodeKey?: string | null
): EpisodeDetail | null {
  if (!currentEpisodeKey || episodes.length === 0) return null;
  const ordered = normalizeEpisodeOrder(episodes);
  const idx = ordered.findIndex((e) => e.episodeKey === currentEpisodeKey);
  if (idx >= 0 && idx + 1 < ordered.length) {
    return ordered[idx + 1] ?? null;
  }
  return null;
}

function isOpaqueEpisodeKey(raw: string): boolean {
  const lower = raw.toLowerCase();
  return (
    lower.startsWith("http://") ||
    lower.startsWith("https://") ||
    lower.startsWith("[") ||
    lower.startsWith("{") ||
    lower.startsWith("/") ||
    raw.includes("://") ||
    raw.includes("?") ||
    raw.includes("&") ||
    raw.includes("=")
  );
}

function padTwo(n: number): string {
  return String(n).padStart(2, "0");
}

export function formatHistoryEpisodeBadge(input: {
  episodeKey?: string | null;
  episodeTitle?: string | null;
  category?: MediaCategory | string | null;
}): string | null {
  const cat = (input.category ?? "").trim().toLowerCase();
  if (cat === "movies" || cat === "movie" || cat === "live") {
    return null;
  }

  const key = (input.episodeKey ?? "").trim();
  const title = (input.episodeTitle ?? "").trim();

  if (/^S\d+E\d+$/i.test(key) || /^E\d+$/i.test(key)) {
    return key.toUpperCase();
  }
  const colonMatch = /^(\d+):(\d+)$/.exec(key);
  if (colonMatch?.[1] && colonMatch[2]) {
    const season = Number.parseInt(colonMatch[1], 10);
    const ep = Number.parseInt(colonMatch[2], 10);
    if (season === 0 && ep === 0) return null;
    if (season > 0 && ep > 0) return `S${padTwo(season)}E${padTwo(ep)}`;
    if (ep > 0) return `E${padTwo(ep)}`;
  }

  if (title && !/^(movie|live)$/i.test(title) && !isOpaqueEpisodeKey(title)) {
    const seMatch = /\bS0*(\d+)\s*E0*(\d+)\b/i.exec(title);
    if (seMatch?.[1] && seMatch[2]) {
      return `S${padTwo(Number.parseInt(seMatch[1], 10))}E${padTwo(Number.parseInt(seMatch[2], 10))}`;
    }
    const epOnlyMatch = /\b(?:ep(?:isode)?\.?\s*)0*(\d+)\b/i.exec(title);
    if (epOnlyMatch?.[1]) {
      return `E${padTwo(Number.parseInt(epOnlyMatch[1], 10))}`;
    }
    return title.length > 18 ? `${title.slice(0, 15)}...` : title;
  }

  if (key) {
    const seQuery =
      /(?:^|[?&])(?:se|season)=(\d+).*?(?:[?&])(?:ep|episode)=(\d+)/i.exec(key) ??
      /(?:^|[?&])(?:ep|episode)=(\d+).*?(?:[?&])(?:se|season)=(\d+)/i.exec(key);
    if (seQuery?.[1] && seQuery[2]) {
      const firstIsEp = /(?:^|[?&])(?:ep|episode)=/i.test(seQuery[0].split("&")[0] ?? "");
      const season = Number.parseInt(firstIsEp ? seQuery[2] : seQuery[1], 10);
      const ep = Number.parseInt(firstIsEp ? seQuery[1] : seQuery[2], 10);
      if (season > 0 && ep > 0) return `S${padTwo(season)}E${padTwo(ep)}`;
    }
    if (!isOpaqueEpisodeKey(key) && key.length <= 16) {
      return key;
    }
  }

  return null;
}

export function formatEpisodeBadge(input: {
  episodeKey?: string | null;
  seasonNumber?: number | null;
  episodeNumber?: number | null;
  title?: string | null;
}): string {
  const key = (input.episodeKey ?? "").trim();
  if (/^S\d+E\d+$/i.test(key) || /^E\d+$/i.test(key)) {
    return key.toUpperCase();
  }
  const colonMatch = /^(\d+):(\d+)$/.exec(key);
  if (colonMatch?.[1] && colonMatch[2]) {
    return `S${colonMatch[1]}E${colonMatch[2]}`;
  }
  const epNum = input.episodeNumber ?? 0;
  const seasonNum = input.seasonNumber ?? 0;
  if (epNum > 0) {
    return seasonNum > 1 ? `S${seasonNum}E${epNum}` : `E${epNum}`;
  }
  const title = (input.title ?? "").trim();
  if (title.length > 0 && title.length <= 24) {
    return title;
  }
  if (key.length > 0 && key.length <= 16 && !isOpaqueEpisodeKey(key)) {
    return key;
  }
  if (title.length > 24) {
    return `${title.slice(0, 21)}...`;
  }
  return "EP";
}

export async function resolveEpisodeStreamSources(params: {
  pluginId: string;
  pluginName: string;
  itemId: string;
  category: MediaCategory;
  episode: EpisodeDetail;
  stremioType?: string;
}): Promise<StreamSource[]> {
  if (params.episode.sources.length > 0) {
    return params.episode.sources;
  }
  if (params.pluginId.startsWith("ext:")) {
    const extId = params.pluginId.slice("ext:".length);
    const videos = await extGetVideoList(extId, params.episode.episodeKey);
    const seen = new Set<string>();
    return [...videos]
      .sort((a, b) => providerQualityRank(b.quality) - providerQualityRank(a.quality))
      .filter((v) => {
        if (!v.url || seen.has(v.url)) return false;
        seen.add(v.url);
        return true;
      })
      .map(mapExtVideoToStreamSource);
  }
  if (params.pluginId.startsWith("provider:")) {
    const providerId = params.pluginId.slice("provider:".length);
    const found = await getStreams(providerId, params.itemId, params.episode.episodeKey);
    const seen = new Set<string>();
    return [...found]
      .sort((a, b) => providerQualityRank(b.quality) - providerQualityRank(a.quality))
      .filter((s) => {
        if (!s.url || seen.has(s.url)) return false;
        seen.add(s.url);
        return true;
      })
      .map((s) => mapProviderStreamToStreamSource(s, params.pluginName));
  }
  const res = await resolveMediaStreams(
    params.pluginId,
    params.itemId,
    params.category,
    params.episode.stremioVideoId,
    params.stremioType
  );
  return res.sources;
}
