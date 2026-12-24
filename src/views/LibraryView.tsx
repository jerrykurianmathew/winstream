import {
  Bookmark,
  Download,
  HardDrive,
  Pause,
  Play,
  RefreshCw,
  Trash2,
  Tv,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useState } from "react";
import { EmptyState } from "../components/EmptyState";
import { ExtensionDetailPanel } from "../components/ExtensionDetailPanel";
import { MediaGrid } from "../components/MediaGrid";
import { ProviderDetailPanel } from "../components/ProviderDetailPanel";
import {
  deleteDownload,
  formatBytes,
  getLocalStreamUrl,
  listDownloads,
  onDownloadProgress,
  pauseDownload,
  resumeDownload,
  type DownloadItem,
} from "../lib/features";
import { formatSimklStatusLabel } from "../lib/format";
import {
  listProviders,
  type ProviderInfo,
  type ProviderMediaItem,
} from "../lib/tauriApi";
import { useAppStore } from "../store/useAppStore";
import { useSyncStore } from "../store/useSyncStore";
import {
  EXTENSIONS_UPDATED_EVENT,
  extListInstalled,
  type ExtInstalledEntry,
} from "../types/extensions";
import type { MediaCategory, SimklStatus } from "../types/media";

type LibraryTab =
  | { kind: "favorites" }
  | { kind: "playlist"; name: string }
  | { kind: "downloads" }
  | { kind: "simkl"; status: SimklStatus };

const SIMKL_TABS: { id: SimklStatus; label: string }[] = [
  { id: "watching", label: "Watching" },
  { id: "plantowatch", label: "Plan to Watch" },
  { id: "completed", label: "Completed" },
  { id: "hold", label: "On Hold" },
  { id: "dropped", label: "Dropped" },
];

export function LibraryView() {
  const {
    library,
    repositories,
    simklStatus,
    simklSyncState,
    setSimklModalOpen,
    syncSimkl,
    setActiveView,
    playCatalogItem,
    playStreamRequest,
    openDetail,
    updateSimklItemStatus,
    playingItemId,
    pushToast,
  } = useAppStore();
  const {
    activeSyncProfile,
    activeProfilePlaylists,
    softDeleteSyncedPlaylistItem,
  } = useSyncStore();

  const [tab, setTab] = useState<LibraryTab>({ kind: "favorites" });
  const [downloads, setDownloads] = useState<DownloadItem[]>([]);
  const [downloadsLoading, setDownloadsLoading] = useState(false);
  const [providers, setProviders] = useState<ProviderInfo[]>([]);
  const [installedExtensions, setInstalledExtensions] = useState<ExtInstalledEntry[]>([]);
  const [selectedProviderDetail, setSelectedProviderDetail] = useState<{
    provider: ProviderInfo;
    item: ProviderMediaItem;
  } | null>(null);
  const [selectedExtDetail, setSelectedExtDetail] = useState<{
    extension: ExtInstalledEntry;
    itemUrl: string;
    itemTitle: string;
    itemPoster?: string;
  } | null>(null);

  useEffect(() => {
    void listProviders()
      .then((list) => setProviders(list))
      .catch(() => {});
    const loadExts = () => {
      void extListInstalled()
        .then((list) => setInstalledExtensions(list))
        .catch(() => {});
    };
    loadExts();
    window.addEventListener(EXTENSIONS_UPDATED_EVENT, loadExts);
    return () => window.removeEventListener(EXTENSIONS_UPDATED_EVENT, loadExts);
  }, []);

  const loadDownloads = useCallback(async () => {
    setDownloadsLoading(true);
    try {
      const items = await listDownloads();
      setDownloads(items);
    } catch {
      // Non-fatal outside desktop/tauri
    } finally {
      setDownloadsLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadDownloads();
    let stop: (() => void) | undefined;
    void onDownloadProgress((updated) => {
      setDownloads((prev) => {
        const idx = prev.findIndex((d) => d.id === updated.id);
        if (idx === -1) return [updated, ...prev];
        const copy = [...prev];
        copy[idx] = updated;
        return copy;
      });
    }).then((fn) => {
      stop = fn;
    });
    return () => {
      stop?.();
    };
  }, [loadDownloads]);

  const localFavoriteKeys = useMemo(
    () => new Set(library.favorites.map((item) => `${item.pluginId}:${item.itemId}`)),
    [library.favorites]
  );

  const remoteOnlyFavorites = useMemo(
    () =>
      activeSyncProfile
        ? activeProfilePlaylists.filter(
            (item) =>
              item.playlist_name === "Favorites" &&
              !localFavoriteKeys.has(`${item.provider_id}:${item.media_id}`)
          )
        : [],
    [activeProfilePlaylists, activeSyncProfile, localFavoriteKeys]
  );

  const customPlaylistNames = useMemo(() => {
    const names = new Set<string>();
    if (activeSyncProfile) {
      names.add("Watchlist");
      for (const entry of activeProfilePlaylists) {
        const trimmed = entry.playlist_name.trim();
        if (trimmed && trimmed !== "Favorites") {
          names.add(trimmed);
        }
      }
    }
    return Array.from(names);
  }, [activeProfilePlaylists, activeSyncProfile]);

  const activePlaylistItems = useMemo(() => {
    if (tab.kind !== "playlist") return [];
    return activeProfilePlaylists.filter((entry) => entry.playlist_name === tab.name);
  }, [activeProfilePlaylists, tab]);

  const filteredSimkl =
    tab.kind === "simkl"
      ? library.simklItems.filter((item) => item.status === tab.status)
      : [];

  const handlePlayOffline = async (dl: DownloadItem) => {
    try {
      const localUrl = await getLocalStreamUrl(dl.id);
      const isSeries = dl.category === "series" || dl.category === "anime";
      const isHls = localUrl.toLowerCase().includes(".m3u8");
      await playStreamRequest(
        {
          pluginId: dl.pluginId,
          pluginName: `${dl.pluginName} (Offline)`,
          itemId: dl.itemId,
          title: dl.title,
          episodeKey: dl.episodeKey ?? undefined,
          episodeTitle: dl.episodeTitle ?? undefined,
          category: isSeries ? "series" : "movies",
          streamUrl: localUrl,
          streamType: isHls ? "hls" : "mp4",
          quality: "1080p",
          posterUrl: dl.posterUrl ?? undefined,
          externalIds: {},
        },
        { sources: [], episodes: [] }
      );
    } catch (err: unknown) {
      pushToast(
        "error",
        "Unable to play offline file",
        err instanceof Error ? err.message : String(err)
      );
    }
  };

  const openSyncedEntry = (entry: (typeof activeProfilePlaylists)[number]) => {
    if (entry.provider_id.startsWith("ext:")) {
      const extId = entry.provider_id.slice("ext:".length);
      const ext = installedExtensions.find((e) => e.id === extId);
      if (!ext) {
        pushToast(
          "info",
          "Extension not installed on this device",
          `Install extension "${extId}" in Extensions to play "${entry.title}".`
        );
        return;
      }
      setSelectedExtDetail({
        extension: ext,
        itemUrl: entry.media_id,
        itemTitle: entry.title,
        itemPoster: entry.poster_url ?? undefined,
      });
      return;
    }
    const rawProviderId = entry.provider_id.startsWith("provider:")
      ? entry.provider_id.slice("provider:".length)
      : entry.provider_id;
    const matchedProvider = providers.find(
      (p) => p.id === rawProviderId || p.id === entry.provider_id
    );
    if (matchedProvider || entry.provider_id.startsWith("provider:")) {
      const provider: ProviderInfo = matchedProvider ?? {
        id: rawProviderId,
        name: rawProviderId,
        kind: "json_rest",
      };
      const lowerType = entry.media_type.toLowerCase();
      setSelectedProviderDetail({
        provider,
        item: {
          id: entry.media_id,
          title: entry.title,
          poster: entry.poster_url ?? "",
          mediaType:
            lowerType === "series" || lowerType === "tv" || lowerType === "anime"
              ? "tv"
              : "movie",
        },
      });
      return;
    }

    if (repositories.some((r) => r.id === entry.provider_id)) {
      openDetail(entry.provider_id, entry.media_id);
      return;
    }

    pushToast(
      "info",
      "Source not installed on this device",
      `Add repository or provider "${entry.provider_id}" to play "${entry.title}".`
    );
  };

  const renderSyncedGrid = (
    items: typeof activeProfilePlaylists,
    emptyTitle: string,
    emptyDesc: string
  ) => {
    if (items.length === 0) {
      return (
        <EmptyState
          icon={Bookmark}
          title={emptyTitle}
          description={emptyDesc}
          actionLabel="Browse Streams"
          onAction={() => setActiveView("browse")}
        />
      );
    }
    return (
      <div className="grid grid-cols-[repeat(auto-fill,minmax(200px,1fr))] gap-4">
        {items.map((entry) => (
          <article
            key={entry.id}
            className="group flex flex-col overflow-hidden rounded-xl border border-[#27272a] bg-[#18181b] transition-colors hover:border-[#3f3f46]"
          >
            <button
              type="button"
              onClick={() => openSyncedEntry(entry)}
              className="relative aspect-[2/3] w-full overflow-hidden bg-[#111114] text-left focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-indigo-500"
            >
              {entry.poster_url ? (
                <img
                  src={entry.poster_url}
                  alt={entry.title}
                  loading="lazy"
                  decoding="async"
                  className="h-full w-full object-cover transition-transform duration-150 group-hover:scale-[1.03]"
                />
              ) : (
                <div className="flex h-full w-full items-center justify-center text-[#52525b]">
                  <Bookmark className="h-8 w-8" />
                </div>
              )}
              <span className="absolute top-2.5 left-2.5 rounded-md border border-[#3f3f46] bg-[#09090b]/85 px-1.5 py-0.5 text-[10px] font-semibold uppercase text-[#fafafa]">
                {entry.playlist_name}
              </span>
            </button>
            <div className="flex flex-1 items-start justify-between gap-2 p-3">
              <button
                type="button"
                onClick={() => openSyncedEntry(entry)}
                className="min-w-0 flex-1 text-left focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 rounded"
              >
                <h3 className="line-clamp-1 text-[13px] font-semibold text-[#fafafa] group-hover:text-indigo-200">
                  {entry.title}
                </h3>
                <p className="mt-0.5 truncate text-[11px] text-[#71717a]">
                  {entry.provider_id} · {entry.media_type}
                </p>
              </button>
              <button
                type="button"
                onClick={() => softDeleteSyncedPlaylistItem(entry.id)}
                aria-label={`Remove ${entry.title} from ${entry.playlist_name}`}
                title={`Remove from ${entry.playlist_name}`}
                className="flex h-7 w-7 shrink-0 items-center justify-center rounded-md text-[#71717a] hover:bg-rose-500/10 hover:text-rose-400"
              >
                <Trash2 className="h-3.5 w-3.5" />
              </button>
            </div>
          </article>
        ))}
      </div>
    );
  };

  if (selectedExtDetail) {
    return (
      <ExtensionDetailPanel
        extension={selectedExtDetail.extension}
        itemUrl={selectedExtDetail.itemUrl}
        itemTitle={selectedExtDetail.itemTitle}
        itemPoster={selectedExtDetail.itemPoster}
        backLabel="Back to Library"
        onBack={() => setSelectedExtDetail(null)}
      />
    );
  }

  if (selectedProviderDetail) {
    return (
      <ProviderDetailPanel
        provider={selectedProviderDetail.provider}
        item={selectedProviderDetail.item}
        backLabel="Back to Library"
        onBack={() => setSelectedProviderDetail(null)}
      />
    );
  }

  return (
    <section aria-labelledby="library-heading" className="space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div>
          <h1 id="library-heading" className="text-[20px] font-semibold text-[#fafafa]">
            Library
          </h1>
          <p className="mt-0.5 text-[12px] text-[#a1a1aa]">
            Favorites, custom synced playlists, offline downloads, and Simkl watchlists
          </p>
        </div>

        <div className="flex items-center gap-2">
          {simklStatus.connected ? (
            <button
              type="button"
              disabled={simklSyncState === "syncing"}
              onClick={() => void syncSimkl()}
              className="inline-flex h-9 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#18181b] px-3.5 text-[12px] font-medium text-[#fafafa] hover:bg-[#1f1f23] disabled:opacity-60"
            >
              <RefreshCw
                className={`h-3.5 w-3.5 ${simklSyncState === "syncing" ? "animate-spin text-indigo-400" : ""}`}
              />
              <span>{simklSyncState === "syncing" ? "Syncing..." : "Sync Simkl"}</span>
            </button>
          ) : (
            <button
              type="button"
              onClick={() => setSimklModalOpen(true)}
              className="h-9 rounded-lg bg-[#6366f1] px-3.5 text-[12px] font-semibold text-white hover:bg-[#4f46e5]"
            >
              Connect Simkl
            </button>
          )}
        </div>
      </div>

      {/* Segmented tabs */}
      <div className="flex flex-wrap gap-1.5 border-b border-[#27272a] pb-3">
        <button
          type="button"
          onClick={() => setTab({ kind: "favorites" })}
          className={`inline-flex h-8 items-center gap-1.5 rounded-lg px-3 text-[12px] font-medium transition-colors ${
            tab.kind === "favorites"
              ? "bg-[#6366f1] text-white"
              : "border border-[#27272a] bg-[#18181b] text-[#a1a1aa] hover:bg-[#1f1f23] hover:text-[#fafafa]"
          }`}
        >
          <span>Favorites</span>
          <span
            className={`rounded px-1 text-[11px] tabular-nums ${
              tab.kind === "favorites" ? "bg-white/20 text-white" : "bg-[#111114] text-[#71717a]"
            }`}
          >
            {library.favorites.length + remoteOnlyFavorites.length}
          </span>
        </button>

        {customPlaylistNames.map((name) => {
          const active = tab.kind === "playlist" && tab.name === name;
          const count = activeProfilePlaylists.filter((e) => e.playlist_name === name).length;
          return (
            <button
              key={`pl-${name}`}
              type="button"
              onClick={() => setTab({ kind: "playlist", name })}
              className={`inline-flex h-8 items-center gap-1.5 rounded-lg px-3 text-[12px] font-medium transition-colors ${
                active
                  ? "bg-[#6366f1] text-white"
                  : "border border-[#27272a] bg-[#18181b] text-[#a1a1aa] hover:bg-[#1f1f23] hover:text-[#fafafa]"
              }`}
            >
              <span>{name}</span>
              <span
                className={`rounded px-1 text-[11px] tabular-nums ${
                  active ? "bg-white/20 text-white" : "bg-[#111114] text-[#71717a]"
                }`}
              >
                {count}
              </span>
            </button>
          );
        })}

        <button
          type="button"
          onClick={() => setTab({ kind: "downloads" })}
          className={`inline-flex h-8 items-center gap-1.5 rounded-lg px-3 text-[12px] font-medium transition-colors ${
            tab.kind === "downloads"
              ? "bg-[#6366f1] text-white"
              : "border border-[#27272a] bg-[#18181b] text-[#a1a1aa] hover:bg-[#1f1f23] hover:text-[#fafafa]"
          }`}
        >
          <Download className="h-3.5 w-3.5" />
          <span>Downloads</span>
          <span
            className={`rounded px-1 text-[11px] tabular-nums ${
              tab.kind === "downloads" ? "bg-white/20 text-white" : "bg-[#111114] text-[#71717a]"
            }`}
          >
            {downloads.length}
          </span>
        </button>

        {SIMKL_TABS.map((t) => {
          const active = tab.kind === "simkl" && tab.status === t.id;
          const count = library.simklItems.filter((s) => s.status === t.id).length;
          return (
            <button
              key={t.id}
              type="button"
              onClick={() => setTab({ kind: "simkl", status: t.id })}
              className={`inline-flex h-8 items-center gap-1.5 rounded-lg px-3 text-[12px] font-medium transition-colors ${
                active
                  ? "bg-[#6366f1] text-white"
                  : "border border-[#27272a] bg-[#18181b] text-[#a1a1aa] hover:bg-[#1f1f23] hover:text-[#fafafa]"
              }`}
            >
              <span>{t.label}</span>
              <span
                className={`rounded px-1 text-[11px] tabular-nums ${
                  active ? "bg-white/20 text-white" : "bg-[#111114] text-[#71717a]"
                }`}
              >
                {count}
              </span>
            </button>
          );
        })}
      </div>

      {tab.kind === "favorites" ? (
        library.favorites.length === 0 && remoteOnlyFavorites.length === 0 ? (
          <EmptyState
            icon={Bookmark}
            title="No favorites yet"
            description="Bookmark movies, series, or live feeds from any item's detail view."
            actionLabel="Browse Streams"
            onAction={() => setActiveView("browse")}
          />
        ) : (
          <div className="space-y-6">
            {library.favorites.length > 0 && <MediaGrid items={library.favorites} />}
            {remoteOnlyFavorites.length > 0 && activeSyncProfile && (
              <div className="space-y-3">
                <div className="flex items-center gap-2">
                  <h2 className="text-[13px] font-semibold text-[#fafafa]">
                    Synced Favorites
                  </h2>
                  <span className="rounded-md border border-indigo-500/30 bg-indigo-500/12 px-2 py-0.5 text-[11px] font-medium text-indigo-300">
                    {activeSyncProfile.name}
                  </span>
                </div>
                {renderSyncedGrid(
                  remoteOnlyFavorites,
                  "No synced favorites",
                  "Titles saved from API feeds or other devices appear here."
                )}
              </div>
            )}
          </div>
        )
      ) : tab.kind === "playlist" ? (
        <div className="space-y-3">
          {activeSyncProfile && (
            <p className="text-[12px] text-[#71717a]">
              Synced list <span className="font-medium text-[#d4d4d8]">{tab.name}</span> for{" "}
              {activeSyncProfile.name}. Use <span className="text-[#d4d4d8]">Save to List</span> on
              any title to add or create lists.
            </p>
          )}
          {renderSyncedGrid(
            activePlaylistItems,
            `No items in ${tab.name}`,
            `Open any movie or series and choose Save to List → ${tab.name}.`
          )}
        </div>
      ) : tab.kind === "downloads" ? (
        downloadsLoading && downloads.length === 0 ? (
          <div className="text-[13px] text-[#a1a1aa]">Loading downloads...</div>
        ) : downloads.length === 0 ? (
          <EmptyState
            icon={HardDrive}
            title="No offline downloads"
            description="Click Download on any MP4, MKV, or VOD HLS (.m3u8) movie or episode to watch offline with pause & resume support."
            actionLabel="Browse Streams"
            onAction={() => setActiveView("browse")}
          />
        ) : (
          <div className="space-y-3">
            <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-[#27272a] bg-[#111114] px-4 py-2.5 text-[12px] text-[#a1a1aa]">
              <span className="tabular-nums">
                Storage used:{" "}
                <strong className="text-[#fafafa]">
                  {formatBytes(
                    downloads.reduce((sum, d) => sum + d.downloadedBytes, 0)
                  )}
                </strong>{" "}
                · {downloads.filter((d) => d.status === "completed").length} completed /{" "}
                {downloads.length} total (max 2 concurrent)
              </span>
              {downloads.some((d) => d.status === "completed") && (
                <button
                  type="button"
                  onClick={() => {
                    const completed = downloads.filter((d) => d.status === "completed");
                    void Promise.all(completed.map((d) => deleteDownload(d.id)))
                      .then(() => {
                        setDownloads((prev) =>
                          prev.filter((item) => item.status !== "completed")
                        );
                        pushToast("info", `Cleared ${completed.length} completed download(s)`);
                      })
                      .catch((err: unknown) =>
                        pushToast(
                          "error",
                          "Clear failed",
                          err instanceof Error ? err.message : String(err)
                        )
                      );
                  }}
                  className="inline-flex h-7 items-center gap-1.5 rounded-md border border-[#27272a] bg-[#18181b] px-2.5 text-[11px] font-medium text-[#fafafa] hover:border-rose-500/40 hover:text-rose-300"
                >
                  <Trash2 className="h-3 w-3" />
                  <span>Clear Completed</span>
                </button>
              )}
            </div>
            {downloads.map((dl) => {
              const pct =
                dl.totalBytes > 0
                  ? Math.min(100, (dl.downloadedBytes / dl.totalBytes) * 100)
                  : dl.status === "completed"
                    ? 100
                    : 0;
              return (
                <div
                  key={dl.id}
                  className="flex flex-wrap items-center gap-4 rounded-xl border border-[#27272a] bg-[#18181b] p-4"
                >
                  {dl.posterUrl ? (
                    <img
                      src={dl.posterUrl}
                      alt={dl.title}
                      className="h-20 w-14 shrink-0 rounded-lg border border-[#27272a] object-cover"
                    />
                  ) : (
                    <div className="flex h-20 w-14 shrink-0 items-center justify-center rounded-lg border border-[#27272a] bg-[#111114] text-[#52525b]">
                      <HardDrive className="h-5 w-5" />
                    </div>
                  )}

                  <div className="min-w-0 flex-1 space-y-1.5">
                    <div className="flex flex-wrap items-center gap-2">
                      <h3 className="truncate text-[14px] font-semibold text-[#fafafa]">
                        {dl.title}
                      </h3>
                      {dl.episodeKey && (
                        <span className="rounded bg-indigo-500/15 px-1.5 py-0.5 font-mono text-[10px] font-semibold text-indigo-300">
                          {dl.episodeKey}
                        </span>
                      )}
                      <span
                        className={`rounded px-1.5 py-0.5 text-[10px] font-semibold uppercase ${
                          dl.status === "completed"
                            ? "bg-emerald-500/15 text-emerald-300"
                            : dl.status === "downloading"
                              ? "bg-indigo-500/15 text-indigo-300"
                              : dl.status === "failed"
                                ? "bg-rose-500/15 text-rose-300"
                                : "bg-[#27272a] text-[#a1a1aa]"
                        }`}
                      >
                        {dl.status}
                      </span>
                    </div>

                    <div className="h-1.5 w-full overflow-hidden rounded-full bg-[#111114]">
                      <div
                        className={`h-full transition-all ${
                          dl.status === "completed" ? "bg-emerald-500" : "bg-[#6366f1]"
                        }`}
                        style={{ width: `${pct}%` }}
                      />
                    </div>

                    <div className="flex flex-wrap items-center justify-between gap-2 text-[11px] text-[#71717a] tabular-nums">
                      <span>
                        {formatBytes(dl.downloadedBytes)}
                        {dl.totalBytes > 0 ? ` / ${formatBytes(dl.totalBytes)} (${pct.toFixed(0)}%)` : ""}
                      </span>
                      {dl.errorMsg && (
                        <span className="truncate text-rose-400">{dl.errorMsg}</span>
                      )}
                    </div>
                  </div>

                  <div className="flex shrink-0 items-center gap-2">
                    {dl.status === "completed" ? (
                      <button
                        type="button"
                        onClick={() => void handlePlayOffline(dl)}
                        className="inline-flex h-8 items-center gap-1.5 rounded-lg bg-[#6366f1] px-3 text-[12px] font-semibold text-white hover:bg-[#4f46e5]"
                      >
                        <Play className="h-3.5 w-3.5 fill-current" />
                        <span>Play</span>
                      </button>
                    ) : dl.status === "downloading" || dl.status === "queued" ? (
                      <button
                        type="button"
                        onClick={() => void pauseDownload(dl.id)}
                        className="inline-flex h-8 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#111114] px-3 text-[12px] font-medium text-[#fafafa] hover:bg-[#1f1f23]"
                      >
                        <Pause className="h-3.5 w-3.5" />
                        <span>Pause</span>
                      </button>
                    ) : (
                      <button
                        type="button"
                        onClick={() =>
                          void resumeDownload(dl.id).catch((err: unknown) =>
                            pushToast(
                              "error",
                              "Resume failed",
                              err instanceof Error ? err.message : String(err)
                            )
                          )
                        }
                        className="inline-flex h-8 items-center gap-1.5 rounded-lg border border-indigo-500/40 bg-indigo-500/15 px-3 text-[12px] font-medium text-indigo-200 hover:bg-indigo-500/25"
                      >
                        <Play className="h-3.5 w-3.5" />
                        <span>Resume</span>
                      </button>
                    )}

                    <button
                      type="button"
                      onClick={() => {
                        void deleteDownload(dl.id)
                          .then(() => {
                            setDownloads((prev) => prev.filter((item) => item.id !== dl.id));
                            pushToast("info", "Deleted download");
                          })
                          .catch((err: unknown) =>
                            pushToast(
                              "error",
                              "Delete failed",
                              err instanceof Error ? err.message : String(err)
                            )
                          );
                      }}
                      aria-label={`Delete download ${dl.title}`}
                      className="flex h-8 w-8 items-center justify-center rounded-lg border border-[#27272a] bg-[#111114] text-[#71717a] hover:border-rose-500/40 hover:text-rose-400"
                    >
                      <Trash2 className="h-3.5 w-3.5" />
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
        )
      ) : !simklStatus.connected && library.simklItems.length === 0 ? (
        <EmptyState
          icon={Tv}
          title="Connect Simkl to sync your lists"
          description="Sign in with a Simkl PIN to view Watching, Plan to Watch, and Completed lists offline."
          actionLabel="Connect Simkl"
          onAction={() => setSimklModalOpen(true)}
        />
      ) : filteredSimkl.length === 0 ? (
        <EmptyState
          icon={Tv}
          title={`No items in ${formatSimklStatusLabel(tab.status)}`}
          description="Items added or synced under this Simkl list will appear here."
          actionLabel="Sync Simkl"
          onAction={() => void syncSimkl()}
        />
      ) : (
        <div className="grid grid-cols-[repeat(auto-fill,minmax(240px,1fr))] gap-4">
          {filteredSimkl.map((entry) => {
            const matched = entry.matchedItem;
            const busy = matched ? playingItemId === matched.itemId : false;
            const mediaCat: MediaCategory =
              entry.mediaType === "anime"
                ? "anime"
                : entry.mediaType === "movies"
                  ? "movies"
                  : "series";

            return (
              <article
                key={`${entry.mediaType}:${entry.simklId}`}
                className="flex flex-col overflow-hidden rounded-xl border border-[#27272a] bg-[#18181b]"
              >
                <div
                  onClick={() => {
                    if (matched) openDetail(matched.pluginId, matched.itemId);
                  }}
                  className={`relative aspect-video w-full overflow-hidden bg-[#111114] ${
                    matched ? "cursor-pointer" : ""
                  }`}
                >
                  {entry.posterUrl ? (
                    <img
                      src={entry.posterUrl}
                      alt={entry.title}
                      loading="lazy"
                      decoding="async"
                      className="h-full w-full object-cover"
                    />
                  ) : (
                    <div className="flex h-full w-full items-center justify-center text-[#52525b]">
                      <Tv className="h-8 w-8" />
                    </div>
                  )}
                  <span className="absolute top-2.5 left-2.5 rounded-md border border-[#3f3f46] bg-[#09090b]/85 px-1.5 py-0.5 text-[11px] font-semibold uppercase text-[#fafafa]">
                    {entry.mediaType}
                  </span>
                </div>

                <div className="flex flex-1 flex-col justify-between gap-3 p-3">
                  <div>
                    <h3 className="line-clamp-1 text-[14px] font-semibold text-[#fafafa]">
                      {entry.title}
                    </h3>
                    <div className="mt-1 flex items-center justify-between text-[12px] text-[#a1a1aa] tabular-nums">
                      <span>{entry.year ?? "—"}</span>
                      {entry.totalEpisodes ? (
                        <span>
                          {entry.watchedEpisodes}/{entry.totalEpisodes} ep
                        </span>
                      ) : null}
                    </div>
                  </div>

                  <div className="space-y-2">
                    {matched ? (
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => void playCatalogItem(matched)}
                        className="inline-flex h-8 w-full items-center justify-center gap-1.5 rounded-lg bg-[#6366f1] text-[12px] font-semibold text-white hover:bg-[#4f46e5] disabled:opacity-60"
                      >
                        <Play className="h-3.5 w-3.5 fill-current" />
                        <span>{busy ? "Launching..." : `Play (${matched.pluginName})`}</span>
                      </button>
                    ) : (
                      <div className="rounded-lg border border-[#27272a] bg-[#111114] px-2.5 py-1.5 text-center text-[11px] text-[#71717a]">
                        No stream source in enabled repos
                      </div>
                    )}

                    <select
                      aria-label={`Change Simkl status for ${entry.title}`}
                      value={entry.status}
                      onChange={(e) => {
                        const next = e.target.value as SimklStatus;
                        void updateSimklItemStatus(
                          {
                            simklId: entry.simklId,
                            imdbId: entry.imdbId,
                            tmdbId: entry.tmdbId,
                            malId: entry.malId,
                          },
                          entry.title,
                          entry.year,
                          mediaCat,
                          next
                        );
                      }}
                      className="h-8 w-full rounded-lg border border-[#27272a] bg-[#111114] px-2.5 text-[12px] text-[#fafafa] focus:border-indigo-500 focus:outline-none"
                    >
                      {(["watching", "plantowatch", "completed", "hold", "dropped"] as SimklStatus[]).map(
                        (st) => (
                          <option key={st} value={st}>
                            {formatSimklStatusLabel(st)}
                          </option>
                        )
                      )}
                    </select>
                  </div>
                </div>
              </article>
            );
          })}
        </div>
      )}
    </section>
  );
}
