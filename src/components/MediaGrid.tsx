import { useAppStore } from "../store/useAppStore";
import type { AspectRatio, CatalogItem } from "../types/media";
import { MediaCard } from "./MediaCard";

interface MediaGridProps {
  items: CatalogItem[];
  aspectRatio?: AspectRatio;
}

export function MediaGrid({ items, aspectRatio }: MediaGridProps) {
  const { settings, openDetail } = useAppStore();
  const effectiveRatio = aspectRatio ?? settings.preferredAspectRatio;

  const gridClass =
    effectiveRatio === "2:3"
      ? "grid-cols-[repeat(auto-fill,minmax(170px,1fr))]"
      : "grid-cols-[repeat(auto-fill,minmax(230px,1fr))]";

  return (
    <div className={`grid gap-4 ${gridClass}`}>
      {items.map((item) => (
        <MediaCard
          key={`${item.pluginId}:${item.itemId}`}
          item={item}
          aspectRatio={effectiveRatio}
          onOpenDetail={(target) => openDetail(target.pluginId, target.itemId)}
        />
      ))}
    </div>
  );
}
