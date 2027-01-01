import { describe, expect, it } from "vitest";
import {
  getEndpointBadgeClass,
  getFailedEndpointErrors,
  getNativeAvailabilityBadge,
  isAnimeMediaItem,
  isLiveMediaItem,
  isSeriesMediaItem,
  pruneByActiveIds,
} from "../providerHelpers";
import {
  buildProviderPlayRequest,
  mapProviderQualityToBadge,
  mapProviderStreamToStreamSource,
} from "../tauriApi";

describe("providerHelpers", () => {
  it("computes accurate native availability badges", () => {
    expect(getNativeAvailabilityBadge({ enabled: true, configured: true }).label).toBe("Active");
    expect(getNativeAvailabilityBadge({ enabled: true, configured: false }).label).toBe(
      "Waiting for config"
    );
    expect(getNativeAvailabilityBadge({ enabled: false, configured: false }).label).toBe(
      "Needs config"
    );
    expect(getNativeAvailabilityBadge({ enabled: false, configured: true }).label).toBe(
      "Disabled"
    );
  });

  it("styles endpoint health badges distinctly for healthy, empty-ok, and failed results", () => {
    expect(getEndpointBadgeClass({ ok: true, itemCount: 12 })).toContain("emerald");
    expect(getEndpointBadgeClass({ ok: true, itemCount: 0 })).toContain("text-[#a1a1aa]");
    expect(getEndpointBadgeClass({ ok: false, itemCount: 0 })).toContain("rose");
  });

  it("extracts failed endpoint error messages with fallback", () => {
    expect(getFailedEndpointErrors(undefined)).toEqual([]);
    expect(
      getFailedEndpointErrors([
        { endpoint: "home", ok: true, latencyMs: 12, itemCount: 20 },
        { endpoint: "search", ok: false, latencyMs: 44, itemCount: 0, error: "HTTP 403" },
        { endpoint: "streams", ok: false, latencyMs: 5, itemCount: 0, error: "   " },
      ])
    ).toEqual([
      { endpoint: "search", message: "HTTP 403" },
      { endpoint: "streams", message: "Request failed" },
    ]);
  });

  it("classifies series, anime/animation, and live media items", () => {
    expect(isSeriesMediaItem({ mediaType: "tv" })).toBe(true);
    expect(isSeriesMediaItem({ mediaType: "series" })).toBe(true);
    expect(isSeriesMediaItem({ mediaType: "movie" })).toBe(false);

    expect(isAnimeMediaItem({ mediaType: "anime" })).toBe(true);
    expect(isAnimeMediaItem({ mediaType: "series", genres: ["Animation", "Action"] })).toBe(false);
    expect(isAnimeMediaItem({ mediaType: "series", genres: ["Anime", "Action"] })).toBe(true);
    expect(isAnimeMediaItem({ mediaType: "movie", section: "Featured Anime" })).toBe(true);
    expect(isAnimeMediaItem({ mediaType: "movie", genres: ["Drama"] })).toBe(false);

    expect(isLiveMediaItem({ mediaType: "live" })).toBe(true);
    expect(isLiveMediaItem({ mediaType: "movie", section: "Live News" })).toBe(true);
    expect(isLiveMediaItem({ mediaType: "movie", section: "Live Action" })).toBe(false);
    expect(isLiveMediaItem({ mediaType: "movie", section: "Alive" })).toBe(false);
    expect(isLiveMediaItem({ mediaType: "movie", section: "Popular" })).toBe(false);
  });

  it("prunes disabled providers or extensions by active id set", () => {
    const rows = [{ id: "a" }, { id: "b" }, { id: "c" }];
    expect(pruneByActiveIds(rows, (r) => r.id, new Set(["a", "c"]))).toEqual([
      { id: "a" },
      { id: "c" },
    ]);
    expect(pruneByActiveIds(rows, (r) => r.id, new Set())).toEqual([]);
  });
});

describe("tauriApi mapping helpers", () => {
  it("maps quality strings, headers, subtitles, and play requests cleanly", () => {
    expect(mapProviderQualityToBadge("2160p HDR")).toBe("4K");
    expect(mapProviderQualityToBadge("1080p WEB-DL")).toBe("1080p");
    expect(mapProviderQualityToBadge("720p")).toBe("720p");
    expect(mapProviderQualityToBadge("480p SD")).toBe("SD");
    expect(mapProviderQualityToBadge("Auto")).toBe("HLS");

    const source = mapProviderStreamToStreamSource(
      {
        url: "https://cdn.example.com/live/master.m3u8",
        quality: "1080p",
        referer: "https://ref.example.com/",
        userAgent: "WinStreamTest/1.0",
        headers: { Origin: "https://ref.example.com" },
        subtitles: [{ url: "https://cdn.example.com/en.vtt", lang: "English" }],
      },
      "4KHDHub"
    );
    expect(source.streamType).toBe("hls");
    expect(source.quality).toBe("1080p");
    expect(source.headers).toEqual({
      Origin: "https://ref.example.com",
      Referer: "https://ref.example.com/",
      "User-Agent": "WinStreamTest/1.0",
    });

    const { request } = buildProviderPlayRequest({
      provider: { id: "fourkhdhub", name: "4KHDHub", kind: "native" },
      item: {
        id: "m1",
        title: "Dune",
        poster: "https://img.example.com/d.jpg",
        mediaType: "movie",
      },
      source: {
        url: "https://cdn.example.com/dune.mp4",
        quality: "720p",
        subtitles: [],
      },
    });
    expect(request.pluginId).toBe("provider:fourkhdhub");
    expect(request.category).toBe("movies");
    expect(request.streamType).toBe("mp4");
  });
});
