import { ArrowLeft, Compass, Film, Languages, Loader2, RefreshCw } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { EmptyState } from "../components/EmptyState";
import { HomeHeroBanner } from "../components/HomeHeroBanner";
import { LanguageFilterBanner } from "../components/LanguageFilterBanner";
import { MediaGrid } from "../components/MediaGrid";
import { ContinueWatchingRail, MediaRail } from "../components/MediaRail";
import { MediaGridSkeleton } from "../components/Skeletons";
import { buildGenreRails } from "../lib/genres";
import { UNTAGGED_LANGUAGE_FILTER } from "../lib/languages";
import { parseIpcError } from "../lib/tauri";
import { useAppStore } from "../store/useAppStore";
import type { CatalogItem } from "../types/media";

export function BrowseView() {
  const {
    bootstrapping,
    catalogLoading,
    catalog,
    history,
    repositories,
    settings,
    debouncedQuery,
    categoryFilter,
    languageFilter,
    untaggedLanguageCount,
    languageScanProgress,
    openDetail,
    toggleItemFavorite,
    refreshRepository,
    setCategoryFilter,
    setIncludeUntaggedInLanguageFilter,
    detectCatalogLanguages,
    resetFilters,
    setActiveView,
    restoreDemo,
    pushToast,
  } = useAppStore();

  const [activeSection, setActiveSection] = useState<string | null>(null);
  const [refreshingRows, setRefreshingRows] = useState(false);
  const [visibleRailCount, setVisibleRailCount] = useState(4);
  const railSentinelRef = useRef<HTMLDivElement | null>(null);

  const handleOpenDetail = useCallback(
    (item: CatalogItem) => {
      openDetail(item.pluginId, item.itemId);
    },
    [openDetail]
  );

  useEffect(() => {
    if (debouncedQuery || categoryFilter !== "all" || languageFilter !== "all") {
      setActiveSection(null);
      setVisibleRailCount(4);
    }
  }, [debouncedQuery, categoryFilter, languageFilter]);

  const continueItems = useMemo(
    () =>
      history
        .filter((h) => !h.completed && (h.positionSecs >= 10 || h.durationSecs > 0))
        .slice(0, 12),
    [history]
  );

  const liveItems = useMemo(
    () => catalog.filter((item) => item.category === "live"),
    [catalog]
  );

  const sectionRails = useMemo(() => buildGenreRails(catalog), [catalog]);

  const heroItems = useMemo(() => {
    const nonLive = catalog.filter((c) => c.category !== "live");
    const candidates = nonLive.length > 0 ? nonLive : catalog;
    const withArtwork = candidates.filter((c) => Boolean(c.backdropUrl || c.posterUrl));
    const nonDemoWithArtwork = withArtwork.filter((c) => c.pluginId !== "winstream-demo");
    const pool =
      nonDemoWithArtwork.length > 0
        ? nonDemoWithArtwork
        : withArtwork.length > 0
          ? withArtwork
          : candidates;
    return pool.slice(0, 6);
  }, [catalog]);

  const refreshableRepos = useMemo(
    () => repositories.filter((repo) => repo.enabled && Boolean(repo.sourceUrl)),
    [repositories]
  );

  const staleStremioRepos = useMemo(
    () =>
      repositories.filter((repo) => {
        if (!repo.enabled || repo.sourceType !== "stremio") return false;
        const repoItems = catalog.filter((c) => c.pluginId === repo.id);
        return (
          repoItems.length > 0 &&
          repoItems.every((c) => !(c.genres && c.genres.length > 0) && !c.section?.trim())
        );
      }),
    [catalog, repositories]
  );

  const activeSectionGroup = useMemo(
    () => (activeSection ? sectionRails.find((r) => r.key === activeSection) ?? null : null),
    [activeSection, sectionRails]
  );

  const hasEnabledRepo = repositories.some((r) => r.enabled);
  const isDiscoveryMode =
    !debouncedQuery &&
    categoryFilter === "all" &&
    languageFilter === "all" &&
    !activeSectionGroup;

  useEffect(() => {
    const el = railSentinelRef.current;
    if (!el || !isDiscoveryMode || visibleRailCount >= sectionRails.length) return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) {
          setVisibleRailCount((prev) => Math.min(sectionRails.length, prev + 4));
        }
      },
      { rootMargin: "600px 0px" }
    );
    observer.observe(el);
    return () => observer.disconnect();
  }, [isDiscoveryMode, sectionRails.length, visibleRailCount]);

  const gridItems = activeSectionGroup ? activeSectionGroup.items : catalog;
  const categoryTitle =
    categoryFilter === "movies"
      ? "Movies"
      : categoryFilter === "series"
        ? "Series"
        : categoryFilter === "anime"
          ? "Anime"
          : categoryFilter === "live"
            ? "Live Channels"
            : null;
  const filterTitleParts = [
    debouncedQuery ? `Results for "${debouncedQuery}"` : null,
    categoryTitle,
    languageFilter === UNTAGGED_LANGUAGE_FILTER
      ? "Untagged Language"
      : languageFilter !== "all"
        ? languageFilter
        : null,
  ].filter(Boolean);
  const gridTitle = activeSectionGroup
    ? activeSectionGroup.title
    : filterTitleParts.length > 0
      ? filterTitleParts.join(" · ")
      : "Home / Browse";

  const handleRefreshStaleRows = async () => {
    const targets = staleStremioRepos.length > 0 ? staleStremioRepos : refreshableRepos;
    if (refreshingRows || targets.length === 0) return;
    setRefreshingRows(true);
    try {
      for (const repo of targets) {
        await refreshRepository(repo.id);
      }
    } finally {
      setRefreshingRows(false);
    }
  };

  if (bootstrapping || catalogLoading) {
    return (
      <div className="space-y-6">
        <div className="h-[300px] w-full animate-pulse rounded-2xl border border-[#27272a] bg-[#18181b]" />
        <MediaGridSkeleton aspectRatio={settings.preferredAspectRatio} />
      </div>
    );
  }

  if (catalog.length === 0) {
    if (!hasEnabledRepo) {
      return (
        <EmptyState
          icon={Film}
          title="No active catalog items"
          description="Enable an installed repository or restore the verified public HLS demo streams."
          actionLabel="Manage Plugins"
          onAction={() => setActiveView("plugins")}
          secondaryLabel="Restore Demo Streams"
          onSecondary={() => void restoreDemo()}
        />
      );
    }
    const showUntaggedFallback =
      languageFilter !== "all" &&
      languageFilter !== UNTAGGED_LANGUAGE_FILTER &&
      untaggedLanguageCount > 0;
    return (
      <EmptyState
        icon={Compass}
        title="No matching streams"
        description={
          showUntaggedFallback
            ? `${untaggedLanguageCount} catalog titles don't have language metadata yet.`
            : "Try clearing your search query, category, or language filter."
        }
        actionLabel={showUntaggedFallback ? "Detect Languages" : "Reset Filters"}
        onAction={
          showUntaggedFallback ? () => void detectCatalogLanguages() : resetFilters
        }
        secondaryLabel={showUntaggedFallback ? "Include Untagged" : undefined}
        onSecondary={
          showUntaggedFallback ? () => setIncludeUntaggedInLanguageFilter(true) : undefined
        }
      />
    );
  }

  const isScanningLanguages = languageScanProgress !== null;
  const scanBtnLabel = languageScanProgress
    ? languageScanProgress.total > 0
      ? `Scanning ${languageScanProgress.scanned}/${languageScanProgress.total}...`
      : "Scanning..."
    : "Detect Languages";

  if (isDiscoveryMode) {
    return (
      <div className="space-y-7 pb-4">
        <h1 className="sr-only">Home / Browse</h1>

        <HomeHeroBanner
          items={heroItems}
          onOpenDetail={handleOpenDetail}
          onToggleFavorite={(item) =>
            void toggleItemFavorite(item.pluginId, item.itemId).catch((err) =>
              pushToast("error", "Favorite update failed", parseIpcError(err).message)
            )
          }
        />

        {/* Horizontal Genre Quick-Jump Bar */}
        {sectionRails.length > 0 && (
          <div className="flex items-center justify-between gap-3">
            <div
              role="navigation"
              aria-label="Browse genres"
              className="scrollbar-none flex min-w-0 flex-1 items-center gap-2 overflow-x-auto py-0.5"
            >
              <span className="inline-flex h-8 shrink-0 items-center rounded-lg bg-[#6366f1] px-3 text-[12px] font-semibold text-white">
                All Genres ({sectionRails.length})
              </span>
              {sectionRails.map((rail) => (
                <button
                  key={`pill-${rail.key}`}
                  type="button"
                  onClick={() => setActiveSection(rail.key)}
                  className="inline-flex h-8 shrink-0 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#18181b] px-3 text-[12px] font-medium text-[#a1a1aa] transition-colors hover:border-[#3f3f46] hover:bg-[#1f1f23] hover:text-[#fafafa] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
                >
                  <span>{rail.title}</span>
                  <span className="text-[11px] text-[#71717a] tabular-nums">
                    {rail.items.length}
                  </span>
                </button>
              ))}
            </div>

            <div className="flex shrink-0 items-center gap-2">
              {(untaggedLanguageCount > 0 || isScanningLanguages) && (
                <button
                  type="button"
                  disabled={isScanningLanguages}
                  onClick={() => void detectCatalogLanguages()}
                  title="Detect audio languages from Stremio/Cinemeta metadata"
                  className="inline-flex h-8 shrink-0 items-center gap-1.5 rounded-lg border border-indigo-500/35 bg-indigo-500/10 px-3 text-[12px] font-medium text-indigo-200 transition-colors hover:bg-indigo-500/20 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 disabled:opacity-60"
                >
                  {isScanningLanguages ? (
                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  ) : (
                    <Languages className="h-3.5 w-3.5" />
                  )}
                  <span>{scanBtnLabel}</span>
                </button>
              )}

              {refreshableRepos.length > 0 && (
                <button
                  type="button"
                  disabled={refreshingRows}
                  onClick={() => void handleRefreshStaleRows()}
                  title="Refresh addon catalogs & genre metadata"
                  className="inline-flex h-8 shrink-0 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#18181b] px-3 text-[12px] font-medium text-[#a1a1aa] transition-colors hover:border-[#3f3f46] hover:bg-[#1f1f23] hover:text-[#fafafa] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 disabled:opacity-60"
                >
                  <RefreshCw className={`h-3.5 w-3.5 ${refreshingRows ? "animate-spin" : ""}`} />
                  <span>{refreshingRows ? "Syncing..." : "Sync Genres"}</span>
                </button>
              )}
            </div>
          </div>
        )}

        {staleStremioRepos.length > 0 && (
          <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-indigo-500/25 bg-[#18181b] px-4 py-3">
            <div className="min-w-0">
              <p className="text-[13px] font-medium text-[#fafafa]">
                Load genres &amp; metadata for installed Stremio addons
              </p>
              <p className="text-[12px] text-[#a1a1aa]">
                Refresh installed Stremio addons once to load genres, backdrops, and IMDb ratings.
              </p>
            </div>
            <button
              type="button"
              disabled={refreshingRows}
              onClick={() => void handleRefreshStaleRows()}
              className="inline-flex h-8 shrink-0 items-center gap-1.5 rounded-lg bg-[#6366f1] px-3.5 text-[12px] font-semibold text-white transition-colors hover:bg-[#4f46e5] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-400 disabled:opacity-60"
            >
              <RefreshCw className={`h-3.5 w-3.5 ${refreshingRows ? "animate-spin" : ""}`} />
              <span>{refreshingRows ? "Refreshing..." : "Refresh Metadata"}</span>
            </button>
          </div>
        )}

        {continueItems.length > 0 && (
          <ContinueWatchingRail
            items={continueItems}
            onOpenDetail={(entry) => openDetail(entry.pluginId, entry.itemId)}
            onSeeAll={() => setActiveView("history")}
          />
        )}

        {liveItems.length > 0 && (
          <MediaRail
            title="Live Now"
            items={liveItems}
            aspectRatio="16:9"
            isLive
            onOpenDetail={handleOpenDetail}
            onSeeAll={() => setCategoryFilter("live")}
          />
        )}

        {sectionRails.slice(0, visibleRailCount).map((rail) => (
          <div key={rail.key} className="rail-auto">
            <MediaRail
              title={rail.title}
              items={rail.items}
              aspectRatio={rail.aspectRatio}
              onOpenDetail={handleOpenDetail}
              onSeeAll={() => setActiveSection(rail.key)}
            />
          </div>
        ))}

        {visibleRailCount < sectionRails.length && (
          <div ref={railSentinelRef} className="h-4" aria-hidden="true" />
        )}
      </div>
    );
  }

  return (
    <section aria-labelledby="browse-heading" className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div className="flex items-center gap-2.5">
          {activeSectionGroup && (
            <button
              type="button"
              onClick={() => setActiveSection(null)}
              className="inline-flex h-8 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#18181b] px-2.5 text-[12px] font-medium text-[#fafafa] transition-colors hover:border-[#3f3f46] hover:bg-[#1f1f23] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
            >
              <ArrowLeft className="h-3.5 w-3.5" />
              <span>Home</span>
            </button>
          )}
          <h1 id="browse-heading" className="text-[20px] font-semibold text-[#fafafa]">
            {gridTitle}
          </h1>
          <span className="rounded-md border border-[#27272a] bg-[#18181b] px-2 py-0.5 text-[11px] font-semibold text-[#a1a1aa] tabular-nums">
            {gridItems.length}
          </span>
        </div>

        <button
          type="button"
          onClick={() => {
            setActiveSection(null);
            resetFilters();
          }}
          className="text-[12px] font-medium text-indigo-400 hover:text-indigo-300"
        >
          Back to Home
        </button>
      </div>

      {!activeSectionGroup && <LanguageFilterBanner />}

      <MediaGrid
        items={gridItems}
        aspectRatio={activeSectionGroup?.aspectRatio}
      />
    </section>
  );
}
