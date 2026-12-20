import { Search } from "lucide-react";
import { EmptyState } from "../components/EmptyState";
import { LanguageFilterBanner } from "../components/LanguageFilterBanner";
import { MediaGrid } from "../components/MediaGrid";
import { MediaGridSkeleton } from "../components/Skeletons";
import { UNTAGGED_LANGUAGE_FILTER } from "../lib/languages";
import { useAppStore } from "../store/useAppStore";

export function SearchView() {
  const {
    bootstrapping,
    catalogLoading,
    catalog,
    debouncedQuery,
    categoryFilter,
    languageFilter,
    settings,
    resetFilters,
    searchInputRef,
  } = useAppStore();

  const hasFilters =
    Boolean(debouncedQuery) || categoryFilter !== "all" || languageFilter !== "all";

  return (
    <section aria-labelledby="search-heading" className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div className="flex items-center gap-2.5">
          <h1 id="search-heading" className="text-[20px] font-semibold text-[#fafafa]">
            Search
          </h1>
          <span className="rounded-md border border-[#27272a] bg-[#18181b] px-2 py-0.5 text-[11px] font-semibold text-[#a1a1aa] tabular-nums">
            {catalog.length}
          </span>
        </div>

        {hasFilters && (
          <button
            type="button"
            onClick={resetFilters}
            className="h-8 rounded-lg border border-[#27272a] bg-[#18181b] px-3 text-[12px] font-medium text-[#fafafa] hover:bg-[#1f1f23]"
          >
            Clear filters
          </button>
        )}
      </div>

      {(debouncedQuery || languageFilter !== "all") && (
        <p className="text-[13px] text-[#a1a1aa]">
          Showing matches
          {debouncedQuery ? (
            <>
              {" "}
              for <span className="font-medium text-[#fafafa]">"{debouncedQuery}"</span>
            </>
          ) : null}
          {categoryFilter !== "all" ? ` in ${categoryFilter}` : ""}
          {languageFilter === UNTAGGED_LANGUAGE_FILTER
            ? " (Untagged)"
            : languageFilter !== "all"
              ? ` (${languageFilter})`
              : ""}.
        </p>
      )}

      <LanguageFilterBanner />

      {bootstrapping || catalogLoading ? (
        <MediaGridSkeleton aspectRatio={settings.preferredAspectRatio} />
      ) : catalog.length === 0 ? (
        <EmptyState
          icon={Search}
          title="No matching streams"
          description="No streams in your enabled repositories matched this query."
          actionLabel={hasFilters ? "Reset Filters" : "Focus Search"}
          onAction={() => {
            if (hasFilters) {
              resetFilters();
            } else {
              searchInputRef.current?.focus();
            }
          }}
        />
      ) : (
        <MediaGrid items={catalog} />
      )}
    </section>
  );
}
