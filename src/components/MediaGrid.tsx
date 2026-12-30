import { useCallback, useEffect, useRef, useState } from "react";
import { useAppStore } from "../store/useAppStore";
import type { AspectRatio, CatalogItem } from "../types/media";
import { MediaCard } from "./MediaCard";

interface MediaGridProps {
  items: CatalogItem[];
  aspectRatio?: AspectRatio;
}

const INITIAL_GRID_COUNT = 48;
const GRID_STEP = 48;

export function MediaGrid({ items, aspectRatio }: MediaGridProps) {
  const { settings, openDetail } = useAppStore();
  const effectiveRatio = aspectRatio ?? settings.preferredAspectRatio;
  const [visibleCount, setVisibleCount] = useState(INITIAL_GRID_COUNT);
  const sentinelRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    setVisibleCount(INITIAL_GRID_COUNT);
  }, [items]);

  useEffect(() => {
    const el = sentinelRef.current;
    if (!el || visibleCount >= items.length) return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) {
          setVisibleCount((prev) => Math.min(items.length, prev + GRID_STEP));
        }
      },
      { rootMargin: "600px 0px" }
    );
    observer.observe(el);
    return () => observer.disconnect();
  }, [items.length, visibleCount]);

  const handleOpenDetail = useCallback(
    (target: CatalogItem) => {
      openDetail(target.pluginId, target.itemId);
    },
    [openDetail]
  );

  const visibleItems = items.slice(0, visibleCount);
  const remaining = items.length - visibleItems.length;

  const gridClass =
    effectiveRatio === "2:3"
      ? "grid-cols-2 sm:grid-cols-[repeat(auto-fill,minmax(170px,1fr))]"
      : "grid-cols-1 sm:grid-cols-[repeat(auto-fill,minmax(230px,1fr))]";

  return (
    <div className="space-y-4">
      <div className={`grid gap-3 sm:gap-4 ${gridClass}`}>
        {visibleItems.map((item) => (
          <MediaCard
            key={`${item.pluginId}:${item.itemId}`}
            item={item}
            aspectRatio={effectiveRatio}
            onOpenDetail={handleOpenDetail}
          />
        ))}
      </div>

      {remaining > 0 && (
        <div ref={sentinelRef} className="flex justify-center py-2">
          <button
            type="button"
            onClick={() => setVisibleCount((prev) => Math.min(items.length, prev + GRID_STEP))}
            className="h-9 rounded-lg border border-[#27272a] bg-[#18181b] px-4 text-[12px] font-medium text-[#a1a1aa] transition-colors hover:border-[#3f3f46] hover:bg-[#1f1f23] hover:text-[#fafafa] active:scale-[0.97]"
          >
            Load more ({remaining} remaining)
          </button>
        </div>
      )}
    </div>
  );
}
