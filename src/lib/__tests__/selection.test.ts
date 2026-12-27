import { describe, expect, it } from "vitest";
import {
  areAllVisibleSelected,
  areSomeVisibleSelected,
  pruneSelection,
  toggleRangeSelection,
  toggleSelectAllVisible,
  toggleSelection,
} from "../selection";

describe("selection helpers", () => {
  it("toggles individual items cleanly", () => {
    const s1 = toggleSelection(new Set(), "a");
    expect([...s1]).toEqual(["a"]);
    const s2 = toggleSelection(s1, "b");
    expect([...s2]).toEqual(["a", "b"]);
    const s3 = toggleSelection(s2, "a");
    expect([...s3]).toEqual(["b"]);
  });

  it("supports shift-range selection and deselection", () => {
    const order = ["a", "b", "c", "d", "e"];
    const s1 = toggleRangeSelection(new Set(["a"]), order, "a", "d");
    expect([...s1].sort()).toEqual(["a", "b", "c", "d"]);

    // Reverse range deselect when target is already selected
    const s2 = toggleRangeSelection(s1, order, "d", "b");
    expect([...s2].sort()).toEqual(["a"]);

    // Falls back to single toggle when anchor missing
    const s3 = toggleRangeSelection(new Set(), order, "missing", "c");
    expect([...s3]).toEqual(["c"]);
  });

  it("selects and deselects only visible filtered items", () => {
    const initial = new Set(["hidden", "a"]);
    const visible = ["a", "b"];
    expect(areAllVisibleSelected(initial, visible)).toBe(false);
    expect(areSomeVisibleSelected(initial, visible)).toBe(true);

    const afterSelectAll = toggleSelectAllVisible(initial, visible);
    expect([...afterSelectAll].sort()).toEqual(["a", "b", "hidden"]);
    expect(areAllVisibleSelected(afterSelectAll, visible)).toBe(true);
    expect(areSomeVisibleSelected(afterSelectAll, visible)).toBe(false);

    const afterDeselectAll = toggleSelectAllVisible(afterSelectAll, visible);
    expect([...afterDeselectAll]).toEqual(["hidden"]);
    expect(areAllVisibleSelected(afterDeselectAll, visible)).toBe(false);
    expect(areSomeVisibleSelected(afterDeselectAll, visible)).toBe(false);

    // Empty visible list is never all/some selected
    expect(areAllVisibleSelected(initial, [])).toBe(false);
    expect(areSomeVisibleSelected(initial, [])).toBe(false);
  });

  it("prunes stale ids no longer in the list", () => {
    const pruned = pruneSelection(new Set(["a", "b", "c"]), ["b", "d"]);
    expect([...pruned]).toEqual(["b"]);
  });
});
