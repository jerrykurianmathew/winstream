import { describe, expect, it } from "vitest";
import {
  cleanSearchTitle,
  computeUpNextEpisode,
  isNsfwContent,
  normalizeDedupTitleKey,
} from "../contentFilter";
import { resolveItemGenres, resolveProviderItemGenres } from "../genres";
import { isAnimeMediaItem, parseProviderYear } from "../providerHelpers";
import type { CatalogItem } from "../../types/media";

function makeCatalogItem(overrides: Partial<CatalogItem> = {}): CatalogItem {
  return {
    pluginId: "cinemeta",
    pluginName: "Cinemeta",
    itemId: "tt1234567",
    title: "Test Movie",
    category: "movies",
    aspectRatio: "2:3",
    quality: "1080p",
    streamType: "hls",
    externalIds: {},
    isFavorite: false,
    completed: false,
    ...overrides,
  };
}

describe("contentFilter", () => {
  it("cleans trailing language, year, and quality tags from titles", () => {
    expect(cleanSearchTitle("Premalu [Malayalam] (2024)")).toBe("Premalu");
    expect(cleanSearchTitle("Joy of Life [Hindi] [Dual Audio]")).toBe("Joy of Life");
    expect(cleanSearchTitle("Dune: Part Two [1080p] [Sub]")).toBe("Dune: Part Two");
    expect(cleanSearchTitle("[Hindi]")).toBe("[Hindi]");
  });

  it("normalizes deduplication keys across slight title formatting differences", () => {
    const a = normalizeDedupTitleKey("Premalu [Malayalam]", 2024, false);
    const b = normalizeDedupTitleKey("Premalu (2024)", "2024-02-09", false);
    const c = normalizeDedupTitleKey("Premalu", 2024, true);
    expect(a).toBe(b);
    expect(a).not.toBe(c);
  });

  it("flags NSFW content without false-positiving mainstream titles", () => {
    expect(isNsfwContent({ title: "Example", genres: ["Hentai"] })).toBe(true);
    expect(isNsfwContent({ title: "Series", section: "18+ Adult" })).toBe(true);
    expect(isNsfwContent({ title: "Uncensored Hentai Episode 1" })).toBe(true);
    expect(isNsfwContent({ title: "Late Night JAV Special" })).toBe(true);

    expect(isNsfwContent({ title: "Premalu", genres: ["Comedy", "Romance"] })).toBe(false);
    expect(isNsfwContent({ title: "Dune", genres: ["Sci-Fi", "Adventure"] })).toBe(false);
    expect(isNsfwContent({ title: "Breaking Bad", genres: ["Crime", "Drama"] })).toBe(false);
    expect(isNsfwContent({ title: "Stree 2", genres: ["Comedy", "Horror"] })).toBe(false);
    expect(isNsfwContent({ title: "Assassin's Game", genres: ["Action"] })).toBe(false);
    expect(isNsfwContent({ title: "Cocktail", genres: ["Drama", "Romance"] })).toBe(false);
  });

  it("computes the next episode badge cleanly", () => {
    expect(computeUpNextEpisode("S01E05")).toBe("S01E06");
    expect(computeUpNextEpisode("2:9")).toBe("S02E10");
    expect(computeUpNextEpisode("Ep 12")).toBe("Ep 13");
    expect(computeUpNextEpisode("E05")).toBe("Ep 6");
    expect(computeUpNextEpisode("special-ova")).toBeNull();
    expect(computeUpNextEpisode("")).toBeNull();
    expect(computeUpNextEpisode(null)).toBeNull();
  });
});

describe("providerHelpers", () => {
  it("distinguishes Anime from Hollywood Animation", () => {
    expect(
      isAnimeMediaItem({ mediaType: "movie", genres: ["Animation", "Family"], section: null })
    ).toBe(false);
    expect(
      isAnimeMediaItem({ mediaType: "movie", genres: ["Anime", "Action"], section: null })
    ).toBe(true);
    expect(isAnimeMediaItem({ mediaType: "anime", genres: [], section: null })).toBe(true);
    expect(isAnimeMediaItem({ mediaType: "tv", genres: [], section: "Top Donghua" })).toBe(true);
  });

  it("parses valid years from numbers or release date strings", () => {
    expect(parseProviderYear(2024)).toBe(2024);
    expect(parseProviderYear("2023-11-05")).toBe(2023);
    expect(parseProviderYear("invalid")).toBeUndefined();
    expect(parseProviderYear(Number.NaN)).toBeUndefined();
  });
});

describe("genres", () => {
  it("ignores arbitrary catalog section labels while preserving canonical genres", () => {
    const arbitrary = makeCatalogItem({
      title: "Ordinary Drama",
      genres: [],
      section: "Top Popular",
      description: "A secret family battle unfolds during a society journey.",
    });
    expect(resolveItemGenres(arbitrary)).toEqual(["Featured Movies"]);

    const canonicalSection = makeCatalogItem({
      title: "Starfall",
      genres: [],
      section: "Sci-Fi",
    });
    expect(resolveItemGenres(canonicalSection)).toEqual(["Sci-Fi"]);

    const withGenres = makeCatalogItem({
      title: "Edge Runner",
      genres: ["Action", "Science Fiction"],
      section: "IMDb Top 250",
    });
    expect(resolveItemGenres(withGenres)).toEqual(["Action", "Sci-Fi"]);
  });

  it("resolves provider item genres consistently", () => {
    expect(
      resolveProviderItemGenres({
        id: "1",
        title: "Cyber Drift",
        poster: "https://example.com/p.jpg",
        mediaType: "movie",
        genres: ["Action", "Science Fiction"],
        section: "Trending Now",
      })
    ).toEqual(["Action", "Sci-Fi"]);
  });
});
