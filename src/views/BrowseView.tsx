import { ArrowLeft, Compass, Film, Languages, Loader2, RefreshCw } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { EmptyState } from "../components/EmptyState";
import { ExtensionDetailPanel } from "../components/ExtensionDetailPanel";
import { HomeHeroBanner } from "../components/HomeHeroBanner";
import { LanguageFilterBanner } from "../components/LanguageFilterBanner";
import { MediaGrid } from "../components/MediaGrid";
import { ContinueWatchingRail, MediaRail } from "../components/MediaRail";
import { ProviderDetailPanel } from "../components/ProviderDetailPanel";
import { ProviderMediaCard } from "../components/ProviderMediaCard";
import { MediaGridSkeleton } from "../components/Skeletons";
import { useDetailScrollRestore } from "../hooks/useDetailScrollRestore";
import { buildGenreRails } from "../lib/genres";
import {
  UNTAGGED_LANGUAGE_FILTER,
  providerItemMatchesLanguage,
} from "../lib/languages";
import {
  isAnimeMediaItem,
  isLiveMediaItem,
  isSeriesMediaItem,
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
import { useAppStore } from "../store/useAppStore";
import { useSyncStore } from "../store/useSyncStore";
import {
  EXTENSIONS_UPDATED_EVENT,
  extListInstalled,
  isNuvioExtension,
  type ExtInstalledEntry,
} from "../types/extensions";
import type { CatalogItem } from "../types/media";

interface ProviderFeedBundle {
  provider: ProviderInfo;
  home: ProviderMediaItem[];
  movies: ProviderMediaItem[];
  series: ProviderMediaItem[];
}

const isSeriesProviderItem = isSeriesMediaItem;
const isAnimeProviderItem = isAnimeMediaItem;
const isLiveProviderItem = isLiveMediaItem;

function parseProviderYear(value?: number | string | null): number | undefined {
  if (typeof value === "number") return Number.isFinite(value) ? value : undefined;
  if (!value) return undefined;
  const match = /\b(19|20)\d{2}\b/.exec(value);
  return match ? Number(match[0]) : undefined;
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
    languageScanProgress,
    openDetail,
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
  const {
    activeSyncProfile,
    activeProfilePlaylists,
    upsertSyncedPlaylistItem,
    softDeleteSyncedPlaylistItem,
    setSyncModalOpen,
  } = useSyncStore();

  const [activeSection, setActiveSection] = useState<string | null>(null);
  const [activeApiRailKey, setActiveApiRailKey] = useState<string | null>(null);
  const [refreshingRows, setRefreshingRows] = useState(false);
  const [visibleRailCount, setVisibleRailCount] = useState(4);
  const [visibleApiRailCount, setVisibleApiRailCount] = useState(4);
  const railSentinelRef = useRef<HTMLDivElement | null>(null);
  const apiRailSentinelRef = useRef<HTMLDivElement | null>(null);
  const scrollAnchorRef = useRef<HTMLDivElement | null>(null);

  const [feedBundles, setFeedBundles] = useState<ProviderFeedBundle[]>([]);
  const [hasFeedProviders, setHasFeedProviders] = useState(false);
  const [apiFeedError, setApiFeedError] = useState<string | null>(null);
  const [apiFeedsLoading, setApiFeedsLoading] = useState(true);
  const [selectedProviderDetail, setSelectedProviderDetail] = useState<{
    provider: ProviderInfo;
    item: ProviderMediaItem;
    initialEpisodeKey?: string;
  } | null>(null);
  const [installedExtensions, setInstalledExtensions] = useState<ExtInstalledEntry[]>([]);
  const feedLoadSeqRef = useRef(0);
  const [selectedExtDetail, setSelectedExtDetail] = useState<{
    extension: ExtInstalledEntry;
    itemUrl: string;
    itemTitle: string;
    itemPoster?: string;
    initialEpisodeKey?: string;
  } | null>(null);

  useDetailScrollRestore(
    Boolean(selectedProviderDetail || selectedExtDetail),
    scrollAnchorRef
  );

  useEffect(() => {
    const loadExts = () => {
      void extListInstalled()
        .then((list) => {
          const enabled = list.filter((e) => e.enabled !== false && !isNuvioExtension(e));
          const enabledIds = new Set(enabled.map((e) => e.id));
          setInstalledExtensions(enabled);
          setSelectedExtDetail((cur) =>
            cur && !enabledIds.has(cur.extension.id) ? null : cur
          );
        })
        .catch(() => {});
    };
    loadExts();
    window.addEventListener(EXTENSIONS_UPDATED_EVENT, loadExts);
    return () => window.removeEventListener(EXTENSIONS_UPDATED_EVENT, loadExts);
  }, []);

  const loadApiFeeds = useCallback(async () => {
    const seq = ++feedLoadSeqRef.current;
    setApiFeedsLoading(true);
    setApiFeedError(null);
    try {
      const providers = await listProviders();
      if (seq !== feedLoadSeqRef.current) return;
      const activeIds = new Set(providers.map((p) => p.id));
      setSelectedProviderDetail((cur) =>
        cur && !activeIds.has(cur.provider.id) ? null : cur
      );
      setFeedBundles((cur) => pruneByActiveIds(cur, (b) => b.provider.id, activeIds));
      const feedProviders = providers.filter(
        (p) => p.hasHome || p.hasMovies || p.hasSeries
      );
      setHasFeedProviders(feedProviders.length > 0);
      if (feedProviders.length === 0) {
        setFeedBundles([]);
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
              errors.push(`${provider.name} ${label}: ${r.reason instanceof Error ? r.reason.message : String(r.reason)}`);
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
      if (errors.length > 0) {
        setApiFeedError(errors[0] ?? null);
      }
    } catch (err: unknown) {
      if (seq !== feedLoadSeqRef.current) return;
      setFeedBundles([]);
      setApiFeedError(err instanceof Error ? err.message : String(err));
    } finally {
      if (seq === feedLoadSeqRef.current) {
        setApiFeedsLoading(false);
      }
    }
  }, []);

  useEffect(() => {
    void loadApiFeeds();
    const onUpdated = () => {
      void loadApiFeeds();
    };
    window.addEventListener(PROVIDERS_UPDATED_EVENT, onUpdated);
    return () => window.removeEventListener(PROVIDERS_UPDATED_EVENT, onUpdated);
  }, [loadApiFeeds]);

  // Publish deduplicated native API feed items to the store so the TopBar language dropdown populates
  useEffect(() => {
    const items: CatalogItem[] = [];
    const seen = new Set<string>();
    for (const bundle of feedBundles) {
      for (const item of [...bundle.home, ...bundle.movies, ...bundle.series]) {
        const key = `${bundle.provider.id}:${item.id}`;
        if (seen.has(key)) continue;
        seen.add(key);
        items.push({
          pluginId: `provider:${bundle.provider.id}`,
          pluginName: bundle.provider.name,
          itemId: item.id,
          title: item.title,
          category: isSeriesProviderItem(item) ? "series" : "movies",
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
  }, [feedBundles, setProviderLanguageItems]);

  useEffect(() => {
    return () => {
      setProviderLanguageItems([]);
    };
  }, [setProviderLanguageItems]);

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

    for (const bundle of feedBundles) {
      pushList(bundle.provider, bundle.home);
    }
    for (const bundle of feedBundles) {
      pushList(bundle.provider, bundle.movies);
      pushList(bundle.provider, bundle.series);
    }

    const withPoster = candidates.filter((entry) => Boolean(entry.item.poster));
    const pool = (withPoster.length > 0 ? withPoster : candidates).slice(0, 6);

    const catalogItems: CatalogItem[] = pool.map(({ provider, item }) => {
      const pluginId = `provider:${provider.id}`;
      lookup.set(`${pluginId}:${item.id}`, { provider, item });
      const isSeries = isSeriesProviderItem(item);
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
        backdropUrl: item.poster,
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
  }, [activeProfilePlaylists, feedBundles]);

  const handleOpenDetail = useCallback(
    (item: CatalogItem) => {
      const apiMatch = apiHeroData.lookup.get(`${item.pluginId}:${item.itemId}`);
      if (apiMatch) {
        setSelectedProviderDetail(apiMatch);
        return;
      }
      openDetail(item.pluginId, item.itemId);
    },
    [apiHeroData.lookup, openDetail]
  );

  const handleHeroToggleFavorite = useCallback(
    (item: CatalogItem) => {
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
            media_type: isSeriesProviderItem(apiMatch.item) ? "series" : "movies",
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
      pushToast,
      setSyncModalOpen,
      softDeleteSyncedPlaylistItem,
      toggleItemFavorite,
      upsertSyncedPlaylistItem,
    ]
  );

  useEffect(() => {
    if (debouncedQuery || categoryFilter !== "all" || languageFilter !== "all") {
      setActiveSection(null);
      setActiveApiRailKey(null);
      setVisibleRailCount(4);
      setVisibleApiRailCount(4);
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
    const pool = withArtwork.length > 0 ? withArtwork : candidates;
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

  const apiRails = useMemo(() => {
    const rails: Array<{
      key: string;
      title: string;
      provider: ProviderInfo;
      items: ProviderMediaItem[];
    }> = [];
    for (const bundle of feedBundles) {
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
        for (const [sectionTitle, items] of sections.entries()) {
          rails.push({
            key: `api-${bundle.provider.id}-home-${secIdx++}-${sectionTitle}`,
            title: sectionTitle,
            provider: bundle.provider,
            items,
          });
        }
      }
      if (bundle.movies.length > 0) {
        rails.push({
          key: `api-${bundle.provider.id}-movies`,
          title: `Movies · ${bundle.provider.name}`,
          provider: bundle.provider,
          items: bundle.movies,
        });
      }
      if (bundle.series.length > 0) {
        rails.push({
          key: `api-${bundle.provider.id}-series`,
          title: `Series · ${bundle.provider.name}`,
          provider: bundle.provider,
          items: bundle.series,
        });
      }
    }
    return rails;
  }, [feedBundles]);

  const activeApiRail = useMemo(
    () => (activeApiRailKey ? apiRails.find((r) => r.key === activeApiRailKey) ?? null : null),
    [activeApiRailKey, apiRails]
  );

  const totalApiFeedItems = useMemo(
    () =>
      feedBundles.reduce(
        (sum, bundle) => sum + bundle.home.length + bundle.movies.length + bundle.series.length,
        0
      ),
    [feedBundles]
  );

  const filteredApiCategoryGroups = useMemo(() => {
    if (categoryFilter === "all" && languageFilter === "all") return [];
    const groups: Array<{
      provider: ProviderInfo;
      items: ProviderMediaItem[];
    }> = [];
    for (const bundle of feedBundles) {
      let candidates: ProviderMediaItem[];
      if (categoryFilter === "movies") {
        const fromHome = bundle.home.filter(
          (item) => !isSeriesProviderItem(item) && !isLiveProviderItem(item)
        );
        candidates = [...bundle.movies, ...fromHome];
      } else if (categoryFilter === "series") {
        const fromHome = bundle.home.filter((item) => isSeriesProviderItem(item));
        candidates = [...bundle.series, ...fromHome];
      } else if (categoryFilter === "anime") {
        candidates = [...bundle.home, ...bundle.series, ...bundle.movies].filter(
          isAnimeProviderItem
        );
      } else if (categoryFilter === "live") {
        candidates = [...bundle.home, ...bundle.movies, ...bundle.series].filter(
          isLiveProviderItem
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
  }, [categoryFilter, feedBundles, includeUntaggedInLanguageFilter, languageFilter]);

  const filteredApiTotal = useMemo(
    () => filteredApiCategoryGroups.reduce((sum, g) => sum + g.items.length, 0),
    [filteredApiCategoryGroups]
  );

  const effectiveHeroItems = heroItems.length > 0 ? heroItems : apiHeroData.catalogItems;

  const hasEnabledRepo = repositories.some((r) => r.enabled);
  const isDiscoveryMode =
    !debouncedQuery &&
    categoryFilter === "all" &&
    languageFilter === "all" &&
    !activeSectionGroup &&
    !activeApiRail;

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

  if (selectedExtDetail) {
    return (
      <div ref={scrollAnchorRef}>
        <ExtensionDetailPanel
          extension={selectedExtDetail.extension}
          itemUrl={selectedExtDetail.itemUrl}
          itemTitle={selectedExtDetail.itemTitle}
          itemPoster={selectedExtDetail.itemPoster}
          initialEpisodeKey={selectedExtDetail.initialEpisodeKey}
          backLabel="Back to Home"
          onBack={() => setSelectedExtDetail(null)}
        />
      </div>
    );
  }

  if (selectedProviderDetail) {
    const bundle = feedBundles.find(
      (b) => b.provider.id === selectedProviderDetail.provider.id
    );
    const pool = bundle ? [...bundle.home, ...bundle.movies, ...bundle.series] : [];
    const seen = new Set<string>();
    const related = pool.filter((p) => {
      if (seen.has(p.id)) return false;
      seen.add(p.id);
      return true;
    });
    return (
      <div ref={scrollAnchorRef}>
        <ProviderDetailPanel
          provider={selectedProviderDetail.provider}
          item={selectedProviderDetail.item}
          initialEpisodeKey={selectedProviderDetail.initialEpisodeKey}
          relatedItems={related}
          onSelectRelated={(rel) =>
            setSelectedProviderDetail({
              provider: selectedProviderDetail.provider,
              item: rel,
            })
          }
          onBack={() => setSelectedProviderDetail(null)}
        />
      </div>
    );
  }

  if (bootstrapping || catalogLoading || (catalog.length === 0 && apiFeedsLoading)) {
    return (
      <div className="space-y-6">
        <div className="h-[300px] w-full animate-pulse rounded-2xl border border-[#27272a] bg-[#18181b]" />
        <MediaGridSkeleton aspectRatio={settings.preferredAspectRatio} />
      </div>
    );
  }

  if (catalog.length === 0 && totalApiFeedItems === 0) {
    if (hasFeedProviders) {
      return (
        <EmptyState
          icon={Film}
          title="Unable to load API feeds"
          description={apiFeedError ?? "API providers returned 0 items."}
          actionLabel="Retry API Feeds"
          onAction={() => void loadApiFeeds()}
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
      <div ref={scrollAnchorRef} className="space-y-7 pb-4">
        <h1 className="sr-only">Home / Browse</h1>

        <HomeHeroBanner
          items={effectiveHeroItems}
          onOpenDetail={handleOpenDetail}
          onToggleFavorite={handleHeroToggleFavorite}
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

              {hasFeedProviders && (
                <button
                  type="button"
                  disabled={apiFeedsLoading}
                  onClick={() => void loadApiFeeds()}
                  title="Refresh live catalog feeds from enabled API providers"
                  className="inline-flex h-8 shrink-0 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#18181b] px-3 text-[12px] font-medium text-[#a1a1aa] transition-colors hover:border-[#3f3f46] hover:bg-[#1f1f23] hover:text-[#fafafa] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 disabled:opacity-60"
                >
                  <RefreshCw className={`h-3.5 w-3.5 ${apiFeedsLoading ? "animate-spin" : ""}`} />
                  <span>{apiFeedsLoading ? "Refreshing..." : "Refresh API"}</span>
                </button>
              )}
            </div>
          </div>
        )}

        {sectionRails.length === 0 && hasFeedProviders && (
          <div className="flex justify-end">
            <button
              type="button"
              disabled={apiFeedsLoading}
              onClick={() => void loadApiFeeds()}
              title="Refresh live catalog feeds from enabled API providers"
              className="inline-flex h-8 shrink-0 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#18181b] px-3 text-[12px] font-medium text-[#a1a1aa] transition-colors hover:border-[#3f3f46] hover:bg-[#1f1f23] hover:text-[#fafafa] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 disabled:opacity-60"
            >
              <RefreshCw className={`h-3.5 w-3.5 ${apiFeedsLoading ? "animate-spin" : ""}`} />
              <span>{apiFeedsLoading ? "Refreshing..." : "Refresh API"}</span>
            </button>
          </div>
        )}

        {hasFeedProviders && totalApiFeedItems === 0 && apiFeedsLoading && (
          <div className="inline-flex items-center gap-2 rounded-lg border border-[#27272a] bg-[#18181b] px-3 py-1.5 text-[12px] text-[#a1a1aa]">
            <Loader2 className="h-3.5 w-3.5 animate-spin text-indigo-400" />
            <span>Loading API catalog feeds...</span>
          </div>
        )}

        {hasFeedProviders && totalApiFeedItems === 0 && !apiFeedsLoading && apiFeedError && (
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
                onClick={() => void loadApiFeeds()}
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
            onOpenDetail={(entry) => {
              if (entry.pluginId.startsWith("ext:")) {
                const extId = entry.pluginId.slice("ext:".length);
                const ext = installedExtensions.find((e) => e.id === extId);
                if (!ext) {
                  pushToast(
                    "info",
                    "Extension not installed",
                    `Install "${entry.pluginName}" in Extensions to resume this title.`
                  );
                  return;
                }
                setSelectedExtDetail({
                  extension: ext,
                  itemUrl: entry.itemId,
                  itemTitle: entry.title,
                  itemPoster: entry.posterUrl ?? undefined,
                  initialEpisodeKey: entry.episodeKey,
                });
                return;
              }
              if (entry.pluginId.startsWith("provider:")) {
                const providerId = entry.pluginId.slice("provider:".length);
                const provider =
                  feedBundles.find((b) => b.provider.id === providerId)?.provider ?? {
                    id: providerId,
                    name: entry.pluginName,
                    kind: "json_rest",
                  };
                setSelectedProviderDetail({
                  provider,
                  initialEpisodeKey: entry.episodeKey,
                  item: {
                    id: entry.itemId,
                    title: entry.title,
                    poster: entry.posterUrl ?? "",
                    mediaType: entry.category === "series" ? "tv" : "movie",
                  },
                });
                return;
              }
              openDetail(entry.pluginId, entry.itemId);
            }}
            onSeeAll={() => setActiveView("history")}
          />
        )}

        {apiRails.slice(0, visibleApiRailCount).map((rail) => (
          <section key={rail.key} className="rail-auto space-y-3">
            <div className="flex items-center justify-between gap-2">
              <div className="flex min-w-0 items-center gap-2">
                <h2 className="truncate text-[16px] font-semibold text-[#fafafa]">
                  {rail.title}
                </h2>
                {!rail.title.includes(rail.provider.name) && (
                  <span className="shrink-0 rounded-md border border-indigo-500/25 bg-indigo-500/10 px-2 py-0.5 text-[11px] font-medium text-indigo-200">
                    {rail.provider.name}
                  </span>
                )}
                <span className="shrink-0 rounded-md border border-[#27272a] bg-[#18181b] px-2 py-0.5 text-[11px] font-semibold text-[#a1a1aa] tabular-nums">
                  {rail.items.length}
                </span>
              </div>
              <button
                type="button"
                onClick={() => setActiveApiRailKey(rail.key)}
                className="shrink-0 text-[12px] font-medium text-indigo-400 transition-colors hover:text-indigo-300 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
              >
                See All
              </button>
            </div>
            <div className="scrollbar-none flex gap-3 overflow-x-auto pb-2 pt-0.5">
              {rail.items.map((item) => (
                <ProviderMediaCard
                  key={`${rail.key}-${item.id}`}
                  item={item}
                  className="w-[152px] shrink-0 sm:w-[168px]"
                  onSelect={() =>
                    setSelectedProviderDetail({ provider: rail.provider, item })
                  }
                />
              ))}
            </div>
          </section>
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

  if (activeApiRail) {
    return (
      <section ref={scrollAnchorRef} aria-labelledby="api-rail-heading" className="space-y-4">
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

        <div className="grid grid-cols-[repeat(auto-fill,minmax(160px,1fr))] gap-4">
          {activeApiRail.items.map((item) => (
            <ProviderMediaCard
              key={`${activeApiRail.key}-grid-${item.id}`}
              item={item}
              onSelect={() =>
                setSelectedProviderDetail({ provider: activeApiRail.provider, item })
              }
            />
          ))}
        </div>
      </section>
    );
  }

  return (
    <section ref={scrollAnchorRef} aria-labelledby="browse-heading" className="space-y-4">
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
            {gridItems.length + (!activeSectionGroup ? filteredApiTotal : 0)}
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

      {!activeSectionGroup &&
        filteredApiCategoryGroups.map(({ provider, items }) => (
          <div key={`cat-${provider.id}`} className="space-y-3">
            <div className="flex items-center gap-2">
              <h2 className="text-[14px] font-semibold text-[#fafafa]">
                {provider.name}
              </h2>
              <span className="rounded-md border border-[#27272a] bg-[#18181b] px-2 py-0.5 text-[11px] font-semibold text-[#a1a1aa] tabular-nums">
                {items.length}
              </span>
            </div>
            <div className="grid grid-cols-[repeat(auto-fill,minmax(160px,1fr))] gap-4">
              {items.map((item) => (
                <ProviderMediaCard
                  key={`cat-${provider.id}-${item.id}`}
                  item={item}
                  onSelect={() => setSelectedProviderDetail({ provider, item })}
                />
              ))}
            </div>
          </div>
        ))}

      {!activeSectionGroup && filteredApiTotal > 0 && gridItems.length > 0 && (
        <div className="flex items-center gap-2 pt-2">
          <h2 className="text-[14px] font-semibold text-[#fafafa]">Local Catalog</h2>
          <span className="rounded-md border border-[#27272a] bg-[#18181b] px-2 py-0.5 text-[11px] font-semibold text-[#a1a1aa] tabular-nums">
            {gridItems.length}
          </span>
        </div>
      )}

      {gridItems.length > 0 ? (
        <MediaGrid
          items={gridItems}
          aspectRatio={activeSectionGroup?.aspectRatio}
        />
      ) : (
        filteredApiTotal === 0 && (() => {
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
                  setActiveSection(null);
                  resetFilters();
                }
              }}
              secondaryLabel={trimmedQuery ? "Reset Filters" : undefined}
              onSecondary={
                trimmedQuery
                  ? () => {
                      setActiveSection(null);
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
