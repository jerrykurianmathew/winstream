import { Check, Loader2, Search, X } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { formatEpisodeBadge } from "../lib/episodeStreams";
import { formatProgressPct } from "../lib/format";
import type { EpisodeDetail } from "../types/media";

interface PlayerEpisodesMenuProps {
  episodes: EpisodeDetail[];
  currentEpisodeKey?: string;
  loadingEpisodeKey: string | null;
  disabled: boolean;
  onSelectEpisode: (ep: EpisodeDetail) => void;
  onClose: () => void;
}

export function PlayerEpisodesMenu({
  episodes,
  currentEpisodeKey,
  loadingEpisodeKey,
  disabled,
  onSelectEpisode,
  onClose,
}: PlayerEpisodesMenuProps) {
  const seasons = useMemo(() => {
    const grouped = new Map<number, EpisodeDetail[]>();
    for (const ep of episodes) {
      const list = grouped.get(ep.seasonNumber);
      if (list) {
        list.push(ep);
      } else {
        grouped.set(ep.seasonNumber, [ep]);
      }
    }
    return Array.from(grouped.entries())
      .sort((a, b) => a[0] - b[0])
      .map(([seasonNumber, eps]) => ({
        seasonNumber,
        episodes: [...eps].sort((a, b) => a.episodeNumber - b.episodeNumber),
      }));
  }, [episodes]);

  const [selectedSeason, setSelectedSeason] = useState<number>(() => {
    const current = currentEpisodeKey
      ? episodes.find((e) => e.episodeKey === currentEpisodeKey)
      : undefined;
    return current?.seasonNumber ?? seasons[0]?.seasonNumber ?? 1;
  });
  const [filterText, setFilterText] = useState("");

  const episodesRef = useRef(episodes);
  episodesRef.current = episodes;

  // Sync active season tab only when the playing episode changes (never on snapshot time ticks)
  useEffect(() => {
    if (!currentEpisodeKey) return;
    const current = episodesRef.current.find((e) => e.episodeKey === currentEpisodeKey);
    if (current) {
      setSelectedSeason(current.seasonNumber);
    }
  }, [currentEpisodeKey]);

  const activeEpRef = useRef<HTMLButtonElement | null>(null);
  useEffect(() => {
    activeEpRef.current?.scrollIntoView({ block: "nearest" });
  }, []);

  const activeSeasonGroup =
    seasons.find((s) => s.seasonNumber === selectedSeason) ?? seasons[0];
  const seasonEpisodes = useMemo(
    () => activeSeasonGroup?.episodes ?? [],
    [activeSeasonGroup]
  );

  const trimmedFilter = filterText.trim().toLowerCase();
  const visibleEpisodes = useMemo(() => {
    if (!trimmedFilter) return seasonEpisodes;
    return seasonEpisodes.filter(
      (ep) =>
        formatEpisodeBadge(ep).toLowerCase().includes(trimmedFilter) ||
        ep.episodeKey.toLowerCase().includes(trimmedFilter) ||
        String(ep.episodeNumber).includes(trimmedFilter) ||
        ep.title.toLowerCase().includes(trimmedFilter)
    );
  }, [seasonEpisodes, trimmedFilter]);

  return (
    <div
      role="dialog"
      aria-label="Episode selector"
      onClick={(e) => e.stopPropagation()}
      onDoubleClick={(e) => e.stopPropagation()}
      className="absolute right-0 bottom-12 z-30 flex max-h-[65vh] w-80 sm:w-96 flex-col overflow-hidden rounded-xl border border-[#27272a] bg-[#18181b]/95 shadow-2xl backdrop-blur-md"
    >
      {/* Header */}
      <div className="flex shrink-0 items-center justify-between gap-2 border-b border-[#27272a] px-3.5 py-2.5">
        <div className="flex items-center gap-2">
          <span className="text-[12px] font-semibold uppercase tracking-wider text-[#fafafa]">
            Episodes
          </span>
          <span className="rounded border border-[#27272a] bg-[#111114] px-1.5 py-0.5 font-mono text-[10px] font-semibold text-[#a1a1aa] tabular-nums">
            {episodes.length}
          </span>
        </div>
        <button
          type="button"
          onClick={onClose}
          aria-label="Close episodes menu"
          className="flex h-6 w-6 items-center justify-center rounded-md text-[#a1a1aa] transition-colors hover:bg-[#27272a] hover:text-white"
        >
          <X className="h-3.5 w-3.5" />
        </button>
      </div>

      {/* Season selector tabs when multiple seasons exist */}
      {seasons.length > 1 && (
        <div className="scrollbar-none flex shrink-0 items-center gap-1.5 overflow-x-auto border-b border-[#27272a] px-3 py-2">
          {seasons.map((s) => {
            const active = s.seasonNumber === activeSeasonGroup?.seasonNumber;
            return (
              <button
                key={s.seasonNumber}
                type="button"
                onClick={() => setSelectedSeason(s.seasonNumber)}
                className={`shrink-0 rounded-md px-2.5 py-1 text-[11px] font-semibold transition-colors ${
                  active
                    ? "bg-[#6366f1] text-white"
                    : "border border-[#27272a] bg-[#111114] text-[#a1a1aa] hover:text-white"
                }`}
              >
                Season {s.seasonNumber}
              </button>
            );
          })}
        </div>
      )}

      {/* Compact quick filter for long-running seasons (e.g. anime) */}
      {seasonEpisodes.length > 12 && (
        <div className="shrink-0 border-b border-[#27272a] px-3 py-2">
          <div className="relative flex items-center">
            <Search className="pointer-events-none absolute left-2.5 h-3.5 w-3.5 text-[#71717a]" />
            <input
              type="text"
              value={filterText}
              onChange={(e) => setFilterText(e.target.value)}
              onClick={(e) => e.stopPropagation()}
              onKeyDown={(e) => {
                if (e.key !== "Escape") {
                  e.stopPropagation();
                }
              }}
              placeholder="Filter episode # or title..."
              aria-label="Filter episodes"
              className="h-8 w-full rounded-lg border border-[#27272a] bg-[#111114] pr-7 pl-8 text-[12px] text-[#fafafa] placeholder-[#71717a] focus:border-indigo-500 focus:outline-none"
            />
            {filterText && (
              <button
                type="button"
                onClick={() => setFilterText("")}
                aria-label="Clear filter"
                className="absolute right-2 flex h-4 w-4 items-center justify-center rounded text-[#71717a] hover:text-white"
              >
                <X className="h-3 w-3" />
              </button>
            )}
          </div>
        </div>
      )}

      {/* Scrollable episode rows */}
      <div className="flex-1 space-y-1 overflow-y-auto p-2">
        {visibleEpisodes.length === 0 ? (
          <p className="px-3 py-6 text-center text-[12px] text-[#71717a]">
            No matching episodes
          </p>
        ) : (
          visibleEpisodes.map((ep) => {
            const isCurrent = ep.episodeKey === currentEpisodeKey;
            const isLoading = loadingEpisodeKey === ep.episodeKey;
            const badge = formatEpisodeBadge(ep);
            const rowTitle =
              ep.title.trim().length > 0 &&
              ep.title.trim().toLowerCase() !== badge.toLowerCase()
                ? ep.title
                : ep.episodeNumber > 0
                  ? `Episode ${ep.episodeNumber}`
                  : badge;
            const pct =
              ep.durationSecs > 0 ? formatProgressPct(ep.positionSecs, ep.durationSecs) : 0;

            return (
              <button
                key={ep.episodeKey}
                ref={isCurrent ? activeEpRef : undefined}
                type="button"
                disabled={disabled && !isLoading}
                onClick={() => onSelectEpisode(ep)}
                className={`relative flex w-full items-center justify-between gap-2.5 overflow-hidden rounded-lg px-2.5 py-2 text-left transition-colors ${
                  isCurrent
                    ? "border border-indigo-500/45 bg-indigo-500/20 text-white"
                    : "border border-transparent text-[#fafafa] hover:bg-[#27272a]"
                } disabled:opacity-60`}
              >
                <div className="flex min-w-0 items-center gap-2.5">
                  <span
                    className={`shrink-0 rounded px-1.5 py-0.5 font-mono text-[10px] font-semibold ${
                      isCurrent
                        ? "bg-indigo-500 text-white"
                        : "border border-[#27272a] bg-[#111114] text-indigo-300"
                    }`}
                  >
                    {badge}
                  </span>
                  <span
                    className={`truncate text-[12px] font-medium ${
                      ep.completed && !isCurrent ? "text-[#a1a1aa]" : ""
                    }`}
                  >
                    {rowTitle}
                  </span>
                </div>

                <div className="flex shrink-0 items-center gap-1.5">
                  {isLoading ? (
                    <Loader2 className="h-3.5 w-3.5 animate-spin text-indigo-400" />
                  ) : isCurrent ? (
                    <>
                      {ep.completed && <Check className="h-3.5 w-3.5 text-emerald-400" />}
                      <span className="text-[10px] font-semibold uppercase tracking-wide text-indigo-300">
                        Playing
                      </span>
                    </>
                  ) : ep.completed ? (
                    <span className="inline-flex items-center gap-1 text-[10px] font-semibold text-emerald-300">
                      <Check className="h-3.5 w-3.5" />
                      Watched
                    </span>
                  ) : pct > 0 ? (
                    <span className="font-mono text-[10px] text-[#a1a1aa] tabular-nums">
                      {pct}%
                    </span>
                  ) : null}
                </div>

                {(ep.completed || pct > 0) && (
                  <span
                    aria-hidden="true"
                    className="absolute right-0 bottom-0 left-0 h-0.5 bg-white/10"
                  >
                    <span
                      className={`block h-full ${ep.completed ? "bg-emerald-500" : "bg-[#6366f1]"}`}
                      style={{ width: `${ep.completed ? 100 : pct}%` }}
                    />
                  </span>
                )}
              </button>
            );
          })
        )}
      </div>
    </div>
  );
}
