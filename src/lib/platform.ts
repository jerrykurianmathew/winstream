export type SpatialDirection = "up" | "down" | "left" | "right";

export function isAndroidPlatform(): boolean {
  if (typeof navigator === "undefined") return false;
  return /android/i.test(navigator.userAgent);
}

export function isIosPlatform(): boolean {
  if (typeof navigator === "undefined") return false;
  const ua = navigator.userAgent;
  if (/iphone|ipad|ipod/i.test(ua)) return true;
  return /macintosh/i.test(ua) && navigator.maxTouchPoints > 1;
}

export function isMacPlatform(): boolean {
  if (typeof navigator === "undefined") return false;
  return /macintosh|mac os x/i.test(navigator.userAgent) && !isIosPlatform();
}

export function isWindowsPlatform(): boolean {
  if (typeof navigator === "undefined") return false;
  return /windows/i.test(navigator.userAgent);
}

export function isMobilePlatform(): boolean {
  return isAndroidPlatform() || isIosPlatform();
}

export function isAndroidTvPlatform(): boolean {
  if (typeof navigator === "undefined") return false;
  const ua = navigator.userAgent;
  if (/android tv|googletv|firetv|aft[a-z0-9]|shield|smarttv|bravia|mibox/i.test(ua)) {
    return true;
  }
  return /android/i.test(ua) && !/mobile/i.test(ua) && typeof window !== "undefined" && window.innerWidth >= 960;
}

const FOCUSABLE_SELECTOR = [
  "button:not(:disabled)",
  "[role='button']:not([aria-disabled='true'])",
  "a[href]",
  "input:not(:disabled)",
  "select:not(:disabled)",
  "[tabindex='0']",
].join(", ");

function isVisibleFocusable(el: HTMLElement): boolean {
  if (el.offsetParent === null) {
    const pos = window.getComputedStyle(el).position;
    if (pos !== "fixed" && pos !== "sticky") return false;
  }
  const rect = el.getBoundingClientRect();
  return rect.width > 0 && rect.height > 0;
}

/**
 * Geometric 2D spatial focus movement for Android TV D-Pad remotes.
 * Selects the nearest aligned visible focusable element in `direction`,
 * calls `focus()`, and scrolls it smoothly into view.
 */
export function moveSpatialFocus(direction: SpatialDirection): boolean {
  if (typeof document === "undefined") return false;
  const all = Array.from(document.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR)).filter(
    isVisibleFocusable
  );
  if (all.length === 0) return false;

  const active = document.activeElement as HTMLElement | null;
  if (!active || !all.includes(active)) {
    all[0]?.focus();
    all[0]?.scrollIntoView({ block: "nearest", inline: "nearest", behavior: "smooth" });
    return true;
  }

  const origin = active.getBoundingClientRect();
  const ox = origin.left + origin.width / 2;
  const oy = origin.top + origin.height / 2;

  let bestEl: HTMLElement | null = null;
  let bestScore = Number.POSITIVE_INFINITY;

  for (const el of all) {
    if (el === active) continue;
    const rect = el.getBoundingClientRect();
    const cx = rect.left + rect.width / 2;
    const cy = rect.top + rect.height / 2;
    const dx = cx - ox;
    const dy = cy - oy;

    let primary: number;
    let secondary: number;
    if (direction === "right") {
      if (dx <= 6) continue;
      primary = dx;
      secondary = Math.abs(dy);
    } else if (direction === "left") {
      if (dx >= -6) continue;
      primary = -dx;
      secondary = Math.abs(dy);
    } else if (direction === "down") {
      if (dy <= 6) continue;
      primary = dy;
      secondary = Math.abs(dx);
    } else {
      if (dy >= -6) continue;
      primary = -dy;
      secondary = Math.abs(dx);
    }

    // Strongly favor elements aligned along the travel axis
    const score = primary + secondary * 2.2;
    if (score < bestScore) {
      bestScore = score;
      bestEl = el;
    }
  }

  if (!bestEl) return false;
  bestEl.focus();
  bestEl.scrollIntoView({ block: "nearest", inline: "nearest", behavior: "smooth" });
  return true;
}
