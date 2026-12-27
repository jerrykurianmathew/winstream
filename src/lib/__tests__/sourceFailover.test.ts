import { describe, expect, it } from "vitest";
import type { StreamSource } from "../../types/media";
import {
  extractSourceHost,
  formatShortSourceLabel,
  getMediaItemFailoverScopeKey,
  pickNextFallbackSource,
} from "../sourceFailover";

const DESIFLIX_1080: StreamSource = {
  label: "DesiFlix · 1080p Dual Audio",
  url: "https://fyvio.songoku.qzz.io/dl/abc/premalu-1080p.mkv",
  streamType: "mp4",
  quality: "1080p",
};

const DESIFLIX_720: StreamSource = {
  label: "DesiFlix · 720p Dual Audio",
  url: "https://fyvio.songoku.qzz.io/dl/abc/premalu-720p.mkv",
  streamType: "mp4",
  quality: "720p",
};

const DESIFLIX_480: StreamSource = {
  label: "DesiFlix · 480p Dual Audio",
  url: "https://fyvio.songoku.qzz.io/dl/abc/premalu-480p.mkv",
  streamType: "mp4",
  quality: "SD",
};

const DAHMER_1080: StreamSource = {
  label: "Dahmermovies-TV · 1080p",
  url: "https://mirror.dahmer.example/premalu-1080p.mkv",
  streamType: "mp4",
  quality: "1080p",
};

describe("sourceFailover", () => {
  it("prefers a distinct host over same-host alternate resolutions", () => {
    const sources = [DESIFLIX_1080, DESIFLIX_720, DESIFLIX_480, DAHMER_1080];
    const next = pickNextFallbackSource(sources, DESIFLIX_1080.url, new Set());
    expect(next).toEqual(DAHMER_1080);
  });

  it("falls back to same-host remaining resolution when no distinct host remains", () => {
    const sources = [DESIFLIX_1080, DESIFLIX_720, DESIFLIX_480, DAHMER_1080];
    const failed = new Set([DESIFLIX_1080.url, DAHMER_1080.url]);
    const next = pickNextFallbackSource(sources, DAHMER_1080.url, failed);
    expect(next).toEqual(DESIFLIX_720);
  });

  it("never returns currentUrl or failedUrls and returns null when exhausted", () => {
    const sources = [DESIFLIX_1080, DESIFLIX_720];
    expect(pickNextFallbackSource(sources, DESIFLIX_1080.url, new Set([DESIFLIX_720.url]))).toBeNull();
    expect(pickNextFallbackSource([DESIFLIX_1080], DESIFLIX_1080.url, new Set())).toBeNull();
  });

  it("handles invalid URLs safely and formats compact scope keys and labels", () => {
    expect(extractSourceHost("not-a-valid-url")).toBeNull();
    expect(extractSourceHost("HTTPS://FYVIO.Songoku.qzz.io/file")).toBe("fyvio.songoku.qzz.io");

    expect(
      getMediaItemFailoverScopeKey({ pluginId: "cinemeta", itemId: "tt28288786" })
    ).toBe("cinemeta::tt28288786::");
    expect(
      getMediaItemFailoverScopeKey({
        pluginId: "cinemeta",
        itemId: "tt123",
        episodeKey: "1:2",
      })
    ).toBe("cinemeta::tt123::1:2");

    expect(
      formatShortSourceLabel({
        label: "  ",
        url: "https://example.com/v.mp4",
        streamType: "mp4",
        quality: "1080p",
      })
    ).toBe("1080p");

    const longLabel = formatShortSourceLabel({
      label: "DesiFlix   ·   1080p Dual Audio Premalu 2024 UNCUT HDRip x264",
      url: "https://example.com/v.mp4",
      streamType: "mp4",
      quality: "1080p",
    });
    expect(longLabel.length).toBeLessThanOrEqual(42);
    expect(longLabel.endsWith("…")).toBe(true);
  });
});
