import { describe, expect, it } from "vitest";
import {
  PHISHER_CS3_REPO_URL,
  hasNativeCloudStreamHost,
  isCloudStreamExtension,
  isCloudStreamExtensionId,
  looksLikeCloudStreamRepoUrl,
} from "../cloudstreamAndroid";

describe("cloudstreamAndroid helpers", () => {
  it("detects cs3 extension ids and kinds", () => {
    expect(isCloudStreamExtensionId("cs3:MovieBoxProvider")).toBe(true);
    expect(isCloudStreamExtensionId("nuvio:moviebox")).toBe(false);
    expect(isCloudStreamExtension({ kind: "cloudstream" })).toBe(true);
    expect(isCloudStreamExtension({ id: "cs3:HDhub4u" })).toBe(true);
    expect(isCloudStreamExtension({ id: "ext1", kind: "mangayomi" })).toBe(false);
  });

  it("recognizes CloudStream repo URLs", () => {
    expect(looksLikeCloudStreamRepoUrl(PHISHER_CS3_REPO_URL)).toBe(true);
    expect(
      looksLikeCloudStreamRepoUrl("https://raw.githubusercontent.com/user/repo/main/builds/repo.json")
    ).toBe(true);
    expect(
      looksLikeCloudStreamRepoUrl("https://raw.githubusercontent.com/user/repo/main/anime_index.json")
    ).toBe(false);
  });

  it("reports unavailable outside Android WebView", () => {
    expect(hasNativeCloudStreamHost()).toBe(false);
  });
});
