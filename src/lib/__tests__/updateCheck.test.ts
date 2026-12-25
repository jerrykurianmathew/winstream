import { describe, expect, it } from "vitest";
import {
  UPDATE_CHECK_COOLDOWN_MS,
  isSafeReleaseUrl,
  shouldRunAutoUpdateCheck,
  shouldShowUpdateBanner,
} from "../updateCheck";
import type { UpdateCheckResult } from "../features";

const baseResult: UpdateCheckResult = {
  currentVersion: "0.3.1",
  latestVersion: "v0.3.2",
  updateAvailable: true,
  releaseUrl: "https://github.com/jerrykurianmathew/winstream/releases/tag/v0.3.2",
  releaseNotes: "Bug fixes",
  publishedAt: "2026-12-25T12:00:00Z",
  error: null,
};

describe("updateCheck helpers", () => {
  it("respects cooldown and malformed timestamps in shouldRunAutoUpdateCheck", () => {
    const now = 1_700_000_000_000;
    expect(shouldRunAutoUpdateCheck(now, null)).toBe(true);
    expect(shouldRunAutoUpdateCheck(now, "not-a-number")).toBe(true);
    expect(shouldRunAutoUpdateCheck(now, "0")).toBe(true);
    expect(shouldRunAutoUpdateCheck(now, String(now - UPDATE_CHECK_COOLDOWN_MS + 1000))).toBe(
      false
    );
    expect(shouldRunAutoUpdateCheck(now, String(now - UPDATE_CHECK_COOLDOWN_MS))).toBe(true);
  });

  it("shows banner only for undismissed available updates", () => {
    expect(shouldShowUpdateBanner(null, null)).toBe(false);
    expect(shouldShowUpdateBanner({ ...baseResult, updateAvailable: false }, null)).toBe(false);
    expect(shouldShowUpdateBanner({ ...baseResult, latestVersion: "   " }, null)).toBe(false);
    expect(shouldShowUpdateBanner(baseResult, null)).toBe(true);
    expect(shouldShowUpdateBanner(baseResult, "v0.3.2")).toBe(false);
    expect(shouldShowUpdateBanner({ ...baseResult, latestVersion: "v0.3.3" }, "v0.3.2")).toBe(
      true
    );
  });

  it("accepts only GitHub HTTPS release URLs", () => {
    expect(isSafeReleaseUrl(baseResult.releaseUrl)).toBe(true);
    expect(isSafeReleaseUrl("http://github.com/jerrykurianmathew/winstream/releases")).toBe(false);
    expect(isSafeReleaseUrl("https://evil.example.com/release")).toBe(false);
    expect(isSafeReleaseUrl(null)).toBe(false);
  });
});
