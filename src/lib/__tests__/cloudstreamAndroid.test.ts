import { describe, expect, it } from "vitest";
import {
  PHISHER_CS3_REPO_URL,
  cs3MatchesCategory,
  dedupeExtRepos,
  hasNativeCloudStreamHost,
  isCloudStreamExtension,
  isCloudStreamExtensionId,
  isMisplacedCloudStreamRepo,
  looksLikeCloudStreamRepoUrl,
  pickBestCs3SearchMatch,
  pickCs3EpisodeForTarget,
} from "../cloudstreamAndroid";

describe("cloudstreamAndroid helpers", () => {
  it("detects cs3 extension ids and kinds", () => {
    expect(isCloudStreamExtensionId("cs3:MovieBoxProvider")).toBe(true);
    expect(isCloudStreamExtensionId("nuvio:moviebox")).toBe(false);
    expect(isCloudStreamExtension({ kind: "cloudstream" })).toBe(true);
    expect(isCloudStreamExtension({ id: "cs3:HDhub4u" })).toBe(true);
    expect(isCloudStreamExtension({ id: "ext1", kind: "mangayomi" })).toBe(false);
  });

  it("recognizes CloudStream repo URLs", () => {
    expect(looksLikeCloudStreamRepoUrl(PHISHER_CS3_REPO_URL)).toBe(true);
    expect(
      looksLikeCloudStreamRepoUrl("https://raw.githubusercontent.com/user/repo/main/builds/repo.json")
    ).toBe(true);
    expect(
      looksLikeCloudStreamRepoUrl("https://raw.githubusercontent.com/user/repo/main/anime_index.json")
    ).toBe(false);
  });

  it("reports unavailable outside Android WebView", () => {
    expect(hasNativeCloudStreamHost()).toBe(false);
  });

  it("matches supportedTypes against category filters", () => {
    expect(cs3MatchesCategory(["Movie", "TvSeries"], "movies")).toBe(true);
    expect(cs3MatchesCategory(["Movie", "TvSeries"], "series")).toBe(true);
    expect(cs3MatchesCategory(["Movie", "TvSeries"], "anime")).toBe(false);
    expect(cs3MatchesCategory(["Anime", "OVA"], "movies")).toBe(false);
    expect(cs3MatchesCategory(["Anime", "OVA"], "anime")).toBe(true);
    expect(cs3MatchesCategory(undefined, "movies")).toBe(true);
    expect(cs3MatchesCategory(["Movie"], "all")).toBe(true);
  });

  it("picks best CS3 search match preferring exact title and year", () => {
    const items = [
      { name: "Lokah: Chapter 1 Chandra (2025)", url: "/1", posterUrl: "" },
      { name: "Lokah (2025)", url: "/2", posterUrl: "" },
      { name: "Lokah (2019)", url: "/3", posterUrl: "" },
    ];
    expect(pickBestCs3SearchMatch(items, "Lokah", 2025)?.url).toBe("/2");
    expect(pickBestCs3SearchMatch(items, "Completely Unrelated", 2025)).toBeNull();
  });

  it("picks matching CS3 episode for movies and series", () => {
    const eps = [
      { name: "S01E01 - Pilot", url: "/s1e1" },
      { name: "S02E07 - Life Support", url: "/s2e7" },
      { name: "Episode 3", url: "/e3" },
    ];
    expect(pickCs3EpisodeForTarget(eps, "movies")?.url).toBe("/s1e1");
    expect(pickCs3EpisodeForTarget(eps, "series", 2, 7)?.url).toBe("/s2e7");
    expect(pickCs3EpisodeForTarget(eps, "series", 1, 3)?.url).toBe("/e3");
    expect(pickCs3EpisodeForTarget(eps, "series", 5, 9)).toBeNull();
  });

  it("detects misplaced CloudStream repos by URL or error message", () => {
    expect(isMisplacedCloudStreamRepo({ url: PHISHER_CS3_REPO_URL })).toBe(true);
    expect(
      isMisplacedCloudStreamRepo({
        url: "https://example.com/custom.json",
        lastError: "This is a CloudStream Android repository (.cs3/.dex bytecode)",
      })
    ).toBe(true);
    expect(
      isMisplacedCloudStreamRepo({
        url: "https://example.com/anime_index.json",
        lastError: null,
      })
    ).toBe(false);
  });

  it("deduplicates repos case-insensitively preferring CS3 entries", () => {
    const rust = [
      { url: "https://example.com/repo.json", name: "Rust Derived", extensionCount: 0 },
      { url: "https://example.com/anime_index.json", name: "Anime", extensionCount: 21 },
    ];
    const cs3 = [
      { url: "https://EXAMPLE.COM/repo.json", name: "Phisher Repo", extensionCount: 105 },
    ];
    const merged = dedupeExtRepos(rust, cs3);
    expect(merged).toHaveLength(2);
    expect(merged[0]?.name).toBe("Phisher Repo");
    expect(merged[0]?.extensionCount).toBe(105);
    expect(merged[1]?.name).toBe("Anime");
  });
});
