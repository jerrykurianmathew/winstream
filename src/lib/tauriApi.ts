import { invoke } from "@tauri-apps/api/core";
import { hasNativeAndroidPlayer, launchNativeAndroidPlayer } from "./androidPlayer";

export interface ProviderInfo {
  id: string;
  name: string;
  kind: string;
  hasHome?: boolean;
  hasMovies?: boolean;
  hasSeries?: boolean;
}

export type ProviderFeedKind = "home" | "movies" | "series";

export interface ProviderMediaItem {
  id: string;
  title: string;
  poster: string;
  mediaType: "movie" | "tv" | string;
  year?: number | null;
}

export interface ProviderEpisode {
  id: string;
  season: number;
  episode: number;
  title: string;
}

export interface ProviderMediaDetails {
  id: string;
  title: string;
  poster: string;
  description: string;
  mediaType: "movie" | "tv" | string;
  episodes: ProviderEpisode[];
}

export interface ProviderSubtitleTrack {
  url: string;
  lang: string;
}

export interface ProviderStreamSource {
  url: string;
  quality: string;
  referer?: string | null;
  userAgent?: string | null;
  headers?: Record<string, string>;
  subtitles: ProviderSubtitleTrack[];
}

export interface PlayStreamResult {
  mode: "mpv" | "mobile-handoff" | string;
  source: ProviderStreamSource;
}

export const PROVIDERS_UPDATED_EVENT = "winstream:providers-updated";

export function notifyProvidersUpdated(): void {
  window.dispatchEvent(new CustomEvent(PROVIDERS_UPDATED_EVENT));
}

export function listProviders(): Promise<ProviderInfo[]> {
  return invoke<ProviderInfo[]>("list_providers");
}

export function getProvidersConfigPath(): Promise<string> {
  return invoke<string>("get_providers_config_path");
}

export function getProvidersConfigJson(): Promise<string> {
  return invoke<string>("get_providers_config_json");
}

export function saveProvidersConfig(rawJson: string): Promise<ProviderInfo[]> {
  return invoke<ProviderInfo[]>("save_providers_config", { rawJson });
}

export function reloadProviders(): Promise<ProviderInfo[]> {
  return invoke<ProviderInfo[]>("reload_providers");
}

export function searchMedia(providerId: string, query: string): Promise<ProviderMediaItem[]> {
  return invoke<ProviderMediaItem[]>("search_media", { providerId, query });
}

export function getProviderFeed(
  providerId: string,
  feed: ProviderFeedKind = "home"
): Promise<ProviderMediaItem[]> {
  return invoke<ProviderMediaItem[]>("get_provider_feed", { providerId, feed });
}

export function getMediaDetails(
  providerId: string,
  mediaId: string
): Promise<ProviderMediaDetails> {
  return invoke<ProviderMediaDetails>("get_media_details", { providerId, mediaId });
}

export function getStreams(
  providerId: string,
  mediaId: string,
  episodeId?: string
): Promise<ProviderStreamSource[]> {
  return invoke<ProviderStreamSource[]>("get_streams", {
    providerId,
    mediaId,
    episodeId: episodeId ?? null,
  });
}

export function playStream(source: ProviderStreamSource): Promise<PlayStreamResult> {
  return invoke<PlayStreamResult>("play_stream", { source });
}

export async function playProviderStream(
  source: ProviderStreamSource,
  meta: {
    title: string;
    pluginName: string;
    episodeKey?: string;
    episodeTitle?: string;
    allSources?: ProviderStreamSource[];
    scrobbleThreshold?: number;
    preferredAudioLang?: string;
    preferredSubtitleLang?: string;
    audioPreference?: "sub" | "dub";
  }
): Promise<PlayStreamResult> {
  const result = await playStream(source);

  if (result.mode === "mobile-handoff" && hasNativeAndroidPlayer()) {
    const sourceList = meta.allSources && meta.allSources.length > 0 ? meta.allSources : [result.source];
    const mapped = sourceList.map((src) => {
      const headers: Record<string, string> = { ...(src.headers ?? {}) };
      if (src.referer && !headers["Referer"] && !headers["referer"]) {
        headers["Referer"] = src.referer;
      }
      if (src.userAgent && !headers["User-Agent"] && !headers["user-agent"]) {
        headers["User-Agent"] = src.userAgent;
      }
      return {
        url: src.url,
        label: `${meta.pluginName} · ${src.quality}`,
        quality: src.quality,
        streamType: (src.url.toLowerCase().includes(".m3u8") ? "hls" : "auto") as "hls" | "auto",
        headers: Object.keys(headers).length > 0 ? headers : undefined,
        subtitles: src.subtitles.map((s) => ({
          url: s.url,
          label: s.lang || "Subtitle",
          lang: s.lang || "und",
        })),
      };
    });
    const selectedIdx = Math.max(
      0,
      mapped.findIndex((s) => s.url === result.source.url)
    );

    await launchNativeAndroidPlayer({
      title: meta.title,
      episodeKey: meta.episodeKey,
      episodeTitle: meta.episodeTitle,
      pluginName: meta.pluginName,
      scrobbleThreshold: meta.scrobbleThreshold ?? 85,
      hasNextEpisode: false,
      selectedSourceIndex: selectedIdx,
      preferredAudioLang: meta.preferredAudioLang ?? "en",
      preferredSubtitleLang: meta.preferredSubtitleLang ?? "en",
      audioPreference: meta.audioPreference ?? "sub",
      sources: mapped,
    });
  }

  return result;
}
