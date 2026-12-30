const TRAILING_TAG_PATTERN =
  /\s*(?:\[(?:[^[\]]*(?:hindi|malayalam|tamil|telugu|kannada|bengali|english|dual\s*audio|multi\s*audio|dub|dubbed|sub|subbed|hd|uhd|4k|1080p|720p|480p|cam|ts|web-?dl|webrip|bluray|brrip|hevc|x264|x265|19\d{2}|20\d{2})[^[\]]*)\]|\((?:19\d{2}|20\d{2}|[^()]*(?:hindi|malayalam|tamil|telugu|dual\s*audio|dub|dubbed|sub|subbed|4k|1080p|720p|480p)[^()]*)\))\s*$/i;

export function cleanSearchTitle(title: string): string {
  const original = title.trim();
  if (!original) return "";
  let cleaned = original;
  for (let i = 0; i < 4; i += 1) {
    const next = cleaned.replace(TRAILING_TAG_PATTERN, "").trim();
    if (next === cleaned) break;
    cleaned = next;
  }
  return cleaned || original;
}

export function normalizeDedupTitleKey(
  title: string,
  year?: number | string | null,
  isSeries?: boolean
): string {
  const base = cleanSearchTitle(title)
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "");
  const typeTag = isSeries ? "tv" : "mv";
  const yearMatch =
    typeof year === "number" && Number.isFinite(year)
      ? String(year)
      : typeof year === "string"
        ? /\b(19|20)\d{2}\b/.exec(year)?.[0] ?? ""
        : "";
  return yearMatch ? `${base}|${typeTag}|${yearMatch}` : `${base}|${typeTag}`;
}

const NSFW_TAG_PATTERN =
  /\b(adult|hentai|erotica|erotic|ecchi|18\+|nsfw|jav|porn|porno|xxx|adult\s*animation|uncensored\s*hentai)\b/i;

const NSFW_TITLE_PATTERN =
  /\b(hentai|jav|18\+|xxx|uncensored\s*hentai|nsfw|erotica)\b/i;

export interface NsfwCheckableItem {
  title?: string | null;
  genres?: string[] | null;
  section?: string | null;
  description?: string | null;
}

export function isNsfwContent(item: NsfwCheckableItem): boolean {
  if (item.genres?.some((g) => NSFW_TAG_PATTERN.test(g))) {
    return true;
  }
  if (item.section && NSFW_TAG_PATTERN.test(item.section)) {
    return true;
  }
  if (item.title && NSFW_TITLE_PATTERN.test(item.title)) {
    return true;
  }
  return false;
}

export function computeUpNextEpisode(episodeKey?: string | null): string | null {
  if (!episodeKey) return null;
  const trimmed = episodeKey.trim();
  if (!trimmed) return null;

  const seMatch = /^S(\d{1,3})\s*E(\d{1,4})$/i.exec(trimmed);
  if (seMatch) {
    const season = Number(seMatch[1]);
    const episode = Number(seMatch[2]);
    if (Number.isFinite(season) && Number.isFinite(episode)) {
      const nextEp = episode + 1;
      const sePad = String(season).padStart(2, "0");
      const epPad = String(nextEp).padStart(2, "0");
      return `S${sePad}E${epPad}`;
    }
    return null;
  }

  const colonMatch = /^(\d{1,3}):(\d{1,4})$/.exec(trimmed);
  if (colonMatch) {
    const season = Number(colonMatch[1]);
    const episode = Number(colonMatch[2]);
    if (Number.isFinite(season) && Number.isFinite(episode)) {
      const nextEp = episode + 1;
      const sePad = String(season).padStart(2, "0");
      const epPad = String(nextEp).padStart(2, "0");
      return `S${sePad}E${epPad}`;
    }
    return null;
  }

  const epMatch = /^(?:ep|episode|e)\s*[-.:]?\s*(\d{1,4})$/i.exec(trimmed);
  if (epMatch) {
    const episode = Number(epMatch[1]);
    if (Number.isFinite(episode)) {
      return `Ep ${episode + 1}`;
    }
    return null;
  }

  return null;
}
