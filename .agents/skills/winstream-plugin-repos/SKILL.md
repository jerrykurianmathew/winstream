---
name: winstream-plugin-repos
description: >-
  Defines the WinStream JSON plugin repository schema, Zod and Rust validation
  pipeline, add/toggle/refresh/remove lifecycle, catalog indexing, and verified
  public HLS demo streams. Use when building plugin/repository management or
  catalog loading in WinStream.
---

# WinStream JSON Plugin & Repository System

## 1. Canonical Plugin Repository JSON Schema

All WinStream plugin repositories (remote HTTPS JSON manifests, imported local JSON, and the built-in demo repository) share one strict contract:

```typescript
import { z } from "zod";

export const MediaCategorySchema = z.enum(["movies", "series", "live"]);
export const StreamTypeSchema = z.enum(["hls", "mp4"]);
export const QualityBadgeSchema = z.enum(["4K", "1080p", "720p", "SD", "HLS"]);
export const AspectRatioSchema = z.enum(["16:9", "2:3"]);

export const HttpUrlSchema = z
  .string()
  .trim()
  .url()
  .refine(
    (value) => /^https?:\/\//i.test(value),
    "Stream and remote URLs must start with http:// or https://"
  );

export const ExternalIdsSchema = z.object({
  simklId: z.number().int().positive().optional(),
  imdbId: z.string().trim().regex(/^tt\d+$/).optional(),
  tmdbId: z.number().int().positive().optional(),
  malId: z.number().int().positive().optional(),
});

export const SubtitleTrackSchema = z.object({
  label: z.string().trim().min(1).max(64),
  lang: z.string().trim().min(2).max(12).optional(),
  url: HttpUrlSchema,
});

export const SafeHeadersSchema = z
  .object({
    Referer: HttpUrlSchema.optional(),
    Origin: HttpUrlSchema.optional(),
    "User-Agent": z.string().trim().min(1).max(256).optional(),
    Accept: z.string().trim().min(1).max(128).optional(),
  })
  .strict();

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
      Boolean(ep.streamUrl && ep.streamType && ep.quality) ||
      Boolean(ep.sources && ep.sources.length > 0),
    "Episode must declare either streamUrl (+ streamType, quality) or sources[]"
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
  })
  .superRefine((item, ctx) => {
    if (item.category === "series") {
      if (!item.seasons || item.seasons.length === 0) {
        ctx.addIssue({
          code: z.ZodIssueCode.custom,
          path: ["seasons"],
          message: "Series items must define at least 1 season with episodes",
        });
      }
      return;
    }
    const hasPrimary = Boolean(item.streamUrl && item.streamType);
    const hasSources = Boolean(item.sources && item.sources.length > 0);
    if (!hasPrimary && !hasSources) {
      ctx.addIssue({
        code: z.ZodIssueCode.custom,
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
    .regex(/^[a-z0-9-]+$/, "Repository id must be lowercase alphanumeric/hyphens"),
  name: z.string().trim().min(1).max(100),
  description: z.string().trim().max(500).default(""),
  author: z.string().trim().max(100).optional(),
  updatedAt: z.string().trim().optional(),
  items: z.array(MediaItemSchema).min(1, "Repository must contain at least 1 stream item"),
});
```

## 2. Built-in Verified Demo Plugin (`winstream-demo`)

WinStream ships with a local demo repository enabled by default so playback, search, category filtering, and history work out of the box without external network setup.

- **Verified Reference File:** [verified-demo-streams.json](./references/verified-demo-streams.json)
- **Strict Anti-Hallucination Rule:** Never invent stream URLs or use unverified CDN hosts. Use only live-verified public test HLS streams:
  1. **Big Buck Bunny** (`movies`, `1080p` ABR HLS): `https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8`
  2. **Tears of Steel** (`movies`, `1080p` ABR HLS): `https://demo.unified-streaming.com/k8s/features/stable/video/tears-of-steel/tears-of-steel.ism/.m3u8`
  3. **Apple BipBop Advanced fMP4** (`live`, `HLS` stream test): `https://devstreaming-cdn.apple.com/videos/streaming/examples/img_bipbop_adv_example_fmp4/master.m3u8`

*(If adding extra demo items such as a `series` test entry, only add URLs tested live with HTTP 200 `#EXTM3U` response, or tag verified episodes cleanly within the same schema.)*

## 3. Repository Lifecycle & Validation Flow

1. **Adding a Repository (`AddRepoModal.tsx`):**
   - Support two clean paths:
     - **Remote Manifest URL:** Validate `https://` URL (or `http://` for local dev), call Rust `fetch_repo_json(url)` (with timeout & size guard, e.g. max 5 MB), then parse JSON and run `PluginRepositorySchema.safeParse(raw)`.
     - **Local JSON Paste / File Import:** Parse JSON directly and run `PluginRepositorySchema.safeParse(raw)`.
   - On invalid JSON or schema failure: show exact field-level error message inline inside the modal AND emit an error toast (`Invalid repository JSON`). Never partially save invalid repositories.
   - Prevent duplicate repository IDs cleanly (offer clear conflict error or explicit replace/update when refreshing the same repo).
2. **Enable / Disable Toggle:**
   - Toggling a repository immediately recomputes the active catalog shown in **Home / Browse** and **Search** and persists the updated `enabled` flag.
3. **Refresh (Remote Repos):**
   - Re-fetches remote URL via Rust, validates with Zod before overwriting cached items, updates `lastSyncedAt`, and notifies via toast. If refresh fails, preserve the previous valid cached catalog.
4. **Remove Repository:**
   - Removes the repository from persisted config (protecting or allowing reset of the built-in demo plugin cleanly with a "Restore Demo Plugin" option if removed), immediately updates the catalog, and emits a confirmation toast.

## 4. SQLite Catalog Indexing & Filtering

- Persist validated repositories, `media_items`, `episodes`, and `stream_sources` in SQLite (`winstream.db`) with an `FTS5` virtual table (`media_items_fts`) synced automatically on every repository add, toggle, refresh, or remove.
- Attach `pluginId`, `pluginName`, and `externalIds` cleanly to catalog records so cards show their source tag, `MediaDetailDrawer` exposes episodes/sources, and Simkl Library items cross-match reliably.
- Filter instantaneously by:
  - **Category pill:** `all` | `movies` | `series` | `live`
  - **Debounced search query (150ms–200ms):** backed by SQLite FTS5 (`query_catalog`) + reactive category filtering so typing never blocks WebView2 frames even on multi-thousand-item repositories.
