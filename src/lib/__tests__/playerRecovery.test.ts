import { describe, expect, it, vi, beforeEach } from "vitest";
import type { PlayRequest, StreamSource } from "../../types/media";

vi.mock("../tauri", () => ({
  resolveMediaStreams: vi.fn(),
  resolveCrossSourceStreams: vi.fn(),
}));

import { resolveCrossSourceStreams, resolveMediaStreams } from "../tauri";
import { resolveInPlayerFallbackSources } from "../playerRecovery";

const mockedResolveMediaStreams = vi.mocked(resolveMediaStreams);
const mockedResolveCrossSourceStreams = vi.mocked(resolveCrossSourceStreams);

function makeSource(url: string, label = "Source"): StreamSource {
  return {
    label,
    url,
    streamType: "mp4",
    quality: "1080p",
  };
}

function makeRequest(overrides: Partial<PlayRequest> = {}): PlayRequest {
  return {
    pluginId: "provider:moviebox",
    pluginName: "MovieBox",
    itemId: "123",
    title: "Premalu",
    category: "movies",
    streamUrl: "https://dead.example.com/1.mp4",
    streamType: "mp4",
    quality: "1080p",
    externalIds: { imdbId: "tt28288786" },
    ...overrides,
  };
}

describe("resolveInPlayerFallbackSources", () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it("skips resolveMediaStreams for provider sources and filters excluded hosts/URLs", async () => {
    mockedResolveCrossSourceStreams.mockResolvedValue([
      makeSource("https://blocked.example.com/a.mp4", "Blocked Host"),
      makeSource("https://dead.example.com/1.mp4", "Current Stream"),
      makeSource("https://tried.example.com/b.mp4", "Already Tried"),
      makeSource("https://good.example.com/c.mp4", "Working Mirror"),
      makeSource("https://good.example.com/c.mp4", "Duplicate Mirror"),
    ]);

    const result = await resolveInPlayerFallbackSources({
      request: makeRequest({
        pluginId: "provider:moviebox",
        seasonNumber: 1,
        episodeNumber: 2,
      }),
      excludeHosts: ["blocked.example.com"],
      failedSourceLabels: ["Blocked Host"],
      audioPreference: "sub",
      excludedUrls: new Set(["https://tried.example.com/b.mp4"]),
    });

    expect(mockedResolveMediaStreams).not.toHaveBeenCalled();
    expect(mockedResolveCrossSourceStreams).toHaveBeenCalledWith({
      excludePluginId: "provider:moviebox",
      title: "Premalu",
      category: "movies",
      imdbId: "tt28288786",
      season: 1,
      episode: 2,
    });
    expect(result.map((s) => s.url)).toEqual(["https://good.example.com/c.mp4"]);
  });

  it("calls resolveMediaStreams first for catalog items and falls back to cross-source when empty", async () => {
    mockedResolveMediaStreams.mockResolvedValue({
      sources: [],
      skippedP2pCount: 0,
      noStreamAddonsInstalled: false,
    });
    mockedResolveCrossSourceStreams.mockResolvedValue([
      makeSource("https://alt.example.com/full.m3u8", "Alt Addon"),
    ]);

    const result = await resolveInPlayerFallbackSources({
      request: makeRequest({
        pluginId: "cinemeta",
        itemId: "tt28288786",
      }),
      stremioVideoId: undefined,
      stremioType: "movie",
      excludeHosts: [],
      failedSourceLabels: [],
      audioPreference: "sub",
      excludedUrls: new Set(),
    });

    expect(mockedResolveMediaStreams).toHaveBeenCalledTimes(1);
    expect(mockedResolveCrossSourceStreams).toHaveBeenCalledTimes(1);
    expect(result.map((s) => s.url)).toEqual(["https://alt.example.com/full.m3u8"]);
  });
});
