import { Bookmark, Film, Radio, Sparkles, Star, Tv, Volume2 } from "lucide-react";
import { memo, useState } from "react";
import { formatProgressPct, getTitleInitials } from "../lib/format";
import { formatCompactAudioBadge, resolveItemAudioLanguages } from "../lib/languages";
import type { AspectRatio, CatalogItem } from "../types/media";

interface MediaCardProps {
  item: CatalogItem;
  aspectRatio: AspectRatio;
  onOpenDetail: (item: CatalogItem) => void;
}

export const MediaCard = memo(function MediaCard({
  item,
  aspectRatio,
  onOpenDetail,
}: MediaCardProps) {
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

  return (
    <article className="card-auto group relative flex flex-col overflow-hidden rounded-xl border border-[#27272a] bg-[#18181b] transition-[border-color,transform] duration-150 ease-out hover:border-[#3f3f46]">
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
        {/* Aspect-locked poster container (CLS = 0) */}
        <div
          className={`relative w-full overflow-hidden bg-[#111114] ${
            aspectRatio === "2:3" ? "aspect-[2/3]" : "aspect-video"
          }`}
        >
          {showImage ? (
            <img
              src={item.posterUrl}
              alt={item.title}
              loading="lazy"
              decoding="async"
              onError={() => setImgFailed(true)}
              className="h-full w-full object-cover transition-transform duration-150 ease-out group-hover:scale-[1.02]"
            />
          ) : (
            <div className="flex h-full w-full flex-col items-center justify-center gap-2 bg-[#141418] px-4 transition-transform duration-150 ease-out group-hover:scale-[1.02]">
              <div className="flex h-10 w-10 items-center justify-center rounded-xl border border-[#27272a] bg-[#18181b] text-[#71717a]">
                <CategoryIcon className="h-5 w-5" />
              </div>
              <span className="font-mono text-[11px] font-semibold tracking-wider text-[#71717a]">
                {getTitleInitials(item.title)}
              </span>
            </div>
          )}

          {/* Quality badge */}
          <span className="absolute top-2.5 left-2.5 rounded-md border border-[#3f3f46] bg-[#09090b]/85 px-1.5 py-0.5 text-[11px] font-semibold tracking-tight text-[#fafafa] tabular-nums">
            {item.quality}
          </span>

          {/* Favorite badge */}
          {item.isFavorite && (
            <span
              title="Favorited"
              className="absolute top-2.5 right-2.5 flex h-6 w-6 items-center justify-center rounded-md border border-indigo-500/40 bg-[#09090b]/85 text-indigo-400"
            >
              <Bookmark className="h-3.5 w-3.5 fill-current" />
            </span>
          )}

          {/* Audio language badge */}
          {audioBadge && (
            <span
              title={`Audio: ${audioLangs.join(", ")}`}
              className={`absolute left-2.5 inline-flex max-w-[calc(100%-5rem)] items-center gap-1 rounded-md border border-[#3f3f46] bg-[#09090b]/85 px-1.5 py-0.5 text-[10px] font-semibold text-zinc-100 ${
                progressPct > 0 ? "bottom-3" : "bottom-2.5"
              }`}
            >
              <Volume2 className="h-2.5 w-2.5 shrink-0 text-indigo-300" />
              <span className="truncate">{audioBadge}</span>
            </span>
          )}

          {/* Rating badge */}
          {item.rating && (
            <span className="absolute right-2.5 bottom-2.5 inline-flex items-center gap-0.5 rounded-md border border-[#3f3f46] bg-[#09090b]/85 px-1.5 py-0.5 text-[11px] font-semibold text-amber-300 tabular-nums">
              <Star className="h-3 w-3 fill-current" />
              <span>{item.rating}</span>
            </span>
          )}

          {/* Optional progress track */}
          {progressPct > 0 && (
            <div className="absolute right-0 bottom-0 left-0 h-1 bg-[#27272a]">
              <div
                className="h-full bg-[#6366f1]"
                style={{ width: `${item.completed ? 100 : progressPct}%` }}
              />
            </div>
          )}
        </div>

        {/* Metadata body */}
        <div className="flex flex-1 flex-col justify-between gap-1 p-3">
          <h3 className="line-clamp-1 text-[14px] font-semibold text-[#fafafa]">
            {item.title}
          </h3>
          <div className="flex items-center justify-between gap-2 text-[12px] text-[#a1a1aa]">
            <span className="truncate">{item.pluginName}</span>
            <span className="shrink-0 tabular-nums text-[#71717a]">
              {item.durationLabel ?? (item.year ? String(item.year) : item.category)}
            </span>
          </div>
        </div>
      </div>
    </article>
  );
});
