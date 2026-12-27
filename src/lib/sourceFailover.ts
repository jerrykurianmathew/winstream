import type { StreamSource } from "../types/media";

export const MAX_AUTO_FAILOVER_ATTEMPTS = 4;

export function extractSourceHost(url: string): string | null {
  try {
    const parsed = new URL(url);
    return parsed.hostname ? parsed.hostname.toLowerCase() : null;
  } catch {
    return null;
  }
}

export function getMediaItemFailoverScopeKey(req: {
  pluginId: string;
  itemId: string;
  episodeKey?: string;
}): string {
  return `${req.pluginId}::${req.itemId}::${req.episodeKey ?? ""}`;
}

export function pickNextFallbackSource(
  sources: readonly StreamSource[],
  currentUrl: string,
  failedUrls: ReadonlySet<string>
): StreamSource | null {
  const excludedUrls = new Set(failedUrls);
  excludedUrls.add(currentUrl);

  const failedHosts = new Set<string>();
  for (const url of excludedUrls) {
    const host = extractSourceHost(url);
    if (host) {
      failedHosts.add(host);
    }
  }

  const candidates = sources.filter((src) => !excludedUrls.has(src.url));
  if (candidates.length === 0) {
    return null;
  }

  const distinctHostCandidate = candidates.find((src) => {
    const host = extractSourceHost(src.url);
    return host !== null && !failedHosts.has(host);
  });

  return distinctHostCandidate ?? candidates[0] ?? null;
}

export function formatShortSourceLabel(src: StreamSource): string {
  const cleaned = src.label.replace(/\s+/g, " ").trim();
  const base = cleaned || src.quality;
  if (base.length <= 42) {
    return base;
  }
  return `${base.slice(0, 41).trimEnd()}…`;
}
