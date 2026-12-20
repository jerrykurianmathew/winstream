import {
  ArrowRight,
  Bookmark,
  ChevronLeft,
  ChevronRight,
  Film,
  Radio,
  Sparkles,
  Star,
  Tv,
  Volume2,
} from "lucide-react";
import { useRef, useState } from "react";
import { formatProgressPct, formatSeconds, getTitleInitials } from "../lib/format";
import { formatCompactAudioBadge, resolveItemAudioLanguages } from "../lib/languages";
import type { AspectRatio, CatalogItem, WatchHistoryEntry } from "../types/media";

interface MediaRailProps {
  title: string;
  items: CatalogItem[];
  aspectRatio?: AspectRatio;
  isLive?: boolean;
  onOpenDetail: (item: CatalogItem) => void;
  onSeeAll?: () => void;
}

export function MediaRail({
  title,
  items,
  aspectRatio = "2:3",
  isLive = false,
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
          {isLive && (
            <span
              aria-hidden="true"
              className="h-2.5 w-2.5 shrink-0 rounded-full bg-red-500 shadow-[0_0_8px_rgba(239,68,68,0.85)]"
            />
          )}
          <h2 className="truncate text-[16px] font-semibold tracking-tight text-[#fafafa]">
            {title}
          </h2>
          <span className="rounded-md border border-[#27272a] bg-[#18181b] px-1.5 py-0.5 text-[11px] font-medium text-[#a1a1aa] tabular-nums">
            {items.length}
          </span>
        </div>

        <div className="flex shrink-0 items-center gap-1.5">
          <button
            type="button"
            onClick={() => scrollRail(-1)}
            aria-label={`Scroll ${title} left`}
            className="flex h-7 w-7 items-center justify-center rounded-lg border border-[#27272a] bg-[#18181b] text-[#a1a1aa] transition-colors hover:border-[#3f3f46] hover:text-[#fafafa] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
          >
            <ChevronLeft className="h-4 w-4" />
          </button>
          <button
            type="button"
            onClick={() => scrollRail(1)}
            aria-label={`Scroll ${title} right`}
            className="flex h-7 w-7 items-center justify-center rounded-lg border border-[#27272a] bg-[#18181b] text-[#a1a1aa] transition-colors hover:border-[#3f3f46] hover:text-[#fafafa] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
          >
            <ChevronRight className="h-4 w-4" />
          </button>
          {onSeeAll && (
            <button
              type="button"
              onClick={onSeeAll}
              aria-label={`View all ${title}`}
              title={`View all in ${title}`}
              className="flex h-7 w-7 items-center justify-center rounded-lg border border-[#27272a] bg-[#18181b] text-[#fafafa] transition-colors hover:border-indigo-500/50 hover:bg-indigo-500/15 hover:text-indigo-300 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
            >
              <ArrowRight className="h-4 w-4" />
            </button>
          )}
        </div>
      </div>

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
  onOpenDetail: (entry: WatchHistoryEntry) => void;
  onSeeAll: () => void;
}

export function ContinueWatchingRail({
  items,
  onOpenDetail,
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
          <h2
            id="continue-watching-heading"
            className="text-[16px] font-semibold tracking-tight text-[#fafafa]"
          >
            Continue Watching
          </h2>
          <span className="rounded-md border border-[#27272a] bg-[#18181b] px-1.5 py-0.5 text-[11px] font-medium text-[#a1a1aa] tabular-nums">
            {items.length}
          </span>
        </div>

        <div className="flex shrink-0 items-center gap-1.5">
          <button
            type="button"
            onClick={() => scrollRail(-1)}
            aria-label="Scroll Continue Watching left"
            className="flex h-7 w-7 items-center justify-center rounded-lg border border-[#27272a] bg-[#18181b] text-[#a1a1aa] transition-colors hover:border-[#3f3f46] hover:text-[#fafafa] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
          >
            <ChevronLeft className="h-4 w-4" />
          </button>
          <button
            type="button"
            onClick={() => scrollRail(1)}
            aria-label="Scroll Continue Watching right"
            className="flex h-7 w-7 items-center justify-center rounded-lg border border-[#27272a] bg-[#18181b] text-[#a1a1aa] transition-colors hover:border-[#3f3f46] hover:text-[#fafafa] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
          >
            <ChevronRight className="h-4 w-4" />
          </button>
          <button
            type="button"
            onClick={onSeeAll}
            aria-label="View all watch history"
            title="View all watch history"
            className="flex h-7 w-7 items-center justify-center rounded-lg border border-[#27272a] bg-[#18181b] text-[#fafafa] transition-colors hover:border-indigo-500/50 hover:bg-indigo-500/15 hover:text-indigo-300 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
          >
            <ArrowRight className="h-4 w-4" />
          </button>
        </div>
      </div>

      <div
        ref={scrollRef}
        className="scrollbar-none flex gap-3.5 overflow-x-auto pb-1"
      >
        {items.map((entry) => (
          <ContinueWatchingCard
            key={entry.id}
            entry={entry}
            onOpenDetail={onOpenDetail}
          />
        ))}
      </div>
    </section>
  );
}

function ContinueWatchingCard({
  entry,
  onOpenDetail,
}: {
  entry: WatchHistoryEntry;
  onOpenDetail: (entry: WatchHistoryEntry) => void;
}) {
  const [imgFailed, setImgFailed] = useState(false);
  const pct = formatProgressPct(entry.positionSecs, entry.durationSecs);
  const showImage = Boolean(entry.posterUrl) && !imgFailed;

  return (
    <button
      type="button"
      onClick={() => onOpenDetail(entry)}
      aria-label={`Inspect ${entry.title}${entry.episodeKey ? ` ${entry.episodeKey}` : ""}`}
      className="group flex w-[144px] sm:w-[158px] shrink-0 flex-col overflow-hidden rounded-xl border border-[#27272a] bg-[#18181b] text-left transition-colors duration-150 hover:border-[#3f3f46] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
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

        {entry.episodeKey && (
          <span className="absolute top-2 left-2 rounded-md border border-indigo-400/35 bg-[#09090b]/85 px-1.5 py-0.5 font-mono text-[10px] font-semibold text-indigo-200">
            {entry.episodeKey}
          </span>
        )}

        <div className="absolute right-0 bottom-0 left-0 h-1 bg-[#27272a]">
          <div
            className="h-full bg-[#6366f1]"
            style={{ width: `${Math.max(8, pct)}%` }}
          />
        </div>
      </div>

      <div className="flex w-full flex-col gap-0.5 p-2.5">
        <span className="line-clamp-1 text-[13px] font-medium text-[#fafafa]">
          {entry.title}
        </span>
        <span className="truncate text-[11px] text-[#a1a1aa] tabular-nums">
          {entry.durationSecs > 0
            ? `${formatSeconds(entry.positionSecs)} / ${formatSeconds(entry.durationSecs)}`
            : formatSeconds(entry.positionSecs)}
        </span>
      </div>
    </button>
  );
}
