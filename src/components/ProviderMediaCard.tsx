import { Film, Tv } from "lucide-react";
import { memo, useState } from "react";
import { isSeriesMediaItem } from "../lib/providerHelpers";
import type { ProviderMediaItem } from "../lib/tauriApi";

function parseProviderYear(value?: number | string | null): number | undefined {
  if (typeof value === "number") return Number.isFinite(value) ? value : undefined;
  if (!value) return undefined;
  const match = /\b(19|20)\d{2}\b/.exec(value);
  return match ? Number(match[0]) : undefined;
}

interface ProviderMediaCardProps {
  item: ProviderMediaItem;
  onSelect: () => void;
  className?: string;
}

export const ProviderMediaCard = memo(function ProviderMediaCard({
  item,
  onSelect,
  className = "",
}: ProviderMediaCardProps) {
  const [failedPoster, setFailedPoster] = useState<string | null>(null);
  const isSeries = isSeriesMediaItem(item);
  const year = parseProviderYear(item.year);
  const showPoster = Boolean(item.poster) && failedPoster !== item.poster;

  return (
    <button
      type="button"
      onClick={onSelect}
      className={`card-auto group flex flex-col overflow-hidden rounded-xl border border-[#27272a] bg-[#18181b] text-left transition-transform duration-150 hover:-translate-y-0.5 hover:border-[#3f3f46] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 ${className}`}
    >
      <div className="relative aspect-[2/3] w-full overflow-hidden bg-[#111114]">
        {showPoster ? (
          <img
            src={item.poster}
            alt={item.title}
            loading="lazy"
            decoding="async"
            onError={() => setFailedPoster(item.poster ?? null)}
            className="h-full w-full object-cover transition-transform duration-200 group-hover:scale-105"
          />
        ) : (
          <div className="flex h-full w-full items-center justify-center text-[#52525b]">
            {isSeries ? <Tv className="h-8 w-8" /> : <Film className="h-8 w-8" />}
          </div>
        )}
      </div>
      <div className="p-2.5">
        <p className="truncate text-[13px] font-semibold text-[#fafafa]">{item.title}</p>
        <p className="mt-0.5 text-[11px] text-[#71717a]">
          {isSeries ? "Series" : "Movie"}
          {year ? ` · ${year}` : ""}
        </p>
      </div>
    </button>
  );
});
