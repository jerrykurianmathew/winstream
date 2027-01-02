import {
  ArrowRight,
  Bookmark,
  Check,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  Film,
  Loader2,
  Play,
  Radio,
  Sparkles,
  Star,
  Tv,
  Volume2,
  X,
} from "lucide-react";
import { useRef, useState } from "react";
import { formatHistoryEpisodeBadge } from "../lib/episodeStreams";
import { formatProgressPct, formatSeconds, getTitleInitials } from "../lib/format";
import { formatCompactAudioBadge, resolveItemAudioLanguages } from "../lib/languages";
import type { AspectRatio, CatalogItem, WatchHistoryEntry } from "../types/media";

interface MediaRailProps {
  title: string;
  items: CatalogItem[];
  aspectRatio?: AspectRatio;
  isLive?: boolean;
  badge?: string;
  collapsed?: boolean;
  onToggleCollapse?: () => void;
  onOpenDetail: (item: CatalogItem) => void;
  onSeeAll?: () => void;
}

export function MediaRail({
  title,
  items,
  aspectRatio = "2:3",
  isLive = false,
  badge,
  collapsed = false,
  onToggleCollapse,
  onOpenDetail,
  onSeeAll,
}: MediaRailProps) {
  const scrollRef = useRef<HTMLDivElement | null>(null);

  if (items.length === 0) {
    return null;
  }

  const scrollRail = (direction: -1 | 1) => {
    const el = scrollRef.current;
    if (!el) return;
    const distance = Math.max(280, Math.round(el.clientWidth * 0.8));
    el.scrollBy({ left: direction * distance, behavior: "smooth" });
  };

  return (
    <section aria-label={title} className="space-y-3">
      <div className="flex items-center justify-between gap-3">
        <div className="flex min-w-0 items-center gap-2.5">
          {onToggleCollapse && (
            <button
              type="button"
              onClick={onToggleCollapse}
              aria-expanded={!collapsed}
              aria-label={`${collapsed ? "Expand" : "Collapse"} ${title}`}
              className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg border border-[#27272a] bg-[#18181b] text-[#a1a1aa] transition-colors hover:border-[#3f3f46] hover:text-[#fafafa] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 sm:h-7 sm:w-7"
            >
              {collapsed ? (
                <ChevronRight className="h-4 w-4" />
              ) : (
                <ChevronDown className="h-4 w-4" />
              )}
            </button>
          )}
          {isLive && (
            <span
              aria-hidden="true"
              className="h-2.5 w-2.5 shrink-0 rounded-full bg-red-500 shadow-[0_0_8px_rgba(239,68,68,0.85)]"
            />
          )}
          {onToggleCollapse ? (
            <button
              type="button"
              onClick={onToggleCollapse}
              className="truncate text-left text-[16px] font-semibold tracking-tight text-[#fafafa] transition-colors hover:text-indigo-200 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
            >
              {title}
            </button>
          ) : (
            <h2 className="truncate text-[16px] font-semibold tracking-tight text-[#fafafa]">
              {title}
            </h2>
          )}
          {badge && (
            <span className="shrink-0 rounded-md border border-indigo-500/25 bg-indigo-500/10 px-2 py-0.5 text-[11px] font-medium text-indigo-200">
              {badge}
            </span>
          )}
          <span className="shrink-0 rounded-md border border-[#27272a] bg-[#18181b] px-1.5 py-0.5 text-[11px] font-medium text-[#a1a1aa] tabular-nums">
            {items.length}
          </span>
        </div>

        <div className="flex shrink-0 items-center gap-1.5">
          {!collapsed && (
            <>
              <button
                type="button"
                onClick={() => scrollRail(-1)}
                aria-label={`Scroll ${title} left`}
                className="flex h-9 w-9 items-center justify-center rounded-lg border border-[#27272a] bg-[#18181b] text-[#a1a1aa] transition-colors hover:border-[#3f3f46] hover:text-[#fafafa] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 sm:h-7 sm:w-7"
              >
                <ChevronLeft className="h-4 w-4" />
              </button>
              <button
                type="button"
                onClick={() => scrollRail(1)}
                aria-label={`Scroll ${title} right`}
                className="flex h-9 w-9 items-center justify-center rounded-lg border border-[#27272a] bg-[#18181b] text-[#a1a1aa] transition-colors hover:border-[#3f3f46] hover:text-[#fafafa] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 sm:h-7 sm:w-7"
              >
                <ChevronRight className="h-4 w-4" />
              </button>
            </>
          )}
          {onSeeAll && (
            <button
              type="button"
              onClick={onSeeAll}
              aria-label={`View all ${title}`}
              title={`View all in ${title}`}
              className="flex h-9 w-9 items-center justify-center rounded-lg border border-[#27272a] bg-[#18181b] text-[#fafafa] transition-colors hover:border-indigo-500/50 hover:bg-indigo-500/15 hover:text-indigo-300 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 sm:h-7 sm:w-7"
            >
              <ArrowRight className="h-4 w-4" />
            </button>
          )}
        </div>
      </div>

      {!collapsed && (
        <div
          ref={scrollRef}
          className="scrollbar-none flex gap-3.5 overflow-x-auto pb-1"
        >
          {items.map((item) => (
            <RailPosterCard
              key={`${item.pluginId}:${item.itemId}`}
              item={item}
              aspectRatio={aspectRatio}
              onOpenDetail={onOpenDetail}
            />
          ))}
        </div>
      )}
    </section>
  );
}

interface RailPosterCardProps {
  item: CatalogItem;
  aspectRatio: AspectRatio;
  onOpenDetail: (item: CatalogItem) => void;
}

function RailPosterCard({
  item,
  aspectRatio,
  onOpenDetail,
}: RailPosterCardProps) {
  const [imgFailed, setImgFailed] = useState(false);

  const progressPct =
    item.progressSecs && item.durationSecs
      ? formatProgressPct(item.progressSecs, item.durationSecs)
      : 0;

  const CategoryIcon =
    item.category === "live"
      ? Radio
      : item.category === "anime"
        ? Sparkles
        : item.category === "series"
          ? Tv
          : Film;

  const showImage = Boolean(item.posterUrl) && !imgFailed;
  const audioLangs = resolveItemAudioLanguages(item);
  const audioBadge = formatCompactAudioBadge(audioLangs);
  const widthClass = aspectRatio === "16:9" ? "w-[224px] sm:w-[244px]" : "w-[144px] sm:w-[158px]";
  const aspectClass = aspectRatio === "16:9" ? "aspect-video" : "aspect-[2/3]";

  return (
    <article
      className={`group flex shrink-0 flex-col overflow-hidden rounded-xl border border-[#27272a] bg-[#18181b] transition-colors duration-150 hover:border-[#3f3f46] ${widthClass}`}
    >
      <div
        onClick={() => onOpenDetail(item)}
        role="button"
        tabIndex={0}
        onKeyDown={(e) => {
          if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            onOpenDetail(item);
          }
        }}
        aria-label={`Inspect ${item.title}`}
        className="flex flex-1 cursor-pointer flex-col text-left focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-indigo-500"
      >
        <div className={`relative w-full overflow-hidden bg-[#111114] ${aspectClass}`}>
          {showImage ? (
            <img
              src={item.posterUrl}
              alt={item.title}
              loading="lazy"
              decoding="async"
              onError={() => setImgFailed(true)}
              className="h-full w-full object-cover transition-transform duration-150 ease-out group-hover:scale-[1.03]"
            />
          ) : (
            <div className="flex h-full w-full flex-col items-center justify-center gap-2 bg-[#141418] px-3 transition-transform duration-150 ease-out group-hover:scale-[1.03]">
              <div className="flex h-9 w-9 items-center justify-center rounded-xl border border-[#27272a] bg-[#18181b] text-[#71717a]">
                <CategoryIcon className="h-4 w-4" />
              </div>
              <span className="font-mono text-[11px] font-semibold tracking-wider text-[#71717a]">
                {getTitleInitials(item.title)}
              </span>
            </div>
          )}

          {item.isFavorite && (
            <span
              title="In My List"
              className="absolute top-2 left-2 flex h-6 w-6 items-center justify-center rounded-md border border-indigo-500/40 bg-[#09090b]/85 text-indigo-400"
            >
              <Bookmark className="h-3.5 w-3.5 fill-current" />
            </span>
          )}

          {item.rating ? (
            <span className="absolute top-2 right-2 inline-flex items-center gap-0.5 rounded-md border border-[#3f3f46] bg-[#09090b]/85 px-1.5 py-0.5 text-[10px] font-semibold text-amber-300 tabular-nums">
              <Star className="h-2.5 w-2.5 fill-current" />
              <span>{item.rating}</span>
            </span>
          ) : (
            <span className="absolute top-2 right-2 rounded-md border border-[#3f3f46] bg-[#09090b]/85 px-1.5 py-0.5 text-[10px] font-semibold tracking-tight text-[#fafafa] tabular-nums">
              {item.quality}
            </span>
          )}

          {audioBadge && (
            <span
              title={`Audio: ${audioLangs.join(", ")}`}
              className={`absolute left-2 inline-flex max-w-[calc(100%-3rem)] items-center gap-1 rounded-md border border-[#3f3f46] bg-[#09090b]/85 px-1.5 py-0.5 text-[10px] font-semibold text-zinc-100 ${
                progressPct > 0 ? "bottom-2.5" : "bottom-2"
              }`}
            >
              <Volume2 className="h-2.5 w-2.5 shrink-0 text-indigo-300" />
              <span className="truncate">{audioBadge}</span>
            </span>
          )}

          {progressPct > 0 && (
            <div className="absolute right-0 bottom-0 left-0 h-1 bg-[#27272a]">
              <div
                className="h-full bg-[#6366f1]"
                style={{ width: `${item.completed ? 100 : progressPct}%` }}
              />
            </div>
          )}
        </div>

        <div className="flex flex-1 flex-col justify-between gap-0.5 p-2.5">
          <h3 className="line-clamp-1 text-[13px] font-medium text-[#fafafa]">
            {item.title}
          </h3>
          <p className="truncate text-[11px] text-[#71717a] tabular-nums">
            {item.durationLabel ?? (item.year ? String(item.year) : item.pluginName)}
          </p>
        </div>
      </div>
    </article>
  );
}

interface ContinueWatchingRailProps {
  items: WatchHistoryEntry[];
  collapsed?: boolean;
  onToggleCollapse?: () => void;
  onOpenDetail: (entry: WatchHistoryEntry) => void;
  onResume?: (entry: WatchHistoryEntry) => void;
  onMarkWatched?: (entry: WatchHistoryEntry) => void;
  onDismiss?: (entry: WatchHistoryEntry) => void;
  busyItemId?: string | null;
  onSeeAll: () => void;
}

export function ContinueWatchingRail({
  items,
  collapsed = false,
  onToggleCollapse,
  onOpenDetail,
  onResume,
  onMarkWatched,
  onDismiss,
  busyItemId,
  onSeeAll,
}: ContinueWatchingRailProps) {
  const scrollRef = useRef<HTMLDivElement | null>(null);

  if (items.length === 0) {
    return null;
  }

  const scrollRail = (direction: -1 | 1) => {
    const el = scrollRef.current;
    if (!el) return;
    const distance = Math.max(280, Math.round(el.clientWidth * 0.8));
    el.scrollBy({ left: direction * distance, behavior: "smooth" });
  };

  return (
    <section aria-labelledby="continue-watching-heading" className="space-y-3">
      <div className="flex items-center justify-between gap-3">
        <div className="flex items-center gap-2.5">
          {onToggleCollapse && (
            <button
              type="button"
              onClick={onToggleCollapse}
              aria-expanded={!collapsed}
              aria-label={`${collapsed ? "Expand" : "Collapse"} Continue Watching`}
              className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg border border-[#27272a] bg-[#18181b] text-[#a1a1aa] transition-colors hover:border-[#3f3f46] hover:text-[#fafafa] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 sm:h-7 sm:w-7"
            >
              {collapsed ? (
                <ChevronRight className="h-4 w-4" />
              ) : (
                <ChevronDown className="h-4 w-4" />
              )}
            </button>
          )}
          <h2
            id="continue-watching-heading"
            className="text-[16px] font-semibold tracking-tight text-[#fafafa]"
          >
            {onToggleCollapse ? (
              <button
                type="button"
                onClick={onToggleCollapse}
                className="transition-colors hover:text-indigo-200 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
              >
                Continue Watching
              </button>
            ) : (
              "Continue Watching"
            )}
          </h2>
          <span className="rounded-md border border-[#27272a] bg-[#18181b] px-1.5 py-0.5 text-[11px] font-medium text-[#a1a1aa] tabular-nums">
            {items.length}
          </span>
        </div>

        <div className="flex shrink-0 items-center gap-1.5">
          {!collapsed && (
            <>
              <button
                type="button"
                onClick={() => scrollRail(-1)}
                aria-label="Scroll Continue Watching left"
                className="flex h-9 w-9 items-center justify-center rounded-lg border border-[#27272a] bg-[#18181b] text-[#a1a1aa] transition-colors hover:border-[#3f3f46] hover:text-[#fafafa] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 sm:h-7 sm:w-7"
              >
                <ChevronLeft className="h-4 w-4" />
              </button>
              <button
                type="button"
                onClick={() => scrollRail(1)}
                aria-label="Scroll Continue Watching right"
                className="flex h-9 w-9 items-center justify-center rounded-lg border border-[#27272a] bg-[#18181b] text-[#a1a1aa] transition-colors hover:border-[#3f3f46] hover:text-[#fafafa] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 sm:h-7 sm:w-7"
              >
                <ChevronRight className="h-4 w-4" />
              </button>
            </>
          )}
          <button
            type="button"
            onClick={onSeeAll}
            aria-label="View all watch history"
            title="View all watch history"
            className="flex h-9 w-9 items-center justify-center rounded-lg border border-[#27272a] bg-[#18181b] text-[#fafafa] transition-colors hover:border-indigo-500/50 hover:bg-indigo-500/15 hover:text-indigo-300 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 sm:h-7 sm:w-7"
          >
            <ArrowRight className="h-4 w-4" />
          </button>
        </div>
      </div>

      {!collapsed && (
        <div
          ref={scrollRef}
          className="scrollbar-none flex gap-3.5 overflow-x-auto pb-1"
        >
          {items.map((entry) => (
            <ContinueWatchingCard
              key={entry.id}
              entry={entry}
              onOpenDetail={onOpenDetail}
              onResume={onResume}
              onMarkWatched={onMarkWatched}
              onDismiss={onDismiss}
              busy={busyItemId === entry.itemId}
            />
          ))}
        </div>
      )}
    </section>
  );
}

function ContinueWatchingCard({
  entry,
  onOpenDetail,
  onResume,
  onMarkWatched,
  onDismiss,
  busy = false,
}: {
  entry: WatchHistoryEntry;
  onOpenDetail: (entry: WatchHistoryEntry) => void;
  onResume?: (entry: WatchHistoryEntry) => void;
  onMarkWatched?: (entry: WatchHistoryEntry) => void;
  onDismiss?: (entry: WatchHistoryEntry) => void;
  busy?: boolean;
}) {
  const [imgFailed, setImgFailed] = useState(false);
  const pct = formatProgressPct(entry.positionSecs, entry.durationSecs);
  const showImage = Boolean(entry.posterUrl) && !imgFailed;
  const episodeBadge = formatHistoryEpisodeBadge(entry);

  return (
    <article className="group flex w-[144px] shrink-0 flex-col overflow-hidden rounded-xl border border-[#27272a] bg-[#18181b] text-left transition-colors duration-150 hover:border-[#3f3f46] sm:w-[158px]">
      <div
        onClick={() => onOpenDetail(entry)}
        role="button"
        tabIndex={0}
        onKeyDown={(e) => {
          if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            onOpenDetail(entry);
          }
        }}
        aria-label={`Inspect ${entry.title}${episodeBadge ? ` ${episodeBadge}` : ""}`}
        className="flex flex-1 cursor-pointer flex-col focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-indigo-500"
      >
        <div className="relative aspect-[2/3] w-full overflow-hidden bg-[#111114]">
          {showImage ? (
            <img
              src={entry.posterUrl}
              alt={entry.title}
              loading="lazy"
              decoding="async"
              onError={() => setImgFailed(true)}
              className="h-full w-full object-cover transition-transform duration-150 ease-out group-hover:scale-[1.03]"
            />
          ) : (
            <div className="flex h-full w-full items-center justify-center bg-[#141418]">
              <span className="font-mono text-[12px] font-semibold text-[#71717a]">
                {getTitleInitials(entry.title)}
              </span>
            </div>
          )}

          {episodeBadge && (
            <span className="absolute top-2 left-2 max-w-[calc(100%-4.5rem)] truncate rounded-md border border-indigo-400/35 bg-[#09090b]/85 px-1.5 py-0.5 font-mono text-[10px] font-semibold text-indigo-200">
              {episodeBadge}
            </span>
          )}

          {(onMarkWatched || onDismiss) && (
            <div className="touch-reveal absolute top-2 right-2 flex items-center gap-1 opacity-100 transition-opacity duration-150 sm:opacity-0 sm:group-hover:opacity-100 sm:group-focus-within:opacity-100">
              {onMarkWatched && (
                <button
                  type="button"
                  onClick={(e) => {
                    e.stopPropagation();
                    onMarkWatched(entry);
                  }}
                  aria-label={`Mark ${entry.title} watched`}
                  title="Mark as watched"
                  className="flex h-8 w-8 items-center justify-center rounded-md border border-white/20 bg-[#09090b]/85 text-zinc-200 hover:border-emerald-400/60 hover:bg-emerald-500/20 hover:text-emerald-200 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-emerald-400 sm:h-6 sm:w-6"
                >
                  <Check className="h-3.5 w-3.5" />
                </button>
              )}
              {onDismiss && (
                <button
                  type="button"
                  onClick={(e) => {
                    e.stopPropagation();
                    onDismiss(entry);
                  }}
                  aria-label={`Remove ${entry.title} from Continue Watching`}
                  title="Remove from Continue Watching"
                  className="flex h-8 w-8 items-center justify-center rounded-md border border-white/20 bg-[#09090b]/85 text-zinc-200 hover:border-rose-400/60 hover:bg-rose-500/20 hover:text-rose-200 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-rose-400 sm:h-6 sm:w-6"
                >
                  <X className="h-3.5 w-3.5" />
                </button>
              )}
            </div>
          )}

          {onResume && (
            <button
              type="button"
              disabled={busy}
              onClick={(e) => {
                e.stopPropagation();
                onResume(entry);
              }}
              aria-label={`Resume ${entry.title}${entry.episodeKey ? ` ${entry.episodeKey}` : ""}`}
              title="Resume playback"
              className="touch-reveal absolute right-2 bottom-2.5 flex h-9 w-9 items-center justify-center rounded-full border border-white/20 bg-[#6366f1] text-white opacity-95 shadow-lg transition-all duration-150 hover:scale-105 hover:bg-[#4f46e5] focus-visible:opacity-100 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-white disabled:opacity-60 sm:opacity-0 sm:group-hover:opacity-100 sm:group-focus-within:opacity-100"
            >
              {busy ? (
                <Loader2 className="h-4 w-4 animate-spin" />
              ) : (
                <Play className="h-4 w-4 translate-x-[1px] fill-current" />
              )}
            </button>
          )}

          <div className="absolute right-0 bottom-0 left-0 h-1 bg-[#27272a]">
            <div
              className="h-full bg-[#6366f1]"
              style={{ width: `${Math.max(8, pct)}%` }}
            />
          </div>
        </div>

        <div className="flex w-full flex-col gap-0.5 p-2.5">
          <span className="line-clamp-1 text-[13px] font-medium text-[#fafafa] transition-colors group-hover:text-indigo-200">
            {entry.title}
          </span>
          <span className="truncate text-[11px] text-[#a1a1aa] tabular-nums">
            {entry.durationSecs > 0
              ? `${formatSeconds(entry.positionSecs)} / ${formatSeconds(entry.durationSecs)}`
              : formatSeconds(entry.positionSecs)}
          </span>
        </div>
      </div>
    </article>
  );
}
