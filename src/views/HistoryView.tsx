import { Clock, Film, Play, RotateCcw, Trash2 } from "lucide-react";
import { useState } from "react";
import { EmptyState } from "../components/EmptyState";
import { HistoryListSkeleton } from "../components/Skeletons";
import {
  formatExactDate,
  formatProgressPct,
  formatRelativeTime,
  formatSeconds,
} from "../lib/format";
import { useAppStore } from "../store/useAppStore";

export function HistoryView() {
  const {
    bootstrapping,
    history,
    playingItemId,
    resumeHistoryItem,
    deleteHistoryItem,
    clearAllHistory,
    setActiveView,
  } = useAppStore();

  const [confirmClear, setConfirmClear] = useState(false);

  return (
    <section aria-labelledby="history-heading" className="space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div className="flex items-center gap-2.5">
          <h1 id="history-heading" className="text-[20px] font-semibold text-[#fafafa]">
            Watch History
          </h1>
          <span className="rounded-md border border-[#27272a] bg-[#18181b] px-2 py-0.5 text-[11px] font-semibold text-[#a1a1aa] tabular-nums">
            {history.length}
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
      ) : (
        <div className="space-y-3">
          {history.map((entry) => {
            const pct = formatProgressPct(entry.positionSecs, entry.durationSecs);
            const canResume = !entry.completed && entry.positionSecs >= 10;
            const busy = playingItemId === entry.itemId;

            return (
              <div
                key={entry.id}
                className="flex flex-wrap items-center justify-between gap-4 rounded-xl border border-[#27272a] bg-[#18181b] p-3"
              >
                <div className="flex min-w-0 flex-1 items-center gap-3.5">
                  <div className="relative aspect-video w-28 shrink-0 overflow-hidden rounded-md border border-[#27272a] bg-[#111114]">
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
                  </div>

                  <div className="min-w-0 flex-1 space-y-1">
                    <div className="flex items-center gap-2">
                      <h2 className="truncate text-[14px] font-semibold text-[#fafafa]">
                        {entry.title}
                      </h2>
                      {entry.episodeKey && (
                        <span className="shrink-0 rounded border border-[#27272a] bg-[#111114] px-1.5 py-0.5 font-mono text-[11px] text-[#a1a1aa]">
                          {entry.episodeKey}
                        </span>
                      )}
                    </div>

                    {entry.episodeTitle && (
                      <p className="truncate text-[12px] text-[#a1a1aa]">
                        {entry.episodeTitle}
                      </p>
                    )}

                    <div className="flex flex-wrap items-center gap-2 text-[12px] text-[#a1a1aa] tabular-nums">
                      <span>{entry.pluginName}</span>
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

                <div className="flex shrink-0 items-center gap-2">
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
