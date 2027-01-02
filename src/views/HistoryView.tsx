import { Check, Clock, Film, Info, Play, RotateCcw, Search, Trash2 } from "lucide-react";
import { useMemo, useState } from "react";
import { EmptyState } from "../components/EmptyState";
import { HistoryListSkeleton } from "../components/Skeletons";
import { computeUpNextEpisode } from "../lib/contentFilter";
import { formatHistoryEpisodeBadge } from "../lib/episodeStreams";
import {
  formatExactDate,
  formatProgressPct,
  formatRelativeTime,
  formatSeconds,
} from "../lib/format";
import { useAppActivity, useAppStore } from "../store/useAppStore";

type HistoryStatusFilter = "all" | "in_progress" | "watched";
type HistoryTypeFilter = "all" | "movies" | "series";

export function HistoryView() {
  const {
    bootstrapping,
    history,
    openHistoryDetail,
    resumeHistoryItem,
    markHistoryItemWatched,
    deleteHistoryItem,
    clearAllHistory,
    setActiveView,
  } = useAppStore();
  const { playingItemId } = useAppActivity();

  const [confirmClear, setConfirmClear] = useState(false);
  const [query, setQuery] = useState("");
  const [statusFilter, setStatusFilter] = useState<HistoryStatusFilter>("all");
  const [typeFilter, setTypeFilter] = useState<HistoryTypeFilter>("all");

  const filteredHistory = useMemo(() => {
    const q = query.trim().toLowerCase();
    return history.filter((entry) => {
      if (statusFilter === "in_progress" && entry.completed) return false;
      if (statusFilter === "watched" && !entry.completed) return false;
      if (typeFilter === "movies" && entry.category !== "movies") return false;
      if (typeFilter === "series" && entry.category !== "series" && entry.category !== "anime") {
        return false;
      }
      if (!q) return true;
      return (
        entry.title.toLowerCase().includes(q) ||
        (entry.episodeTitle?.toLowerCase().includes(q) ?? false) ||
        entry.pluginName.toLowerCase().includes(q) ||
        (entry.episodeKey?.toLowerCase().includes(q) ?? false)
      );
    });
  }, [history, query, statusFilter, typeFilter]);

  const hasFilters = Boolean(query.trim()) || statusFilter !== "all" || typeFilter !== "all";

  return (
    <section aria-labelledby="history-heading" className="space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div className="flex items-center gap-2.5">
          <h1 id="history-heading" className="text-[20px] font-semibold text-[#fafafa]">
            Watch History
          </h1>
          <span className="rounded-md border border-[#27272a] bg-[#18181b] px-2 py-0.5 text-[11px] font-semibold text-[#a1a1aa] tabular-nums">
            {hasFilters ? `${filteredHistory.length} / ${history.length}` : history.length}
          </span>
        </div>

        {history.length > 0 && (
          <div className="flex items-center gap-2">
            {confirmClear ? (
              <div className="flex items-center gap-2 rounded-lg border border-red-500/35 bg-red-500/10 px-3 py-1.5">
                <span className="text-[12px] text-red-300">Clear all history?</span>
                <button
                  type="button"
                  onClick={() => {
                    setConfirmClear(false);
                    void clearAllHistory();
                  }}
                  className="rounded bg-red-600 px-2.5 py-1 text-[11px] font-semibold text-white hover:bg-red-500"
                >
                  Confirm
                </button>
                <button
                  type="button"
                  onClick={() => setConfirmClear(false)}
                  className="rounded px-2 py-1 text-[11px] text-[#a1a1aa] hover:text-[#fafafa]"
                >
                  Cancel
                </button>
              </div>
            ) : (
              <button
                type="button"
                onClick={() => setConfirmClear(true)}
                className="inline-flex h-9 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#18181b] px-3 text-[12px] font-medium text-[#a1a1aa] hover:border-red-500/40 hover:text-red-300"
              >
                <Trash2 className="h-3.5 w-3.5" />
                <span>Clear History</span>
              </button>
            )}
          </div>
        )}
      </div>

      {!bootstrapping && history.length > 0 && (
        <div className="flex flex-wrap items-center gap-3">
          <div className="relative w-full sm:min-w-[200px] sm:max-w-sm sm:flex-1">
            <Search className="pointer-events-none absolute top-1/2 left-3 h-3.5 w-3.5 -translate-y-1/2 text-[#71717a]" />
            <input
              type="search"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Filter history..."
              className="h-9 w-full rounded-lg border border-[#27272a] bg-[#18181b] pr-3 pl-9 text-[12px] text-[#fafafa] placeholder:text-[#71717a] focus:border-indigo-500 focus:outline-none focus:ring-2 focus:ring-indigo-500/30"
            />
          </div>

          <div className="flex flex-wrap items-center gap-1.5">
            {(
              [
                { id: "all", label: "All" },
                { id: "in_progress", label: "In Progress" },
                { id: "watched", label: "Watched" },
              ] as const
            ).map((opt) => (
              <button
                key={opt.id}
                type="button"
                onClick={() => setStatusFilter(opt.id)}
                className={`h-9 rounded-lg px-2.5 text-[12px] font-medium transition-colors sm:h-8 ${
                  statusFilter === opt.id
                    ? "bg-[#6366f1] text-white"
                    : "border border-[#27272a] bg-[#18181b] text-[#a1a1aa] hover:border-[#3f3f46] hover:text-[#fafafa]"
                }`}
              >
                {opt.label}
              </button>
            ))}
          </div>

          <div className="flex flex-wrap items-center gap-1.5">
            {(
              [
                { id: "all", label: "All Types" },
                { id: "movies", label: "Movies" },
                { id: "series", label: "Series" },
              ] as const
            ).map((opt) => (
              <button
                key={opt.id}
                type="button"
                onClick={() => setTypeFilter(opt.id)}
                className={`h-9 rounded-lg px-2.5 text-[12px] font-medium transition-colors sm:h-8 ${
                  typeFilter === opt.id
                    ? "border border-indigo-400/50 bg-indigo-500/20 text-indigo-200"
                    : "border border-[#27272a] bg-[#18181b] text-[#a1a1aa] hover:border-[#3f3f46] hover:text-[#fafafa]"
                }`}
              >
                {opt.label}
              </button>
            ))}
          </div>
        </div>
      )}

      {bootstrapping ? (
        <HistoryListSkeleton />
      ) : history.length === 0 ? (
        <EmptyState
          icon={Clock}
          title="No watch history yet"
          description="Items you launch in mpv are recorded here automatically for one-click resume."
          actionLabel="Browse Streams"
          onAction={() => setActiveView("browse")}
        />
      ) : filteredHistory.length === 0 ? (
        <EmptyState
          icon={Search}
          title="No matching history entries"
          description="Try clearing your search or switching status/type filters."
          actionLabel="Clear Filters"
          onAction={() => {
            setQuery("");
            setStatusFilter("all");
            setTypeFilter("all");
          }}
        />
      ) : (
        <div className="space-y-3">
          {filteredHistory.map((entry) => {
            const pct = formatProgressPct(entry.positionSecs, entry.durationSecs);
            const canResume = !entry.completed && entry.positionSecs >= 10;
            const busy = playingItemId === entry.itemId;
            const episodeBadge = formatHistoryEpisodeBadge(entry);
            const upNext =
              entry.completed && (entry.category === "series" || entry.category === "anime")
                ? computeUpNextEpisode(entry.episodeKey)
                : null;

            return (
              <div
                key={entry.id}
                className="flex flex-col gap-3 rounded-xl border border-[#27272a] bg-[#18181b] p-3 sm:flex-row sm:items-center sm:justify-between sm:gap-4"
              >
                <div className="flex min-w-0 flex-1 items-start gap-3 sm:items-center sm:gap-3.5">
                  <button
                    type="button"
                    onClick={() => void openHistoryDetail(entry, "Back to History")}
                    aria-label={`Open details for ${entry.title}${episodeBadge ? ` ${episodeBadge}` : ""}`}
                    className="group relative aspect-video w-24 shrink-0 overflow-hidden rounded-md border border-[#27272a] bg-[#111114] transition-colors hover:border-indigo-500/60 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 sm:w-28"
                  >
                    {entry.posterUrl ? (
                      <img
                        src={entry.posterUrl}
                        alt={entry.title}
                        loading="lazy"
                        decoding="async"
                        className="h-full w-full object-cover transition-transform duration-150 group-hover:scale-[1.03]"
                      />
                    ) : (
                      <div className="flex h-full w-full items-center justify-center text-[#52525b]">
                        <Film className="h-5 w-5" />
                      </div>
                    )}
                    {pct > 0 && (
                      <div className="absolute right-0 bottom-0 left-0 h-1 bg-[#27272a]">
                        <div
                          className="h-full bg-[#6366f1]"
                          style={{ width: `${entry.completed ? 100 : pct}%` }}
                        />
                      </div>
                    )}
                  </button>

                  <div className="min-w-0 flex-1 space-y-1">
                    <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
                      <button
                        type="button"
                        onClick={() => void openHistoryDetail(entry, "Back to History")}
                        className="min-w-0 max-w-full truncate rounded text-left text-[14px] font-semibold text-[#fafafa] transition-colors hover:text-indigo-300 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
                      >
                        {entry.title}
                      </button>
                      {episodeBadge && (
                        <span className="max-w-[140px] shrink-0 truncate rounded border border-[#27272a] bg-[#111114] px-1.5 py-0.5 font-mono text-[11px] text-[#a1a1aa]">
                          {episodeBadge}
                        </span>
                      )}
                      {upNext && (
                        <button
                          type="button"
                          onClick={() => void openHistoryDetail(entry, "Back to History")}
                          className="shrink-0 rounded border border-indigo-500/35 bg-indigo-500/15 px-1.5 py-0.5 font-mono text-[10px] font-semibold text-indigo-200 transition-colors hover:bg-indigo-500/25"
                        >
                          Up Next: {upNext}
                        </button>
                      )}
                    </div>

                    {entry.episodeTitle && (
                      <p className="truncate text-[12px] text-[#a1a1aa]">
                        {entry.episodeTitle}
                      </p>
                    )}

                    <div className="flex flex-wrap items-center gap-x-1.5 gap-y-1 text-[12px] text-[#a1a1aa] tabular-nums">
                      <span className="max-w-[180px] truncate sm:max-w-none">{entry.pluginName}</span>
                      <span>·</span>
                      <span className="rounded border border-[#27272a] bg-[#111114] px-1.5 py-0.5 text-[11px] font-semibold text-[#fafafa]">
                        {entry.quality}
                      </span>
                      {entry.durationSecs > 0 && (
                        <>
                          <span>·</span>
                          <span>
                            {entry.completed
                              ? "Watched"
                              : `${formatSeconds(entry.positionSecs)} / ${formatSeconds(entry.durationSecs)}`}
                          </span>
                        </>
                      )}
                      <span>·</span>
                      <span
                        title={formatExactDate(entry.playedAt)}
                        className="text-[#71717a]"
                      >
                        {formatRelativeTime(entry.playedAt)}
                      </span>
                    </div>
                  </div>
                </div>

                <div className="flex flex-wrap items-center gap-2 border-t border-[#27272a]/70 pt-2.5 sm:shrink-0 sm:border-t-0 sm:pt-0">
                  <button
                    type="button"
                    onClick={() => void openHistoryDetail(entry, "Back to History")}
                    className="inline-flex h-9 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#111114] px-3 text-[12px] font-medium text-[#fafafa] transition-colors hover:border-[#3f3f46] hover:bg-[#1f1f23] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
                  >
                    <Info className="h-3.5 w-3.5 text-[#a1a1aa]" />
                    <span>Details</span>
                  </button>

                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => void resumeHistoryItem(entry)}
                    className="inline-flex h-9 items-center gap-1.5 rounded-lg bg-[#6366f1] px-3.5 text-[12px] font-semibold text-white hover:bg-[#4f46e5] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 disabled:opacity-60"
                  >
                    {canResume ? (
                      <RotateCcw className="h-3.5 w-3.5" />
                    ) : (
                      <Play className="h-3.5 w-3.5 fill-current" />
                    )}
                    <span>
                      {busy
                        ? "Launching..."
                        : canResume
                          ? `Resume ${formatSeconds(entry.positionSecs)}`
                          : "Play Again"}
                    </span>
                  </button>

                  {!entry.completed && (
                    <button
                      type="button"
                      onClick={() => void markHistoryItemWatched(entry)}
                      aria-label={`Mark ${entry.title} watched`}
                      title="Mark as watched"
                      className="flex h-9 w-9 items-center justify-center rounded-lg border border-[#27272a] bg-[#111114] text-[#a1a1aa] transition-colors hover:border-emerald-500/40 hover:bg-emerald-500/10 hover:text-emerald-300"
                    >
                      <Check className="h-4 w-4" />
                    </button>
                  )}

                  <button
                    type="button"
                    onClick={() => void deleteHistoryItem(entry.id)}
                    aria-label={`Remove ${entry.title} from history`}
                    title="Remove entry"
                    className="flex h-9 w-9 items-center justify-center rounded-lg border border-[#27272a] bg-[#111114] text-[#71717a] hover:border-red-500/40 hover:text-red-400"
                  >
                    <Trash2 className="h-4 w-4" />
                  </button>
                </div>
              </div>
            );
          })}
        </div>
      )}
    </section>
  );
}
