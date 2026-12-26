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

export function inferExtStreamType(url: string): StreamType {
  const lower = url.toLowerCase();
  if (lower.includes(".m3u8")) return "hls";
  return "mp4";
}

export function inferExtQualityBadge(quality: string): QualityBadge {
  const lower = quality.toLowerCase();
  if (lower.includes("2160") || lower.includes("4k")) return "4K";
  if (lower.includes("1080")) return "1080p";
  if (lower.includes("720")) return "720p";
  if (lower.includes("480") || lower.includes("360") || lower.includes("sd")) return "SD";
  return "HLS";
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
    streamType: inferExtStreamType(v.url),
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
  if (lower.includes("2160") || lower.includes("4k")) return 2160;
  if (lower.includes("1440") || lower.includes("2k")) return 1440;
  if (lower.includes("1080")) return 1080;
  if (lower.includes("720")) return 720;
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
  if (key.length > 0 && key.length <= 16) {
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
    return [...videos]
      .sort((a, b) => providerQualityRank(b.quality) - providerQualityRank(a.quality))
      .map(mapExtVideoToStreamSource);
  }
  if (params.pluginId.startsWith("provider:")) {
    const providerId = params.pluginId.slice("provider:".length);
    const found = await getStreams(providerId, params.itemId, params.episode.episodeKey);
    return [...found]
      .sort((a, b) => providerQualityRank(b.quality) - providerQualityRank(a.quality))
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
