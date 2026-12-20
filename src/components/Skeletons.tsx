import type { AspectRatio } from "../types/media";

export function MediaGridSkeleton({
  count = 8,
  aspectRatio = "16:9",
}: {
  count?: number;
  aspectRatio?: AspectRatio;
}) {
  const minWidthClass =
    aspectRatio === "2:3"
      ? "grid-cols-[repeat(auto-fill,minmax(170px,1fr))]"
      : "grid-cols-[repeat(auto-fill,minmax(230px,1fr))]";

  return (
    <div className={`grid gap-4 ${minWidthClass}`} aria-busy="true" aria-label="Loading catalog">
      {Array.from({ length: count }).map((_, idx) => (
        <div
          key={idx}
          className="overflow-hidden rounded-xl border border-[#27272a] bg-[#18181b]"
        >
          <div
            className={`w-full animate-pulse bg-[#27272a]/70 ${
              aspectRatio === "2:3" ? "aspect-[2/3]" : "aspect-video"
            }`}
          />
          <div className="space-y-2 p-3">
            <div className="h-4 w-3/4 animate-pulse rounded bg-[#27272a]" />
            <div className="h-3 w-1/2 animate-pulse rounded bg-[#27272a]/70" />
          </div>
        </div>
      ))}
    </div>
  );
}

export function HistoryListSkeleton({ count = 4 }: { count?: number }) {
  return (
    <div className="space-y-3" aria-busy="true" aria-label="Loading watch history">
      {Array.from({ length: count }).map((_, idx) => (
        <div
          key={idx}
          className="flex items-center gap-4 rounded-xl border border-[#27272a] bg-[#18181b] p-3"
        >
          <div className="aspect-video w-28 shrink-0 animate-pulse rounded-md bg-[#27272a]" />
          <div className="flex-1 space-y-2">
            <div className="h-4 w-48 animate-pulse rounded bg-[#27272a]" />
            <div className="h-3 w-32 animate-pulse rounded bg-[#27272a]/70" />
          </div>
          <div className="h-9 w-24 shrink-0 animate-pulse rounded-lg bg-[#27272a]" />
        </div>
      ))}
    </div>
  );
}
