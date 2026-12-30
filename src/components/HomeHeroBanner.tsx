import {
  Check,
  ChevronLeft,
  ChevronRight,
  Film,
  Info,
  Plus,
  Radio,
  Sparkles,
  Star,
  Tv,
  Volume2,
} from "lucide-react";
import { useEffect, useState } from "react";
import { resolveItemAudioLanguages } from "../lib/languages";
import type { CatalogItem } from "../types/media";

interface HomeHeroBannerProps {
  items: CatalogItem[];
  onOpenDetail: (item: CatalogItem) => void;
  onToggleFavorite: (item: CatalogItem) => void;
}

export function HomeHeroBanner({
  items,
  onOpenDetail,
  onToggleFavorite,
}: HomeHeroBannerProps) {
  const [activeIdx, setActiveIdx] = useState(0);
  const [failedUrls, setFailedUrls] = useState<Record<string, boolean>>({});

  useEffect(() => {
    if (activeIdx >= items.length) {
      setActiveIdx(0);
    }
  }, [activeIdx, items.length]);

  const active = items[activeIdx];
  if (!active) {
    return null;
  }

  const markFailed = (url: string) => {
    setFailedUrls((prev) => (prev[url] ? prev : { ...prev, [url]: true }));
  };

  const validBackdrop =
    active.backdropUrl && !failedUrls[active.backdropUrl] ? active.backdropUrl : undefined;
  const validPoster =
    active.posterUrl && !failedUrls[active.posterUrl] ? active.posterUrl : undefined;

  const CategoryIcon =
    active.category === "live"
      ? Radio
      : active.category === "anime"
        ? Sparkles
        : active.category === "series"
          ? Tv
          : Film;

  const metaParts: string[] = [];
  if (active.genres && active.genres.length > 0) {
    metaParts.push(...active.genres.slice(0, 3));
  }
  if (active.year) {
    metaParts.push(String(active.year));
  }
  metaParts.push(active.pluginName);

  const audioLangs = resolveItemAudioLanguages(active);

  const cycle = (delta: number) => {
    if (items.length <= 1) return;
    setActiveIdx((prev) => (prev + delta + items.length) % items.length);
  };

  return (
    <section
      aria-label="Featured showcase"
      onClick={() => onOpenDetail(active)}
      className="group relative min-h-[300px] w-full max-w-full lg:min-h-[360px] cursor-pointer overflow-hidden rounded-2xl border border-[#27272a] bg-[#111114]"
    >
      {/* Background visual layer */}
      {validBackdrop ? (
        <img
          src={validBackdrop}
          alt={active.title}
          fetchPriority="high"
          decoding="async"
          onError={() => markFailed(validBackdrop)}
          className="absolute inset-0 h-full w-full object-cover object-center transition-opacity duration-300"
        />
      ) : validPoster ? (
        <img
          src={validPoster}
          alt=""
          aria-hidden="true"
          fetchPriority="high"
          decoding="async"
          onError={() => markFailed(validPoster)}
          className="absolute inset-0 h-full w-full scale-110 object-cover object-center opacity-35 blur-2xl"
        />
      ) : (
        <div
          aria-hidden="true"
          className="absolute inset-0 bg-gradient-to-br from-[#18181b] via-[#111114] to-[#09090b]"
        />
      )}

      {/* Smooth obsidian scrims */}
      <div
        aria-hidden="true"
        className="absolute inset-0 bg-gradient-to-t from-[#09090b] via-[#09090b]/55 to-[#09090b]/20"
      />
      <div
        aria-hidden="true"
        className="absolute inset-0 bg-gradient-to-r from-[#09090b]/95 via-[#09090b]/60 to-transparent"
      />

      {/* Foreground content */}
      <div className="relative z-10 flex min-h-[300px] lg:min-h-[360px] items-end justify-between gap-4 px-4 pt-12 pb-6 sm:gap-8 sm:px-6 lg:px-8 lg:pb-7">
        <div className="min-w-0 max-w-xl flex-1 space-y-3">
          {/* Eyebrow badges */}
          <div className="flex flex-wrap items-center gap-2">
            <span className="inline-flex items-center gap-1.5 rounded-md border border-indigo-400/35 bg-indigo-500/20 px-2.5 py-0.5 text-[11px] font-semibold tracking-wide text-indigo-200 uppercase">
              <CategoryIcon className="h-3 w-3" />
              <span>{active.section ?? "Featured"}</span>
            </span>

            {active.rating && (
              <span className="inline-flex items-center gap-1 rounded-md border border-amber-400/30 bg-[#09090b]/80 px-2 py-0.5 text-[11px] font-semibold text-amber-300 tabular-nums">
                <Star className="h-3 w-3 fill-current" />
                <span>{active.rating}</span>
              </span>
            )}

            <span className="rounded-md border border-white/15 bg-[#09090b]/75 px-2 py-0.5 text-[11px] font-semibold text-zinc-200 tabular-nums">
              {active.quality}
            </span>

            {audioLangs.length > 0 && (
              <span
                title={`Audio: ${audioLangs.join(", ")}`}
                className="inline-flex items-center gap-1 rounded-md border border-white/15 bg-[#09090b]/75 px-2 py-0.5 text-[11px] font-semibold text-zinc-200"
              >
                <Volume2 className="h-3 w-3 text-indigo-300" />
                <span>
                  Audio: {audioLangs.slice(0, 3).join(", ")}
                  {audioLangs.length > 3 ? ` +${audioLangs.length - 3}` : ""}
                </span>
              </span>
            )}
          </div>

          <h2 className="line-clamp-2 text-[26px] leading-tight font-bold tracking-tight text-white lg:text-[32px]">
            {active.title}
          </h2>

          <p className="truncate text-[13px] font-medium text-zinc-300">
            {metaParts.join(" · ")}
          </p>

          {active.description && (
            <p className="line-clamp-2 max-w-lg text-[13px] leading-relaxed text-zinc-300/85">
              {active.description}
            </p>
          )}

          {/* CloudStream-style actions: open detail & favorite */}
          <div
            onClick={(e) => e.stopPropagation()}
            className="flex flex-wrap items-center gap-2.5 pt-1"
          >
            <button
              type="button"
              onClick={() => onOpenDetail(active)}
              className="inline-flex h-10 items-center gap-2 rounded-lg bg-[#6366f1] px-5 text-[13px] font-semibold text-white shadow-lg transition-colors hover:bg-[#4f46e5] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-white"
            >
              <Info className="h-4 w-4" />
              <span>View Details</span>
            </button>

            <button
              type="button"
              onClick={() => onToggleFavorite(active)}
              aria-pressed={active.isFavorite}
              className="inline-flex h-10 items-center gap-1.5 rounded-lg border border-white/15 bg-[#18181b]/80 px-4 text-[13px] font-medium text-[#fafafa] backdrop-blur-sm transition-colors hover:border-white/30 hover:bg-[#27272a] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
            >
              {active.isFavorite ? (
                <Check className="h-4 w-4 text-indigo-400" />
              ) : (
                <Plus className="h-4 w-4 text-zinc-300" />
              )}
              <span>{active.isFavorite ? "In My List" : "My List"}</span>
            </button>
          </div>
        </div>

        {/* Crisp framed portrait poster when showing ambient blurred poster backdrop */}
        {!validBackdrop && validPoster && (
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              onOpenDetail(active);
            }}
            aria-label={`Inspect ${active.title}`}
            className="hidden shrink-0 overflow-hidden rounded-xl border border-white/15 bg-[#18181b] shadow-2xl transition-transform duration-150 hover:scale-[1.02] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 md:block"
          >
            <img
              src={validPoster}
              alt={active.title}
              onError={() => markFailed(validPoster)}
              className="h-[245px] lg:h-[290px] aspect-[2/3] object-cover"
            />
          </button>
        )}
      </div>

      {/* Carousel navigation controls */}
      {items.length > 1 && (
        <>
          <div
            onClick={(e) => e.stopPropagation()}
            className="absolute top-4 right-5 z-20 flex items-center gap-1.5"
          >
            <button
              type="button"
              onClick={() => cycle(-1)}
              aria-label="Previous featured title"
              className="flex h-8 w-8 items-center justify-center rounded-lg border border-white/15 bg-[#09090b]/70 text-zinc-200 backdrop-blur-sm transition-colors hover:bg-[#18181b] hover:text-white focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
            >
              <ChevronLeft className="h-4 w-4" />
            </button>
            <button
              type="button"
              onClick={() => cycle(1)}
              aria-label="Next featured title"
              className="flex h-8 w-8 items-center justify-center rounded-lg border border-white/15 bg-[#09090b]/70 text-zinc-200 backdrop-blur-sm transition-colors hover:bg-[#18181b] hover:text-white focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
            >
              <ChevronRight className="h-4 w-4" />
            </button>
          </div>

          <div
            role="tablist"
            aria-label="Featured slides"
            onClick={(e) => e.stopPropagation()}
            className="absolute right-6 bottom-4 z-20 flex items-center gap-1.5"
          >
            {items.map((slide, idx) => (
              <button
                key={`${slide.pluginId}:${slide.itemId}`}
                type="button"
                role="tab"
                aria-selected={idx === activeIdx}
                aria-label={`Show ${slide.title}`}
                onClick={() => setActiveIdx(idx)}
                className={`h-1.5 rounded-full transition-all ${
                  idx === activeIdx
                    ? "w-5 bg-[#6366f1]"
                    : "w-1.5 bg-white/35 hover:bg-white/60"
                }`}
              />
            ))}
          </div>
        </>
      )}
    </section>
  );
}
