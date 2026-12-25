import { describe, expect, it } from "vitest";
import { QUICK_ACTIONS, filterQuickActions } from "../commandActions";

describe("commandActions", () => {
  it("returns all quick actions for empty or whitespace query", () => {
    expect(filterQuickActions("")).toHaveLength(QUICK_ACTIONS.length);
    expect(filterQuickActions("   ")).toHaveLength(QUICK_ACTIONS.length);
  });

  it("filters quick actions by label, subtitle, and keywords", () => {
    expect(filterQuickActions("plugins").map((a) => a.id)).toContain("nav-plugins");
    expect(filterQuickActions("add source").map((a) => a.id)).toContain("action-add-repo");
    expect(filterQuickActions("sidebar").map((a) => a.id)).toContain("action-toggle-sidebar");
    expect(filterQuickActions("zzz-no-such-action")).toEqual([]);
  });
});
