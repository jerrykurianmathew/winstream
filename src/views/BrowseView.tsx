import {
  ArrowLeft,
  ArrowRight,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  ChevronsDownUp,
  ChevronsUpDown,
  Compass,
  Film,
  Languages,
  Loader2,
  RefreshCw,
  X,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { EmptyState } from "../components/EmptyState";
import { HomeHeroBanner } from "../components/HomeHeroBanner";
import { LanguageFilterBanner } from "../components/LanguageFilterBanner";
import { MediaGrid } from "../components/MediaGrid";
import { ContinueWatchingRail, MediaRail } from "../components/MediaRail";
import { ProviderMediaCard } from "../components/ProviderMediaCard";
import { MediaGridSkeleton } from "../components/Skeletons";
import { isCloudStreamExtension } from "../lib/cloudstreamAndroid";
import { isNsfwContent, normalizeDedupTitleKey } from "../lib/contentFilter";
import {
  buildGenreRails,
  buildUnifiedGenreSummary,
  resolveItemGenres,
  resolveProviderItemGenres,
} from "../lib/genres";
import {
  HOME_PREFS_UPDATED_EVENT,
  clearCachedExtHomeFeeds,
  clearCachedHomeFeeds,
  getCachedExtHomeFeeds,
  getCachedHomeFeeds,
  getCollapsedHomeSections,
  getHideNsfw,
  getHomeSourceFilter,
  getPinnedHomeExtIds,
  isExtHomeFeedCacheStale,
  isHomeFeedCacheStale,
  setCachedExtHomeFeeds,
  setCachedHomeFeeds,
  setCollapsedHomeSections,
  setHomeSourceFilter,
  type ExtHomeFeedBundle,
  type ProviderFeedBundle,
} from "../lib/homePreferences";
import {
  EXTENSIONS_UPDATED_EVENT,
  extGetHomeSections,
  extListInstalled,
  type ExtHomeItem,
  type ExtInstalledEntry,
} from "../types/extensions";
import {
  UNTAGGED_LANGUAGE_FILTER,
  providerItemMatchesLanguage,
} from "../lib/languages";
import {
  isAnimeMediaItem,
  isLiveMediaItem,
  isSeriesMediaItem,
  parseProviderYear,
  pruneByActiveIds,
} from "../lib/providerHelpers";
import { parseIpcError } from "../lib/tauri";
import {
  PROVIDERS_UPDATED_EVENT,
  getProviderFeed,
  listProviders,
  type ProviderInfo,
  type ProviderMediaItem,
} from "../lib/tauriApi";
import { useAppActivity, useAppStore } from "../store/useAppStore";
import { useSyncStore } from "../store/useSyncStore";
import type { CatalogItem } from "../types/media";

interface ApiRail {
  key: string;
  title: string;
  provider: ProviderInfo;
  items: ProviderMediaItem[];
  relatedPool: ProviderMediaItem[];
}

interface ExtRail {
  key: string;
  title: string;
  ext: ExtInstalledEntry;
  items: ExtHomeItem[];
}

interface ExtHomeCardProps {
  item: ExtHomeItem;
  sourceName: string;
  className?: string;
  onSelect: () => void;
}

function ExtHomeCard({ item, sourceName, className = "", onSelect }: ExtHomeCardProps) {
  const [failedPoster, setFailedPoster] = useState<string | null>(null);
  const showPoster = Boolean(item.posterUrl?.trim()) && failedPoster !== item.posterUrl;
  return (
    <button
      type="button"
      onClick={onSelect}
      className={`card-auto group overflow-hidden rounded-xl border border-[#27272a] bg-[#18181b] text-left transition-transform duration-150 hover:-translate-y-0.5 hover:border-[#3f3f46] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 ${className}`}
    >
      <div className="relative aspect-[2/3] w-full overflow-hidden bg-[#111114]">
        {showPoster ? (
          <img
            src={item.posterUrl}
            alt={item.name}
            loading="lazy"
            decoding="async"
            onError={() => setFailedPoster(item.posterUrl || null)}
            className="h-full w-full object-cover transition-transform duration-200 group-hover:scale-105"
          />
        ) : (
          <div className="flex h-full w-full items-center justify-center text-[#52525b]">
            <Film className="h-8 w-8" />
          </div>
        )}
      </div>
      <div className="p-2.5">
        <p className="truncate text-[13px] font-semibold text-[#fafafa]">{item.name}</p>
        <p className="mt-0.5 truncate text-[11px] text-[#71717a]">{sourceName}</p>
      </div>
    </button>
  );
}

interface CollapsibleExtRailProps {
  rail: ExtRail;
  collapsed: boolean;
  onToggleCollapse: () => void;
  onSeeAll: () => void;
  onSelectItem: (item: ExtHomeItem) => void;
}

function CollapsibleExtRail({
  rail,
  collapsed,
  onToggleCollapse,
  onSeeAll,
  onSelectItem,
}: CollapsibleExtRailProps) {
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const showExtBadge = !rail.title.toLowerCase().includes(rail.ext.name.toLowerCase());

  const scrollRail = (direction: -1 | 1) => {
    const el = scrollRef.current;
    if (!el) return;
    const distance = Math.max(280, Math.round(el.clientWidth * 0.8));
    el.scrollBy({ left: direction * distance, behavior: "smooth" });
  };

  return (
    <section className="rail-auto space-y-3" aria-label={rail.title}>
      <div className="flex items-center justify-between gap-2">
        <div className="flex min-w-0 items-center gap-2">
          <button
            type="button"
            onClick={onToggleCollapse}
            aria-expanded={!collapsed}
            aria-label={`${collapsed ? "Expand" : "Collapse"} ${rail.title}`}
            className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg border border-[#27272a] bg-[#18181b] text-[#a1a1aa] transition-colors hover:border-[#3f3f46] hover:text-[#fafafa] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 sm:h-7 sm:w-7"
          >
            {collapsed ? (
              <ChevronRight className="h-4 w-4" />
            ) : (
              <ChevronDown className="h-4 w-4" />
            )}
          </button>
          <button
            type="button"
            onClick={onToggleCollapse}
            className="truncate text-left text-[16px] font-semibold text-[#fafafa] transition-colors hover:text-amber-200 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
          >
            {rail.title}
          </button>
          <span className="shrink-0 rounded bg-amber-500/15 px-1.5 py-0.5 text-[10px] font-semibold text-amber-300">
            CS3
          </span>
          {showExtBadge && (
            <span className="hidden shrink-0 rounded-md border border-[#27272a] bg-[#18181b] px-2 py-0.5 text-[11px] font-medium text-[#a1a1aa] sm:inline-flex">
              {rail.ext.name}
            </span>
          )}
          <span className="shrink-0 rounded-md border border-[#27272a] bg-[#18181b] px-2 py-0.5 text-[11px] font-semibold text-[#a1a1aa] tabular-nums">
            {rail.items.length}
          </span>
        </div>

        <div className="flex shrink-0 items-center gap-1.5">
          {!collapsed && (
            <>
              <button
                type="button"
                onClick={() => scrollRail(-1)}
                aria-label={`Scroll ${rail.title} left`}
                className="flex h-9 w-9 items-center justify-center rounded-lg border border-[#27272a] bg-[#18181b] text-[#a1a1aa] transition-colors hover:border-[#3f3f46] hover:text-[#fafafa] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 sm:h-7 sm:w-7"
              >
                <ChevronLeft className="h-4 w-4" />
              </button>
              <button
                type="button"
                onClick={() => scrollRail(1)}
                aria-label={`Scroll ${rail.title} right`}
                className="flex h-9 w-9 items-center justify-center rounded-lg border border-[#27272a] bg-[#18181b] text-[#a1a1aa] transition-colors hover:border-[#3f3f46] hover:text-[#fafafa] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 sm:h-7 sm:w-7"
              >
                <ChevronRight className="h-4 w-4" />
              </button>
            </>
          )}
          <button
            type="button"
            onClick={onSeeAll}
            aria-label={`View all ${rail.title}`}
            title={`View all in ${rail.title}`}
            className="flex h-9 w-9 items-center justify-center rounded-lg border border-[#27272a] bg-[#18181b] text-[#fafafa] transition-colors hover:border-amber-500/50 hover:bg-amber-500/15 hover:text-amber-300 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 sm:h-7 sm:w-7"
          >
            <ArrowRight className="h-4 w-4" />
          </button>
        </div>
      </div>

      {!collapsed && (
        <div
          ref={scrollRef}
          className="scrollbar-none flex gap-3 overflow-x-auto pb-2 pt-0.5"
        >
          {rail.items.map((item) => (
            <ExtHomeCard
              key={`${rail.key}-${item.url}`}
              item={item}
              sourceName={rail.ext.name}
              className="w-[152px] shrink-0 sm:w-[168px]"
              onSelect={() => onSelectItem(item)}
            />
          ))}
        </div>
      )}
    </section>
  );
}

interface CollapsibleApiRailProps {
  rail: ApiRail;
  collapsed: boolean;
  onToggleCollapse: () => void;
  onSeeAll: () => void;
  onSelectItem: (item: ProviderMediaItem) => void;
}

function CollapsibleApiRail({
  rail,
  collapsed,
  onToggleCollapse,
  onSeeAll,
  onSelectItem,
}: CollapsibleApiRailProps) {
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const showProviderBadge = !rail.title.includes(rail.provider.name);

  const scrollRail = (direction: -1 | 1) => {
    const el = scrollRef.current;
    if (!el) return;
    const distance = Math.max(280, Math.round(el.clientWidth * 0.8));
    el.scrollBy({ left: direction * distance, behavior: "smooth" });
  };

  return (
    <section className="rail-auto space-y-3" aria-label={rail.title}>
      <div className="flex items-center justify-between gap-2">
        <div className="flex min-w-0 items-center gap-2">
          <button
            type="button"
            onClick={onToggleCollapse}
            aria-expanded={!collapsed}
            aria-label={`${collapsed ? "Expand" : "Collapse"} ${rail.title}`}
            className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg border border-[#27272a] bg-[#18181b] text-[#a1a1aa] transition-colors hover:border-[#3f3f46] hover:text-[#fafafa] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 sm:h-7 sm:w-7"
          >
            {collapsed ? (
              <ChevronRight className="h-4 w-4" />
            ) : (
              <ChevronDown className="h-4 w-4" />
            )}
          </button>
          <button
            type="button"
            onClick={onToggleCollapse}
            className="truncate text-left text-[16px] font-semibold text-[#fafafa] transition-colors hover:text-indigo-200 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
          >
            {rail.title}
          </button>
          {showProviderBadge && (
            <span className="shrink-0 rounded-md border border-indigo-500/25 bg-indigo-500/10 px-2 py-0.5 text-[11px] font-medium text-indigo-200">
              {rail.provider.name}
            </span>
          )}
          <span className="shrink-0 rounded-md border border-[#27272a] bg-[#18181b] px-2 py-0.5 text-[11px] font-semibold text-[#a1a1aa] tabular-nums">
            {rail.items.length}
          </span>
        </div>

        <div className="flex shrink-0 items-center gap-1.5">
          {!collapsed && (
            <>
              <button
                type="button"
                onClick={() => scrollRail(-1)}
                aria-label={`Scroll ${rail.title} left`}
                className="flex h-9 w-9 items-center justify-center rounded-lg border border-[#27272a] bg-[#18181b] text-[#a1a1aa] transition-colors hover:border-[#3f3f46] hover:text-[#fafafa] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 sm:h-7 sm:w-7"
              >
                <ChevronLeft className="h-4 w-4" />
              </button>
              <button
                type="button"
                onClick={() => scrollRail(1)}
                aria-label={`Scroll ${rail.title} right`}
                className="flex h-9 w-9 items-center justify-center rounded-lg border border-[#27272a] bg-[#18181b] text-[#a1a1aa] transition-colors hover:border-[#3f3f46] hover:text-[#fafafa] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 sm:h-7 sm:w-7"
              >
                <ChevronRight className="h-4 w-4" />
              </button>
            </>
          )}
          <button
            type="button"
            onClick={onSeeAll}
            aria-label={`View all ${rail.title}`}
            title={`View all in ${rail.title}`}
            className="flex h-9 w-9 items-center justify-center rounded-lg border border-[#27272a] bg-[#18181b] text-[#fafafa] transition-colors hover:border-indigo-500/50 hover:bg-indigo-500/15 hover:text-indigo-300 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 sm:h-7 sm:w-7"
          >
            <ArrowRight className="h-4 w-4" />
          </button>
        </div>
      </div>

      {!collapsed && (
        <div
          ref={scrollRef}
          className="scrollbar-none flex gap-3 overflow-x-auto pb-2 pt-0.5"
        >
          {rail.items.map((item) => (
            <ProviderMediaCard
              key={`${rail.key}-${item.id}`}
              item={item}
              className="w-[152px] shrink-0 sm:w-[168px]"
              onSelect={() => onSelectItem(item)}
            />
          ))}
        </div>
      )}
    </section>
  );
}

function preferPosterItems(items: ProviderMediaItem[]): ProviderMediaItem[] {
  const withPoster = items.filter((item) => Boolean(item.poster?.trim()));
  return withPoster.length > 0 ? withPoster : items;
}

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
    includeUntaggedInLanguageFilter,
    untaggedLanguageCount,
    openDetail,
    openProviderDetail,
    openExtensionDetail,
    openHistoryDetail,
    resumeHistoryItem,
    markHistoryItemWatched,
    deleteHistoryItem,
    toggleItemFavorite,
    refreshRepository,
    setCategoryFilter,
    setIncludeUntaggedInLanguageFilter,
    setProviderLanguageItems,
    detectCatalogLanguages,
    resetFilters,
    loadDefaultCatalog,
    setActiveView,
    pushToast,
  } = useAppStore();
  const { languageScanProgress, playingItemId } = useAppActivity();
  const {
    activeSyncProfile,
    activeProfilePlaylists,
    upsertSyncedPlaylistItem,
    softDeleteSyncedPlaylistItem,
    setSyncModalOpen,
  } = useSyncStore();

  const initialCache = useMemo(() => getCachedHomeFeeds(), []);
  const initialExtCache = useMemo(() => getCachedExtHomeFeeds(), []);

  const [activeGenre, setActiveGenre] = useState<string | null>(null);
  const [activeApiRailKey, setActiveApiRailKey] = useState<string | null>(null);
  const [activeExtRailKey, setActiveExtRailKey] = useState<string | null>(null);
  const [drilldownSort, setDrilldownSort] = useState<"default" | "rating" | "year" | "az">(
    "default"
  );
  const [refreshingRows, setRefreshingRows] = useState(false);
  const [visibleRailCount, setVisibleRailCount] = useState(4);
  const [visibleApiRailCount, setVisibleApiRailCount] = useState(4);
  const [visibleExtRailCount, setVisibleExtRailCount] = useState(4);
  const railSentinelRef = useRef<HTMLDivElement | null>(null);
  const apiRailSentinelRef = useRef<HTMLDivElement | null>(null);
  const extRailSentinelRef = useRef<HTMLDivElement | null>(null);

  const [hideNsfw, setHideNsfwState] = useState<boolean>(() => getHideNsfw());
  const [sourceFilter, setSourceFilterState] = useState<string>(() => getHomeSourceFilter());
  const [collapsedSections, setCollapsedSectionsState] = useState<Record<string, boolean>>(
    () => getCollapsedHomeSections()
  );

  const [feedBundles, setFeedBundles] = useState<ProviderFeedBundle[]>(
    () => initialCache?.bundles ?? []
  );
  const [hasFeedProviders, setHasFeedProviders] = useState<boolean>(
    () => initialCache?.hasFeedProviders ?? false
  );
  const [apiFeedError, setApiFeedError] = useState<string | null>(null);
  const [apiFeedsLoading, setApiFeedsLoading] = useState<boolean>(() => !initialCache);
  const feedLoadSeqRef = useRef(0);

  const [extFeedBundles, setExtFeedBundles] = useState<ExtHomeFeedBundle[]>(
    () => initialExtCache?.bundles ?? []
  );
  const [hasExtFeeds, setHasExtFeeds] = useState<boolean>(
    () => initialExtCache?.hasExtFeeds ?? false
  );
  const [extFeedsLoading, setExtFeedsLoading] = useState<boolean>(false);
  const extFeedLoadSeqRef = useRef(0);

  useEffect(() => {
    const syncPrefs = () => {
      setHideNsfwState(getHideNsfw());
      setSourceFilterState(getHomeSourceFilter());
      setCollapsedSectionsState(getCollapsedHomeSections());
    };
    window.addEventListener(HOME_PREFS_UPDATED_EVENT, syncPrefs);
    return () => window.removeEventListener(HOME_PREFS_UPDATED_EVENT, syncPrefs);
  }, []);

  useEffect(() => {
    const onAndroidBack = (e: Event) => {
      if (activeExtRailKey) {
        e.preventDefault();
        setActiveExtRailKey(null);
        return;
      }
      if (activeApiRailKey) {
        e.preventDefault();
        setActiveApiRailKey(null);
        return;
      }
      if (activeGenre) {
        e.preventDefault();
        setActiveGenre(null);
      }
    };
    window.addEventListener("winstream:android-back", onAndroidBack);
    return () => window.removeEventListener("winstream:android-back", onAndroidBack);
  }, [activeApiRailKey, activeExtRailKey, activeGenre]);

  const loadApiFeeds = useCallback(async (force = false) => {
    const cached = getCachedHomeFeeds();
    if (!force && cached && !isHomeFeedCacheStale(cached)) {
      setFeedBundles(cached.bundles);
      setHasFeedProviders(cached.hasFeedProviders);
      setApiFeedsLoading(false);
      return;
    }

    const seq = ++feedLoadSeqRef.current;
    if (!cached || force) {
      setApiFeedsLoading(true);
    }
    setApiFeedError(null);
    try {
      const providers = await listProviders();
      if (seq !== feedLoadSeqRef.current) return;
      const activeIds = new Set(providers.map((p) => p.id));
      setFeedBundles((cur) => pruneByActiveIds(cur, (b) => b.provider.id, activeIds));
      const feedProviders = providers.filter(
        (p) => p.hasHome || p.hasMovies || p.hasSeries
      );
      setHasFeedProviders(feedProviders.length > 0);
      if (feedProviders.length === 0) {
        setFeedBundles([]);
        setCachedHomeFeeds({
          bundles: [],
          hasFeedProviders: false,
          fetchedAt: Date.now(),
        });
        return;
      }
      const errors: string[] = [];
      const results = await Promise.allSettled(
        feedProviders.map(async (provider): Promise<ProviderFeedBundle> => {
          const [homeRes, moviesRes, seriesRes] = await Promise.allSettled([
            provider.hasHome ? getProviderFeed(provider.id, "home") : Promise.resolve([]),
            provider.hasMovies ? getProviderFeed(provider.id, "movies") : Promise.resolve([]),
            provider.hasSeries ? getProviderFeed(provider.id, "series") : Promise.resolve([]),
          ]);
          const collectErr = (label: string, r: PromiseSettledResult<ProviderMediaItem[]>) => {
            if (r.status === "rejected") {
              errors.push(
                `${provider.name} ${label}: ${r.reason instanceof Error ? r.reason.message : String(r.reason)}`
              );
            }
          };
          collectErr("home", homeRes);
          collectErr("movies", moviesRes);
          collectErr("series", seriesRes);
          return {
            provider,
            home: homeRes.status === "fulfilled" ? homeRes.value : [],
            movies: moviesRes.status === "fulfilled" ? moviesRes.value : [],
            series: seriesRes.status === "fulfilled" ? seriesRes.value : [],
          };
        })
      );
      if (seq !== feedLoadSeqRef.current) return;
      const nextBundles: ProviderFeedBundle[] = [];
      for (const res of results) {
        if (res.status === "fulfilled") {
          nextBundles.push(res.value);
        }
      }
      setFeedBundles(nextBundles);
      setCachedHomeFeeds({
        bundles: nextBundles,
        hasFeedProviders: true,
        fetchedAt: Date.now(),
      });
      if (errors.length > 0) {
        setApiFeedError(errors[0] ?? null);
      }
    } catch (err: unknown) {
      if (seq !== feedLoadSeqRef.current) return;
      if (!cached) {
        setFeedBundles([]);
      }
      setApiFeedError(err instanceof Error ? err.message : String(err));
    } finally {
      if (seq === feedLoadSeqRef.current) {
        setApiFeedsLoading(false);
      }
    }
  }, []);

  useEffect(() => {
    void loadApiFeeds(false);
    const onUpdated = () => {
      clearCachedHomeFeeds();
      void loadApiFeeds(true);
    };
    window.addEventListener(PROVIDERS_UPDATED_EVENT, onUpdated);
    return () => window.removeEventListener(PROVIDERS_UPDATED_EVENT, onUpdated);
  }, [loadApiFeeds]);

  const loadExtFeeds = useCallback(async (force = false) => {
    const cached = getCachedExtHomeFeeds();
    if (!force && cached && !isExtHomeFeedCacheStale(cached)) {
      setExtFeedBundles(cached.bundles);
      setHasExtFeeds(cached.hasExtFeeds);
      setExtFeedsLoading(false);
      return;
    }

    const seq = ++extFeedLoadSeqRef.current;
    if (!cached || force) {
      setExtFeedsLoading(true);
    }
    try {
      const installed = await extListInstalled();
      if (seq !== extFeedLoadSeqRef.current) return;
      const hideNsfwPref = getHideNsfw();
      const pinnedIds = getPinnedHomeExtIds();
      const pinnedIndex = new Map(pinnedIds.map((id, idx) => [id, idx]));
      const cs3Plugins = installed
        .filter(
          (e) =>
            e.enabled !== false &&
            isCloudStreamExtension(e) &&
            (!hideNsfwPref || !e.isNsfw)
        )
        .sort((a, b) => {
          const aPin = pinnedIndex.get(a.id) ?? Number.MAX_SAFE_INTEGER;
          const bPin = pinnedIndex.get(b.id) ?? Number.MAX_SAFE_INTEGER;
          if (aPin !== bPin) return aPin - bPin;
          const aHasTypes = (a.supportedTypes?.length ?? 0) > 0 ? 0 : 1;
          const bHasTypes = (b.supportedTypes?.length ?? 0) > 0 ? 0 : 1;
          if (aHasTypes !== bHasTypes) return aHasTypes - bHasTypes;
          return a.name.localeCompare(b.name);
        })
        .slice(0, 10);
      setHasExtFeeds(cs3Plugins.length > 0);
      if (cs3Plugins.length === 0) {
        setExtFeedBundles([]);
        setCachedExtHomeFeeds({
          bundles: [],
          hasExtFeeds: false,
          fetchedAt: Date.now(),
        });
        return;
      }

      const slots: Array<ExtHomeFeedBundle | null> = cs3Plugins.map(() => null);
      const CONCURRENCY = 4;
      let cursor = 0;
      const worker = async (): Promise<void> => {
        while (seq === extFeedLoadSeqRef.current && cursor < cs3Plugins.length) {
          const idx = cursor;
          cursor += 1;
          const ext = cs3Plugins[idx];
          if (!ext) continue;
          try {
            const sections = await extGetHomeSections(ext.id);
            if (sections.length > 0) {
              slots[idx] = { ext, sections };
            }
          } catch {
            // Skip failing plugin without blocking other home feeds
          }
        }
      };
      await Promise.all(
        Array.from({ length: Math.min(CONCURRENCY, cs3Plugins.length) }, () => worker())
      );
      if (seq !== extFeedLoadSeqRef.current) return;
      const nextBundles = slots.filter((b): b is ExtHomeFeedBundle => b !== null);
      setExtFeedBundles(nextBundles);
      setCachedExtHomeFeeds({
        bundles: nextBundles,
        hasExtFeeds: true,
        fetchedAt: Date.now(),
      });
    } catch {
      if (seq !== extFeedLoadSeqRef.current) return;
    } finally {
      if (seq === extFeedLoadSeqRef.current) {
        setExtFeedsLoading(false);
      }
    }
  }, []);

  useEffect(() => {
    void loadExtFeeds(false);
    const onExtUpdated = () => {
      clearCachedExtHomeFeeds();
      void loadExtFeeds(true);
    };
    window.addEventListener(EXTENSIONS_UPDATED_EVENT, onExtUpdated);
    return () => window.removeEventListener(EXTENSIONS_UPDATED_EVENT, onExtUpdated);
  }, [loadExtFeeds]);

  const sanitizedExtFeedBundles = useMemo<ExtHomeFeedBundle[]>(() => {
    if (!hideNsfw) return extFeedBundles;
    return extFeedBundles
      .filter((bundle) => !bundle.ext.isNsfw)
      .map((bundle) => ({
        ext: bundle.ext,
        sections: bundle.sections
          .map((sec) => ({
            name: sec.name,
            items: sec.items.filter(
              (item) => !item.isNsfw && !isNsfwContent({ title: item.name })
            ),
          }))
          .filter((sec) => sec.items.length > 0),
      }))
      .filter((bundle) => bundle.sections.length > 0);
  }, [extFeedBundles, hideNsfw]);

  const sanitizedCatalog = useMemo(
    () => (hideNsfw ? catalog.filter((item) => !isNsfwContent(item)) : catalog),
    [catalog, hideNsfw]
  );

  const sanitizedFeedBundles = useMemo<ProviderFeedBundle[]>(() => {
    if (!hideNsfw) return feedBundles;
    return feedBundles.map((bundle) => ({
      provider: bundle.provider,
      home: bundle.home.filter((item) => !isNsfwContent(item)),
      movies: bundle.movies.filter((item) => !isNsfwContent(item)),
      series: bundle.series.filter((item) => !isNsfwContent(item)),
    }));
  }, [feedBundles, hideNsfw]);

  // Publish deduplicated native API feed items to the store so the TopBar language dropdown populates
  useEffect(() => {
    const items: CatalogItem[] = [];
    const seen = new Set<string>();
    for (const bundle of sanitizedFeedBundles) {
      for (const item of [...bundle.home, ...bundle.movies, ...bundle.series]) {
        const key = `${bundle.provider.id}:${item.id}`;
        if (seen.has(key)) continue;
        seen.add(key);
        items.push({
          pluginId: `provider:${bundle.provider.id}`,
          pluginName: bundle.provider.name,
          itemId: item.id,
          title: item.title,
          category: isSeriesMediaItem(item) ? "series" : "movies",
          posterUrl: item.poster,
          aspectRatio: "2:3",
          quality: "HLS",
          streamType: "hls",
          year: parseProviderYear(item.year),
          externalIds: {},
          genres: item.genres,
          section: item.section ?? undefined,
          audioLanguages: item.language ? [item.language] : undefined,
          isFavorite: false,
          completed: false,
        });
      }
    }
    setProviderLanguageItems(items);
  }, [sanitizedFeedBundles, setProviderLanguageItems]);

  useEffect(() => {
    return () => {
      setProviderLanguageItems([]);
    };
  }, [setProviderLanguageItems]);

  const availableSources = useMemo(() => {
    const list: Array<{ id: string; label: string }> = [
      { id: "all", label: "All Sources" },
    ];
    for (const bundle of sanitizedExtFeedBundles) {
      list.push({ id: `ext:${bundle.ext.id}`, label: `${bundle.ext.name} · CS3` });
    }
    for (const bundle of sanitizedFeedBundles) {
      const count = bundle.home.length + bundle.movies.length + bundle.series.length;
      if (count > 0) {
        list.push({ id: `provider:${bundle.provider.id}`, label: bundle.provider.name });
      }
    }
    if (sanitizedCatalog.length > 0) {
      list.push({ id: "catalog", label: "Local Catalog" });
    }
    return list;
  }, [sanitizedCatalog.length, sanitizedExtFeedBundles, sanitizedFeedBundles]);

  const effectiveSourceFilter = useMemo(() => {
    if (sourceFilter === "all") return "all";
    return availableSources.some((s) => s.id === sourceFilter) ? sourceFilter : "all";
  }, [availableSources, sourceFilter]);

  useEffect(() => {
    if (sourceFilter !== effectiveSourceFilter) {
      setHomeSourceFilter(effectiveSourceFilter);
    }
  }, [effectiveSourceFilter, sourceFilter]);

  const visibleCatalog = useMemo(
    () =>
      effectiveSourceFilter === "all" || effectiveSourceFilter === "catalog"
        ? sanitizedCatalog
        : [],
    [effectiveSourceFilter, sanitizedCatalog]
  );

  const visibleFeedBundles = useMemo(() => {
    if (effectiveSourceFilter === "all") return sanitizedFeedBundles;
    if (effectiveSourceFilter === "catalog" || effectiveSourceFilter.startsWith("ext:")) {
      return [];
    }
    if (effectiveSourceFilter.startsWith("provider:")) {
      const targetId = effectiveSourceFilter.slice("provider:".length);
      return sanitizedFeedBundles.filter((b) => b.provider.id === targetId);
    }
    return sanitizedFeedBundles;
  }, [effectiveSourceFilter, sanitizedFeedBundles]);

  const visibleExtFeedBundles = useMemo(() => {
    if (effectiveSourceFilter === "all") return sanitizedExtFeedBundles;
    if (effectiveSourceFilter.startsWith("ext:")) {
      const targetId = effectiveSourceFilter.slice("ext:".length);
      return sanitizedExtFeedBundles.filter((b) => b.ext.id === targetId);
    }
    return [];
  }, [effectiveSourceFilter, sanitizedExtFeedBundles]);

  const providerRelatedPools = useMemo(() => {
    const pools = new Map<string, ProviderMediaItem[]>();
    for (const bundle of sanitizedFeedBundles) {
      const seen = new Set<string>();
      const pool: ProviderMediaItem[] = [];
      for (const item of [...bundle.home, ...bundle.movies, ...bundle.series]) {
        if (seen.has(item.id)) continue;
        seen.add(item.id);
        pool.push(item);
      }
      pools.set(bundle.provider.id, pool);
    }
    return pools;
  }, [sanitizedFeedBundles]);

  const openProviderCard = useCallback(
    (provider: ProviderInfo, item: ProviderMediaItem) => {
      openProviderDetail(provider, item, {
        backLabel: "Back to Home",
        relatedItems: providerRelatedPools.get(provider.id) ?? [],
      });
    },
    [openProviderDetail, providerRelatedPools]
  );

  const apiHeroData = useMemo(() => {
    const lookup = new Map<string, { provider: ProviderInfo; item: ProviderMediaItem }>();
    const candidates: Array<{ provider: ProviderInfo; item: ProviderMediaItem }> = [];
    const seen = new Set<string>();

    const pushList = (provider: ProviderInfo, list: ProviderMediaItem[]) => {
      for (const item of list) {
        const key = `${provider.id}:${item.id}`;
        if (seen.has(key)) continue;
        seen.add(key);
        candidates.push({ provider, item });
      }
    };

    for (const bundle of visibleFeedBundles) {
      pushList(bundle.provider, bundle.home);
    }
    for (const bundle of visibleFeedBundles) {
      pushList(bundle.provider, bundle.movies);
      pushList(bundle.provider, bundle.series);
    }

    const withPoster = candidates.filter((entry) => Boolean(entry.item.poster?.trim()));
    const pool = (withPoster.length > 0 ? withPoster : candidates).slice(0, 6);

    const catalogItems: CatalogItem[] = pool.map(({ provider, item }) => {
      const pluginId = `provider:${provider.id}`;
      lookup.set(`${pluginId}:${item.id}`, { provider, item });
      const isSeries = isSeriesMediaItem(item);
      const isFav = activeProfilePlaylists.some(
        (entry) =>
          entry.playlist_name === "Favorites" &&
          entry.provider_id === provider.id &&
          entry.media_id === item.id
      );
      return {
        pluginId,
        pluginName: provider.name,
        itemId: item.id,
        title: item.title,
        category: isSeries ? "series" : "movies",
        posterUrl: item.poster,
        backdropUrl: undefined,
        aspectRatio: "2:3",
        quality: "HLS",
        streamType: "hls",
        year: parseProviderYear(item.year),
        externalIds: {},
        genres: item.genres,
        section: item.section ?? undefined,
        audioLanguages: item.language ? [item.language] : undefined,
        isFavorite: isFav,
        completed: false,
      };
    });

    return { catalogItems, lookup };
  }, [activeProfilePlaylists, visibleFeedBundles]);

  const extHeroData = useMemo(() => {
    const lookup = new Map<string, { ext: ExtInstalledEntry; item: ExtHomeItem }>();
    const candidates: Array<{ ext: ExtInstalledEntry; item: ExtHomeItem }> = [];
    const seen = new Set<string>();
    for (const bundle of visibleExtFeedBundles) {
      for (const sec of bundle.sections) {
        for (const item of sec.items) {
          const key = `${bundle.ext.id}:${item.url}`;
          if (seen.has(key)) continue;
          seen.add(key);
          candidates.push({ ext: bundle.ext, item });
        }
      }
    }
    const withPoster = candidates.filter((entry) => Boolean(entry.item.posterUrl?.trim()));
    const pool = (withPoster.length > 0 ? withPoster : candidates).slice(0, 6);
    const catalogItems: CatalogItem[] = pool.map(({ ext, item }) => {
      const pluginId = `ext:${ext.id}`;
      lookup.set(`${pluginId}:${item.url}`, { ext, item });
      const cat =
        item.mediaType === "series"
          ? "series"
          : item.mediaType === "anime"
            ? "anime"
            : item.mediaType === "live"
              ? "live"
              : "movies";
      return {
        pluginId,
        pluginName: ext.name,
        itemId: item.url,
        title: item.name,
        category: cat,
        posterUrl: item.posterUrl,
        backdropUrl: undefined,
        aspectRatio: "2:3",
        quality: "HLS",
        streamType: "hls",
        externalIds: {},
        isFavorite: false,
        completed: false,
      };
    });
    return { catalogItems, lookup };
  }, [visibleExtFeedBundles]);

  const handleOpenDetail = useCallback(
    (item: CatalogItem) => {
      const extMatch = extHeroData.lookup.get(`${item.pluginId}:${item.itemId}`);
      if (extMatch) {
        openExtensionDetail(extMatch.ext, extMatch.item.url, extMatch.item.name, {
          itemPoster: extMatch.item.posterUrl || undefined,
          backLabel: "Back to Home",
        });
        return;
      }
      const apiMatch = apiHeroData.lookup.get(`${item.pluginId}:${item.itemId}`);
      if (apiMatch) {
        openProviderCard(apiMatch.provider, apiMatch.item);
        return;
      }
      openDetail(item.pluginId, item.itemId);
    },
    [apiHeroData.lookup, extHeroData.lookup, openDetail, openExtensionDetail, openProviderCard]
  );

  const handleHeroToggleFavorite = useCallback(
    (item: CatalogItem) => {
      const extMatch = extHeroData.lookup.get(`${item.pluginId}:${item.itemId}`);
      if (extMatch) {
        openExtensionDetail(extMatch.ext, extMatch.item.url, extMatch.item.name, {
          itemPoster: extMatch.item.posterUrl || undefined,
          backLabel: "Back to Home",
        });
        return;
      }
      const apiMatch = apiHeroData.lookup.get(`${item.pluginId}:${item.itemId}`);
      if (apiMatch) {
        if (!activeSyncProfile) {
          pushToast("info", "Sign in to save favorites from API feeds");
          setSyncModalOpen(true);
          return;
        }
        const existing = activeProfilePlaylists.find(
          (entry) =>
            entry.playlist_name === "Favorites" &&
            entry.provider_id === apiMatch.provider.id &&
            entry.media_id === apiMatch.item.id
        );
        if (existing) {
          softDeleteSyncedPlaylistItem(existing.id);
          pushToast("info", "Removed from Favorites");
        } else {
          upsertSyncedPlaylistItem({
            playlist_name: "Favorites",
            provider_id: apiMatch.provider.id,
            media_id: apiMatch.item.id,
            title: apiMatch.item.title,
            poster_url: apiMatch.item.poster ?? null,
            media_type: isSeriesMediaItem(apiMatch.item) ? "series" : "movies",
          });
          pushToast("info", "Saved to Favorites");
        }
        return;
      }
      void toggleItemFavorite(item.pluginId, item.itemId).catch((err) =>
        pushToast("error", "Favorite update failed", parseIpcError(err).message)
      );
    },
    [
      activeProfilePlaylists,
      activeSyncProfile,
      apiHeroData.lookup,
      extHeroData.lookup,
      openExtensionDetail,
      pushToast,
      setSyncModalOpen,
      softDeleteSyncedPlaylistItem,
      toggleItemFavorite,
      upsertSyncedPlaylistItem,
    ]
  );

  useEffect(() => {
    if (debouncedQuery || categoryFilter !== "all" || languageFilter !== "all") {
      setActiveGenre(null);
      setActiveApiRailKey(null);
      setActiveExtRailKey(null);
      setVisibleRailCount(4);
      setVisibleApiRailCount(4);
      setVisibleExtRailCount(4);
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
    () => visibleCatalog.filter((item) => item.category === "live"),
    [visibleCatalog]
  );

  const sectionRails = useMemo(() => buildGenreRails(visibleCatalog), [visibleCatalog]);

  const heroItems = useMemo(() => {
    const nonLive = visibleCatalog.filter((c) => c.category !== "live");
    const candidates = nonLive.length > 0 ? nonLive : visibleCatalog;
    const withArtwork = candidates.filter((c) => Boolean(c.backdropUrl || c.posterUrl));
    const pool = withArtwork.length > 0 ? withArtwork : candidates;
    return pool.slice(0, 6);
  }, [visibleCatalog]);

  const effectiveHeroItems = useMemo(() => {
    if (effectiveSourceFilter === "catalog") {
      return heroItems;
    }
    if (effectiveSourceFilter.startsWith("ext:")) {
      return extHeroData.catalogItems;
    }
    if (effectiveSourceFilter.startsWith("provider:")) {
      return apiHeroData.catalogItems;
    }
    // Blend CloudStream, API, and local catalog hero items, deduplicated by normalized title
    const blended: CatalogItem[] = [];
    const seenTitles = new Set<string>();
    const pushCandidate = (candidate: CatalogItem | undefined) => {
      if (!candidate || blended.length >= 6) return;
      const key = normalizeDedupTitleKey(
        candidate.title,
        candidate.year,
        candidate.category === "series"
      );
      if (seenTitles.has(key)) return;
      seenTitles.add(key);
      blended.push(candidate);
    };
    const maxLen = Math.max(
      extHeroData.catalogItems.length,
      apiHeroData.catalogItems.length,
      heroItems.length
    );
    for (let i = 0; i < maxLen && blended.length < 6; i += 1) {
      pushCandidate(extHeroData.catalogItems[i]);
      pushCandidate(apiHeroData.catalogItems[i]);
      pushCandidate(heroItems[i]);
    }
    return blended;
  }, [apiHeroData.catalogItems, effectiveSourceFilter, extHeroData.catalogItems, heroItems]);

  const refreshableRepos = useMemo(
    () => repositories.filter((repo) => repo.enabled && Boolean(repo.sourceUrl)),
    [repositories]
  );

  const staleStremioRepos = useMemo(
    () =>
      repositories.filter((repo) => {
        if (!repo.enabled || repo.sourceType !== "stremio") return false;
        const repoItems = sanitizedCatalog.filter((c) => c.pluginId === repo.id);
        return (
          repoItems.length > 0 &&
          repoItems.every((c) => !(c.genres && c.genres.length > 0) && !c.section?.trim())
        );
      }),
    [sanitizedCatalog, repositories]
  );

  const apiRails = useMemo<ApiRail[]>(() => {
    const rails: ApiRail[] = [];
    for (const bundle of visibleFeedBundles) {
      const shownTitles = new Set<string>();
      const relatedPool = providerRelatedPools.get(bundle.provider.id) ?? [];

      if (bundle.home.length > 0) {
        const sections = new Map<string, ProviderMediaItem[]>();
        const fallbackTitle = `Trending · ${bundle.provider.name}`;
        for (const item of bundle.home) {
          const sectionTitle = item.section?.trim() || fallbackTitle;
          let bucket = sections.get(sectionTitle);
          if (!bucket) {
            bucket = [];
            sections.set(sectionTitle, bucket);
          }
          bucket.push(item);
        }
        let secIdx = 0;
        for (const [sectionTitle, rawItems] of sections.entries()) {
          const deduped: ProviderMediaItem[] = [];
          for (const item of rawItems) {
            const key = normalizeDedupTitleKey(item.title, item.year, isSeriesMediaItem(item));
            if (shownTitles.has(key)) continue;
            shownTitles.add(key);
            deduped.push(item);
          }
          const filtered = preferPosterItems(deduped);
          if (filtered.length === 0) continue;
          rails.push({
            key: `api-${bundle.provider.id}-home-${secIdx++}-${sectionTitle}`,
            title: sectionTitle,
            provider: bundle.provider,
            items: filtered,
            relatedPool,
          });
        }
      }

      if (bundle.movies.length > 0) {
        const remaining: ProviderMediaItem[] = [];
        for (const item of bundle.movies) {
          if (isSeriesMediaItem(item) || isLiveMediaItem(item)) continue;
          const key = normalizeDedupTitleKey(item.title, item.year, false);
          if (shownTitles.has(key)) continue;
          shownTitles.add(key);
          remaining.push(item);
        }
        const filtered = preferPosterItems(remaining);
        if (filtered.length > 0) {
          rails.push({
            key: `api-${bundle.provider.id}-movies`,
            title: `Movies · ${bundle.provider.name}`,
            provider: bundle.provider,
            items: filtered,
            relatedPool,
          });
        }
      }

      if (bundle.series.length > 0) {
        const remaining: ProviderMediaItem[] = [];
        for (const item of bundle.series) {
          if (isLiveMediaItem(item)) continue;
          const key = normalizeDedupTitleKey(item.title, item.year, true);
          if (shownTitles.has(key)) continue;
          shownTitles.add(key);
          remaining.push(item);
        }
        const filtered = preferPosterItems(remaining);
        if (filtered.length > 0) {
          rails.push({
            key: `api-${bundle.provider.id}-series`,
            title: `Series · ${bundle.provider.name}`,
            provider: bundle.provider,
            items: filtered,
            relatedPool,
          });
        }
      }
    }
    return rails;
  }, [providerRelatedPools, visibleFeedBundles]);

  const activeApiRail = useMemo(
    () => (activeApiRailKey ? apiRails.find((r) => r.key === activeApiRailKey) ?? null : null),
    [activeApiRailKey, apiRails]
  );

  const extRails = useMemo<ExtRail[]>(() => {
    const rails: ExtRail[] = [];
    for (const bundle of visibleExtFeedBundles) {
      const shownTitles = new Set<string>();
      bundle.sections.forEach((sec, secIdx) => {
        const deduped: ExtHomeItem[] = [];
        for (const item of sec.items) {
          const key = normalizeDedupTitleKey(
            item.name,
            undefined,
            item.mediaType === "series"
          );
          if (shownTitles.has(key)) continue;
          shownTitles.add(key);
          deduped.push(item);
        }
        const withPoster = deduped.filter((item) => Boolean(item.posterUrl?.trim()));
        const items = withPoster.length > 0 ? withPoster : deduped;
        if (items.length === 0) return;
        rails.push({
          key: `ext-${bundle.ext.id}-${secIdx}-${sec.name}`,
          title: sec.name,
          ext: bundle.ext,
          items,
        });
      });
    }
    return rails;
  }, [visibleExtFeedBundles]);

  const activeExtRail = useMemo(
    () => (activeExtRailKey ? extRails.find((r) => r.key === activeExtRailKey) ?? null : null),
    [activeExtRailKey, extRails]
  );

  const totalExtFeedItems = useMemo(
    () =>
      sanitizedExtFeedBundles.reduce(
        (sum, b) => sum + b.sections.reduce((s, sec) => s + sec.items.length, 0),
        0
      ),
    [sanitizedExtFeedBundles]
  );

  const filteredExtCategoryGroups = useMemo(() => {
    const trimmedQuery = debouncedQuery.trim().toLowerCase();
    if (categoryFilter === "all" && languageFilter === "all" && !trimmedQuery) {
      return [];
    }
    const groups: Array<{ ext: ExtInstalledEntry; items: ExtHomeItem[] }> = [];
    for (const bundle of visibleExtFeedBundles) {
      const extLang =
        bundle.ext.lang &&
        bundle.ext.lang.toLowerCase() !== "all" &&
        bundle.ext.lang.toLowerCase() !== "multi"
          ? bundle.ext.lang
          : undefined;
      const seen = new Set<string>();
      const matched: ExtHomeItem[] = [];
      for (const sec of bundle.sections) {
        for (const item of sec.items) {
          if (seen.has(item.url)) continue;
          const mType = (item.mediaType ?? "movie").toLowerCase();
          if (categoryFilter === "movies" && mType !== "movie") continue;
          if (categoryFilter === "series" && mType !== "series") continue;
          if (categoryFilter === "anime" && mType !== "anime") continue;
          if (categoryFilter === "live" && mType !== "live") continue;
          if (
            trimmedQuery &&
            !item.name.toLowerCase().includes(trimmedQuery) &&
            !sec.name.toLowerCase().includes(trimmedQuery)
          ) {
            continue;
          }
          if (
            languageFilter !== "all" &&
            !providerItemMatchesLanguage(
              {
                title: item.name,
                language: extLang,
                section: sec.name,
              },
              languageFilter,
              includeUntaggedInLanguageFilter
            )
          ) {
            continue;
          }
          seen.add(item.url);
          matched.push(item);
        }
      }
      if (matched.length > 0) groups.push({ ext: bundle.ext, items: matched });
    }
    return groups;
  }, [
    categoryFilter,
    debouncedQuery,
    includeUntaggedInLanguageFilter,
    languageFilter,
    visibleExtFeedBundles,
  ]);

  const filteredExtTotal = useMemo(
    () => filteredExtCategoryGroups.reduce((sum, g) => sum + g.items.length, 0),
    [filteredExtCategoryGroups]
  );

  // Build unified Genre pill counts across local catalog, API feeds, and CS3 home feeds
  const unifiedGenreSummary = useMemo(
    () =>
      buildUnifiedGenreSummary(
        visibleCatalog,
        visibleFeedBundles,
        visibleExtFeedBundles
      ),
    [visibleCatalog, visibleExtFeedBundles, visibleFeedBundles]
  );
  const unifiedGenres = unifiedGenreSummary.genres;
  const totalUnifiedGenreItems = unifiedGenreSummary.totalItems;

  const activeGenreExtGroups = useMemo(() => {
    if (!activeGenre) return [];
    const groups: Array<{ ext: ExtInstalledEntry; items: ExtHomeItem[] }> = [];
    for (const bundle of visibleExtFeedBundles) {
      const seen = new Set<string>();
      const matched: ExtHomeItem[] = [];
      for (const sec of bundle.sections) {
        for (const item of sec.items) {
          if ((item.mediaType ?? "movie").toLowerCase() === "live") continue;
          if (seen.has(item.url)) continue;
          seen.add(item.url);
          const genres = unifiedGenreSummary.extItemGenres.get(
            `${bundle.ext.id}:${item.url}`
          );
          if (genres?.includes(activeGenre)) {
            matched.push(item);
          }
        }
      }
      if (matched.length > 0) {
        groups.push({ ext: bundle.ext, items: matched });
      }
    }
    return groups;
  }, [activeGenre, unifiedGenreSummary.extItemGenres, visibleExtFeedBundles]);

  const activeGenreExtTotal = useMemo(
    () => activeGenreExtGroups.reduce((sum, g) => sum + g.items.length, 0),
    [activeGenreExtGroups]
  );

  const activeGenreCatalogItems = useMemo(() => {
    if (!activeGenre) return [];
    return visibleCatalog.filter(
      (item) =>
        item.category !== "live" &&
        resolveItemGenres(item).slice(0, 6).includes(activeGenre)
    );
  }, [activeGenre, visibleCatalog]);

  const activeGenreApiGroups = useMemo(() => {
    if (!activeGenre) return [];
    const groups: Array<{ provider: ProviderInfo; items: ProviderMediaItem[] }> = [];
    for (const bundle of visibleFeedBundles) {
      const seen = new Set<string>();
      const matched: ProviderMediaItem[] = [];
      for (const item of [...bundle.home, ...bundle.movies, ...bundle.series]) {
        if (seen.has(item.id)) continue;
        seen.add(item.id);
        if (isLiveMediaItem(item)) continue;
        if (resolveProviderItemGenres(item).slice(0, 6).includes(activeGenre)) {
          matched.push(item);
        }
      }
      if (matched.length > 0) {
        groups.push({ provider: bundle.provider, items: matched });
      }
    }
    return groups;
  }, [activeGenre, visibleFeedBundles]);

  const activeGenreApiTotal = useMemo(
    () => activeGenreApiGroups.reduce((sum, g) => sum + g.items.length, 0),
    [activeGenreApiGroups]
  );

  const totalApiFeedItems = useMemo(
    () =>
      sanitizedFeedBundles.reduce(
        (sum, bundle) => sum + bundle.home.length + bundle.movies.length + bundle.series.length,
        0
      ),
    [sanitizedFeedBundles]
  );

  const filteredApiCategoryGroups = useMemo(() => {
    if (categoryFilter === "all" && languageFilter === "all") return [];
    const groups: Array<{
      provider: ProviderInfo;
      items: ProviderMediaItem[];
    }> = [];
    for (const bundle of visibleFeedBundles) {
      let candidates: ProviderMediaItem[];
      if (categoryFilter === "movies") {
        candidates = [...bundle.movies, ...bundle.home].filter(
          (item) =>
            !isSeriesMediaItem(item) && !isLiveMediaItem(item) && !isAnimeMediaItem(item)
        );
      } else if (categoryFilter === "series") {
        candidates = [...bundle.series, ...bundle.home].filter(
          (item) => isSeriesMediaItem(item) && !isAnimeMediaItem(item)
        );
      } else if (categoryFilter === "anime") {
        candidates = [...bundle.home, ...bundle.series, ...bundle.movies].filter(
          isAnimeMediaItem
        );
      } else if (categoryFilter === "live") {
        candidates = [...bundle.home, ...bundle.movies, ...bundle.series].filter(
          isLiveMediaItem
        );
      } else {
        candidates = [...bundle.home, ...bundle.movies, ...bundle.series];
      }
      const seen = new Set<string>();
      const merged: ProviderMediaItem[] = [];
      for (const item of candidates) {
        if (seen.has(item.id)) continue;
        seen.add(item.id);
        if (
          languageFilter !== "all" &&
          !providerItemMatchesLanguage(item, languageFilter, includeUntaggedInLanguageFilter)
        ) {
          continue;
        }
        merged.push(item);
      }
      if (merged.length > 0) {
        groups.push({ provider: bundle.provider, items: merged });
      }
    }
    return groups;
  }, [categoryFilter, visibleFeedBundles, includeUntaggedInLanguageFilter, languageFilter]);

  const filteredApiTotal = useMemo(
    () => filteredApiCategoryGroups.reduce((sum, g) => sum + g.items.length, 0),
    [filteredApiCategoryGroups]
  );

  const hasEnabledRepo = repositories.some((r) => r.enabled);
  const isDiscoveryMode =
    !debouncedQuery &&
    categoryFilter === "all" &&
    languageFilter === "all" &&
    !activeGenre &&
    !activeApiRail &&
    !activeExtRail;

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

  useEffect(() => {
    const el = apiRailSentinelRef.current;
    if (!el || !isDiscoveryMode || visibleApiRailCount >= apiRails.length) return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) {
          setVisibleApiRailCount((prev) => Math.min(apiRails.length, prev + 4));
        }
      },
      { rootMargin: "600px 0px" }
    );
    observer.observe(el);
    return () => observer.disconnect();
  }, [apiRails.length, isDiscoveryMode, visibleApiRailCount]);

  useEffect(() => {
    const el = extRailSentinelRef.current;
    if (!el || !isDiscoveryMode || visibleExtRailCount >= extRails.length) return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) {
          setVisibleExtRailCount((prev) => Math.min(extRails.length, prev + 4));
        }
      },
      { rootMargin: "600px 0px" }
    );
    observer.observe(el);
    return () => observer.disconnect();
  }, [extRails.length, isDiscoveryMode, visibleExtRailCount]);

  const toggleSection = useCallback((key: string) => {
    setCollapsedSectionsState((prev) => {
      const next = { ...prev, [key]: !prev[key] };
      if (!next[key]) delete next[key];
      setCollapsedHomeSections(next);
      return next;
    });
  }, []);

  const allHomeSectionKeys = useMemo(() => {
    const keys: string[] = [];
    if (continueItems.length > 0) keys.push("continue-watching");
    for (const rail of extRails) keys.push(rail.key);
    for (const rail of apiRails) keys.push(rail.key);
    if (liveItems.length > 0) keys.push("live-now");
    for (const rail of sectionRails) keys.push(rail.key);
    return keys;
  }, [apiRails, continueItems.length, extRails, liveItems.length, sectionRails]);

  const allCollapsed =
    allHomeSectionKeys.length > 0 &&
    allHomeSectionKeys.every((key) => Boolean(collapsedSections[key]));

  const handleToggleCollapseAll = useCallback(() => {
    if (allCollapsed) {
      setCollapsedSectionsState({});
      setCollapsedHomeSections({});
    } else {
      const next: Record<string, boolean> = {};
      for (const key of allHomeSectionKeys) {
        next[key] = true;
      }
      setCollapsedSectionsState(next);
      setCollapsedHomeSections(next);
    }
  }, [allCollapsed, allHomeSectionKeys]);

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

  if (
    bootstrapping ||
    catalogLoading ||
    (catalog.length === 0 && apiFeedsLoading && totalExtFeedItems === 0) ||
    (catalog.length === 0 && totalApiFeedItems === 0 && extFeedsLoading && totalExtFeedItems === 0)
  ) {
    return (
      <div className="space-y-6">
        <div className="h-[300px] w-full animate-pulse rounded-2xl border border-[#27272a] bg-[#18181b]" />
        <MediaGridSkeleton aspectRatio={settings.preferredAspectRatio} />
      </div>
    );
  }

  if (sanitizedCatalog.length === 0 && totalApiFeedItems === 0 && totalExtFeedItems === 0) {
    if (hasFeedProviders) {
      return (
        <EmptyState
          icon={Film}
          title="Unable to load API feeds"
          description={apiFeedError ?? "API providers returned 0 items."}
          actionLabel="Retry API Feeds"
          onAction={() => void loadApiFeeds(true)}
          secondaryLabel="Manage Plugins"
          onSecondary={() => setActiveView("plugins")}
        />
      );
    }
    if (!hasEnabledRepo) {
      return (
        <EmptyState
          icon={Film}
          title="No active catalog items"
          description="Load the default Cinemeta catalog, enable an installed repository, or configure a native API provider in Plugins."
          actionLabel="Load Default Catalog"
          onAction={() => void loadDefaultCatalog()}
          secondaryLabel="Manage Plugins"
          onSecondary={() => setActiveView("plugins")}
        />
      );
    }
    const showUntaggedFallback =
      languageFilter !== "all" &&
      languageFilter !== UNTAGGED_LANGUAGE_FILTER &&
      untaggedLanguageCount > 0;
    const trimmedQuery = debouncedQuery.trim();
    const hasActiveFilters =
      Boolean(trimmedQuery) || categoryFilter !== "all" || languageFilter !== "all";
    if (!hasActiveFilters) {
      return (
        <EmptyState
          icon={Film}
          title="No browse catalog items yet"
          description="Your enabled repositories or addons don't list any browse catalog items (stream-only addons only supply playback links when you open a title). Load the default Cinemeta catalog or search live providers instead."
          actionLabel="Load Default Catalog"
          onAction={() => void loadDefaultCatalog()}
          secondaryLabel="Search All Providers"
          onSecondary={() => setActiveView("search")}
        />
      );
    }
    return (
      <EmptyState
        icon={Compass}
        title="No matching streams"
        description={
          showUntaggedFallback
            ? `${untaggedLanguageCount} catalog titles don't have language metadata yet.`
            : trimmedQuery
              ? `No local catalog titles matched "${trimmedQuery}". Search all enabled providers and extensions instead.`
              : "Try clearing your search query, category, or language filter."
        }
        actionLabel={
          showUntaggedFallback
            ? "Detect Languages"
            : trimmedQuery
              ? `Search All Providers for "${trimmedQuery}"`
              : "Reset Filters"
        }
        onAction={
          showUntaggedFallback
            ? () => void detectCatalogLanguages()
            : trimmedQuery
              ? () => setActiveView("search")
              : resetFilters
        }
        secondaryLabel={
          showUntaggedFallback
            ? "Include Untagged"
            : trimmedQuery
              ? "Reset Filters"
              : undefined
        }
        onSecondary={
          showUntaggedFallback
            ? () => setIncludeUntaggedInLanguageFilter(true)
            : trimmedQuery
              ? resetFilters
              : undefined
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
      <div className="min-w-0 max-w-full space-y-6 pb-4">
        <h1 className="sr-only">Home / Browse</h1>

        <HomeHeroBanner
          items={effectiveHeroItems}
          onOpenDetail={handleOpenDetail}
          onToggleFavorite={handleHeroToggleFavorite}
        />

        {/* Source Switcher + Actions */}
        {(availableSources.length > 2 || allHomeSectionKeys.length > 0 || hasFeedProviders || hasExtFeeds) && (
          <div className="flex min-w-0 max-w-full flex-col gap-2.5 sm:flex-row sm:items-center sm:justify-between">
            {availableSources.length > 2 ? (
              <div
                role="tablist"
                aria-label="Home source filter"
                className="scrollbar-none flex w-full max-w-full min-w-0 items-center gap-1.5 overflow-x-auto py-0.5 sm:w-auto sm:flex-1"
              >
                {availableSources.map((src) => {
                  const active = effectiveSourceFilter === src.id;
                  return (
                    <button
                      key={src.id}
                      type="button"
                      role="tab"
                      aria-selected={active}
                      onClick={() => {
                        setSourceFilterState(src.id);
                        setHomeSourceFilter(src.id);
                        setActiveGenre(null);
                        setActiveApiRailKey(null);
                        setActiveExtRailKey(null);
                      }}
                      className={`inline-flex h-9 shrink-0 items-center rounded-lg px-3 text-[12px] font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 sm:h-8 ${
                        active
                          ? "border border-indigo-400/50 bg-indigo-600 font-semibold text-white"
                          : "border border-[#27272a] bg-[#18181b] text-[#a1a1aa] hover:border-[#3f3f46] hover:bg-[#1f1f23] hover:text-[#fafafa]"
                      }`}
                    >
                      {src.label}
                    </button>
                  );
                })}
              </div>
            ) : (
              <div />
            )}

            <div className="flex min-w-0 max-w-full flex-wrap items-center gap-2">
              {allHomeSectionKeys.length > 0 && (
                <button
                  type="button"
                  onClick={handleToggleCollapseAll}
                  className="inline-flex h-9 shrink-0 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#18181b] px-3 text-[12px] font-medium text-[#a1a1aa] transition-colors hover:border-[#3f3f46] hover:bg-[#1f1f23] hover:text-[#fafafa] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 sm:h-8"
                >
                  {allCollapsed ? (
                    <ChevronsUpDown className="h-3.5 w-3.5" />
                  ) : (
                    <ChevronsDownUp className="h-3.5 w-3.5" />
                  )}
                  <span>{allCollapsed ? "Expand All" : "Collapse All"}</span>
                </button>
              )}

              {(untaggedLanguageCount > 0 || isScanningLanguages) && (
                <button
                  type="button"
                  disabled={isScanningLanguages}
                  onClick={() => void detectCatalogLanguages()}
                  title="Detect audio languages from Stremio/Cinemeta metadata"
                  className="inline-flex h-9 shrink-0 items-center gap-1.5 rounded-lg border border-indigo-500/35 bg-indigo-500/10 px-3 text-[12px] font-medium text-indigo-200 transition-colors hover:bg-indigo-500/20 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 disabled:opacity-60 sm:h-8"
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
                  className="inline-flex h-9 shrink-0 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#18181b] px-3 text-[12px] font-medium text-[#a1a1aa] transition-colors hover:border-[#3f3f46] hover:bg-[#1f1f23] hover:text-[#fafafa] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 disabled:opacity-60 sm:h-8"
                >
                  <RefreshCw className={`h-3.5 w-3.5 ${refreshingRows ? "animate-spin" : ""}`} />
                  <span>{refreshingRows ? "Syncing..." : "Sync Genres"}</span>
                </button>
              )}

              {(hasFeedProviders || hasExtFeeds) && (
                <button
                  type="button"
                  disabled={apiFeedsLoading || extFeedsLoading}
                  onClick={() => {
                    if (hasFeedProviders) void loadApiFeeds(true);
                    if (hasExtFeeds) void loadExtFeeds(true);
                  }}
                  title="Refresh live catalog feeds from enabled API providers & CloudStream plugins"
                  className="inline-flex h-9 shrink-0 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#18181b] px-3 text-[12px] font-medium text-[#a1a1aa] transition-colors hover:border-[#3f3f46] hover:bg-[#1f1f23] hover:text-[#fafafa] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 disabled:opacity-60 sm:h-8"
                >
                  <RefreshCw className={`h-3.5 w-3.5 ${apiFeedsLoading || extFeedsLoading ? "animate-spin" : ""}`} />
                  <span>{apiFeedsLoading || extFeedsLoading ? "Refreshing..." : "Refresh Feeds"}</span>
                </button>
              )}
            </div>
          </div>
        )}

        {/* Unified Horizontal Genre Quick-Jump Bar */}
        {unifiedGenres.length > 0 && (
          <div
            role="navigation"
            aria-label="Browse genres"
            className="scrollbar-none flex min-w-0 items-center gap-2 overflow-x-auto py-0.5"
          >
            <span
              title={`${unifiedGenres.length} genres`}
              className="inline-flex h-9 shrink-0 items-center gap-1.5 rounded-lg bg-[#6366f1] px-3 text-[12px] font-semibold text-white sm:h-8"
            >
              <span>All</span>
              <span className="text-[11px] text-indigo-100/85 tabular-nums">
                {totalUnifiedGenreItems}
              </span>
            </span>
            {unifiedGenres.map(({ genre, count }) => (
              <button
                key={`pill-${genre}`}
                type="button"
                onClick={() => setActiveGenre(genre)}
                className="inline-flex h-9 shrink-0 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#18181b] px-3 text-[12px] font-medium text-[#a1a1aa] transition-colors hover:border-[#3f3f46] hover:bg-[#1f1f23] hover:text-[#fafafa] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 sm:h-8"
              >
                <span>{genre}</span>
                <span className="text-[11px] text-[#71717a] tabular-nums">{count}</span>
              </button>
            ))}
          </div>
        )}

        {hasFeedProviders &&
          totalApiFeedItems === 0 &&
          apiFeedsLoading &&
          (effectiveSourceFilter === "all" || effectiveSourceFilter.startsWith("provider:")) && (
          <div className="inline-flex items-center gap-2 rounded-lg border border-[#27272a] bg-[#18181b] px-3 py-1.5 text-[12px] text-[#a1a1aa]">
            <Loader2 className="h-3.5 w-3.5 animate-spin text-indigo-400" />
            <span>Loading API catalog feeds...</span>
          </div>
        )}

        {hasFeedProviders &&
          totalApiFeedItems === 0 &&
          !apiFeedsLoading &&
          apiFeedError &&
          (effectiveSourceFilter === "all" || effectiveSourceFilter.startsWith("provider:")) && (
          <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-amber-500/25 bg-[#18181b] px-4 py-3">
            <div className="min-w-0">
              <p className="text-[13px] font-medium text-[#fafafa]">
                Unable to load API catalog feeds
              </p>
              <p className="truncate text-[12px] text-[#a1a1aa]">{apiFeedError}</p>
            </div>
            <div className="flex shrink-0 items-center gap-2">
              <button
                type="button"
                onClick={() => void loadApiFeeds(true)}
                className="inline-flex h-8 items-center gap-1.5 rounded-lg bg-[#6366f1] px-3 text-[12px] font-semibold text-white transition-colors hover:bg-[#4f46e5] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-400"
              >
                <RefreshCw className="h-3.5 w-3.5" />
                <span>Retry</span>
              </button>
              <button
                type="button"
                onClick={() => setActiveView("plugins")}
                className="inline-flex h-8 items-center rounded-lg border border-[#27272a] bg-[#09090b] px-3 text-[12px] font-medium text-[#a1a1aa] transition-colors hover:border-[#3f3f46] hover:text-[#fafafa] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
              >
                Plugins
              </button>
            </div>
          </div>
        )}

        {staleStremioRepos.length > 0 && !effectiveSourceFilter.startsWith("provider:") && (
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

        {hasExtFeeds &&
          totalExtFeedItems === 0 &&
          extFeedsLoading &&
          (effectiveSourceFilter === "all" || effectiveSourceFilter.startsWith("ext:")) && (
          <div className="inline-flex items-center gap-2 rounded-lg border border-[#27272a] bg-[#18181b] px-3 py-1.5 text-[12px] text-[#a1a1aa]">
            <Loader2 className="h-3.5 w-3.5 animate-spin text-amber-400" />
            <span>Loading CloudStream plugin feeds...</span>
          </div>
        )}

        {continueItems.length > 0 && (
          <ContinueWatchingRail
            items={continueItems}
            collapsed={Boolean(collapsedSections["continue-watching"])}
            onToggleCollapse={() => toggleSection("continue-watching")}
            onOpenDetail={(entry) => void openHistoryDetail(entry, "Back to Home")}
            onResume={(entry) => void resumeHistoryItem(entry)}
            onMarkWatched={(entry) => void markHistoryItemWatched(entry)}
            onDismiss={(entry) => void deleteHistoryItem(entry.id)}
            busyItemId={playingItemId}
            onSeeAll={() => setActiveView("history")}
          />
        )}

        {extRails.slice(0, visibleExtRailCount).map((rail) => (
          <CollapsibleExtRail
            key={rail.key}
            rail={rail}
            collapsed={Boolean(collapsedSections[rail.key])}
            onToggleCollapse={() => toggleSection(rail.key)}
            onSeeAll={() => setActiveExtRailKey(rail.key)}
            onSelectItem={(item) =>
              openExtensionDetail(rail.ext, item.url, item.name, {
                itemPoster: item.posterUrl || undefined,
                backLabel: "Back to Home",
              })
            }
          />
        ))}

        {visibleExtRailCount < extRails.length && (
          <div ref={extRailSentinelRef} className="h-4" aria-hidden="true" />
        )}

        {apiRails.slice(0, visibleApiRailCount).map((rail) => (
          <CollapsibleApiRail
            key={rail.key}
            rail={rail}
            collapsed={Boolean(collapsedSections[rail.key])}
            onToggleCollapse={() => toggleSection(rail.key)}
            onSeeAll={() => setActiveApiRailKey(rail.key)}
            onSelectItem={(item) => openProviderCard(rail.provider, item)}
          />
        ))}

        {visibleApiRailCount < apiRails.length && (
          <div ref={apiRailSentinelRef} className="h-4" aria-hidden="true" />
        )}

        {liveItems.length > 0 && (
          <MediaRail
            title="Live Now"
            items={liveItems}
            aspectRatio="16:9"
            isLive
            collapsed={Boolean(collapsedSections["live-now"])}
            onToggleCollapse={() => toggleSection("live-now")}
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
              collapsed={Boolean(collapsedSections[rail.key])}
              onToggleCollapse={() => toggleSection(rail.key)}
              onOpenDetail={handleOpenDetail}
              onSeeAll={() => setActiveGenre(rail.title)}
            />
          </div>
        ))}

        {visibleRailCount < sectionRails.length && (
          <div ref={railSentinelRef} className="h-4" aria-hidden="true" />
        )}
      </div>
    );
  }

  if (activeExtRail) {
    return (
      <section aria-labelledby="ext-rail-heading" className="space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-4">
          <div className="flex min-w-0 items-center gap-2.5">
            <button
              type="button"
              onClick={() => setActiveExtRailKey(null)}
              className="inline-flex h-8 shrink-0 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#18181b] px-2.5 text-[12px] font-medium text-[#fafafa] transition-colors hover:border-[#3f3f46] hover:bg-[#1f1f23] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
            >
              <ArrowLeft className="h-3.5 w-3.5" />
              <span>Home</span>
            </button>
            <h1 id="ext-rail-heading" className="truncate text-[20px] font-semibold text-[#fafafa]">
              {activeExtRail.title}
            </h1>
            <span className="shrink-0 rounded bg-amber-500/15 px-1.5 py-0.5 text-[10px] font-semibold text-amber-300">
              CS3
            </span>
            <span className="shrink-0 rounded-md border border-[#27272a] bg-[#18181b] px-2 py-0.5 text-[11px] font-semibold text-[#a1a1aa] tabular-nums">
              {activeExtRail.items.length}
            </span>
          </div>

          <button
            type="button"
            onClick={() => {
              setActiveExtRailKey(null);
              resetFilters();
            }}
            className="text-[12px] font-medium text-indigo-400 hover:text-indigo-300"
          >
            Back to Home
          </button>
        </div>

        <div className="grid grid-cols-2 gap-3 sm:grid-cols-[repeat(auto-fill,minmax(160px,1fr))] sm:gap-4">
          {activeExtRail.items.map((item) => (
            <ExtHomeCard
              key={`${activeExtRail.key}-grid-${item.url}`}
              item={item}
              sourceName={activeExtRail.ext.name}
              onSelect={() =>
                openExtensionDetail(activeExtRail.ext, item.url, item.name, {
                  itemPoster: item.posterUrl || undefined,
                  backLabel: "Back to Home",
                })
              }
            />
          ))}
        </div>
      </section>
    );
  }

  if (activeApiRail) {
    return (
      <section aria-labelledby="api-rail-heading" className="space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-4">
          <div className="flex min-w-0 items-center gap-2.5">
            <button
              type="button"
              onClick={() => setActiveApiRailKey(null)}
              className="inline-flex h-8 shrink-0 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#18181b] px-2.5 text-[12px] font-medium text-[#fafafa] transition-colors hover:border-[#3f3f46] hover:bg-[#1f1f23] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
            >
              <ArrowLeft className="h-3.5 w-3.5" />
              <span>Home</span>
            </button>
            <h1 id="api-rail-heading" className="truncate text-[20px] font-semibold text-[#fafafa]">
              {activeApiRail.title}
            </h1>
            {!activeApiRail.title.includes(activeApiRail.provider.name) && (
              <span className="shrink-0 rounded-md border border-indigo-500/25 bg-indigo-500/10 px-2 py-0.5 text-[11px] font-medium text-indigo-200">
                {activeApiRail.provider.name}
              </span>
            )}
            <span className="shrink-0 rounded-md border border-[#27272a] bg-[#18181b] px-2 py-0.5 text-[11px] font-semibold text-[#a1a1aa] tabular-nums">
              {activeApiRail.items.length}
            </span>
          </div>

          <button
            type="button"
            onClick={() => {
              setActiveApiRailKey(null);
              resetFilters();
            }}
            className="text-[12px] font-medium text-indigo-400 hover:text-indigo-300"
          >
            Back to Home
          </button>
        </div>

        <div className="grid grid-cols-2 gap-3 sm:grid-cols-[repeat(auto-fill,minmax(160px,1fr))] sm:gap-4">
          {activeApiRail.items.map((item) => (
            <ProviderMediaCard
              key={`${activeApiRail.key}-grid-${item.id}`}
              item={item}
              onSelect={() => openProviderCard(activeApiRail.provider, item)}
            />
          ))}
        </div>
      </section>
    );
  }

  const rawGridItems = activeGenre ? activeGenreCatalogItems : visibleCatalog;
  const rawApiGroups = activeGenre ? activeGenreApiGroups : filteredApiCategoryGroups;
  const apiTotal = activeGenre ? activeGenreApiTotal : filteredApiTotal;
  const rawExtGroups = activeGenre ? activeGenreExtGroups : filteredExtCategoryGroups;
  const extTotal = activeGenre ? activeGenreExtTotal : filteredExtTotal;

  const gridItems =
    drilldownSort === "default"
      ? rawGridItems
      : [...rawGridItems].sort((a, b) => {
          if (drilldownSort === "az") return a.title.localeCompare(b.title);
          if (drilldownSort === "year") {
            return (b.year ?? 0) - (a.year ?? 0) || a.title.localeCompare(b.title);
          }
          return (
            (parseFloat(b.rating ?? "0") || 0) - (parseFloat(a.rating ?? "0") || 0) ||
            a.title.localeCompare(b.title)
          );
        });

  const apiGroups =
    drilldownSort === "default"
      ? rawApiGroups
      : rawApiGroups.map((grp) => ({
          ...grp,
          items: [...grp.items].sort((a, b) => {
            if (drilldownSort === "az") return a.title.localeCompare(b.title);
            return (
              (parseProviderYear(b.year) ?? 0) - (parseProviderYear(a.year) ?? 0) ||
              a.title.localeCompare(b.title)
            );
          }),
        }));

  const extGroups =
    drilldownSort !== "az"
      ? rawExtGroups
      : rawExtGroups.map((grp) => ({
          ...grp,
          items: [...grp.items].sort((a, b) => a.name.localeCompare(b.name)),
        }));
  const activeSourceLabel =
    effectiveSourceFilter !== "all"
      ? availableSources.find((s) => s.id === effectiveSourceFilter)?.label ?? null
      : null;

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
  const gridTitle = activeGenre
    ? activeGenre
    : filterTitleParts.length > 0
      ? filterTitleParts.join(" · ")
      : "Home / Browse";

  return (
    <section aria-labelledby="browse-heading" className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div className="flex items-center gap-2.5">
          {activeGenre && (
            <button
              type="button"
              onClick={() => setActiveGenre(null)}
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
            {gridItems.length + apiTotal + extTotal}
          </span>
          {activeSourceLabel && (
            <button
              type="button"
              onClick={() => {
                setSourceFilterState("all");
                setHomeSourceFilter("all");
              }}
              aria-label={`Clear source filter ${activeSourceLabel}`}
              title="Show all sources"
              className="inline-flex h-7 items-center gap-1 rounded-md border border-indigo-500/35 bg-indigo-500/15 px-2 text-[11px] font-medium text-indigo-200 transition-colors hover:bg-indigo-500/25"
            >
              <span>{activeSourceLabel}</span>
              <X className="h-3 w-3" />
            </button>
          )}
        </div>

        <div className="flex flex-wrap items-center gap-2.5">
          {gridItems.length + apiTotal + extTotal > 1 && (
            <div
              role="group"
              aria-label="Sort items"
              className="inline-flex items-center rounded-lg border border-[#27272a] bg-[#111114] p-0.5"
            >
              {(
                [
                  { id: "default", label: "Default" },
                  { id: "rating", label: "Rating" },
                  { id: "year", label: "Year" },
                  { id: "az", label: "A–Z" },
                ] as const
              ).map((opt) => (
                <button
                  key={opt.id}
                  type="button"
                  onClick={() => setDrilldownSort(opt.id)}
                  className={`h-7 rounded-md px-2.5 text-[11px] font-medium transition-colors ${
                    drilldownSort === opt.id
                      ? "bg-[#6366f1] text-white"
                      : "text-[#a1a1aa] hover:text-[#fafafa]"
                  }`}
                >
                  {opt.label}
                </button>
              ))}
            </div>
          )}

          <button
            type="button"
            onClick={() => {
              setActiveGenre(null);
              resetFilters();
            }}
            className="text-[12px] font-medium text-indigo-400 hover:text-indigo-300"
          >
            Back to Home
          </button>
        </div>
      </div>

      {!activeGenre && <LanguageFilterBanner />}

      {extGroups.map(({ ext, items }) => (
        <div key={`ext-grp-${ext.id}`} className="space-y-3">
          <div className="flex items-center gap-2">
            <h2 className="text-[14px] font-semibold text-[#fafafa]">{ext.name}</h2>
            <span className="rounded bg-amber-500/15 px-1.5 py-0.5 text-[10px] font-semibold text-amber-300">
              CS3
            </span>
            <span className="rounded-md border border-[#27272a] bg-[#18181b] px-2 py-0.5 text-[11px] font-semibold text-[#a1a1aa] tabular-nums">
              {items.length}
            </span>
          </div>
          <div className="grid grid-cols-2 gap-3 sm:grid-cols-[repeat(auto-fill,minmax(160px,1fr))] sm:gap-4">
            {items.map((item) => (
              <ExtHomeCard
                key={`ext-grp-${ext.id}-${item.url}`}
                item={item}
                sourceName={ext.name}
                onSelect={() =>
                  openExtensionDetail(ext, item.url, item.name, {
                    itemPoster: item.posterUrl || undefined,
                    backLabel: "Back to Home",
                  })
                }
              />
            ))}
          </div>
        </div>
      ))}

      {apiGroups.map(({ provider, items }) => (
        <div key={`grp-${provider.id}`} className="space-y-3">
          <div className="flex items-center gap-2">
            <h2 className="text-[14px] font-semibold text-[#fafafa]">{provider.name}</h2>
            <span className="rounded-md border border-[#27272a] bg-[#18181b] px-2 py-0.5 text-[11px] font-semibold text-[#a1a1aa] tabular-nums">
              {items.length}
            </span>
          </div>
          <div className="grid grid-cols-2 gap-3 sm:grid-cols-[repeat(auto-fill,minmax(160px,1fr))] sm:gap-4">
            {items.map((item) => (
              <ProviderMediaCard
                key={`grp-${provider.id}-${item.id}`}
                item={item}
                onSelect={() => openProviderCard(provider, item)}
              />
            ))}
          </div>
        </div>
      ))}

      {(apiTotal > 0 || extTotal > 0) && gridItems.length > 0 && (
        <div className="flex items-center gap-2 pt-2">
          <h2 className="text-[14px] font-semibold text-[#fafafa]">Local Catalog</h2>
          <span className="rounded-md border border-[#27272a] bg-[#18181b] px-2 py-0.5 text-[11px] font-semibold text-[#a1a1aa] tabular-nums">
            {gridItems.length}
          </span>
        </div>
      )}

      {gridItems.length > 0 ? (
        <MediaGrid items={gridItems} />
      ) : (
        apiTotal === 0 && extTotal === 0 && (() => {
          const trimmedQuery = debouncedQuery.trim();
          return (
            <EmptyState
              icon={Compass}
              title="No matching streams"
              description={
                trimmedQuery
                  ? `No local catalog titles matched "${trimmedQuery}". Search all enabled providers and extensions instead.`
                  : "Try clearing your search query, category, or language filter."
              }
              actionLabel={
                trimmedQuery
                  ? `Search All Providers for "${trimmedQuery}"`
                  : "Reset Filters"
              }
              onAction={() => {
                if (trimmedQuery) {
                  setActiveView("search");
                } else {
                  setActiveGenre(null);
                  resetFilters();
                }
              }}
              secondaryLabel={trimmedQuery ? "Reset Filters" : undefined}
              onSecondary={
                trimmedQuery
                  ? () => {
                      setActiveGenre(null);
                      resetFilters();
                    }
                  : undefined
              }
            />
          );
        })()
      )}
    </section>
  );
}
