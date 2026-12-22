import type { AudioPreference, CatalogItem, MpvTrackInfo, StreamSource } from "../types/media";

const ISO_LANGUAGE_ALIASES: Record<string, string> = {
  eng: "en",
  kor: "ko",
  hin: "hi",
  jpn: "ja",
  spa: "es",
  fra: "fr",
  fre: "fr",
  deu: "de",
  ger: "de",
  zho: "zh",
  chi: "zh",
  ara: "ar",
  por: "pt",
  pob: "pt-BR",
  pb: "pt-BR",
  rus: "ru",
  ita: "it",
  tam: "ta",
  tel: "te",
  mal: "ml",
  kan: "kn",
  ben: "bn",
  mar: "mr",
  pan: "pa",
  urd: "ur",
  ind: "id",
  msa: "ms",
  may: "ms",
  tha: "th",
  vie: "vi",
  tur: "tr",
  pol: "pl",
  nld: "nl",
  dut: "nl",
  swe: "sv",
  nor: "no",
  dan: "da",
  fin: "fi",
  ces: "cs",
  cze: "cs",
  hun: "hu",
  ron: "ro",
  rum: "ro",
  ukr: "uk",
  heb: "he",
  ell: "el",
  gre: "el",
  fil: "fil",
  tgl: "tl",
  slk: "sk",
  slo: "sk",
  slv: "sl",
  hrv: "hr",
  srp: "sr",
  bul: "bg",
  cat: "ca",
  eus: "eu",
  baq: "eu",
  isl: "is",
  ice: "is",
  fas: "fa",
  per: "fa",
  mya: "my",
  bur: "my",
  kat: "ka",
  geo: "ka",
  hye: "hy",
  arm: "hy",
  sqi: "sq",
  alb: "sq",
  mkd: "mk",
  mac: "mk",
};

const BARE_LANGUAGE_CODE_RE = /^[a-z]{2,3}(?:[-_][a-z0-9]{2,8})*$/i;
const SUBTITLE_EXT_RE = /\.(?:vtt|srt|ass|ssa|sub|m3u8|txt|sup)$/i;

const cachedDisplayNames =
  typeof Intl !== "undefined" && typeof Intl.DisplayNames === "function"
    ? new Intl.DisplayNames(["en"], { type: "language" })
    : null;

/**
 * Returns true when a track title looks like an opaque URL, hex hash, UUID,
 * or CDN file token rather than a human-readable track label.
 */
export function isOpaqueTrackTitle(raw: string): boolean {
  const trimmed = raw.trim();
  if (!trimmed) return true;
  if (/^https?:\/\//i.test(trimmed)) return true;

  const stem = trimmed.replace(SUBTITLE_EXT_RE, "");
  if (/\s/.test(stem)) return false;

  if (stem.length >= 12 && /^[0-9a-f_-]+$/i.test(stem)) {
    return true;
  }

  if (stem.length >= 20) {
    const digits = stem.match(/\d/g)?.length ?? 0;
    const letters = stem.match(/[a-z]/gi)?.length ?? 0;
    if (digits >= 4 && letters >= 4) {
      return true;
    }
  }

  return false;
}

/**
 * Converts ISO 639-1/2/B or BCP-47 language tags into readable English names
 * (e.g. `eng` -> `English`, `kor` -> `Korean`, `pt-BR` -> `Portuguese (Brazil)`).
 */
export function formatLanguageName(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed) return "Unknown";

  const lower = trimmed.toLowerCase();
  if (lower === "und" || lower === "unknown") {
    return "Unknown";
  }

  const aliased = ISO_LANGUAGE_ALIASES[lower];
  if (!aliased && !BARE_LANGUAGE_CODE_RE.test(trimmed)) {
    return trimmed;
  }

  const bcp47 = (aliased ?? trimmed).replace(/_/g, "-");
  if (cachedDisplayNames) {
    try {
      const resolved = cachedDisplayNames.of(bcp47);
      if (resolved && resolved.toLowerCase() !== bcp47.toLowerCase()) {
        return resolved;
      }
    } catch {
      // Fall through cleanly on unrecognized region/subtag combinations
    }
  }

  return trimmed.length <= 3 ? trimmed.toUpperCase() : trimmed;
}

/**
 * Formats an mpv audio or subtitle track into a clean human-readable label,
 * stripping opaque CDN hash titles and avoiding duplicate language tags.
 */
export function formatTrackLabel(track: MpvTrackInfo, fallbackPrefix: string): string {
  const rawLang = track.lang?.trim() ?? "";
  const validLang = rawLang && !isOpaqueTrackTitle(rawLang) ? formatLanguageName(rawLang) : null;
  const usableLang = validLang && validLang !== "Unknown" ? validLang : null;

  const rawTitle = track.title?.trim() ?? "";
  let cleanTitle: string | null = null;
  if (rawTitle && !isOpaqueTrackTitle(rawTitle)) {
    cleanTitle = BARE_LANGUAGE_CODE_RE.test(rawTitle) ? formatLanguageName(rawTitle) : rawTitle;
    if (cleanTitle === "Unknown") {
      cleanTitle = null;
    }
  }

  if (usableLang && cleanTitle) {
    const langLower = usableLang.toLowerCase();
    const titleLower = cleanTitle.toLowerCase();
    if (titleLower === langLower || titleLower.includes(langLower)) {
      return cleanTitle;
    }
    if (langLower.includes(titleLower)) {
      return usableLang;
    }
    return `${usableLang} · ${cleanTitle}`;
  }

  return cleanTitle ?? usableLang ?? validLang ?? `${fallbackPrefix} ${track.id}`;
}

/**
 * Builds unique display labels keyed by `track.id` so identical tracks are
 * cleanly disambiguated (e.g. `English`, `English (2)`).
 */
export function buildTrackDisplayLabels(
  tracks: MpvTrackInfo[],
  fallbackPrefix: string
): Map<number, string> {
  const baseEntries = tracks.map((track) => ({
    id: track.id,
    label: formatTrackLabel(track, fallbackPrefix),
  }));

  const totals = new Map<string, number>();
  for (const entry of baseEntries) {
    const key = entry.label.toLowerCase();
    totals.set(key, (totals.get(key) ?? 0) + 1);
  }

  const seen = new Map<string, number>();
  const out = new Map<number, string>();
  for (const entry of baseEntries) {
    const key = entry.label.toLowerCase();
    const total = totals.get(key) ?? 1;
    if (total <= 1) {
      out.set(entry.id, entry.label);
      continue;
    }
    const index = (seen.get(key) ?? 0) + 1;
    seen.set(key, index);
    out.set(entry.id, index === 1 ? entry.label : `${entry.label} (${index})`);
  }

  return out;
}

const EXPLICIT_AUDIO_NAMES: Record<string, string> = {
  english: "English",
  hindi: "Hindi",
  korean: "Korean",
  japanese: "Japanese",
  tamil: "Tamil",
  telugu: "Telugu",
  malayalam: "Malayalam",
  kannada: "Kannada",
  bengali: "Bengali",
  bangla: "Bengali",
  punjabi: "Punjabi",
  marathi: "Marathi",
  gujarati: "Gujarati",
  urdu: "Urdu",
  spanish: "Spanish",
  french: "French",
  german: "German",
  chinese: "Chinese",
  mandarin: "Mandarin",
  cantonese: "Cantonese",
  portuguese: "Portuguese",
  russian: "Russian",
  italian: "Italian",
  arabic: "Arabic",
  turkish: "Turkish",
  thai: "Thai",
  indonesian: "Indonesian",
  vietnamese: "Vietnamese",
  malay: "Malay",
  filipino: "Filipino",
  tagalog: "Filipino",
  polish: "Polish",
  dutch: "Dutch",
  swedish: "Swedish",
  norwegian: "Norwegian",
  danish: "Danish",
  finnish: "Finnish",
  ukrainian: "Ukrainian",
  persian: "Persian",
};

const AUDIO_CODE_NAMES: Record<string, string> = {
  en: "English",
  eng: "English",
  hi: "Hindi",
  hin: "Hindi",
  ko: "Korean",
  kor: "Korean",
  ja: "Japanese",
  jp: "Japanese",
  jpn: "Japanese",
  ta: "Tamil",
  tam: "Tamil",
  te: "Telugu",
  tel: "Telugu",
  ml: "Malayalam",
  mal: "Malayalam",
  kn: "Kannada",
  kan: "Kannada",
  bn: "Bengali",
  ben: "Bengali",
  pa: "Punjabi",
  pan: "Punjabi",
  mr: "Marathi",
  mar: "Marathi",
  gu: "Gujarati",
  guj: "Gujarati",
  ur: "Urdu",
  urd: "Urdu",
  es: "Spanish",
  spa: "Spanish",
  fr: "French",
  fra: "French",
  fre: "French",
  de: "German",
  deu: "German",
  ger: "German",
  zh: "Chinese",
  zho: "Chinese",
  chi: "Chinese",
  cmn: "Mandarin",
  yue: "Cantonese",
  pt: "Portuguese",
  por: "Portuguese",
  pob: "Portuguese (Brazil)",
  pb: "Portuguese (Brazil)",
  ru: "Russian",
  rus: "Russian",
  it: "Italian",
  ita: "Italian",
  ar: "Arabic",
  ara: "Arabic",
  tr: "Turkish",
  tur: "Turkish",
  th: "Thai",
  tha: "Thai",
  id: "Indonesian",
  ind: "Indonesian",
  vi: "Vietnamese",
  vie: "Vietnamese",
  ms: "Malay",
  msa: "Malay",
  may: "Malay",
  fil: "Filipino",
  tl: "Filipino",
  tgl: "Filipino",
  pl: "Polish",
  pol: "Polish",
  nl: "Dutch",
  nld: "Dutch",
  dut: "Dutch",
};

function normalizeAudioToken(raw: string, allowLowercaseCodes: boolean): string | null {
  let cleaned = raw.trim();
  if (!cleaned) return null;

  const lowerOrig = cleaned.toLowerCase();
  if (
    lowerOrig === "sub" ||
    lowerOrig === "subs" ||
    lowerOrig === "subbed" ||
    lowerOrig === "subtitle" ||
    lowerOrig === "subtitles" ||
    /(?:^|\s|-)subs?(?:bed)?$/i.test(lowerOrig)
  ) {
    return null;
  }

  if (lowerOrig === "dual audio" || lowerOrig === "dual-audio" || lowerOrig === "dual") {
    return "Dual Audio";
  }
  if (lowerOrig === "multi audio" || lowerOrig === "multi-audio") {
    return "Multi Audio";
  }

  cleaned = cleaned.replace(/\s+(?:dubbed|dub|audio|org)$/i, "").trim();
  const lower = cleaned.toLowerCase();
  const explicit = EXPLICIT_AUDIO_NAMES[lower];
  if (explicit) {
    return explicit;
  }

  const fromCode = AUDIO_CODE_NAMES[lower];
  if (fromCode) {
    if (!allowLowercaseCodes && cleaned.length <= 3 && cleaned !== cleaned.toUpperCase()) {
      return null;
    }
    return fromCode;
  }

  return null;
}

function pushUniqueAudio(out: string[], candidate: string | null): void {
  if (!candidate || out.length >= 8) return;
  const trimmed = candidate.trim();
  if (!trimmed) return;
  if (!out.some((existing) => existing.toLowerCase() === trimmed.toLowerCase())) {
    out.push(trimmed);
  }
}

/**
 * Extracts explicit audio language tags from a title, description line (`Audio: ...` / `Language: ...`),
 * or bracketed/parenthesized segments while ignoring subtitle tags such as `[Eng Sub]`.
 */
export function extractAudioLanguagesFromText(text: string): string[] {
  const out: string[] = [];
  if (!text) return out;

  if (/\bdual[-\s]audio\b/i.test(text)) {
    pushUniqueAudio(out, "Dual Audio");
  }
  if (/\bmulti[-\s]audio\b/i.test(text)) {
    pushUniqueAudio(out, "Multi Audio");
  }

  // Match bracketed/parenthesized tags (e.g. `[Hindi]`, `(Tamil / Telugu)`)
  const bracketMatches = text.match(/\[([^\]]+)\]|\(([^)]+)\)/g) ?? [];
  for (const segment of bracketMatches) {
    const inner = segment.slice(1, -1).trim();
    if (!inner) continue;
    if (/\bsub(?:s|bed|titles?)?\b/i.test(inner) && !/\b(?:dub|audio)\b/i.test(inner)) {
      continue;
    }
    for (const part of inner.split(/[,/|&+·-]+/)) {
      pushUniqueAudio(out, normalizeAudioToken(part, true));
    }
  }

  // Match explicit `Audio:` or `Language(s):` metadata lines in descriptions
  const fieldMatches =
    text.match(/(?:^|\n)\s*(?:audio(?:\s+languages?)?|languages?)\s*:\s*([^\n.;]+)/gi) ?? [];
  for (const line of fieldMatches) {
    const colonIdx = line.indexOf(":");
    if (colonIdx < 0) continue;
    const rhs = line.slice(colonIdx + 1);
    for (const part of rhs.split(/[,/|&+·]+/)) {
      pushUniqueAudio(out, normalizeAudioToken(part, true));
    }
  }

  return out;
}

const FLAG_LANGUAGE_MAP: ReadonlyArray<readonly [string, string]> = [
  ["🇮🇳", "Hindi"],
  ["🇺🇸", "English"],
  ["🇬🇧", "English"],
  ["🇮🇹", "Italian"],
  ["🇯🇵", "Japanese"],
  ["🇰🇷", "Korean"],
  ["🇪🇸", "Spanish"],
  ["🇲🇽", "Spanish"],
  ["🇫🇷", "French"],
  ["🇩🇪", "German"],
  ["🇧🇷", "Portuguese"],
  ["🇵🇹", "Portuguese"],
  ["🇷🇺", "Russian"],
  ["🇨🇳", "Chinese"],
  ["🇹🇷", "Turkish"],
  ["🇸🇦", "Arabic"],
  ["🇹🇭", "Thai"],
  ["🇮🇩", "Indonesian"],
];

export function extractAudioLanguagesFromSourceLabel(label: string): string[] {
  const out = extractAudioLanguagesFromText(label);
  for (const [flag, lang] of FLAG_LANGUAGE_MAP) {
    if (label.includes(flag)) {
      pushUniqueAudio(out, lang);
    }
  }
  for (const part of label.split(/[,/|&+·—–[\]()\s]+/)) {
    pushUniqueAudio(out, normalizeAudioToken(part, false));
  }
  return out;
}

/**
 * Resolves deduplicated audio languages for a media item from persisted metadata,
 * explicit title/description tags, and resolved stream source labels.
 */
export function resolveItemAudioLanguages(
  item: Pick<CatalogItem, "title" | "description" | "audioLanguages">,
  sources?: StreamSource[]
): string[] {
  const out: string[] = [];

  for (const raw of item.audioLanguages ?? []) {
    const trimmed = raw.trim();
    if (!trimmed) continue;
    const normalized =
      trimmed.toLowerCase() === "dual audio" || trimmed.toLowerCase() === "multi audio"
        ? trimmed
        : formatLanguageName(trimmed);
    if (normalized !== "Unknown") {
      pushUniqueAudio(out, normalized);
    }
  }

  for (const tag of extractAudioLanguagesFromText(item.title)) {
    pushUniqueAudio(out, tag);
  }
  if (item.description) {
    for (const tag of extractAudioLanguagesFromText(item.description)) {
      pushUniqueAudio(out, tag);
    }
  }
  if (sources) {
    for (const src of sources) {
      for (const tag of extractAudioLanguagesFromSourceLabel(src.label)) {
        pushUniqueAudio(out, tag);
      }
    }
  }

  return out;
}

/**
 * Formats a concise label for poster thumbnails (e.g. `Hindi`, `Korean +1`, `Multi Audio`).
 */
export function formatCompactAudioBadge(languages: string[]): string | null {
  if (languages.length === 0) return null;
  if (languages.length === 1) {
    return languages[0] ?? null;
  }
  if (languages.some((l) => l.toLowerCase() === "multi audio")) {
    return "Multi Audio";
  }
  const first = languages[0];
  if (!first) return null;
  return `${first} +${languages.length - 1}`;
}

export const UNTAGGED_LANGUAGE_FILTER = "__untagged__";

export interface LanguageFilterOption {
  name: string;
  count: number;
}

/**
 * Resolves all known language labels for catalog filtering by combining explicit
 * audio metadata/tags with language-specific genres/sections (such as `Hindi`, `Punjabi`, or `K-Dramas`).
 */
export function resolveItemFilterLanguages(
  item: Pick<CatalogItem, "title" | "description" | "audioLanguages" | "genres" | "section">
): string[] {
  const out = resolveItemAudioLanguages(item);
  const metadataTags = [...(item.genres ?? [])];
  if (item.section) {
    metadataTags.push(item.section);
  }

  for (const tag of metadataTags) {
    const trimmed = tag.trim();
    if (!trimmed) continue;

    if (/\bk[-\s]?dramas?\b/i.test(trimmed)) {
      pushUniqueAudio(out, "Korean");
    }
    if (/\bhollywood\b/i.test(trimmed)) {
      pushUniqueAudio(out, "English");
    }
    if (/\bbollywood\b/i.test(trimmed)) {
      pushUniqueAudio(out, "Hindi");
    }

    pushUniqueAudio(out, normalizeAudioToken(trimmed, false));
    for (const part of trimmed.split(/[\s,/|&+·—–[\]()-]+/)) {
      pushUniqueAudio(out, normalizeAudioToken(part, false));
    }
  }

  return out;
}

/**
 * Collects all distinct filterable languages present across the catalog sorted by frequency descending.
 */
export function collectAvailableLanguages(items: CatalogItem[]): LanguageFilterOption[] {
  const counts = new Map<string, { name: string; count: number }>();

  for (const item of items) {
    const langs = resolveItemFilterLanguages(item);
    for (const lang of langs) {
      const key = lang.toLowerCase();
      const existing = counts.get(key);
      if (existing) {
        existing.count += 1;
      } else {
        counts.set(key, { name: lang, count: 1 });
      }
    }
  }

  return Array.from(counts.values()).sort(
    (a, b) => b.count - a.count || a.name.localeCompare(b.name)
  );
}

/**
 * Counts catalog items that do not have any detected audio or catalog language yet.
 */
export function countUntaggedItems(items: CatalogItem[]): number {
  let count = 0;
  for (const item of items) {
    if (resolveItemFilterLanguages(item).length === 0) {
      count += 1;
    }
  }
  return count;
}

/**
 * Filters a catalog list to items matching the active language filter (`"all"` returns all items,
 * `UNTAGGED_LANGUAGE_FILTER` returns untagged items, and `includeUntagged` optionally keeps untagged titles after matches).
 */
export function filterItemsByLanguage(
  items: CatalogItem[],
  languageFilter: string,
  includeUntagged = false
): CatalogItem[] {
  const target = languageFilter.trim().toLowerCase();
  if (!target || target === "all") {
    return items;
  }

  if (target === UNTAGGED_LANGUAGE_FILTER) {
    return items.filter((item) => resolveItemFilterLanguages(item).length === 0);
  }

  const matched: CatalogItem[] = [];
  const untagged: CatalogItem[] = [];

  for (const item of items) {
    const langs = resolveItemFilterLanguages(item);
    if (langs.some((lang) => lang.toLowerCase() === target)) {
      matched.push(item);
    } else if (includeUntagged && langs.length === 0) {
      untagged.push(item);
    }
  }

  return includeUntagged && untagged.length > 0 ? [...matched, ...untagged] : matched;
}

/**
 * Checks whether a native API provider item matches the active language filter,
 * reusing `resolveItemFilterLanguages` for consistent normalization.
 */
export function providerItemMatchesLanguage(
  item: {
    title: string;
    language?: string | null;
    genres?: string[];
    section?: string | null;
  },
  languageFilter: string,
  includeUntagged = false
): boolean {
  const target = languageFilter.trim().toLowerCase();
  if (!target || target === "all") {
    return true;
  }
  const langs = resolveItemFilterLanguages({
    title: item.title,
    audioLanguages: item.language ? [item.language] : undefined,
    genres: item.genres,
    section: item.section ?? undefined,
  });
  if (target === UNTAGGED_LANGUAGE_FILTER) {
    return langs.length === 0;
  }
  if (langs.some((lang) => lang.toLowerCase() === target)) {
    return true;
  }
  return includeUntagged && langs.length === 0;
}

export const LANGUAGE_PREFERENCE_OPTIONS: { code: string; label: string }[] = [
  { code: "en", label: "English" },
  { code: "hi", label: "Hindi" },
  { code: "ta", label: "Tamil" },
  { code: "te", label: "Telugu" },
  { code: "ml", label: "Malayalam" },
  { code: "kn", label: "Kannada" },
  { code: "bn", label: "Bengali" },
  { code: "pa", label: "Punjabi" },
  { code: "ko", label: "Korean" },
  { code: "ja", label: "Japanese" },
  { code: "es", label: "Spanish" },
  { code: "fr", label: "French" },
  { code: "de", label: "German" },
  { code: "pt", label: "Portuguese" },
  { code: "zh", label: "Chinese" },
  { code: "ar", label: "Arabic" },
  { code: "ru", label: "Russian" },
  { code: "it", label: "Italian" },
  { code: "tr", label: "Turkish" },
  { code: "id", label: "Indonesian" },
];

export type StreamSubDubTag = "sub" | "dub" | "dual" | "unknown";

/**
 * Classifies a stream source label into `sub`, `dub`, `dual`, or `unknown`
 * based on explicit tags in its display label.
 */
export function classifyStreamSubDub(src: Pick<StreamSource, "label">): StreamSubDubTag {
  if (/\b(?:dual|multi)[-\s]?audio\b/i.test(src.label)) {
    return "dual";
  }
  if (/\bdub(?:bed)?\b/i.test(src.label)) {
    return "dub";
  }
  if (/\bsub(?:s|bed|titles?)?\b/i.test(src.label)) {
    return "sub";
  }
  return "unknown";
}

/**
 * Stably reorders resolved stream sources according to the active Sub/Dub
 * mode and preferred dub audio language.
 */
export function sortSourcesByAudioPreference(
  sources: StreamSource[],
  audioPreference: AudioPreference,
  preferredAudioLang: string
): StreamSource[] {
  if (sources.length <= 1) {
    return sources;
  }

  const prefLower = preferredAudioLang.trim().toLowerCase();
  const langOpt = LANGUAGE_PREFERENCE_OPTIONS.find((o) => o.code.toLowerCase() === prefLower);
  const preferredLabelLower = (langOpt?.label ?? prefLower).trim().toLowerCase();

  const scoreSource = (src: StreamSource): number => {
    const tag = classifyStreamSubDub(src);
    const langs = extractAudioLanguagesFromSourceLabel(src.label);
    const hasPreferredLang =
      preferredLabelLower.length > 0 &&
      (langs.some((l) => l.toLowerCase() === preferredLabelLower) ||
        src.label.toLowerCase().includes(preferredLabelLower));

    if (audioPreference === "dub") {
      let s = 0;
      if (hasPreferredLang) s += 3;
      if (tag === "dub" || tag === "dual") s += 2;
      if (tag === "sub") s -= 1;
      return s;
    }

    if (tag === "sub" || tag === "dual") return 2;
    if (tag === "dub") return -1;
    return 0;
  };

  return sources
    .map((src, idx) => ({ src, idx, s: scoreSource(src) }))
    .sort((a, b) => b.s - a.s || a.idx - b.idx)
    .map((entry) => entry.src);
}

/**
 * Returns true when an `mpv` audio or subtitle track matches the given ISO code
 * (e.g. `en` matches `eng`, `en-US`, and `English`).
 */
export function trackMatchesLanguageCode(
  track: Pick<MpvTrackInfo, "lang" | "title">,
  code: string
): boolean {
  const cleanCode = code.trim().toLowerCase();
  if (!cleanCode || cleanCode === "off") return false;

  const targetName = (
    LANGUAGE_PREFERENCE_OPTIONS.find((o) => o.code === cleanCode)?.label ??
    AUDIO_CODE_NAMES[cleanCode] ??
    formatLanguageName(cleanCode)
  ).toLowerCase();

  const aliasTokens = new Set<string>([cleanCode, targetName]);
  for (const [k, v] of Object.entries(AUDIO_CODE_NAMES)) {
    if (v.toLowerCase() === targetName) {
      aliasTokens.add(k);
    }
  }

  for (const field of [track.lang, track.title]) {
    const val = field?.trim().toLowerCase();
    if (!val) continue;
    if (aliasTokens.has(val)) return true;
    const formatted = formatLanguageName(val).toLowerCase();
    if (formatted === targetName) return true;
    const words = val.split(/[^a-z0-9]+/).filter(Boolean);
    if (words.some((w) => aliasTokens.has(w))) return true;
  }

  return false;
}
