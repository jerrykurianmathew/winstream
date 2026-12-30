import { isNuvioExtension, type ExtInstalledEntry } from "../types/extensions";
import type {
  CatalogItem,
  EpisodeDetail,
  RepositorySummary,
  SeasonDetail,
  WatchHistoryEntry,
} from "../types/media";
import type { ProviderInfo, ProviderMediaItem } from "./tauriApi";

export type HistoryDetailResolution =
  | {
      kind: "extension";
      extension: ExtInstalledEntry;
      itemUrl: string;
      itemTitle: string;
      itemPoster?: string;
      initialEpisodeKey?: string;
    }
  | {
      kind: "provider";
      provider: ProviderInfo;
      item: ProviderMediaItem;
      initialEpisodeKey?: string;
    }
  | {
      kind: "catalog";
      pluginId: string;
      itemId: string;
      episodeKey?: string;
    }
  | {
      kind: "unavailable";
      title: string;
      detail: string;
      searchTitle: string;
    };

export interface HistoryDetailContext {
  extensions: ExtInstalledEntry[];
  providers: ProviderInfo[];
  repositories: RepositorySummary[];
  catalog: CatalogItem[];
}

export function resolveHistoryDetailTarget(
  entry: WatchHistoryEntry,
  ctx: HistoryDetailContext
): HistoryDetailResolution {
  if (entry.pluginId.startsWith("ext:")) {
    const extId = entry.pluginId.slice("ext:".length);
    const ext = ctx.extensions.find(
      (e) => e.id === extId && e.enabled !== false && !isNuvioExtension(e)
    );
    if (ext) {
      return {
        kind: "extension",
        extension: ext,
        itemUrl: entry.itemId,
        itemTitle: entry.title,
        itemPoster: entry.posterUrl ?? undefined,
        initialEpisodeKey: entry.episodeKey,
      };
    }
    return {
      kind: "unavailable",
      title: "Extension unavailable",
      detail: `"${entry.pluginName}" is disabled or not installed. Enable/install it in Extensions or search for this title.`,
      searchTitle: entry.title,
    };
  }

  if (entry.pluginId.startsWith("provider:")) {
    const providerId = entry.pluginId.slice("provider:".length);
    const provider = ctx.providers.find((p) => p.id === providerId);
    if (provider) {
      return {
        kind: "provider",
        provider,
        item: {
          id: entry.itemId,
          title: entry.title,
          poster: entry.posterUrl ?? "",
          mediaType:
            entry.category === "series" || entry.category === "anime" ? "tv" : "movie",
        },
        initialEpisodeKey: entry.episodeKey,
      };
    }
    return {
      kind: "unavailable",
      title: "Provider unavailable",
      detail: `"${entry.pluginName}" is currently disabled or unconfigured. Enable/configure it in Plugins / Repos or search for this title.`,
      searchTitle: entry.title,
    };
  }

  const repoEnabled = ctx.repositories.some(
    (r) => r.enabled && r.id === entry.pluginId
  );
  const inCatalog = ctx.catalog.some(
    (c) => c.pluginId === entry.pluginId && c.itemId === entry.itemId
  );
  if (repoEnabled || inCatalog) {
    return {
      kind: "catalog",
      pluginId: entry.pluginId,
      itemId: entry.itemId,
      episodeKey: entry.episodeKey,
    };
  }

  return {
    kind: "unavailable",
    title: "Catalog source unavailable",
    detail: `"${entry.pluginName}" is disabled or removed. Re-enable it in Plugins / Repos or search for this title.`,
    searchTitle: entry.title,
  };
}

export function parseSeasonEpisodeKey(
  episodeKey?: string | null
): { season: number; episode: number } | null {
  const raw = episodeKey?.trim();
  if (!raw) return null;
  const seMatch = /^s(\d+)\s*e(\d+)$/i.exec(raw);
  if (seMatch?.[1] && seMatch[2]) {
    return {
      season: Number.parseInt(seMatch[1], 10),
      episode: Number.parseInt(seMatch[2], 10),
    };
  }
  const colonMatch = /^(\d+)\s*:\s*(\d+)$/.exec(raw);
  if (colonMatch?.[1] && colonMatch[2]) {
    return {
      season: Number.parseInt(colonMatch[1], 10),
      episode: Number.parseInt(colonMatch[2], 10),
    };
  }
  const xMatch = /^(\d+)\s*x\s*(\d+)$/i.exec(raw);
  if (xMatch?.[1] && xMatch[2]) {
    return {
      season: Number.parseInt(xMatch[1], 10),
      episode: Number.parseInt(xMatch[2], 10),
    };
  }
  return null;
}

export function matchSeasonEpisodeIndex(
  seasons: SeasonDetail[],
  episodeKey?: string | null
): { seasonIndex: number; episode: EpisodeDetail } | null {
  const raw = episodeKey?.trim();
  if (!raw || seasons.length === 0) return null;
  const targetLower = raw.toLowerCase();

  for (let i = 0; i < seasons.length; i++) {
    const season = seasons[i];
    if (!season) continue;
    const exact = season.episodes.find(
      (ep) => ep.episodeKey.trim().toLowerCase() === targetLower
    );
    if (exact) {
      return { seasonIndex: i, episode: exact };
    }
  }

  const parsed = parseSeasonEpisodeKey(raw);
  if (!parsed) return null;

  for (let i = 0; i < seasons.length; i++) {
    const season = seasons[i];
    if (!season) continue;
    const match = season.episodes.find(
      (ep) =>
        (season.seasonNumber === parsed.season || ep.seasonNumber === parsed.season) &&
        ep.episodeNumber === parsed.episode
    );
    if (match) {
      return { seasonIndex: i, episode: match };
    }
  }

  return null;
}
