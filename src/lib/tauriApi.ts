import { invoke } from "@tauri-apps/api/core";
import type {
  ExternalIds,
  PlayRequest,
  QualityBadge,
  StreamSource,
  StreamType,
} from "../types/media";

export interface ProviderInfo {
  id: string;
  name: string;
  kind: string;
  hasHome?: boolean;
  hasMovies?: boolean;
  hasSeries?: boolean;
}

export interface JsonProviderStatus {
  id: string;
  name: string;
  kind: string;
  enabled: boolean;
  hasHome?: boolean;
  hasMovies?: boolean;
  hasSeries?: boolean;
}

export interface NativeProviderStatus {
  id: string;
  name: string;
  kind: string;
  description: string;
  enabled: boolean;
  defaultEnabled: boolean;
  configured: boolean;
  statusNote?: string | null;
  envVars?: string[];
  configSource?: string;
  requiresRestartForEnv?: boolean;
  supportsUiConfig?: boolean;
  endpointUrl?: string | null;
  defaultEndpointUrl?: string | null;
  hasHome?: boolean;
  hasMovies?: boolean;
  hasSeries?: boolean;
}

export interface MovieBoxConfigStatus {
  configured: boolean;
  configSource: string;
  hasSecret: boolean;
  secretSource: string;
  hosts: string[];
  secretEncoding: string;
  clientBuildCertSha256: string;
  clientBuildSalt: string;
  gslbPackageName: string;
  gslbDeviceId: string;
  appId: string;
  region: string;
  userAgent: string;
  streamUserAgent: string;
  streamReferer: string;
  envVars: string[];
  requiresRestartForEnv: boolean;
  configError?: string | null;
}

export interface SaveMovieBoxConfigInput {
  hosts: string[];
  secret?: string | null;
  secretEncoding?: string | null;
  clientBuildCertSha256?: string | null;
  clientBuildSalt?: string | null;
  gslbPackageName?: string | null;
  gslbDeviceId?: string | null;
  appId?: string | null;
  region?: string | null;
  userAgent?: string | null;
  streamUserAgent?: string | null;
  streamReferer?: string | null;
}

export type ProviderFeedKind = "home" | "movies" | "series";

export interface ProviderMediaItem {
  id: string;
  title: string;
  poster: string;
  mediaType: "movie" | "tv" | string;
  year?: number | null;
  genres?: string[];
  section?: string | null;
  language?: string | null;
}

export interface ProviderEpisode {
  id: string;
  season: number;
  episode: number;
  title: string;
}

export interface ProviderDubVariant {
  id: string;
  label: string;
}

export interface ProviderMediaDetails {
  id: string;
  title: string;
  poster: string;
  description: string;
  mediaType: "movie" | "tv" | string;
  episodes: ProviderEpisode[];
  dubs?: ProviderDubVariant[];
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

export function listJsonProviders(): Promise<JsonProviderStatus[]> {
  return invoke<JsonProviderStatus[]>("list_json_providers");
}

export function toggleJsonProvider(
  providerId: string,
  enabled: boolean
): Promise<JsonProviderStatus[]> {
  return invoke<JsonProviderStatus[]>("toggle_json_provider", { providerId, enabled });
}

export function listNativeProviders(): Promise<NativeProviderStatus[]> {
  return invoke<NativeProviderStatus[]>("list_native_providers");
}

export function toggleNativeProvider(
  providerId: string,
  enabled: boolean
): Promise<NativeProviderStatus[]> {
  return invoke<NativeProviderStatus[]>("toggle_native_provider", { providerId, enabled });
}

export function saveNativeProviderEndpoint(
  providerId: string,
  url: string
): Promise<NativeProviderStatus[]> {
  return invoke<NativeProviderStatus[]>("save_native_provider_endpoint", { providerId, url });
}

export function clearNativeProviderEndpoint(
  providerId: string
): Promise<NativeProviderStatus[]> {
  return invoke<NativeProviderStatus[]>("clear_native_provider_endpoint", { providerId });
}

export function getMovieBoxConfig(): Promise<MovieBoxConfigStatus> {
  return invoke<MovieBoxConfigStatus>("get_moviebox_config");
}

export function saveMovieBoxConfig(
  params: SaveMovieBoxConfigInput
): Promise<NativeProviderStatus[]> {
  return invoke<NativeProviderStatus[]>("save_moviebox_config", {
    config: {
      hosts: params.hosts,
      secret: params.secret ?? null,
      secretEncoding: params.secretEncoding ?? null,
      clientBuildCertSha256: params.clientBuildCertSha256 ?? null,
      clientBuildSalt: params.clientBuildSalt ?? null,
      gslbPackageName: params.gslbPackageName ?? null,
      gslbDeviceId: params.gslbDeviceId ?? null,
      appId: params.appId ?? null,
      region: params.region ?? null,
      userAgent: params.userAgent ?? null,
      streamUserAgent: params.streamUserAgent ?? null,
      streamReferer: params.streamReferer ?? null,
    },
  });
}

export function clearMovieBoxConfig(): Promise<NativeProviderStatus[]> {
  return invoke<NativeProviderStatus[]>("clear_moviebox_config");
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

export function mapProviderQualityToBadge(quality: string): QualityBadge {
  const lower = quality.toLowerCase();
  if (lower.includes("2160") || lower.includes("4k")) return "4K";
  if (lower.includes("1440") || lower.includes("1080") || lower.includes("2k")) return "1080p";
  if (lower.includes("720")) return "720p";
  if (lower.includes("480") || lower.includes("360") || lower.includes("sd")) return "SD";
  return "HLS";
}

export function mapProviderStreamToStreamSource(
  source: ProviderStreamSource,
  pluginName: string
): StreamSource {
  const headers: Record<string, string> = { ...(source.headers ?? {}) };
  if (source.referer && !headers["Referer"] && !headers["referer"]) {
    headers["Referer"] = source.referer;
  }
  if (source.userAgent && !headers["User-Agent"] && !headers["user-agent"]) {
    headers["User-Agent"] = source.userAgent;
  }
  const streamType: StreamType = source.url.toLowerCase().includes(".m3u8") ? "hls" : "mp4";
  return {
    label: `${pluginName} · ${source.quality}`,
    url: source.url,
    streamType,
    quality: mapProviderQualityToBadge(source.quality),
    headers: Object.keys(headers).length > 0 ? headers : undefined,
    subtitles: source.subtitles.map((s) => ({
      url: s.url,
      label: s.lang || "Subtitle",
      lang: s.lang || undefined,
    })),
  };
}

export function buildProviderPlayRequest(params: {
  provider: ProviderInfo;
  item: ProviderMediaItem;
  source: ProviderStreamSource;
  title?: string;
  posterUrl?: string;
  episode?: ProviderEpisode | null;
  resumeSecs?: number;
  externalIds?: ExternalIds;
}): { request: PlayRequest; mappedSource: StreamSource } {
  const { provider, item, source, episode } = params;
  const lowerType = item.mediaType.toLowerCase();
  const isSeries = lowerType === "tv" || lowerType === "series" || Boolean(episode);
  const mappedSource = mapProviderStreamToStreamSource(source, provider.name);
  const request: PlayRequest = {
    pluginId: `provider:${provider.id}`,
    pluginName: provider.name,
    itemId: item.id,
    title: params.title ?? item.title,
    episodeKey: episode?.id,
    episodeTitle: episode?.title,
    seasonNumber: episode?.season,
    episodeNumber: episode?.episode,
    category: isSeries ? "series" : "movies",
    streamUrl: mappedSource.url,
    streamType: mappedSource.streamType,
    quality: mappedSource.quality,
    posterUrl: params.posterUrl || item.poster || undefined,
    headers: mappedSource.headers,
    subtitles: mappedSource.subtitles,
    resumeSecs: params.resumeSecs,
    externalIds: params.externalIds ?? {},
  };
  return { request, mappedSource };
}
