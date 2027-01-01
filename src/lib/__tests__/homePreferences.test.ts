import { beforeEach, describe, expect, it } from "vitest";
import {
  addRecentSearchQuery,
  clearRecentSearchQueries,
  getExtensionUpdateCount,
  getPinnedHomeExtIds,
  getRecentSearchQueries,
  removeRecentSearchQuery,
  setExtensionUpdateCount,
  togglePinnedHomeExtId,
} from "../homePreferences";

describe("homePreferences helpers", () => {
  beforeEach(() => {
    const store = new Map<string, string>();
    Object.defineProperty(globalThis, "window", {
      value: {
        localStorage: {
          getItem: (k: string) => store.get(k) ?? null,
          setItem: (k: string, v: string) => {
            store.set(k, v);
          },
          removeItem: (k: string) => {
            store.delete(k);
          },
        },
        dispatchEvent: () => true,
      },
      configurable: true,
      writable: true,
    });
  });

  it("toggles pinned Home extension IDs in MRU order", () => {
    expect(getPinnedHomeExtIds()).toEqual([]);
    expect(togglePinnedHomeExtId("cs3:MovieBoxProvider")).toBe(true);
    expect(togglePinnedHomeExtId("cs3:UHDMoviesProvider")).toBe(true);
    expect(getPinnedHomeExtIds()).toEqual([
      "cs3:UHDMoviesProvider",
      "cs3:MovieBoxProvider",
    ]);
    expect(togglePinnedHomeExtId("cs3:MovieBoxProvider")).toBe(false);
    expect(getPinnedHomeExtIds()).toEqual(["cs3:UHDMoviesProvider"]);
  });

  it("manages recent search queries with case-insensitive deduplication and cap", () => {
    expect(getRecentSearchQueries()).toEqual([]);
    addRecentSearchQuery("a"); // ignored (< 2 chars)
    expect(getRecentSearchQueries()).toEqual([]);

    addRecentSearchQuery("Breaking Bad");
    addRecentSearchQuery("Dark");
    addRecentSearchQuery("breaking bad");
    expect(getRecentSearchQueries()).toEqual(["breaking bad", "Dark"]);

    removeRecentSearchQuery("DARK");
    expect(getRecentSearchQueries()).toEqual(["breaking bad"]);

    clearRecentSearchQueries();
    expect(getRecentSearchQueries()).toEqual([]);
  });

  it("persists and clamps extension update count", () => {
    expect(getExtensionUpdateCount()).toBe(0);
    setExtensionUpdateCount(7);
    expect(getExtensionUpdateCount()).toBe(7);
    setExtensionUpdateCount(-4);
    expect(getExtensionUpdateCount()).toBe(0);
  });
});
