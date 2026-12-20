import { z } from "zod";
import type { PluginRepository } from "../../types/media";

export const MediaCategorySchema = z.enum(["movies", "series", "anime", "live"]);
export const StreamTypeSchema = z.enum(["hls", "mp4"]);
export const QualityBadgeSchema = z.enum(["4K", "1080p", "720p", "SD", "HLS"]);
export const AspectRatioSchema = z.enum(["16:9", "2:3"]);

export const HttpUrlSchema = z
  .string()
  .trim()
  .url("Must be a valid URL")
  .refine(
    (value) => /^https?:\/\//i.test(value),
    "URL must start with http:// or https://"
  );

export const ExternalIdsSchema = z.object({
  simklId: z.number().int().positive().optional(),
  imdbId: z
    .string()
    .trim()
    .regex(/^tt\d+$/, "IMDb ID must match tt1234567")
    .optional(),
  tmdbId: z.number().int().positive().optional(),
  malId: z.number().int().positive().optional(),
});

export const SubtitleTrackSchema = z.object({
  label: z.string().trim().min(1).max(64),
  lang: z.string().trim().min(2).max(12).optional(),
  url: HttpUrlSchema,
});

export const SafeHeadersSchema = z.strictObject({
  Referer: HttpUrlSchema.optional(),
  Origin: HttpUrlSchema.optional(),
  "User-Agent": z.string().trim().min(1).max(512).optional(),
  Accept: z.string().trim().min(1).max(512).optional(),
  "Accept-Language": z.string().trim().min(1).max(128).optional(),
  Cookie: z.string().trim().min(1).max(4096).optional(),
  Authorization: z.string().trim().min(1).max(4096).optional(),
  "X-Requested-With": z.string().trim().min(1).max(512).optional(),
});

export const StreamSourceSchema = z.object({
  label: z.string().trim().min(1).max(80),
  url: HttpUrlSchema,
  streamType: StreamTypeSchema,
  quality: QualityBadgeSchema,
  headers: SafeHeadersSchema.optional(),
  subtitles: z.array(SubtitleTrackSchema).max(20).optional(),
});

export const EpisodeItemSchema = z
  .object({
    episodeNumber: z.number().int().min(1),
    title: z.string().trim().min(1).max(200),
    durationLabel: z.string().trim().max(32).optional(),
    streamUrl: HttpUrlSchema.optional(),
    streamType: StreamTypeSchema.optional(),
    quality: QualityBadgeSchema.optional(),
    sources: z.array(StreamSourceSchema).min(1).optional(),
  })
  .refine(
    (ep) =>
      Boolean(ep.streamUrl && ep.streamType) ||
      Boolean(ep.sources && ep.sources.length > 0),
    "Episode must declare either streamUrl (+ streamType) or sources[]"
  );

export const SeasonGroupSchema = z.object({
  seasonNumber: z.number().int().min(0),
  title: z.string().trim().max(100).optional(),
  episodes: z.array(EpisodeItemSchema).min(1),
});

export const MediaItemSchema = z
  .object({
    id: z.string().trim().min(1).max(128),
    title: z.string().trim().min(1).max(200),
    category: MediaCategorySchema,
    streamUrl: HttpUrlSchema.optional(),
    streamType: StreamTypeSchema.optional(),
    quality: QualityBadgeSchema.default("HLS"),
    sources: z.array(StreamSourceSchema).min(1).optional(),
    seasons: z.array(SeasonGroupSchema).min(1).optional(),
    posterUrl: HttpUrlSchema.optional(),
    aspectRatio: AspectRatioSchema.default("16:9"),
    description: z.string().trim().max(1000).optional(),
    year: z.number().int().min(1900).max(2100).optional(),
    durationLabel: z.string().trim().max(32).optional(),
    externalIds: ExternalIdsSchema.optional(),
    section: z.string().trim().max(80).optional(),
    backdropUrl: HttpUrlSchema.optional(),
    rating: z.string().trim().max(16).optional(),
    genres: z.array(z.string().trim().min(1).max(40)).max(10).optional(),
    audioLanguages: z.array(z.string().trim().min(1).max(40)).max(10).optional(),
  })
  .superRefine((item, ctx) => {
    if (item.category === "series") {
      if (!item.seasons || item.seasons.length === 0) {
        ctx.addIssue({
          code: "custom",
          path: ["seasons"],
          message: "Series items must define at least 1 season with episodes",
        });
      }
      return;
    }
    const hasSeasons = Boolean(item.seasons && item.seasons.length > 0);
    const hasPrimary = Boolean(item.streamUrl && item.streamType);
    const hasSources = Boolean(item.sources && item.sources.length > 0);
    if (item.category === "anime") {
      if (!hasSeasons && !hasPrimary && !hasSources) {
        ctx.addIssue({
          code: "custom",
          path: ["streamUrl"],
          message: "Anime items must define seasons[], streamUrl (+ streamType), or sources[]",
        });
      }
      return;
    }
    if (!hasPrimary && !hasSources) {
      ctx.addIssue({
        code: "custom",
        path: ["streamUrl"],
        message: "Movies/Live items must define streamUrl (+ streamType) or sources[]",
      });
    }
  });

export const PluginRepositorySchema = z.object({
  repoVersion: z.literal(1),
  id: z
    .string()
    .trim()
    .min(2)
    .max(64)
    .regex(/^[a-z0-9-]+$/, "Repository id must use lowercase letters, digits, or hyphens"),
  name: z.string().trim().min(1).max(100),
  description: z.string().trim().max(500).default(""),
  author: z.string().trim().max(100).optional(),
  updatedAt: z.string().trim().optional(),
  items: z.array(MediaItemSchema).min(1, "Repository must contain at least 1 stream item"),
});

export function validateRepoJsonText(
  rawText: string
): { ok: true; data: PluginRepository } | { ok: false; error: string } {
  let parsed: unknown;
  try {
    parsed = JSON.parse(rawText);
  } catch (err) {
    const msg = err instanceof Error ? err.message : "Invalid JSON syntax";
    return { ok: false, error: `Invalid JSON syntax: ${msg}` };
  }

  const res = PluginRepositorySchema.safeParse(parsed);
  if (!res.success) {
    const first = res.error.issues[0];
    if (!first) {
      return { ok: false, error: "Invalid repository schema" };
    }
    const path = first.path.length > 0 ? `${first.path.join(".")}: ` : "";
    return { ok: false, error: `${path}${first.message}` };
  }

  return { ok: true, data: res.data as PluginRepository };
}
