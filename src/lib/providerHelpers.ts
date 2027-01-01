import type { NativeProviderStatus, ProviderMediaItem } from "./tauriApi";
import type { EndpointHealthResult } from "./features";

export interface AvailabilityBadge {
  label: "Active" | "Waiting for config" | "Needs config" | "Disabled";
  className: string;
}

export function getNativeAvailabilityBadge(
  p: Pick<NativeProviderStatus, "enabled" | "configured">
): AvailabilityBadge {
  if (p.enabled && p.configured) {
    return {
      label: "Active",
      className: "border-emerald-500/35 bg-emerald-500/10 text-emerald-300",
    };
  }
  if (p.enabled && !p.configured) {
    return {
      label: "Waiting for config",
      className: "border-amber-500/35 bg-amber-500/10 text-amber-300",
    };
  }
  if (!p.configured) {
    return {
      label: "Needs config",
      className: "border-amber-500/35 bg-amber-500/10 text-amber-300",
    };
  }
  return {
    label: "Disabled",
    className: "border-[#3f3f46] bg-[#18181b] text-[#a1a1aa]",
  };
}

export function getEndpointBadgeClass(
  result: Pick<EndpointHealthResult, "ok" | "itemCount">
): string {
  if (!result.ok) {
    return "border border-rose-500/30 bg-rose-500/10 text-rose-300";
  }
  if (result.itemCount === 0) {
    return "border border-[#3f3f46] bg-[#18181b] text-[#a1a1aa]";
  }
  return "border border-emerald-500/30 bg-emerald-500/10 text-emerald-300";
}

export function getFailedEndpointErrors(
  results: EndpointHealthResult[] | undefined
): Array<{ endpoint: string; message: string }> {
  if (!results || results.length === 0) return [];
  return results
    .filter((r) => !r.ok)
    .map((r) => ({
      endpoint: r.endpoint,
      message: (r.error ?? "Request failed").trim() || "Request failed",
    }));
}

export function parseProviderYear(value?: number | string | null): number | undefined {
  if (typeof value === "number") return Number.isFinite(value) ? value : undefined;
  if (!value) return undefined;
  const match = /\b(19|20)\d{2}\b/.exec(value);
  return match ? Number(match[0]) : undefined;
}

export function isSeriesMediaItem(item: Pick<ProviderMediaItem, "mediaType">): boolean {
  const lower = item.mediaType.toLowerCase();
  return lower === "tv" || lower === "series";
}

const ANIME_TAG_PATTERN = /\b(anime|donghua|shonen|seinen|isekai|ova)\b/i;

export function isAnimeMediaItem(
  item: Pick<ProviderMediaItem, "mediaType" | "genres" | "section">
): boolean {
  if (item.mediaType.toLowerCase() === "anime") return true;
  if (item.genres?.some((g) => ANIME_TAG_PATTERN.test(g))) {
    return true;
  }
  return item.section ? ANIME_TAG_PATTERN.test(item.section) : false;
}

export function isLiveMediaItem(
  item: Pick<ProviderMediaItem, "mediaType" | "section">
): boolean {
  if (item.mediaType.toLowerCase() === "live") return true;
  const section = item.section?.trim() ?? "";
  if (!section || /\blive[\s-]*action\b/i.test(section)) return false;
  return /\blive\b/i.test(section) || /\biptv\b/i.test(section);
}

export function pruneByActiveIds<T>(
  items: T[],
  getId: (item: T) => string,
  activeIds: Set<string>
): T[] {
  return items.filter((item) => activeIds.has(getId(item)));
}
