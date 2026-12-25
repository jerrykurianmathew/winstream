import type { UpdateCheckResult } from "./features";

export const UPDATE_CHECK_COOLDOWN_MS = 24 * 60 * 60 * 1000;
export const STORAGE_LAST_CHECK_KEY = "winstream:lastUpdateCheckAt";
export const STORAGE_DISMISSED_VERSION_KEY = "winstream:dismissedUpdateVersion";

export function shouldRunAutoUpdateCheck(
  nowMs: number,
  lastCheckRaw: string | null
): boolean {
  if (!Number.isFinite(nowMs)) return false;
  if (!lastCheckRaw) return true;
  const lastCheckMs = Number(lastCheckRaw);
  if (!Number.isFinite(lastCheckMs) || lastCheckMs <= 0) return true;
  return nowMs - lastCheckMs >= UPDATE_CHECK_COOLDOWN_MS;
}

export function shouldShowUpdateBanner(
  result: UpdateCheckResult | null,
  dismissedVersion: string | null
): boolean {
  if (!result || !result.updateAvailable) return false;
  const latest = result.latestVersion?.trim();
  if (!latest) return false;
  return latest !== dismissedVersion?.trim();
}

export function isSafeReleaseUrl(url: string | null | undefined): url is string {
  if (typeof url !== "string") return false;
  return url.trim().startsWith("https://github.com/");
}
