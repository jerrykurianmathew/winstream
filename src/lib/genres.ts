import type { AspectRatio, CatalogItem } from "../types/media";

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

const CATCHALL_RAILS = new Set(["Series", "Featured Movies"]);

const KEYWORD_GENRE_RULES: { genre: string; pattern: RegExp }[] = [
  { genre: "Anime", pattern: /\b(anime|shonen|seinen|isekai|manga|crunchyroll|subbed)\b/i },
  {
    genre: "Kids & Family",
    pattern: /\b(kids|cocomelon|little angel|nursery|rhymes|cartoon|nunu|baby|toddlers?|family)\b/i,
  },
  { genre: "Action", pattern: /\b(action|mission|battle|agent|spy|assassin|fighter|combat|rescue)\b/i },
  { genre: "Adventure", pattern: /\b(adventure|quest|expedition|journey|voyage|explorer)\b/i },
  { genre: "Comedy", pattern: /\b(comedy|funny|hilarious|sitcom|panchayat|humor|parody|laugh)\b/i },
  { genre: "Thriller", pattern: /\b(thriller|deception|undercover|suspense|conspiracy|espionage|hostage)\b/i },
  { genre: "Crime", pattern: /\b(crime|detective|murder|mafia|gangster|police|heist|investigation)\b/i },
  { genre: "Romance", pattern: /\b(romance|love story|romantic|wedding|heartbreak)\b/i },
  { genre: "Sci-Fi", pattern: /\b(sci-fi|science fiction|space|alien|cyberpunk|android|futuristic|time travel|robot|robots|visual effects)\b/i },
  { genre: "Horror", pattern: /\b(horror|ghost|haunted|zombie|vampire|demon|slasher|terror)\b/i },
  { genre: "Fantasy", pattern: /\b(fantasy|magic|wizard|dragon|mythology|kingdom|sorcery)\b/i },
  { genre: "Mystery", pattern: /\b(mystery|secret|clue|enigma|disappearance|whodunit)\b/i },
  { genre: "Animation", pattern: /\b(animation|animated|pixar|blender|open movie|cgi)\b/i },
  { genre: "War", pattern: /\b(war|army|military|soldier|battlefield|platoon)\b/i },
  { genre: "History", pattern: /\b(history|historical|colonial|empire|dynasty|century)\b/i },
  { genre: "Documentary", pattern: /\b(documentary|docuseries|biography|nature|wildlife)\b/i },
  { genre: "Drama", pattern: /\b(drama|emotional|relationship|society|struggle)\b/i },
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
        pushUnique(token);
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

  const orderedGenres = Array.from(byGenre.keys()).sort((a, b) => {
    const aCatch = CATCHALL_RAILS.has(a);
    const bCatch = CATCHALL_RAILS.has(b);
    if (aCatch !== bCatch) return aCatch ? 1 : -1;

    const aIdx = GENRE_PRIORITY.indexOf(a);
    const bIdx = GENRE_PRIORITY.indexOf(b);
    if (aIdx !== -1 && bIdx !== -1) return aIdx - bIdx;
    if (aIdx !== -1) return -1;
    if (bIdx !== -1) return 1;

    const countDiff = (byGenre.get(b)?.length ?? 0) - (byGenre.get(a)?.length ?? 0);
    if (countDiff !== 0) return countDiff;
    return a.localeCompare(b);
  });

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
