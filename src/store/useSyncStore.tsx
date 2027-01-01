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
  loadDirtyPlaylistIds,
  mergePlaylistChanges,
  readAndClearLegacyLocalStoragePlaylists,
  saveDirtyPlaylistIds,
  softDeletePlaylistItem,
  syncAuth,
  syncGetProfiles,
  syncGetSession,
  syncLogout,
  syncPlaylists,
  syncProgress,
  syncUpsertProfile,
  upsertPlaylistItem,
  type SyncPlaylistItem,
  type SyncProfile,
  type SyncSession,
  type SyncStatus,
  type UpsertPlaylistInput,
} from "../lib/playlistSync";
import {
  hasNativeCloudStreamHost,
  looksLikeCloudStreamRepoUrl,
} from "../lib/cloudstreamAndroid";
import {
  EXTENSIONS_UPDATED_EVENT,
  extListRepos,
  extMergeSyncRepos,
  notifyExtensionsUpdated,
} from "../types/extensions";
import { useAppStore } from "./useAppStore";

const EXT_REPOS_PLAYLIST_NAME = "__winstream_ext_repos__";

interface SyncStoreValue {
  syncModalOpen: boolean;
  setSyncModalOpen: (open: boolean) => void;
  syncSession: SyncSession | null;
  syncProfiles: SyncProfile[];
  activeSyncProfile: SyncProfile | null;
  syncStatus: SyncStatus;
  syncError: string | null;
  syncedPlaylistItems: SyncPlaylistItem[];
  activeProfilePlaylists: SyncPlaylistItem[];
  authenticateSync: (mode: "login" | "register", email: string, password: string) => Promise<void>;
  logoutSync: () => Promise<void>;
  createSyncProfile: (name: string, avatarColor: string) => Promise<SyncProfile>;
  renameSyncProfile: (profileId: string, name: string, avatarColor: string) => Promise<SyncProfile>;
  deleteSyncProfile: (profileId: string) => Promise<void>;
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
  const [syncError, setSyncError] = useState<string | null>(null);
  const [syncedPlaylistItems, setSyncedPlaylistItems] = useState<SyncPlaylistItem[]>([]);

  const syncSessionRef = useRef<SyncSession | null>(null);
  const syncedPlaylistItemsRef = useRef<SyncPlaylistItem[]>([]);
  const dirtyIdsRef = useRef<Set<string>>(loadDirtyPlaylistIds());
  const syncDebounceRef = useRef<number | null>(null);
  const progressSyncDebounceRef = useRef<number | null>(null);
  const syncInFlightRef = useRef(false);
  const progressSyncInFlightRef = useRef(false);
  const pendingResyncRef = useRef(false);
  const lastFocusSyncMsRef = useRef(0);
  syncSessionRef.current = syncSession;
  syncedPlaylistItemsRef.current = syncedPlaylistItems;

  const markDirty = useCallback((id: string) => {
    dirtyIdsRef.current.add(id);
    saveDirtyPlaylistIds(dirtyIdsRef.current);
  }, []);

  const handleSessionExpired = useCallback(() => {
    setSyncStatus("expired");
    setSyncError("Session expired — please sign in again.");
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
        pendingResyncRef.current = true;
        return false;
      }
      syncInFlightRef.current = true;
      pendingResyncRef.current = false;
      setSyncStatus("syncing");
      setSyncError(null);
      try {
        const switching =
          profileIdOverride !== undefined &&
          profileIdOverride !== session.active_profile_id;
        const effectiveLastSyncedAt = switching ? 0 : session.last_synced_at;
        const localChanges = getPendingChangesForSync(
          syncedPlaylistItemsRef.current,
          targetProfileId,
          effectiveLastSyncedAt,
          dirtyIdsRef.current
        );
        const pushedIds = localChanges.map((item) => item.id);
        const response = await syncPlaylists(targetProfileId, localChanges);
        for (const id of pushedIds) {
          dirtyIdsRef.current.delete(id);
        }
        saveDirtyPlaylistIds(dirtyIdsRef.current);

        const merged = mergePlaylistChanges(
          syncedPlaylistItemsRef.current,
          response.changes
        );
        syncedPlaylistItemsRef.current = merged;
        setSyncedPlaylistItems(merged);
        if (response.changes.length > 0) {
          void dbUpsertSyncedPlaylists(response.changes).catch(() => {});
          const remoteRepoUrls = response.changes
            .filter(
              (item) =>
                item.playlist_name === EXT_REPOS_PLAYLIST_NAME &&
                item.deleted_at === null &&
                item.media_id.startsWith("http")
            )
            .map((item) => item.media_id);
          if (remoteRepoUrls.length > 0) {
            void extMergeSyncRepos(remoteRepoUrls)
              .then(() => notifyExtensionsUpdated())
              .catch(() => {});
          }
        }

        const updatedSession: SyncSession = {
          ...session,
          active_profile_id: targetProfileId,
          last_synced_at: response.server_time,
        };
        syncSessionRef.current = updatedSession;
        setSyncSession(updatedSession);
        setSyncStatus("synced");
        setSyncError(null);
        // Sync watch progress alongside playlists; 404/offline never breaks playlist sync
        if (!progressSyncInFlightRef.current) {
          progressSyncInFlightRef.current = true;
          void syncProgress(targetProfileId)
            .catch(() => {})
            .finally(() => {
              progressSyncInFlightRef.current = false;
            });
        }
        return true;
      } catch (err) {
        const msg = err instanceof Error ? err.message : String(err);
        if (isSessionExpiredError(err)) {
          handleSessionExpired();
        } else {
          setSyncStatus("offline");
          setSyncError(msg);
          if (!/network error|dns|timeout|failed to fetch/i.test(msg)) {
            pushToast("error", "Sync failed", msg);
          }
        }
        return false;
      } finally {
        syncInFlightRef.current = false;
        if (pendingResyncRef.current) {
          pendingResyncRef.current = false;
          void syncActiveProfile();
        }
      }
    },
    [handleSessionExpired, pushToast]
  );

  const scheduleDebouncedSync = useCallback(() => {
    if (syncDebounceRef.current !== null) {
      window.clearTimeout(syncDebounceRef.current);
    }
    syncDebounceRef.current = window.setTimeout(() => {
      syncDebounceRef.current = null;
      void syncActiveProfile();
    }, 800);
  }, [syncActiveProfile]);

  useEffect(() => {
    const triggerFocusSync = () => {
      if (document.visibilityState !== "visible") return;
      if (!syncSessionRef.current?.active_profile_id) return;
      const now = Date.now();
      if (now - lastFocusSyncMsRef.current < 30_000) return;
      lastFocusSyncMsRef.current = now;
      void syncActiveProfile();
    };
    window.addEventListener("focus", triggerFocusSync);
    document.addEventListener("visibilitychange", triggerFocusSync);
    return () => {
      window.removeEventListener("focus", triggerFocusSync);
      document.removeEventListener("visibilitychange", triggerFocusSync);
    };
  }, [syncActiveProfile]);

  useEffect(() => {
    const onProgressChanged = (event: Event) => {
      const session = syncSessionRef.current;
      const profileId = session?.active_profile_id;
      if (!profileId) return;
      const immediate = Boolean(
        (event as CustomEvent<{ immediate?: boolean } | undefined>).detail?.immediate
      );
      if (progressSyncDebounceRef.current !== null) {
        window.clearTimeout(progressSyncDebounceRef.current);
        progressSyncDebounceRef.current = null;
      }
      const delayMs = immediate ? 300 : 3000;
      progressSyncDebounceRef.current = window.setTimeout(() => {
        progressSyncDebounceRef.current = null;
        if (progressSyncInFlightRef.current) return;
        const latestProfileId = syncSessionRef.current?.active_profile_id;
        if (!latestProfileId) return;
        progressSyncInFlightRef.current = true;
        void syncProgress(latestProfileId)
          .catch(() => {})
          .finally(() => {
            progressSyncInFlightRef.current = false;
          });
      }, delayMs);
    };
    window.addEventListener("winstream:progress-changed", onProgressChanged);
    return () => {
      window.removeEventListener("winstream:progress-changed", onProgressChanged);
      if (progressSyncDebounceRef.current !== null) {
        window.clearTimeout(progressSyncDebounceRef.current);
        progressSyncDebounceRef.current = null;
      }
      if (syncDebounceRef.current !== null) {
        window.clearTimeout(syncDebounceRef.current);
        syncDebounceRef.current = null;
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
      const nowMs = Math.max(Date.now(), (syncSessionRef.current?.last_synced_at ?? 0) + 1);
      const result = upsertPlaylistItem(
        syncedPlaylistItemsRef.current,
        {
          ...input,
          profile_id: profileId,
        },
        nowMs
      );
      syncedPlaylistItemsRef.current = result.items;
      setSyncedPlaylistItems(result.items);
      markDirty(result.item.id);
      void dbUpsertSyncedPlaylists([result.item]).catch(() => {});
      scheduleDebouncedSync();
    },
    [markDirty, scheduleDebouncedSync]
  );

  const softDeleteSyncedPlaylistItem = useCallback(
    (itemId: string) => {
      const nowMs = Math.max(Date.now(), (syncSessionRef.current?.last_synced_at ?? 0) + 1);
      const result = softDeletePlaylistItem(syncedPlaylistItemsRef.current, itemId, nowMs);
      if (!result.updated) return;
      syncedPlaylistItemsRef.current = result.items;
      setSyncedPlaylistItems(result.items);
      markDirty(result.updated.id);
      void dbUpsertSyncedPlaylists([result.updated]).catch(() => {});
      scheduleDebouncedSync();
    },
    [markDirty, scheduleDebouncedSync]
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

  const renameSyncProfile = useCallback(
    async (profileId: string, name: string, avatarColor: string) => {
      const cleanName = name.trim();
      if (!cleanName) {
        throw new Error("Profile name is required");
      }
      const existing = syncProfiles.find((p) => p.id === profileId);
      const updated: SyncProfile = {
        id: profileId,
        name: cleanName,
        avatar_color: avatarColor,
        updated_at: Math.max(Date.now(), (existing?.updated_at ?? 0) + 1),
        deleted_at: null,
      };
      await syncUpsertProfile(updated);
      setSyncProfiles((prev) => {
        const next = prev.map((p) => (p.id === profileId ? updated : p));
        void dbReplaceSyncProfiles(next).catch(() => {});
        return next;
      });
      pushToast("success", "Profile updated", cleanName);
      return updated;
    },
    [pushToast, syncProfiles]
  );

  const deleteSyncProfile = useCallback(
    async (profileId: string) => {
      const existing = syncProfiles.find((p) => p.id === profileId);
      if (!existing) return;
      const tombstone: SyncProfile = {
        ...existing,
        updated_at: Math.max(Date.now(), existing.updated_at + 1),
        deleted_at: Math.max(Date.now(), existing.updated_at + 1),
      };
      await syncUpsertProfile(tombstone);
      const remaining = syncProfiles.filter((p) => p.id !== profileId && p.deleted_at === null);
      setSyncProfiles(remaining);
      void dbReplaceSyncProfiles(remaining).catch(() => {});

      const session = syncSessionRef.current;
      if (session && session.active_profile_id === profileId) {
        const fallbackId = remaining[0]?.id ?? null;
        const updatedSession: SyncSession = {
          ...session,
          active_profile_id: fallbackId,
          last_synced_at: 0,
          last_progress_synced_at: 0,
        };
        syncSessionRef.current = updatedSession;
        setSyncSession(updatedSession);
        if (fallbackId) {
          await syncActiveProfile(fallbackId);
        }
      }
      pushToast("info", "Profile deleted", existing.name);
    },
    [pushToast, syncActiveProfile, syncProfiles]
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
    () =>
      getActivePlaylistItems(syncedPlaylistItems, syncSession?.active_profile_id).filter(
        (item) => item.playlist_name !== EXT_REPOS_PLAYLIST_NAME
      ),
    [syncedPlaylistItems, syncSession?.active_profile_id]
  );

  // Mirror extension repositories into reserved synced playlist slot for cross-device sync
  useEffect(() => {
    const pushLocalReposToSync = () => {
      const profileId = syncSessionRef.current?.active_profile_id;
      if (!profileId) return;
      void extListRepos()
        .then((repos) => {
          const existing = syncedPlaylistItemsRef.current.filter(
            (i) =>
              i.profile_id === profileId &&
              i.playlist_name === EXT_REPOS_PLAYLIST_NAME
          );
          const repoSet = new Set(repos.map((r) => r.url));
          let current = syncedPlaylistItemsRef.current;
          const mutated: SyncPlaylistItem[] = [];
          for (const repo of repos) {
            const match = existing.find((e) => e.media_id === repo.url);
            if (!match || match.deleted_at !== null) {
              const res = upsertPlaylistItem(current, {
                profile_id: profileId,
                playlist_name: EXT_REPOS_PLAYLIST_NAME,
                provider_id: "winstream-ext",
                media_id: repo.url,
                title: repo.name,
                poster_url: null,
                media_type: "ext_repo",
              });
              current = res.items;
              mutated.push(res.item);
              markDirty(res.item.id);
            }
          }
          for (const ex of existing) {
            if (ex.deleted_at === null && !repoSet.has(ex.media_id)) {
              if (!hasNativeCloudStreamHost() && looksLikeCloudStreamRepoUrl(ex.media_id)) {
                continue;
              }
              const res = softDeletePlaylistItem(current, ex.id);
              if (res.updated) {
                current = res.items;
                mutated.push(res.updated);
                markDirty(res.updated.id);
              }
            }
          }
          if (mutated.length > 0) {
            syncedPlaylistItemsRef.current = current;
            setSyncedPlaylistItems(current);
            void dbUpsertSyncedPlaylists(mutated).catch(() => {});
            scheduleDebouncedSync();
          }
        })
        .catch(() => {});
    };
    window.addEventListener(EXTENSIONS_UPDATED_EVENT, pushLocalReposToSync);
    return () => {
      window.removeEventListener(EXTENSIONS_UPDATED_EVENT, pushLocalReposToSync);
    };
  }, [markDirty, scheduleDebouncedSync]);

  const value = useMemo<SyncStoreValue>(
    () => ({
      syncModalOpen,
      setSyncModalOpen,
      syncSession,
      syncProfiles,
      activeSyncProfile,
      syncStatus,
      syncError,
      syncedPlaylistItems,
      activeProfilePlaylists,
      authenticateSync,
      logoutSync,
      createSyncProfile,
      renameSyncProfile,
      deleteSyncProfile,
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
      syncError,
      syncedPlaylistItems,
      activeProfilePlaylists,
      authenticateSync,
      logoutSync,
      createSyncProfile,
      renameSyncProfile,
      deleteSyncProfile,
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
