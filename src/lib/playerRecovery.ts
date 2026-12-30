import { sortSourcesByAudioPreference } from "./languages";
import { extractSourceHost } from "./sourceFailover";
import { resolveCrossSourceStreams, resolveMediaStreams } from "./tauri";
import type { AudioPreference, PlayRequest, StreamSource } from "../types/media";

export interface InPlayerFallbackParams {
  request: PlayRequest;
  stremioVideoId?: string;
  stremioType?: string;
  excludeHosts: string[];
  failedSourceLabels: string[];
  audioPreference: AudioPreference;
  preferredAudioLang?: string;
  excludedUrls: Set<string>;
}

export async function resolveInPlayerFallbackSources(
  params: InPlayerFallbackParams
): Promise<StreamSource[]> {
  const {
    request,
    stremioVideoId,
    stremioType,
    excludeHosts,
    failedSourceLabels,
    audioPreference,
    preferredAudioLang,
    excludedUrls,
  } = params;

  const isNonCatalogSource =
    request.pluginId.startsWith("provider:") || request.pluginId.startsWith("ext:");

  const rawSources: StreamSource[] = [];

  if (!isNonCatalogSource) {
    try {
      const resolved = await resolveMediaStreams(
        request.pluginId,
        request.itemId,
        request.category,
        stremioVideoId,
        stremioType,
        {
          forceRefresh: true,
          excludeHosts,
          failedSourceLabels,
        }
      );
      rawSources.push(...resolved.sources);
    } catch {
      // Fall through to cross-source fallback below
    }
  }

  if (isNonCatalogSource || rawSources.length === 0) {
    const crossSources = await resolveCrossSourceStreams({
      excludePluginId: request.pluginId,
      title: request.title,
      category: request.category,
      imdbId: request.externalIds?.imdbId,
      season: request.seasonNumber,
      episode: request.episodeNumber,
    });
    rawSources.push(...crossSources);
  }

  const excludedHostSet = new Set(
    excludeHosts.map((h) => h.trim().toLowerCase()).filter(Boolean)
  );
  const seenUrls = new Set<string>();
  const filtered: StreamSource[] = [];

  for (const src of rawSources) {
    if (src.url === request.streamUrl) continue;
    if (excludedUrls.has(src.url)) continue;
    const host = extractSourceHost(src.url);
    if (host && excludedHostSet.has(host)) continue;
    if (seenUrls.has(src.url)) continue;
    seenUrls.add(src.url);
    filtered.push(src);
  }

  return sortSourcesByAudioPreference(filtered, audioPreference, preferredAudioLang ?? "en");
}
