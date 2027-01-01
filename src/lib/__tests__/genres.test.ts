import { describe, expect, it } from "vitest";
import { buildUnifiedGenreSummary, resolveExtItemGenres } from "../genres";
import type { CatalogItem } from "../../types/media";

function makeCatalogItem(overrides: Partial<CatalogItem>): CatalogItem {
  return {
    pluginId: "cinemeta",
    pluginName: "Cinemeta",
    itemId: "tt1",
    title: "Sample Movie",
    category: "movies",
    posterUrl: "",
    aspectRatio: "2:3",
    quality: "1080p",
    streamType: "hls",
    externalIds: {},
    isFavorite: false,
    completed: false,
    ...overrides,
  };
}

describe("genres helpers", () => {
  it("resolves CloudStream item genres from mediaType, section, and title keywords", () => {
    expect(resolveExtItemGenres({ name: "Naruto", mediaType: "anime" }, "Popular")).toEqual([
      "Anime",
    ]);
    expect(
      resolveExtItemGenres({ name: "John Wick", mediaType: "movie" }, "Action & Thriller")
    ).toEqual(["Action", "Thriller"]);
    expect(
      resolveExtItemGenres({ name: "Some Show", mediaType: "series" }, "Trending")
    ).toEqual(["Series"]);
    expect(
      resolveExtItemGenres({ name: "Unknown Film", mediaType: "movie" }, "Latest")
    ).toEqual(["Featured Movies"]);
    expect(
      resolveExtItemGenres({ name: "Zombie Night", mediaType: "movie" }, "New")
    ).toEqual(["Horror"]);
  });

  it("deduplicates non-live items across sources and keeps totalItems >= every genre count", () => {
    const catalog: CatalogItem[] = [
      makeCatalogItem({ itemId: "1", genres: ["Action", "Thriller"] }),
      makeCatalogItem({ itemId: "1", genres: ["Action", "Thriller"] }),
      makeCatalogItem({ itemId: "2", category: "live", genres: ["Action"] }),
    ];

    const apiBundles = [
      {
        provider: { id: "mb" },
        home: [
          { id: "a", title: "Alpha", poster: "", mediaType: "movie", genres: ["Action", "Drama"] },
          { id: "live1", title: "Live TV", poster: "", mediaType: "live", genres: ["Action"] },
        ],
        movies: [
          { id: "a", title: "Alpha", poster: "", mediaType: "movie", genres: ["Action", "Drama"] },
          { id: "b", title: "Beta", poster: "", mediaType: "movie", genres: ["Comedy"] },
        ],
        series: [],
      },
    ];

    const extBundles = [
      {
        ext: { id: "cs3:MovieBoxProvider" },
        sections: [
          {
            name: "Trending",
            items: [
              { name: "Shared Film", url: "/shared", posterUrl: "", mediaType: "movie" },
              { name: "News Live", url: "/live", posterUrl: "", mediaType: "live" },
            ],
          },
          {
            name: "Action Movies",
            items: [
              { name: "Shared Film", url: "/shared", posterUrl: "", mediaType: "movie" },
              { name: "Action Two", url: "/act2", posterUrl: "", mediaType: "movie" },
            ],
          },
        ],
      },
    ];

    const summary = buildUnifiedGenreSummary(catalog, apiBundles, extBundles);

    // 1 catalog + 2 api + 2 ext = 5 unique non-live items
    expect(summary.totalItems).toBe(5);

    const byGenre = new Map(summary.genres.map((g) => [g.genre, g.count]));
    expect(byGenre.get("Action")).toBe(4); // catalog:1, api:a, ext:/shared, ext:/act2
    expect(byGenre.get("Thriller")).toBe(1);
    expect(byGenre.get("Drama")).toBe(1);
    expect(byGenre.get("Comedy")).toBe(1);
    expect(byGenre.get("Featured Movies")).toBeUndefined();

    for (const entry of summary.genres) {
      expect(entry.count).toBeLessThanOrEqual(summary.totalItems);
    }

    // Shared CS3 item should keep canonical "Action" genre and drop catch-all fallback
    expect(summary.extItemGenres.get("cs3:MovieBoxProvider:/shared")).toEqual(["Action"]);
    expect(summary.extItemGenres.get("cs3:MovieBoxProvider:/act2")).toEqual(["Action"]);
    expect(summary.extItemGenres.get("cs3:MovieBoxProvider:/live")).toBeUndefined();
  });
});
