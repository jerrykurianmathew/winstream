import type { ExtHomeItem, ExtHomeSection, ExtInstalledEntry } from "../types/extensions";
import type { ProviderMediaItem } from "./tauriApi";
import type { AspectRatio, CatalogItem } from "../types/media";
import { isAnimeMediaItem, isLiveMediaItem, isSeriesMediaItem } from "./providerHelpers";

export interface GenreRailGroup {
  key: string;
  title: string;
  items: CatalogItem[];
  aspectRatio: AspectRatio;
}

const IGNORED_SECTION_LABELS = new Set([
  "main",
  "default",
  "catalog",
  "catalogs",
  "featured",
  "home",
  "all",
  "movies",
  "movie",
  "series",
  "tv",
  "shows",
  "show",
  "videos",
  "stremio addon",
]);

const GENRE_PRIORITY: string[] = [
  "Anime",
  "Action",
  "Adventure",
  "Drama",
  "Comedy",
  "Thriller",
  "Crime",
  "Sci-Fi",
  "Romance",
  "Fantasy",
  "Horror",
  "Mystery",
  "Animation",
  "Kids & Family",
  "War",
  "History",
  "Music",
  "Western",
  "Documentary",
  "Bollywood",
  "Hollywood",
  "Trending",
  "In Cinema",
  "New Release",
];

const CANONICAL_GENRES = new Set([
  "Anime",
  "Action",
  "Adventure",
  "Drama",
  "Comedy",
  "Thriller",
  "Crime",
  "Sci-Fi",
  "Romance",
  "Fantasy",
  "Horror",
  "Mystery",
  "Animation",
  "Kids & Family",
  "War",
  "History",
  "Music",
  "Western",
  "Documentary",
  "Bollywood",
  "Hollywood",
]);

const CATCHALL_RAILS = new Set(["Series", "Featured Movies"]);

const KEYWORD_GENRE_RULES: { genre: string; pattern: RegExp }[] = [
  { genre: "Anime", pattern: /\b(anime|shonen|seinen|isekai|donghua)\b/i },
  { genre: "Kids & Family", pattern: /\b(cocomelon|little angel|nursery rhymes)\b/i },
  { genre: "Comedy", pattern: /\b(stand-up|comedy|rom-com|sitcom)\b/i },
  { genre: "Thriller", pattern: /\b(thriller)\b/i },
  { genre: "Crime", pattern: /\b(heist|murder mystery)\b/i },
  { genre: "Sci-Fi", pattern: /\b(sci-fi|science fiction|cyberpunk)\b/i },
  { genre: "Horror", pattern: /\b(horror|zombie|vampire)\b/i },
  { genre: "Fantasy", pattern: /\b(fantasy)\b/i },
  { genre: "Animation", pattern: /\b(animated)\b/i },
  { genre: "Documentary", pattern: /\b(documentary|docuseries)\b/i },
];

function toTitleCase(input: string): string {
  return input
    .trim()
    .split(/\s+/)
    .filter(Boolean)
    .map((w) => w.charAt(0).toUpperCase() + w.slice(1).toLowerCase())
    .join(" ");
}

export function normalizeGenreTokens(raw: string): string[] {
  const cleaned = raw.trim();
  if (!cleaned) return [];

  const parts = cleaned
    .split(/\s*[&,/]\s*/)
    .map((p) => p.trim())
    .filter(Boolean);

  const out: string[] = [];
  for (const part of parts) {
    const lower = part.toLowerCase();
    if (IGNORED_SECTION_LABELS.has(lower)) continue;

    let canonical: string;
    if (lower === "science fiction" || lower === "sci fi" || lower === "scifi" || lower === "sci-fi") {
      canonical = "Sci-Fi";
    } else if (lower === "kids" || lower === "family" || lower === "children" || lower === "cartoon" || lower === "cartoons") {
      canonical = "Kids & Family";
    } else if (lower === "stand up" || lower === "stand-up") {
      canonical = "Comedy";
    } else if (lower === "hindi" || lower === "bollywood") {
      canonical = "Bollywood";
    } else if (lower === "docuseries") {
      canonical = "Documentary";
    } else {
      canonical = toTitleCase(part);
    }

    if (!out.includes(canonical)) {
      out.push(canonical);
    }
  }
  return out;
}

export function resolveItemGenres(item: CatalogItem): string[] {
  const resolved: string[] = [];
  const pushUnique = (genre: string) => {
    if (genre && !resolved.includes(genre)) {
      resolved.push(genre);
    }
  };

  if (
    item.category === "anime" ||
    (typeof item.externalIds?.malId === "number" && item.externalIds.malId > 0)
  ) {
    pushUnique("Anime");
  }

  for (const rawGenre of item.genres ?? []) {
    for (const token of normalizeGenreTokens(rawGenre)) {
      pushUnique(token);
    }
  }

  if (item.section && (resolved.length === 0 || resolved.length < 4)) {
    const secTrimmed = item.section.trim();
    if (secTrimmed.toLowerCase() !== item.pluginName.toLowerCase()) {
      for (const token of normalizeGenreTokens(secTrimmed)) {
        if (CANONICAL_GENRES.has(token)) {
          pushUnique(token);
        }
      }
    }
  }

  if (resolved.length === 0) {
    const textBlob = `${item.title} ${item.description ?? ""}`;
    for (const rule of KEYWORD_GENRE_RULES) {
      if (rule.pattern.test(textBlob)) {
        pushUnique(rule.genre);
      }
    }
  }

  if (resolved.length === 0) {
    if (item.category === "anime") {
      pushUnique("Anime");
    } else if (item.category === "series") {
      pushUnique("Series");
    } else {
      pushUnique("Featured Movies");
    }
  }

  return resolved;
}

export function resolveProviderItemGenres(item: ProviderMediaItem): string[] {
  const resolved: string[] = [];
  const pushUnique = (genre: string) => {
    if (genre && !resolved.includes(genre)) {
      resolved.push(genre);
    }
  };

  if (isAnimeMediaItem(item)) {
    pushUnique("Anime");
  }

  for (const rawGenre of item.genres ?? []) {
    for (const token of normalizeGenreTokens(rawGenre)) {
      pushUnique(token);
    }
  }

  if (item.section && (resolved.length === 0 || resolved.length < 4)) {
    for (const token of normalizeGenreTokens(item.section)) {
      if (CANONICAL_GENRES.has(token)) {
        pushUnique(token);
      }
    }
  }

  if (resolved.length === 0) {
    for (const rule of KEYWORD_GENRE_RULES) {
      if (rule.pattern.test(item.title)) {
        pushUnique(rule.genre);
      }
    }
  }

  if (resolved.length === 0) {
    if (isAnimeMediaItem(item)) {
      pushUnique("Anime");
    } else if (isSeriesMediaItem(item)) {
      pushUnique("Series");
    } else {
      pushUnique("Featured Movies");
    }
  }

  return resolved;
}

export function compareGenreNames(
  a: string,
  b: string,
  counts: Map<string, number>
): number {
  const aCatch = CATCHALL_RAILS.has(a);
  const bCatch = CATCHALL_RAILS.has(b);
  if (aCatch !== bCatch) return aCatch ? 1 : -1;

  const aIdx = GENRE_PRIORITY.indexOf(a);
  const bIdx = GENRE_PRIORITY.indexOf(b);
  if (aIdx !== -1 && bIdx !== -1) return aIdx - bIdx;
  if (aIdx !== -1) return -1;
  if (bIdx !== -1) return 1;

  const countDiff = (counts.get(b) ?? 0) - (counts.get(a) ?? 0);
  if (countDiff !== 0) return countDiff;
  return a.localeCompare(b);
}

export function resolveExtItemGenres(
  item: Pick<ExtHomeItem, "name" | "mediaType">,
  sectionName?: string
): string[] {
  const resolved: string[] = [];
  const pushUnique = (genre: string) => {
    if (genre && !resolved.includes(genre)) {
      resolved.push(genre);
    }
  };

  const mediaType = (item.mediaType ?? "").toLowerCase();
  if (mediaType === "anime") {
    pushUnique("Anime");
  }

  if (sectionName) {
    for (const token of normalizeGenreTokens(sectionName)) {
      if (CANONICAL_GENRES.has(token)) {
        pushUnique(token);
        continue;
      }
      const stripped = token
        .replace(
          /\b(movies?|films?|series|shows?|tv|cinema|latest|popular|trending|top|best|new|featured|recent|hot|hits?|dubbed|dual|audio|hd|4k|uhd|web|dl)\b/gi,
          " "
        )
        .replace(/\s+/g, " ")
        .trim();
      if (stripped && stripped !== token) {
        for (const subToken of normalizeGenreTokens(stripped)) {
          if (CANONICAL_GENRES.has(subToken)) {
            pushUnique(subToken);
          }
        }
      }
    }
  }

  if (resolved.length === 0) {
    const textBlob = `${item.name} ${sectionName ?? ""}`;
    for (const rule of KEYWORD_GENRE_RULES) {
      if (rule.pattern.test(textBlob)) {
        pushUnique(rule.genre);
      }
    }
  }

  if (resolved.length === 0) {
    pushUnique(mediaType === "series" ? "Series" : "Featured Movies");
  }

  return resolved;
}

export interface UnifiedGenreSummary {
  totalItems: number;
  genres: Array<{ genre: string; count: number }>;
  extItemGenres: Map<string, string[]>;
}

export function buildUnifiedGenreSummary(
  catalog: CatalogItem[],
  apiBundles: Array<{
    provider: { id: string };
    home: ProviderMediaItem[];
    movies: ProviderMediaItem[];
    series: ProviderMediaItem[];
  }>,
  extBundles: Array<{
    ext: Pick<ExtInstalledEntry, "id">;
    sections: ExtHomeSection[];
  }>
): UnifiedGenreSummary {
  const counts = new Map<string, number>();
  const extItemGenres = new Map<string, string[]>();
  let totalItems = 0;

  const bump = (genre: string) => {
    counts.set(genre, (counts.get(genre) ?? 0) + 1);
  };

  const seenCatalog = new Set<string>();
  for (const item of catalog) {
    if (item.category === "live") continue;
    const key = `${item.pluginId}:${item.itemId}`;
    if (seenCatalog.has(key)) continue;
    seenCatalog.add(key);
    totalItems += 1;
    for (const genre of resolveItemGenres(item).slice(0, 6)) {
      bump(genre);
    }
  }

  for (const bundle of apiBundles) {
    const seenIds = new Set<string>();
    for (const item of [...bundle.home, ...bundle.movies, ...bundle.series]) {
      const key = `${bundle.provider.id}:${item.id}`;
      if (seenIds.has(key)) continue;
      seenIds.add(key);
      if (isLiveMediaItem(item)) continue;
      totalItems += 1;
      for (const genre of resolveProviderItemGenres(item).slice(0, 6)) {
        bump(genre);
      }
    }
  }

  for (const bundle of extBundles) {
    const perItem = new Map<string, { genres: Set<string>; fallback: string }>();
    for (const sec of bundle.sections) {
      for (const item of sec.items) {
        const mediaType = (item.mediaType ?? "movie").toLowerCase();
        if (mediaType === "live") continue;
        const key = `${bundle.ext.id}:${item.url}`;
        let entry = perItem.get(key);
        if (!entry) {
          entry = {
            genres: new Set<string>(),
            fallback: mediaType === "series" ? "Series" : "Featured Movies",
          };
          perItem.set(key, entry);
        } else if (mediaType === "series") {
          entry.fallback = "Series";
        }
        for (const genre of resolveExtItemGenres(item, sec.name)) {
          if (!CATCHALL_RAILS.has(genre)) {
            entry.genres.add(genre);
          }
        }
      }
    }

    for (const [key, entry] of perItem.entries()) {
      const finalGenres =
        entry.genres.size > 0 ? Array.from(entry.genres).slice(0, 6) : [entry.fallback];
      extItemGenres.set(key, finalGenres);
      totalItems += 1;
      for (const genre of finalGenres) {
        bump(genre);
      }
    }
  }

  const genres = Array.from(counts.keys())
    .sort((a, b) => compareGenreNames(a, b, counts))
    .map((genre) => ({ genre, count: counts.get(genre) ?? 0 }));

  return { totalItems, genres, extItemGenres };
}

export function buildGenreRails(items: CatalogItem[]): GenreRailGroup[] {
  const byGenre = new Map<string, CatalogItem[]>();

  for (const item of items) {
    if (item.category === "live") continue;
    const itemGenres = resolveItemGenres(item).slice(0, 6);
    for (const genre of itemGenres) {
      const list = byGenre.get(genre);
      if (list) {
        list.push(item);
      } else {
        byGenre.set(genre, [item]);
      }
    }
  }

  const counts = new Map<string, number>();
  for (const [genre, list] of byGenre.entries()) {
    counts.set(genre, list.length);
  }
  const orderedGenres = Array.from(byGenre.keys()).sort((a, b) =>
    compareGenreNames(a, b, counts)
  );

  return orderedGenres.map((genre) => {
    const railItems = byGenre.get(genre) ?? [];
    const allLandscape = railItems.length > 0 && railItems.every((i) => i.aspectRatio === "16:9");
    return {
      key: `genre:${genre}`,
      title: genre,
      items: railItems,
      aspectRatio: allLandscape ? "16:9" : "2:3",
    };
  });
}
