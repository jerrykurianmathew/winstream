import { Bookmark, Play, RefreshCw, Tv } from "lucide-react";
import { useState } from "react";
import { EmptyState } from "../components/EmptyState";
import { MediaGrid } from "../components/MediaGrid";
import { formatSimklStatusLabel } from "../lib/format";
import { useAppStore } from "../store/useAppStore";
import type { MediaCategory, SimklStatus } from "../types/media";

type LibraryTab = "favorites" | SimklStatus;

const TABS: { id: LibraryTab; label: string }[] = [
  { id: "favorites", label: "Favorites" },
  { id: "watching", label: "Watching" },
  { id: "plantowatch", label: "Plan to Watch" },
  { id: "completed", label: "Completed" },
  { id: "hold", label: "On Hold" },
  { id: "dropped", label: "Dropped" },
];

export function LibraryView() {
  const {
    library,
    simklStatus,
    simklSyncState,
    setSimklModalOpen,
    syncSimkl,
    setActiveView,
    playCatalogItem,
    openDetail,
    updateSimklItemStatus,
    playingItemId,
  } = useAppStore();

  const [tab, setTab] = useState<LibraryTab>("favorites");

  const filteredSimkl =
    tab === "favorites"
      ? []
      : library.simklItems.filter((item) => item.status === tab);

  return (
    <section aria-labelledby="library-heading" className="space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div>
          <h1 id="library-heading" className="text-[20px] font-semibold text-[#fafafa]">
            Library
          </h1>
          <p className="mt-0.5 text-[12px] text-[#a1a1aa]">
            Local Favorites and cached Simkl watchlists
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
        {TABS.map((t) => {
          const active = tab === t.id;
          const count =
            t.id === "favorites"
              ? library.favorites.length
              : library.simklItems.filter((s) => s.status === t.id).length;
          return (
            <button
              key={t.id}
              type="button"
              onClick={() => setTab(t.id)}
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

      {tab === "favorites" ? (
        library.favorites.length === 0 ? (
          <EmptyState
            icon={Bookmark}
            title="No favorites yet"
            description="Bookmark movies, series, or live feeds from any item's detail drawer."
            actionLabel="Browse Streams"
            onAction={() => setActiveView("browse")}
          />
        ) : (
          <MediaGrid items={library.favorites} />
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
          title={`No items in ${formatSimklStatusLabel(tab)}`}
          description="Items added or synced under this Simkl list will appear here."
          actionLabel="Sync Simkl"
          onAction={() => void syncSimkl()}
        />
      ) : (
        <div className="grid gap-4 grid-cols-[repeat(auto-fill,minmax(240px,1fr))]">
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
