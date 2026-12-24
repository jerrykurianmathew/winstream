import { describe, expect, it } from "vitest";
import {
  getActivePlaylistItems,
  getPendingChangesForSync,
  mergePlaylistChanges,
  softDeletePlaylistItem,
  upsertPlaylistItem,
  type SyncPlaylistItem,
} from "../playlistSync";

describe("playlistSync helpers", () => {
  const baseInput = {
    profile_id: "profile-1",
    playlist_name: "Favorites",
    provider_id: "ext:123",
    media_id: "show-1",
    title: "Test Show",
    poster_url: "https://img.example/1.jpg",
    media_type: "anime",
  };

  it("upserts, soft-deletes, and filters active items", () => {
    const first = upsertPlaylistItem([], baseInput, 1000);
    expect(first.items).toHaveLength(1);
    expect(first.item.deleted_at).toBeNull();

    const second = upsertPlaylistItem(first.items, { ...baseInput, title: "Updated" }, 2000);
    expect(second.items).toHaveLength(1);
    expect(second.item.id).toBe(first.item.id);
    expect(second.item.title).toBe("Updated");

    const del = softDeletePlaylistItem(second.items, first.item.id, 3000);
    expect(del.updated?.deleted_at).toBe(3000);
    expect(getActivePlaylistItems(del.items, "profile-1")).toHaveLength(0);
  });

  it("merges remote changes using last-write-wins", () => {
    const local: SyncPlaylistItem[] = [
      { ...baseInput, id: "a", updated_at: 2000, deleted_at: null },
      { ...baseInput, id: "b", media_id: "show-2", updated_at: 1000, deleted_at: null },
    ];
    const remote: SyncPlaylistItem[] = [
      { ...baseInput, id: "a", title: "Older Remote", updated_at: 1500, deleted_at: null },
      { ...baseInput, id: "b", media_id: "show-2", title: "Newer Remote", updated_at: 2500, deleted_at: null },
      { ...baseInput, id: "c", media_id: "show-3", title: "Brand New", updated_at: 3000, deleted_at: null },
    ];
    const merged = mergePlaylistChanges(local, remote);
    expect(merged.find((i) => i.id === "a")?.title).toBe("Test Show");
    expect(merged.find((i) => i.id === "b")?.title).toBe("Newer Remote");
    expect(merged.find((i) => i.id === "c")?.title).toBe("Brand New");
  });

  it("selects pending items using lastSyncedAt or dirtyIds", () => {
    const items: SyncPlaylistItem[] = [
      { ...baseInput, id: "old-clean", updated_at: 100, deleted_at: null },
      { ...baseInput, id: "old-dirty", updated_at: 100, deleted_at: null },
      { ...baseInput, id: "new-clean", updated_at: 500, deleted_at: null },
    ];
    const pending = getPendingChangesForSync(items, "profile-1", 200, new Set(["old-dirty"]));
    expect(pending.map((i) => i.id).sort()).toEqual(["new-clean", "old-dirty"]);
  });
});
