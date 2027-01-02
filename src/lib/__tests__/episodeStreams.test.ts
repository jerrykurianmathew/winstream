import { describe, expect, it } from "vitest";
import type { EpisodeDetail } from "../../types/media";
import { sortStreamSourcesByPreferredQuality } from "../features";
import {
  findNextEpisode,
  formatEpisodeBadge,
  formatHistoryEpisodeBadge,
  inferExtQualityBadge,
  inferExtStreamType,
  mapExtVideoToStreamSource,
  normalizeEpisodeOrder,
  parseExtEpisodeNumber,
  parseExtSeasonEpisode,
} from "../episodeStreams";

function makeEp(season: number, ep: number, key: string, title = `E${ep}`): EpisodeDetail {
  return {
    seasonNumber: season,
    episodeNumber: ep,
    episodeKey: key,
    title,
    sources: [],
    positionSecs: 0,
    durationSecs: 0,
    completed: false,
  };
}

describe("episodeStreams", () => {
  it("parses episode numbers from common extension labels", () => {
    expect(parseExtEpisodeNumber("E1", 0)).toBe(1);
    expect(parseExtEpisodeNumber("E12", 0)).toBe(12);
    expect(parseExtEpisodeNumber("Episode 4", 0)).toBe(4);
    expect(parseExtEpisodeNumber("Ep. 7 - Battle", 0)).toBe(7);
    expect(parseExtEpisodeNumber("S01E05 - Intro", 0)).toBe(5);
    expect(parseExtEpisodeNumber("Title - 9", 0)).toBe(9);
    expect(parseExtEpisodeNumber("Special OVA", 2)).toBe(3);
  });

  it("reverses descending Mangayomi episode lists and keeps ascending lists intact", () => {
    const desc = [
      makeEp(1, 12, "197715|12"),
      makeEp(1, 11, "197715|11"),
      makeEp(1, 2, "197715|2"),
      makeEp(1, 1, "197715|1"),
    ];
    expect(normalizeEpisodeOrder(desc).map((e) => e.episodeNumber)).toEqual([1, 2, 11, 12]);

    const asc = [makeEp(1, 1, "1:1"), makeEp(1, 2, "1:2"), makeEp(1, 3, "1:3")];
    expect(normalizeEpisodeOrder(asc).map((e) => e.episodeNumber)).toEqual([1, 2, 3]);
  });

  it("finds next episode chronologically even for descending input lists", () => {
    const desc = [
      makeEp(1, 12, "197715|12"),
      makeEp(1, 3, "197715|3"),
      makeEp(1, 2, "197715|2"),
      makeEp(1, 1, "197715|1"),
    ];
    expect(findNextEpisode(desc, "197715|2")?.episodeKey).toBe("197715|3");
    expect(findNextEpisode(desc, "197715|1")?.episodeKey).toBe("197715|2");
    expect(findNextEpisode(desc, "197715|12")).toBeNull();
  });

  it("formats clean episode badges instead of leaking raw IDs or URLs", () => {
    expect(
      formatEpisodeBadge({ episodeKey: "197715|2", seasonNumber: 1, episodeNumber: 2, title: "E2" })
    ).toBe("E2");
    expect(
      formatEpisodeBadge({
        episodeKey: "https://example.com/watch/show-ep-3-really-long-slug",
        seasonNumber: 1,
        episodeNumber: 3,
        title: "Episode 3",
      })
    ).toBe("E3");
    expect(formatEpisodeBadge({ episodeKey: "2:5", seasonNumber: 2, episodeNumber: 5 })).toBe(
      "S2E5"
    );
    expect(formatEpisodeBadge({ episodeKey: "S01E04" })).toBe("S01E04");
    expect(
      formatEpisodeBadge({ episodeKey: "ext-id-99", seasonNumber: 2, episodeNumber: 10 })
    ).toBe("S2E10");
    expect(
      formatEpisodeBadge({
        episodeKey: '["https://greenmotors.example/?id=abc123"]',
        title: "Movie",
      })
    ).toBe("Movie");
    expect(
      formatEpisodeBadge({
        episodeKey: '["https://greenmotors.example/?id=abc123"]',
      })
    ).toBe("EP");
  });

  it("formats history and continue-watching badges without leaking URLs or JSON arrays", () => {
    expect(
      formatHistoryEpisodeBadge({
        episodeKey: '["https://greenmotors.example/?id=cUk4cEpVbFU1NW8yUV"]',
        category: "movies",
      })
    ).toBeNull();
    expect(
      formatHistoryEpisodeBadge({
        episodeKey: "https://apig.inmoviebox.com/subject-api/play-info?subjectId=123",
        episodeTitle: "S02E07 - Life Support",
        category: "series",
      })
    ).toBe("S02E07");
    expect(
      formatHistoryEpisodeBadge({
        episodeKey: "https://apig.inmoviebox.com/subject-api/play-info?subjectId=123&se=1&ep=4",
        category: "series",
      })
    ).toBe("S01E04");
    expect(
      formatHistoryEpisodeBadge({
        episodeKey: "https://apig.inmoviebox.com/subject-api/play-info?subjectId=123",
        category: "series",
      })
    ).toBeNull();
    expect(
      formatHistoryEpisodeBadge({
        episodeKey: "S02E04",
        category: "series",
      })
    ).toBe("S02E04");
    expect(
      formatHistoryEpisodeBadge({
        episodeKey: "2:4",
        category: "series",
      })
    ).toBe("S02E04");
    expect(
      formatHistoryEpisodeBadge({
        episodeKey: "E12",
        category: "anime",
      })
    ).toBe("E12");
    expect(
      formatHistoryEpisodeBadge({
        episodeKey: "0:0",
        category: "series",
      })
    ).toBeNull();
  });

  it("maps extension video sources with headers, subtitles, stream type, and quality badge", () => {
    const mapped = mapExtVideoToStreamSource({
      url: "https://cdn.example.com/master.m3u8",
      quality: "1080p Sub",
      headers: { Referer: "https://site.example.com/" },
      subtitles: [{ url: "https://cdn.example.com/en.vtt", label: "English", lang: "en" }],
    });
    expect(mapped.streamType).toBe("hls");
    expect(mapped.quality).toBe("1080p");
    expect(mapped.headers).toEqual({ Referer: "https://site.example.com/" });
    expect(mapped.subtitles).toEqual([
      { label: "English", lang: "en", url: "https://cdn.example.com/en.vtt" },
    ]);
  });

  it("parses season/episode pairs, honors explicit streamType, and detects UHD/1440p badges", () => {
    expect(parseExtSeasonEpisode("S02E07 - Life Support", 0)).toEqual({ season: 2, episode: 7 });
    expect(parseExtSeasonEpisode("Season 3 Episode 4", 0)).toEqual({ season: 3, episode: 4 });
    expect(parseExtSeasonEpisode("Episode 9", 0)).toEqual({ episode: 9 });

    expect(inferExtStreamType("https://cdn.example.com/play?id=123", "hls")).toBe("hls");
    expect(inferExtStreamType("https://cdn.example.com/file.mp4")).toBe("mp4");

    expect(inferExtQualityBadge("2160p UHD")).toBe("4K");
    expect(inferExtQualityBadge("1440p QHD")).toBe("1080p");
    expect(inferExtQualityBadge("FHD")).toBe("1080p");
    expect(inferExtQualityBadge("720p HD")).toBe("720p");
    expect(inferExtQualityBadge("480p")).toBe("SD");
  });

  it("sorts stream sources by quality descending in auto mode and honors explicit preference", () => {
    const sources = [
      { label: "Server A 480p", url: "https://a.example/480.mp4", streamType: "mp4" as const, quality: "SD" as const },
      { label: "Server B 1080p", url: "https://b.example/1080.mp4", streamType: "mp4" as const, quality: "1080p" as const },
      { label: "Server C 4K UHD", url: "https://c.example/4k.mp4", streamType: "mp4" as const, quality: "4K" as const },
      { label: "Server D 720p", url: "https://d.example/720.mp4", streamType: "mp4" as const, quality: "720p" as const },
    ];
    expect(sortStreamSourcesByPreferredQuality(sources, "auto").map((s) => s.quality)).toEqual([
      "4K",
      "1080p",
      "720p",
      "SD",
    ]);
    expect(sortStreamSourcesByPreferredQuality(sources, "720p").map((s) => s.quality)).toEqual([
      "720p",
      "4K",
      "1080p",
      "SD",
    ]);
  });
});
