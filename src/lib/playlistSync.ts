import { invoke } from "@tauri-apps/api/core";

export const SESSION_EXPIRED_PREFIX = "SESSION_EXPIRED: ";

export interface SyncSession {
  user_id: number;
  email: string;
  token?: string;
  active_profile_id: string | null;
  last_synced_at: number;
  last_progress_synced_at?: number;
}

export interface SyncProfile {
  id: string;
  name: string;
  avatar_color: string;
  updated_at: number;
  deleted_at: number | null;
}

export interface SyncPlaylistItem {
  id: string;
  profile_id: string;
  playlist_name: string;
  provider_id: string;
  media_id: string;
  title: string;
  poster_url: string | null;
  media_type: string;
  updated_at: number;
  deleted_at: number | null;
}

export interface SyncResponse {
  server_time: number;
  changes: SyncPlaylistItem[];
}

export interface ProgressSyncSummary {
  supported: boolean;
  pushed: number;
  pulled: number;
  server_time: number;
}

export type SyncStatus = "idle" | "syncing" | "synced" | "offline" | "expired";

export interface UpsertPlaylistInput {
  profile_id: string;
  playlist_name: string;
  provider_id: string;
  media_id: string;
  title: string;
  poster_url: string | null;
  media_type: string;
}

const LEGACY_SYNCED_PLAYLISTS_KEY = "winstream.synced_playlists.v1";
const LEGACY_SYNC_PROFILES_KEY = "winstream.sync_profiles.v1";
const DIRTY_IDS_KEY = "winstream.sync_dirty_ids.v1";

export function loadDirtyPlaylistIds(): Set<string> {
  try {
    const raw = window.localStorage.getItem(DIRTY_IDS_KEY);
    if (!raw) return new Set();
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return new Set();
    return new Set(parsed.filter((v): v is string => typeof v === "string"));
  } catch {
    return new Set();
  }
}

export function saveDirtyPlaylistIds(ids: ReadonlySet<string>): void {
  try {
    if (ids.size === 0) {
      window.localStorage.removeItem(DIRTY_IDS_KEY);
    } else {
      window.localStorage.setItem(DIRTY_IDS_KEY, JSON.stringify(Array.from(ids)));
    }
  } catch {
    // Ignore storage quota errors
  }
}

export function isSessionExpiredError(err: unknown): boolean {
  const msg = err instanceof Error ? err.message : String(err);
  return msg.startsWith(SESSION_EXPIRED_PREFIX);
}

export function stripSessionExpiredPrefix(err: unknown): string {
  const msg = err instanceof Error ? err.message : String(err);
  return msg.startsWith(SESSION_EXPIRED_PREFIX)
    ? msg.slice(SESSION_EXPIRED_PREFIX.length)
    : msg;
}

export function generateUuidV4(): string {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
    return crypto.randomUUID();
  }
  return "xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx".replace(/[xy]/g, (c) => {
    const r = (Math.random() * 16) | 0;
    const v = c === "x" ? r : (r & 0x3) | 0x8;
    return v.toString(16);
  });
}

export function readAndClearLegacyLocalStoragePlaylists(): SyncPlaylistItem[] {
  try {
    const raw = window.localStorage.getItem(LEGACY_SYNCED_PLAYLISTS_KEY);
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    window.localStorage.removeItem(LEGACY_SYNCED_PLAYLISTS_KEY);
    window.localStorage.removeItem(LEGACY_SYNC_PROFILES_KEY);
    if (!Array.isArray(parsed)) return [];
    return parsed.filter(
      (entry): entry is SyncPlaylistItem =>
        typeof entry === "object" &&
        entry !== null &&
        typeof (entry as Record<string, unknown>).id === "string" &&
        typeof (entry as Record<string, unknown>).profile_id === "string" &&
        typeof (entry as Record<string, unknown>).playlist_name === "string" &&
        typeof (entry as Record<string, unknown>).provider_id === "string" &&
        typeof (entry as Record<string, unknown>).media_id === "string" &&
        typeof (entry as Record<string, unknown>).title === "string" &&
        typeof (entry as Record<string, unknown>).media_type === "string" &&
        typeof (entry as Record<string, unknown>).updated_at === "number"
    );
  } catch {
    return [];
  }
}

export function getActivePlaylistItems(
  items: SyncPlaylistItem[],
  profileId: string | null | undefined
): SyncPlaylistItem[] {
  if (!profileId) return [];
  return items
    .filter((item) => item.profile_id === profileId && item.deleted_at === null)
    .sort((a, b) => b.updated_at - a.updated_at);
}

export function getPendingChangesForSync(
  items: SyncPlaylistItem[],
  profileId: string,
  lastSyncedAt: number,
  dirtyIds?: ReadonlySet<string>
): SyncPlaylistItem[] {
  return items.filter(
    (item) =>
      item.profile_id === profileId &&
      (lastSyncedAt === 0 ||
        item.updated_at > lastSyncedAt ||
        (dirtyIds?.has(item.id) ?? false))
  );
}

export function mergePlaylistChanges(
  localItems: SyncPlaylistItem[],
  remoteChanges: SyncPlaylistItem[]
): SyncPlaylistItem[] {
  if (remoteChanges.length === 0) return localItems;
  const byId = new Map<string, SyncPlaylistItem>();
  for (const item of localItems) {
    byId.set(item.id, item);
  }
  for (const remote of remoteChanges) {
    const existing = byId.get(remote.id);
    if (!existing || remote.updated_at >= existing.updated_at) {
      byId.set(remote.id, remote);
    }
  }
  return Array.from(byId.values());
}

export function softDeletePlaylistItem(
  items: SyncPlaylistItem[],
  itemId: string,
  nowMs = Date.now()
): { items: SyncPlaylistItem[]; updated: SyncPlaylistItem | null } {
  let updated: SyncPlaylistItem | null = null;
  const next = items.map((item) => {
    if (item.id !== itemId) return item;
    updated = {
      ...item,
      deleted_at: nowMs,
      updated_at: nowMs,
    };
    return updated;
  });
  return { items: updated ? next : items, updated };
}

export function upsertPlaylistItem(
  items: SyncPlaylistItem[],
  input: UpsertPlaylistInput,
  nowMs = Date.now()
): { items: SyncPlaylistItem[]; item: SyncPlaylistItem } {
  const existing = items.find(
    (entry) =>
      entry.profile_id === input.profile_id &&
      entry.playlist_name === input.playlist_name &&
      entry.provider_id === input.provider_id &&
      entry.media_id === input.media_id
  );

  if (existing) {
    const updated: SyncPlaylistItem = {
      ...existing,
      title: input.title,
      poster_url: input.poster_url,
      media_type: input.media_type,
      updated_at: nowMs,
      deleted_at: null,
    };
    return {
      items: items.map((entry) => (entry.id === existing.id ? updated : entry)),
      item: updated,
    };
  }

  const created: SyncPlaylistItem = {
    id: generateUuidV4(),
    profile_id: input.profile_id,
    playlist_name: input.playlist_name,
    provider_id: input.provider_id,
    media_id: input.media_id,
    title: input.title,
    poster_url: input.poster_url,
    media_type: input.media_type,
    updated_at: nowMs,
    deleted_at: null,
  };
  return {
    items: [created, ...items],
    item: created,
  };
}

export function syncGetSession(): Promise<SyncSession | null> {
  return invoke<SyncSession | null>("sync_get_session");
}

export function syncLogout(): Promise<void> {
  return invoke<void>("sync_logout");
}

export function syncAuth(
  mode: "login" | "register",
  email: string,
  password: string,
  deviceName: string
): Promise<SyncSession> {
  return invoke<SyncSession>("sync_auth", {
    mode,
    email,
    password,
    deviceName,
  });
}

export function syncGetProfiles(): Promise<SyncProfile[]> {
  return invoke<SyncProfile[]>("sync_get_profiles");
}

export function syncUpsertProfile(profile: SyncProfile): Promise<number> {
  return invoke<number>("sync_upsert_profile", { profile });
}

export function syncPlaylists(
  profileId: string,
  localChanges: SyncPlaylistItem[]
): Promise<SyncResponse> {
  return invoke<SyncResponse>("sync_playlists", {
    profileId,
    localChanges,
  });
}

export function syncProgress(profileId: string): Promise<ProgressSyncSummary> {
  return invoke<ProgressSyncSummary>("sync_progress", {
    profileId,
  });
}

export function dbListSyncedPlaylists(): Promise<SyncPlaylistItem[]> {
  return invoke<SyncPlaylistItem[]>("db_list_synced_playlists");
}

export function dbUpsertSyncedPlaylists(items: SyncPlaylistItem[]): Promise<void> {
  return invoke<void>("db_upsert_synced_playlists", { items });
}

export function dbListSyncProfiles(): Promise<SyncProfile[]> {
  return invoke<SyncProfile[]>("db_list_sync_profiles");
}

export function dbReplaceSyncProfiles(profiles: SyncProfile[]): Promise<void> {
  return invoke<void>("db_replace_sync_profiles", { profiles });
}
