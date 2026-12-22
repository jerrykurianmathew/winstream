import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { isAndroidPlatform } from "../lib/platform";
import {
  dbListSyncProfiles,
  dbListSyncedPlaylists,
  dbReplaceSyncProfiles,
  dbUpsertSyncedPlaylists,
  generateUuidV4,
  getActivePlaylistItems,
  getPendingChangesForSync,
  isSessionExpiredError,
  mergePlaylistChanges,
  readAndClearLegacyLocalStoragePlaylists,
  softDeletePlaylistItem,
  syncAuth,
  syncGetProfiles,
  syncGetSession,
  syncLogout,
  syncPlaylists,
  syncUpsertProfile,
  upsertPlaylistItem,
  type SyncPlaylistItem,
  type SyncProfile,
  type SyncSession,
  type SyncStatus,
  type UpsertPlaylistInput,
} from "../lib/playlistSync";
import { useAppStore } from "./useAppStore";

interface SyncStoreValue {
  syncModalOpen: boolean;
  setSyncModalOpen: (open: boolean) => void;
  syncSession: SyncSession | null;
  syncProfiles: SyncProfile[];
  activeSyncProfile: SyncProfile | null;
  syncStatus: SyncStatus;
  syncedPlaylistItems: SyncPlaylistItem[];
  activeProfilePlaylists: SyncPlaylistItem[];
  authenticateSync: (mode: "login" | "register", email: string, password: string) => Promise<void>;
  logoutSync: () => Promise<void>;
  createSyncProfile: (name: string, avatarColor: string) => Promise<SyncProfile>;
  switchSyncProfile: (profileId: string) => Promise<void>;
  syncActiveProfile: (profileIdOverride?: string) => Promise<boolean>;
  upsertSyncedPlaylistItem: (input: Omit<UpsertPlaylistInput, "profile_id">) => void;
  softDeleteSyncedPlaylistItem: (itemId: string) => void;
  mirrorFavoriteToggle: (params: {
    pluginId: string;
    itemId: string;
    nowFav: boolean;
    title?: string;
    posterUrl?: string | null;
    mediaType?: string;
  }) => void;
}

const SyncStoreContext = createContext<SyncStoreValue | null>(null);

export function SyncStoreProvider({ children }: { children: ReactNode }) {
  const { pushToast } = useAppStore();

  const [syncModalOpen, setSyncModalOpen] = useState(false);
  const [syncSession, setSyncSession] = useState<SyncSession | null>(null);
  const [syncProfiles, setSyncProfiles] = useState<SyncProfile[]>([]);
  const [syncStatus, setSyncStatus] = useState<SyncStatus>("idle");
  const [syncedPlaylistItems, setSyncedPlaylistItems] = useState<SyncPlaylistItem[]>([]);

  const syncSessionRef = useRef<SyncSession | null>(null);
  const syncedPlaylistItemsRef = useRef<SyncPlaylistItem[]>([]);
  const syncDebounceRef = useRef<number | null>(null);
  const syncInFlightRef = useRef(false);
  syncSessionRef.current = syncSession;
  syncedPlaylistItemsRef.current = syncedPlaylistItems;

  const handleSessionExpired = useCallback(() => {
    setSyncStatus("expired");
    pushToast("error", "Session expired", "Please sign in again to resume syncing.");
  }, [pushToast]);

  const syncActiveProfile = useCallback(
    async (profileIdOverride?: string) => {
      const session = syncSessionRef.current;
      if (!session) {
        setSyncStatus("idle");
        return false;
      }
      const targetProfileId = profileIdOverride ?? session.active_profile_id;
      if (!targetProfileId) {
        setSyncStatus("idle");
        return false;
      }
      if (syncInFlightRef.current) {
        return false;
      }
      syncInFlightRef.current = true;
      setSyncStatus("syncing");
      try {
        const switching =
          profileIdOverride !== undefined &&
          profileIdOverride !== session.active_profile_id;
        const effectiveLastSyncedAt = switching ? 0 : session.last_synced_at;
        const localChanges = getPendingChangesForSync(
          syncedPlaylistItemsRef.current,
          targetProfileId,
          effectiveLastSyncedAt
        );
        const response = await syncPlaylists(targetProfileId, localChanges);
        const merged = mergePlaylistChanges(
          syncedPlaylistItemsRef.current,
          response.changes
        );
        syncedPlaylistItemsRef.current = merged;
        setSyncedPlaylistItems(merged);
        if (response.changes.length > 0) {
          void dbUpsertSyncedPlaylists(response.changes).catch(() => {});
        }

        const updatedSession: SyncSession = {
          ...session,
          active_profile_id: targetProfileId,
          last_synced_at: response.server_time,
        };
        syncSessionRef.current = updatedSession;
        setSyncSession(updatedSession);
        setSyncStatus("synced");
        return true;
      } catch (err) {
        if (isSessionExpiredError(err)) {
          handleSessionExpired();
        } else {
          setSyncStatus("offline");
        }
        return false;
      } finally {
        syncInFlightRef.current = false;
      }
    },
    [handleSessionExpired]
  );

  const scheduleDebouncedSync = useCallback(() => {
    if (syncDebounceRef.current !== null) {
      window.clearTimeout(syncDebounceRef.current);
    }
    syncDebounceRef.current = window.setTimeout(() => {
      syncDebounceRef.current = null;
      void syncActiveProfile();
    }, 2500);
  }, [syncActiveProfile]);

  useEffect(() => {
    return () => {
      if (syncDebounceRef.current !== null) {
        window.clearTimeout(syncDebounceRef.current);
      }
    };
  }, []);

  // Hydrate SQLite playlists/profiles + migrate any legacy localStorage rows + auto-sync
  useEffect(() => {
    let active = true;
    (async () => {
      try {
        const legacyItems = readAndClearLegacyLocalStoragePlaylists();
        if (legacyItems.length > 0) {
          await dbUpsertSyncedPlaylists(legacyItems).catch(() => {});
        }
        const [localItems, cachedProfiles] = await Promise.all([
          dbListSyncedPlaylists().catch(() => [] as SyncPlaylistItem[]),
          dbListSyncProfiles().catch(() => [] as SyncProfile[]),
        ]);
        if (!active) return;
        const mergedLocal = mergePlaylistChanges(localItems, legacyItems);
        syncedPlaylistItemsRef.current = mergedLocal;
        setSyncedPlaylistItems(mergedLocal);
        if (cachedProfiles.length > 0) {
          setSyncProfiles(cachedProfiles.filter((p) => p.deleted_at === null));
        }

        const session = await syncGetSession();
        if (!active || !session) return;
        syncSessionRef.current = session;
        setSyncSession(session);

        try {
          const profiles = await syncGetProfiles();
          if (!active) return;
          const visibleProfiles = profiles.filter((p) => p.deleted_at === null);
          setSyncProfiles(visibleProfiles);
          void dbReplaceSyncProfiles(visibleProfiles).catch(() => {});

          const chosenProfileId =
            session.active_profile_id &&
            visibleProfiles.some((p) => p.id === session.active_profile_id)
              ? session.active_profile_id
              : visibleProfiles[0]?.id ?? null;

          if (chosenProfileId) {
            await syncActiveProfile(
              chosenProfileId !== session.active_profile_id ? chosenProfileId : undefined
            );
          } else {
            setSyncStatus("synced");
          }
        } catch (err) {
          if (!active) return;
          if (isSessionExpiredError(err)) {
            handleSessionExpired();
          } else {
            setSyncStatus("offline");
          }
        }
      } catch {
        // Keep app usable offline if hydration fails
      }
    })();
    return () => {
      active = false;
    };
  }, [handleSessionExpired, syncActiveProfile]);

  const upsertSyncedPlaylistItem = useCallback(
    (input: Omit<UpsertPlaylistInput, "profile_id">) => {
      const profileId = syncSessionRef.current?.active_profile_id;
      if (!profileId) return;
      const result = upsertPlaylistItem(syncedPlaylistItemsRef.current, {
        ...input,
        profile_id: profileId,
      });
      syncedPlaylistItemsRef.current = result.items;
      setSyncedPlaylistItems(result.items);
      void dbUpsertSyncedPlaylists([result.item]).catch(() => {});
      scheduleDebouncedSync();
    },
    [scheduleDebouncedSync]
  );

  const softDeleteSyncedPlaylistItem = useCallback(
    (itemId: string) => {
      const result = softDeletePlaylistItem(syncedPlaylistItemsRef.current, itemId);
      if (!result.updated) return;
      syncedPlaylistItemsRef.current = result.items;
      setSyncedPlaylistItems(result.items);
      void dbUpsertSyncedPlaylists([result.updated]).catch(() => {});
      scheduleDebouncedSync();
    },
    [scheduleDebouncedSync]
  );

  const mirrorFavoriteToggle = useCallback(
    (params: {
      pluginId: string;
      itemId: string;
      nowFav: boolean;
      title?: string;
      posterUrl?: string | null;
      mediaType?: string;
    }) => {
      const activeProfileId = syncSessionRef.current?.active_profile_id;
      if (!activeProfileId) return;
      if (params.nowFav) {
        if (params.title) {
          upsertSyncedPlaylistItem({
            playlist_name: "Favorites",
            provider_id: params.pluginId,
            media_id: params.itemId,
            title: params.title,
            poster_url: params.posterUrl ?? null,
            media_type: params.mediaType ?? "movies",
          });
        }
      } else {
        const existing = syncedPlaylistItemsRef.current.find(
          (entry) =>
            entry.profile_id === activeProfileId &&
            entry.playlist_name === "Favorites" &&
            entry.provider_id === params.pluginId &&
            entry.media_id === params.itemId &&
            entry.deleted_at === null
        );
        if (existing) {
          softDeleteSyncedPlaylistItem(existing.id);
        }
      }
    },
    [softDeleteSyncedPlaylistItem, upsertSyncedPlaylistItem]
  );

  useEffect(() => {
    const onFavToggled = (event: Event) => {
      const detail = (
        event as CustomEvent<{
          pluginId: string;
          itemId: string;
          nowFav: boolean;
          title?: string;
          posterUrl?: string | null;
          mediaType?: string;
        }>
      ).detail;
      if (detail) {
        mirrorFavoriteToggle(detail);
      }
    };
    window.addEventListener("winstream:favorite-toggled", onFavToggled);
    return () => window.removeEventListener("winstream:favorite-toggled", onFavToggled);
  }, [mirrorFavoriteToggle]);

  const authenticateSync = useCallback(
    async (mode: "login" | "register", email: string, password: string) => {
      const deviceName = isAndroidPlatform() ? "WinStream Android" : "WinStream Desktop";
      const session = await syncAuth(mode, email, password, deviceName);
      syncSessionRef.current = session;
      setSyncSession(session);
      try {
        const profiles = await syncGetProfiles();
        const visibleProfiles = profiles.filter((p) => p.deleted_at === null);
        setSyncProfiles(visibleProfiles);
        void dbReplaceSyncProfiles(visibleProfiles).catch(() => {});
        if (visibleProfiles[0]) {
          await syncActiveProfile(visibleProfiles[0].id);
        } else {
          setSyncStatus("synced");
        }
      } catch (err) {
        if (isSessionExpiredError(err)) {
          handleSessionExpired();
        } else {
          setSyncStatus("offline");
        }
      }
      pushToast("success", mode === "register" ? "Account created" : "Signed in to WinStream Sync");
    },
    [handleSessionExpired, pushToast, syncActiveProfile]
  );

  const logoutSync = useCallback(async () => {
    if (syncDebounceRef.current !== null) {
      window.clearTimeout(syncDebounceRef.current);
      syncDebounceRef.current = null;
    }
    await syncLogout();
    syncSessionRef.current = null;
    setSyncSession(null);
    setSyncProfiles([]);
    setSyncStatus("idle");
    pushToast("info", "Signed out of WinStream Sync");
  }, [pushToast]);

  const createSyncProfile = useCallback(
    async (name: string, avatarColor: string) => {
      const cleanName = name.trim();
      if (!cleanName) {
        throw new Error("Profile name is required");
      }
      const profile: SyncProfile = {
        id: generateUuidV4(),
        name: cleanName,
        avatar_color: avatarColor,
        updated_at: Date.now(),
        deleted_at: null,
      };
      await syncUpsertProfile(profile);
      setSyncProfiles((prev) => {
        const next = [...prev.filter((p) => p.id !== profile.id), profile];
        void dbReplaceSyncProfiles(next).catch(() => {});
        return next;
      });
      if (syncSessionRef.current) {
        const updatedSession: SyncSession = {
          ...syncSessionRef.current,
          active_profile_id: profile.id,
          last_synced_at: 0,
        };
        syncSessionRef.current = updatedSession;
        setSyncSession(updatedSession);
      }
      await syncActiveProfile(profile.id);
      pushToast("success", "Profile created", profile.name);
      return profile;
    },
    [pushToast, syncActiveProfile]
  );

  const switchSyncProfile = useCallback(
    async (profileId: string) => {
      const session = syncSessionRef.current;
      if (!session) return;
      const updatedSession: SyncSession = {
        ...session,
        active_profile_id: profileId,
        last_synced_at: profileId === session.active_profile_id ? session.last_synced_at : 0,
      };
      syncSessionRef.current = updatedSession;
      setSyncSession(updatedSession);
      await syncActiveProfile(profileId);
    },
    [syncActiveProfile]
  );

  const activeSyncProfile = useMemo(() => {
    const id = syncSession?.active_profile_id;
    if (!id) return null;
    return syncProfiles.find((p) => p.id === id && p.deleted_at === null) ?? null;
  }, [syncProfiles, syncSession?.active_profile_id]);

  const activeProfilePlaylists = useMemo(
    () => getActivePlaylistItems(syncedPlaylistItems, syncSession?.active_profile_id),
    [syncedPlaylistItems, syncSession?.active_profile_id]
  );

  const value = useMemo<SyncStoreValue>(
    () => ({
      syncModalOpen,
      setSyncModalOpen,
      syncSession,
      syncProfiles,
      activeSyncProfile,
      syncStatus,
      syncedPlaylistItems,
      activeProfilePlaylists,
      authenticateSync,
      logoutSync,
      createSyncProfile,
      switchSyncProfile,
      syncActiveProfile,
      upsertSyncedPlaylistItem,
      softDeleteSyncedPlaylistItem,
      mirrorFavoriteToggle,
    }),
    [
      syncModalOpen,
      syncSession,
      syncProfiles,
      activeSyncProfile,
      syncStatus,
      syncedPlaylistItems,
      activeProfilePlaylists,
      authenticateSync,
      logoutSync,
      createSyncProfile,
      switchSyncProfile,
      syncActiveProfile,
      upsertSyncedPlaylistItem,
      softDeleteSyncedPlaylistItem,
      mirrorFavoriteToggle,
    ]
  );

  return <SyncStoreContext.Provider value={value}>{children}</SyncStoreContext.Provider>;
}

export function useSyncStore(): SyncStoreValue {
  const ctx = useContext(SyncStoreContext);
  if (!ctx) {
    throw new Error("useSyncStore must be used inside SyncStoreProvider");
  }
  return ctx;
}
