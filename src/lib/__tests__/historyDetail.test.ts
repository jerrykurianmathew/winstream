import { describe, expect, it } from "vitest";
import type { ExtInstalledEntry } from "../../types/extensions";
import type {
  CatalogItem,
  RepositorySummary,
  SeasonDetail,
  WatchHistoryEntry,
} from "../../types/media";
import {
  matchSeasonEpisodeIndex,
  parseSeasonEpisodeKey,
  resolveHistoryDetailTarget,
} from "../historyDetail";
import type { ProviderInfo } from "../tauriApi";

function makeEntry(overrides: Partial<WatchHistoryEntry>): WatchHistoryEntry {
  return {
    id: "h1",
    pluginId: "cinemeta",
    pluginName: "Cinemeta",
    itemId: "tt1234567",
    title: "Sample Title",
    streamUrl: "https://cdn.example.com/stream.m3u8",
    streamType: "hls",
    quality: "1080p",
    category: "series",
    positionSecs: 120,
    durationSecs: 1800,
    completed: false,
    playedAt: "2026-12-30T00:00:00Z",
    ...overrides,
  };
}

function makeExtension(overrides: Partial<ExtInstalledEntry> = {}): ExtInstalledEntry {
  return {
    id: "my-ext",
    name: "My Ext",
    version: "1.0.0",
    lang: "en",
    iconUrl: "",
    sourceCodeUrl: "https://repo.example.com/my-ext.js",
    baseUrl: "https://ext.example.com",
    isNsfw: false,
    hasCloudflare: false,
    repoUrl: "https://repo.example.com/index.json",
    installedAt: 1_700_000_000,
    kind: "mangayomi",
    enabled: true,
    ...overrides,
  };
}

describe("resolveHistoryDetailTarget", () => {
  const provider: ProviderInfo = {
    id: "moviebox",
    name: "MovieBox-Compatible API (Custom)",
    kind: "native",
    hasHome: true,
    hasMovies: true,
    hasSeries: true,
  };
  const repo: RepositorySummary = {
    id: "cinemeta",
    name: "Cinemeta",
    description: "Default metadata catalog",
    sourceType: "stremio",
    enabled: true,
    itemCount: 10,
  };
  const catalogItem: CatalogItem = {
    pluginId: "legacy-repo",
    pluginName: "Legacy",
    itemId: "m1",
    title: "Legacy Movie",
    category: "movies",
    aspectRatio: "2:3",
    quality: "1080p",
    streamType: "hls",
    externalIds: {},
    isFavorite: false,
    completed: false,
  };

  it("resolves enabled extension entries and flags missing/disabled extensions", () => {
    const ext = makeExtension();
    const ok = resolveHistoryDetailTarget(
      makeEntry({
        pluginId: "ext:my-ext",
        pluginName: "My Ext",
        itemId: "https://ext.example.com/show/1",
        episodeKey: "https://ext.example.com/show/1/ep2",
        posterUrl: "https://img.example.com/p.jpg",
      }),
      { extensions: [ext], providers: [], repositories: [], catalog: [] }
    );
    expect(ok).toEqual({
      kind: "extension",
      extension: ext,
      itemUrl: "https://ext.example.com/show/1",
      itemTitle: "Sample Title",
      itemPoster: "https://img.example.com/p.jpg",
      initialEpisodeKey: "https://ext.example.com/show/1/ep2",
    });

    const disabled = resolveHistoryDetailTarget(
      makeEntry({ pluginId: "ext:my-ext", pluginName: "My Ext" }),
      {
        extensions: [makeExtension({ enabled: false })],
        providers: [],
        repositories: [],
        catalog: [],
      }
    );
    expect(disabled.kind).toBe("unavailable");
    if (disabled.kind === "unavailable") {
      expect(disabled.title).toBe("Extension unavailable");
      expect(disabled.searchTitle).toBe("Sample Title");
    }

    const missing = resolveHistoryDetailTarget(
      makeEntry({ pluginId: "ext:removed-ext", pluginName: "Removed Ext" }),
      { extensions: [ext], providers: [], repositories: [], catalog: [] }
    );
    expect(missing.kind).toBe("unavailable");
  });

  it("resolves active/search-only providers and flags disabled providers", () => {
    const searchOnly: ProviderInfo = {
      id: "fourkhdhub",
      name: "4KHDHub",
      kind: "native",
      hasHome: false,
      hasMovies: false,
      hasSeries: false,
    };
    const ok = resolveHistoryDetailTarget(
      makeEntry({
        pluginId: "provider:fourkhdhub",
        pluginName: "4KHDHub",
        itemId: "item-42",
        category: "movies",
        episodeKey: undefined,
      }),
      {
        extensions: [],
        providers: [provider, searchOnly],
        repositories: [],
        catalog: [],
      }
    );
    expect(ok).toEqual({
      kind: "provider",
      provider: searchOnly,
      item: {
        id: "item-42",
        title: "Sample Title",
        poster: "",
        mediaType: "movie",
      },
      initialEpisodeKey: undefined,
    });

    const unavailable = resolveHistoryDetailTarget(
      makeEntry({
        pluginId: "provider:moviebox",
        pluginName: "MovieBox-Compatible API (Custom)",
      }),
      { extensions: [], providers: [searchOnly], repositories: [], catalog: [] }
    );
    expect(unavailable.kind).toBe("unavailable");
    if (unavailable.kind === "unavailable") {
      expect(unavailable.title).toBe("Provider unavailable");
    }
  });

  it("resolves catalog entries via enabled repo or cached catalog item, else unavailable", () => {
    const viaRepo = resolveHistoryDetailTarget(
      makeEntry({ episodeKey: "S02E05" }),
      { extensions: [], providers: [], repositories: [repo], catalog: [] }
    );
    expect(viaRepo).toEqual({
      kind: "catalog",
      pluginId: "cinemeta",
      itemId: "tt1234567",
      episodeKey: "S02E05",
    });

    const viaCatalog = resolveHistoryDetailTarget(
      makeEntry({ pluginId: "legacy-repo", itemId: "m1" }),
      {
        extensions: [],
        providers: [],
        repositories: [{ ...repo, id: "legacy-repo", enabled: false }],
        catalog: [catalogItem],
      }
    );
    expect(viaCatalog.kind).toBe("catalog");

    const removed = resolveHistoryDetailTarget(
      makeEntry({ pluginId: "gone-repo", pluginName: "Old Repo", itemId: "x1" }),
      { extensions: [], providers: [], repositories: [repo], catalog: [catalogItem] }
    );
    expect(removed.kind).toBe("unavailable");
    if (removed.kind === "unavailable") {
      expect(removed.title).toBe("Catalog source unavailable");
      expect(removed.searchTitle).toBe("Sample Title");
    }
  });
});

describe("parseSeasonEpisodeKey & matchSeasonEpisodeIndex", () => {
  const seasons: SeasonDetail[] = [
    {
      seasonNumber: 1,
      title: "Season 1",
      episodes: [
        {
          episodeKey: "S01E01",
          title: "Pilot",
          seasonNumber: 1,
          episodeNumber: 1,
          sources: [],
          positionSecs: 0,
          durationSecs: 0,
          completed: false,
        },
      ],
    },
    {
      seasonNumber: 2,
      title: "Season 2",
      episodes: [
        {
          episodeKey: "S02E05",
          title: "Turning Point",
          seasonNumber: 2,
          episodeNumber: 5,
          sources: [],
          positionSecs: 300,
          durationSecs: 2400,
          completed: false,
        },
      ],
    },
  ];

  it("parses common season/episode formats", () => {
    expect(parseSeasonEpisodeKey("S02E05")).toEqual({ season: 2, episode: 5 });
    expect(parseSeasonEpisodeKey("2:5")).toEqual({ season: 2, episode: 5 });
    expect(parseSeasonEpisodeKey("2x05")).toEqual({ season: 2, episode: 5 });
    expect(parseSeasonEpisodeKey("invalid")).toBeNull();
    expect(parseSeasonEpisodeKey(undefined)).toBeNull();
  });

  it("matches exact keys and normalized season/episode keys", () => {
    expect(matchSeasonEpisodeIndex(seasons, "S02E05")?.seasonIndex).toBe(1);
    expect(matchSeasonEpisodeIndex(seasons, "s02e05")?.episode.title).toBe("Turning Point");
    expect(matchSeasonEpisodeIndex(seasons, "2:5")?.episode.episodeKey).toBe("S02E05");
    expect(matchSeasonEpisodeIndex(seasons, "S09E99")).toBeNull();
    expect(matchSeasonEpisodeIndex(seasons, "")).toBeNull();
  });
});
