import { Loader2, Puzzle, Search, Tv } from "lucide-react";
import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { EmptyState } from "../components/EmptyState";
import { LanguageFilterBanner } from "../components/LanguageFilterBanner";
import { MediaGrid } from "../components/MediaGrid";
import { ProviderMediaCard } from "../components/ProviderMediaCard";
import { MediaGridSkeleton } from "../components/Skeletons";
import {
  OPEN_EXT_DETAIL_EVENT,
  OPEN_PROVIDER_DETAIL_EVENT,
} from "../lib/commandActions";
import { isNsfwContent } from "../lib/contentFilter";
import { HOME_PREFS_UPDATED_EVENT, getHideNsfw } from "../lib/homePreferences";
import {
  UNTAGGED_LANGUAGE_FILTER,
  providerItemMatchesLanguage,
} from "../lib/languages";
import {
  isAnimeMediaItem,
  isLiveMediaItem,
  pruneByActiveIds,
} from "../lib/providerHelpers";
import {
  PROVIDERS_UPDATED_EVENT,
  getProviderFeed,
  listProviders,
  searchMedia,
  type ProviderFeedKind,
  type ProviderInfo,
  type ProviderMediaItem,
} from "../lib/tauriApi";
import { searchStremioCatalogs } from "../lib/tauri";
import type { CatalogItem } from "../types/media";
import {
  EXTENSIONS_UPDATED_EVENT,
  extLatest,
  extListInstalled,
  extSearch,
  isNuvioExtension,
  type ExtInstalledEntry,
  type ExtSearchItem,
} from "../types/extensions";
import { useAppStore } from "../store/useAppStore";

interface ProviderCardGridProps {
  items: ProviderMediaItem[];
  keyPrefix?: string;
  onSelect: (item: ProviderMediaItem) => void;
}

interface ExtResultCardProps {
  entry: ExtSearchItem;
  sourceName: string;
  onSelect: () => void;
}

const ExtResultCard = memo(function ExtResultCard({
  entry,
  sourceName,
  onSelect,
}: ExtResultCardProps) {
  const [failedPoster, setFailedPoster] = useState<string | null>(null);
  const showPoster = Boolean(entry.posterUrl) && failedPoster !== entry.posterUrl;
  return (
    <button
      type="button"
      onClick={onSelect}
      className="card-auto group overflow-hidden rounded-xl border border-[#27272a] bg-[#18181b] text-left transition-transform duration-150 hover:-translate-y-0.5 hover:border-[#3f3f46] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
    >
      <div className="relative aspect-[2/3] w-full overflow-hidden bg-[#111114]">
        {showPoster ? (
          <img
            src={entry.posterUrl}
            alt={entry.name}
            loading="lazy"
            decoding="async"
            onError={() => setFailedPoster(entry.posterUrl || null)}
            className="h-full w-full object-cover transition-transform duration-200 group-hover:scale-105"
          />
        ) : (
          <div className="flex h-full w-full items-center justify-center text-[#52525b]">
            <Tv className="h-8 w-8" />
          </div>
        )}
      </div>
      <div className="p-2.5">
        <p className="truncate text-[13px] font-semibold text-[#fafafa]">{entry.name}</p>
        <p className="mt-0.5 text-[11px] text-[#71717a]">{sourceName}</p>
      </div>
    </button>
  );
});

const ProviderCardGrid = memo(function ProviderCardGrid({
  items,
  keyPrefix = "",
  onSelect,
}: ProviderCardGridProps) {
  return (
    <div className="grid grid-cols-[repeat(auto-fill,minmax(160px,1fr))] gap-4">
      {items.map((item) => (
        <ProviderMediaCard
          key={keyPrefix ? `${keyPrefix}-${item.id}` : item.id}
          item={item}
          onSelect={() => onSelect(item)}
        />
      ))}
    </div>
  );
});

export function SearchView() {
  const {
    bootstrapping,
    catalogLoading,
    catalog,
    debouncedQuery,
    categoryFilter,
    languageFilter,
    includeUntaggedInLanguageFilter,
    settings,
    resetFilters,
    setActiveView,
    openProviderDetail,
    openExtensionDetail,
    closeDetail,
    searchInputRef,
  } = useAppStore();

  const [hideNsfw, setHideNsfwState] = useState<boolean>(() => getHideNsfw());
  useEffect(() => {
    const syncPrefs = () => setHideNsfwState(getHideNsfw());
    window.addEventListener(HOME_PREFS_UPDATED_EVENT, syncPrefs);
    return () => window.removeEventListener(HOME_PREFS_UPDATED_EVENT, syncPrefs);
  }, []);

  const [providers, setProviders] = useState<ProviderInfo[]>([]);
  const [extensions, setExtensions] = useState<ExtInstalledEntry[]>([]);
  const [selectedProviderId, setSelectedProviderId] = useState<string>("catalog");
  const [extQuery, setExtQuery] = useState("");
  const [extBrowseMode, setExtBrowseMode] = useState<"popular" | "latest">("popular");
  const [extPage, setExtPage] = useState(1);
  const [extItems, setExtItems] = useState<ExtSearchItem[]>([]);
  const [extHasNext, setExtHasNext] = useState(false);
  const [extLoading, setExtLoading] = useState(false);
  const [extError, setExtError] = useState<string | null>(null);
  const [providerQuery, setProviderQuery] = useState("");
  const [activeFeed, setActiveFeed] = useState<ProviderFeedKind>("home");
  const [providerItems, setProviderItems] = useState<ProviderMediaItem[]>([]);
  const [providerLoading, setProviderLoading] = useState(false);
  const [providerError, setProviderError] = useState<string | null>(null);

  const [rawGlobalProviderResults, setRawGlobalProviderResults] = useState<
    Array<{ provider: ProviderInfo; items: ProviderMediaItem[]; error: string | null }>
  >([]);
  const [globalProvidersLoading, setGlobalProvidersLoading] = useState(false);

  const [rawGlobalExtResults, setRawGlobalExtResults] = useState<
    Array<{ ext: ExtInstalledEntry; items: ExtSearchItem[]; error: string | null; loading: boolean }>
  >([]);
  const [liveCatalogItems, setLiveCatalogItems] = useState<CatalogItem[]>([]);
  const [liveCatalogLoading, setLiveCatalogLoading] = useState(false);
  const [showFailedSources, setShowFailedSources] = useState(false);

  useEffect(() => {
    setShowFailedSources(false);
  }, [debouncedQuery]);

  const lastGlobalQueryRef = useRef(debouncedQuery.trim());
  const selectedProviderIdRef = useRef(selectedProviderId);
  selectedProviderIdRef.current = selectedProviderId;

  const consumePendingProviderDetail = useCallback(
    (list: ProviderInfo[]) => {
      const raw = window.sessionStorage.getItem("winstream.open_provider_detail");
      if (!raw) return;
      window.sessionStorage.removeItem("winstream.open_provider_detail");
      try {
        const parsed = JSON.parse(raw) as {
          provider?: ProviderInfo;
          item?: ProviderMediaItem;
        };
        if (
          parsed.provider &&
          parsed.item &&
          list.some((p) => p.id === parsed.provider?.id)
        ) {
          setSelectedProviderId(parsed.provider.id);
          openProviderDetail(parsed.provider, parsed.item, {
            backLabel: `Back to ${parsed.provider.name}`,
          });
        }
      } catch {
        // Ignore malformed sessionStorage payload
      }
    },
    [openProviderDetail]
  );

  const loadProviders = useCallback(async () => {
    try {
      const list = await listProviders();
      const activeIds = new Set(list.map((p) => p.id));
      setProviders(list);
      setRawGlobalProviderResults((cur) =>
        pruneByActiveIds(cur, (row) => row.provider.id, activeIds)
      );
      setSelectedProviderId((prev) =>
        prev !== "catalog" && !prev.startsWith("ext:") && !activeIds.has(prev)
          ? "catalog"
          : prev
      );
      consumePendingProviderDetail(list);
    } catch {
      // Keep local catalog available even if provider registry failed
    }
  }, [consumePendingProviderDetail]);

  const loadExtensions = useCallback(async () => {
    try {
      const list = (await extListInstalled()).filter(
        (e) => e.enabled !== false && !isNuvioExtension(e)
      );
      const enabledIds = new Set(list.map((e) => e.id));
      setExtensions(list);
      setRawGlobalExtResults((cur) =>
        pruneByActiveIds(cur, (row) => row.ext.id, enabledIds)
      );
      if (selectedProviderIdRef.current.startsWith("ext:")) {
        const currentExtId = selectedProviderIdRef.current.slice(4);
        if (!enabledIds.has(currentExtId)) {
          setSelectedProviderId("catalog");
        }
      }
      const pending = window.sessionStorage.getItem("winstream.active_ext_id");
      const pendingDetail = window.sessionStorage.getItem("winstream.open_ext_detail");
      if (pending && list.some((e) => e.id === pending)) {
        const targetExt = list.find((e) => e.id === pending);
        window.sessionStorage.removeItem("winstream.active_ext_id");
        setSelectedProviderId(`ext:${pending}`);
        if (pendingDetail && targetExt) {
          window.sessionStorage.removeItem("winstream.open_ext_detail");
          try {
            const parsed = JSON.parse(pendingDetail) as ExtSearchItem;
            openExtensionDetail(targetExt, parsed.url, parsed.name, {
              itemPoster: parsed.posterUrl || undefined,
              backLabel: `Back to ${targetExt.name}`,
            });
          } catch {
            // Ignore malformed sessionStorage payload
          }
        }
      }
    } catch {
      // Ignore outside Tauri runtime
    }
  }, [openExtensionDetail]);

  useEffect(() => {
    void loadProviders();
    void loadExtensions();
    const onUpdated = () => {
      void loadProviders();
    };
    const onExtUpdated = () => {
      void loadExtensions();
    };
    window.addEventListener(PROVIDERS_UPDATED_EVENT, onUpdated);
    window.addEventListener(EXTENSIONS_UPDATED_EVENT, onExtUpdated);
    window.addEventListener(OPEN_PROVIDER_DETAIL_EVENT, onUpdated);
    window.addEventListener(OPEN_EXT_DETAIL_EVENT, onExtUpdated);
    return () => {
      window.removeEventListener(PROVIDERS_UPDATED_EVENT, onUpdated);
      window.removeEventListener(EXTENSIONS_UPDATED_EVENT, onExtUpdated);
      window.removeEventListener(OPEN_PROVIDER_DETAIL_EVENT, onUpdated);
      window.removeEventListener(OPEN_EXT_DETAIL_EVENT, onExtUpdated);
    };
  }, [loadExtensions, loadProviders]);

  const activeExtension = useMemo(
    () =>
      selectedProviderId.startsWith("ext:")
        ? extensions.find((e) => `ext:${e.id}` === selectedProviderId) ?? null
        : null,
    [extensions, selectedProviderId]
  );

  useEffect(() => {
    if (!activeExtension) return;
    let active = true;
    const timer = window.setTimeout(() => {
      setExtLoading(true);
      setExtError(null);
      const trimmed = extQuery.trim();
      const req =
        trimmed === "" && extBrowseMode === "latest"
          ? extLatest(activeExtension.id, extPage)
          : extSearch(activeExtension.id, trimmed, extPage);
      void req
        .then((res) => {
          if (!active) return;
          setExtItems(res.items);
          setExtHasNext(res.hasNextPage);
        })
        .catch((err: unknown) => {
          if (!active) return;
          setExtItems([]);
          setExtHasNext(false);
          setExtError(err instanceof Error ? err.message : String(err));
        })
        .finally(() => {
          if (active) setExtLoading(false);
        });
    }, 200);
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [activeExtension, extBrowseMode, extPage, extQuery]);

  const activeProvider = useMemo(
    () => providers.find((p) => p.id === selectedProviderId) ?? null,
    [providers, selectedProviderId]
  );

  const availableFeeds = useMemo<ProviderFeedKind[]>(() => {
    if (!activeProvider) return [];
    const list: ProviderFeedKind[] = [];
    if (activeProvider.hasHome) list.push("home");
    if (activeProvider.hasMovies) list.push("movies");
    if (activeProvider.hasSeries) list.push("series");
    return list;
  }, [activeProvider]);

  useEffect(() => {
    const first = availableFeeds[0];
    if (first && !availableFeeds.includes(activeFeed)) {
      setActiveFeed(first);
    }
  }, [availableFeeds, activeFeed]);

  // Sync top-bar search query into provider / extension query when typing in top bar
  useEffect(() => {
    if (selectedProviderId.startsWith("ext:") && debouncedQuery) {
      setExtQuery(debouncedQuery);
      setExtPage(1);
    } else if (selectedProviderId !== "catalog" && debouncedQuery) {
      setProviderQuery(debouncedQuery);
    }
  }, [debouncedQuery, selectedProviderId]);

  useEffect(() => {
    if (!activeProvider) return;
    let active = true;
    const trimmed = providerQuery.trim();
    const useFeed = trimmed === "" && availableFeeds.length > 0;
    if (trimmed === "" && !useFeed) {
      setProviderItems([]);
      setProviderError(null);
      setProviderLoading(false);
      return;
    }
    const feedToLoad = availableFeeds.includes(activeFeed)
      ? activeFeed
      : availableFeeds[0] ?? "home";
    const timer = window.setTimeout(() => {
      setProviderLoading(true);
      setProviderError(null);
      const req = useFeed
        ? getProviderFeed(activeProvider.id, feedToLoad)
        : searchMedia(activeProvider.id, trimmed);
      void req
        .then((res) => {
          if (active) setProviderItems(res);
        })
        .catch((err: unknown) => {
          if (active) {
            setProviderItems([]);
            setProviderError(err instanceof Error ? err.message : String(err));
          }
        })
        .finally(() => {
          if (active) setProviderLoading(false);
        });
    }, 220);

    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [activeProvider, providerQuery, activeFeed, availableFeeds]);

  // Auto-close any open detail view when a new global search query arrives
  useEffect(() => {
    const trimmed = debouncedQuery.trim();
    if (trimmed && trimmed !== lastGlobalQueryRef.current) {
      closeDetail();
    }
    lastGlobalQueryRef.current = trimmed;
  }, [closeDetail, debouncedQuery]);

  // Unified global search across all enabled JS extensions when on "All Sources"
  useEffect(() => {
    const trimmed = debouncedQuery.trim();
    if (
      selectedProviderId !== "catalog" ||
      extensions.length === 0 ||
      !trimmed ||
      categoryFilter === "live"
    ) {
      setRawGlobalExtResults([]);
      return;
    }
    let active = true;
    setRawGlobalExtResults(
      extensions.map((ext) => ({ ext, items: [], error: null, loading: true }))
    );
    extensions.forEach((ext) => {
      void extSearch(ext.id, trimmed, 1)
        .then((res) => {
          if (!active) return;
          setRawGlobalExtResults((prev) =>
            prev.map((row) =>
              row.ext.id === ext.id
                ? { ext, items: res.items, error: null, loading: false }
                : row
            )
          );
        })
        .catch((err: unknown) => {
          if (!active) return;
          const msg = err instanceof Error ? err.message : String(err);
          setRawGlobalExtResults((prev) =>
            prev.map((row) =>
              row.ext.id === ext.id
                ? { ext, items: [], error: msg, loading: false }
                : row
            )
          );
        });
    });
    return () => {
      active = false;
    };
  }, [selectedProviderId, extensions, debouncedQuery, categoryFilter]);

  const globalExtLoading = useMemo(
    () => rawGlobalExtResults.some((row) => row.loading),
    [rawGlobalExtResults]
  );

  const globalExtResults = useMemo(
    () =>
      rawGlobalExtResults.map((row) => ({
        ...row,
        items: hideNsfw
          ? row.items.filter((entry) => !isNsfwContent({ title: entry.name }))
          : row.items,
      })),
    [hideNsfw, rawGlobalExtResults]
  );

  const visibleExtItems = useMemo(
    () =>
      hideNsfw
        ? extItems.filter((entry) => !isNsfwContent({ title: entry.name }))
        : extItems,
    [extItems, hideNsfw]
  );

  const visibleProviderItems = useMemo(
    () => (hideNsfw ? providerItems.filter((item) => !isNsfwContent(item)) : providerItems),
    [hideNsfw, providerItems]
  );

  const globalExtTotal = useMemo(
    () => globalExtResults.reduce((sum, row) => sum + row.items.length, 0),
    [globalExtResults]
  );

  // Unified global search across all enabled providers when on "All Sources"
  useEffect(() => {
    if (selectedProviderId !== "catalog" || providers.length === 0) {
      setRawGlobalProviderResults([]);
      setGlobalProvidersLoading(false);
      return;
    }
    const trimmed = debouncedQuery.trim();
    if (!trimmed) {
      setRawGlobalProviderResults([]);
      setGlobalProvidersLoading(false);
      return;
    }
    let active = true;
    setGlobalProvidersLoading(true);
    void Promise.allSettled(
      providers.map((p) => searchMedia(p.id, trimmed).then((items) => ({ provider: p, items })))
    )
      .then((settled) => {
        if (!active) return;
        const mapped = settled.map((res, idx) => {
          const fallbackProvider = providers[idx];
          if (res.status === "fulfilled") {
            return { provider: res.value.provider, items: res.value.items, error: null };
          }
          return {
            provider: fallbackProvider ?? { id: String(idx), name: "Provider", kind: "json_rest" },
            items: [],
            error: res.reason instanceof Error ? res.reason.message : String(res.reason),
          };
        });
        setRawGlobalProviderResults(mapped);
      })
      .finally(() => {
        if (active) setGlobalProvidersLoading(false);
      });

    return () => {
      active = false;
    };
  }, [selectedProviderId, providers, debouncedQuery]);

  const globalProviderResults = useMemo(
    () =>
      rawGlobalProviderResults.map((entry) => ({
        ...entry,
        items: entry.items.filter((item) => {
          if (hideNsfw && isNsfwContent(item)) return false;
          const lower = item.mediaType.toLowerCase();
          if (categoryFilter === "movies" && lower !== "movie") return false;
          if (categoryFilter === "series" && lower !== "tv" && lower !== "series") return false;
          if (categoryFilter === "anime" && !isAnimeMediaItem(item)) return false;
          if (categoryFilter === "live" && !isLiveMediaItem(item)) return false;
          return providerItemMatchesLanguage(
            item,
            languageFilter,
            includeUntaggedInLanguageFilter
          );
        }),
      })),
    [
      rawGlobalProviderResults,
      hideNsfw,
      categoryFilter,
      languageFilter,
      includeUntaggedInLanguageFilter,
    ]
  );

  const globalProviderTotal = useMemo(
    () => globalProviderResults.reduce((sum, entry) => sum + entry.items.length, 0),
    [globalProviderResults]
  );

  // Live Stremio/Cinemeta catalog search so any title is discoverable beyond cached Home items
  useEffect(() => {
    const trimmed = debouncedQuery.trim();
    if (selectedProviderId !== "catalog" || trimmed.length < 2) {
      setLiveCatalogItems([]);
      setLiveCatalogLoading(false);
      return;
    }
    let active = true;
    setLiveCatalogLoading(true);
    void searchStremioCatalogs(trimmed, categoryFilter, 36)
      .then((items) => {
        if (active) setLiveCatalogItems(items);
      })
      .catch(() => {
        if (active) setLiveCatalogItems([]);
      })
      .finally(() => {
        if (active) setLiveCatalogLoading(false);
      });
    return () => {
      active = false;
    };
  }, [selectedProviderId, debouncedQuery, categoryFilter]);

  const mergedCatalog = useMemo(() => {
    const filterNsfw = (list: CatalogItem[]) =>
      hideNsfw ? list.filter((item) => !isNsfwContent(item)) : list;
    if (!debouncedQuery.trim() || liveCatalogItems.length === 0) {
      return filterNsfw(catalog);
    }
    const seen = new Set<string>();
    const out: CatalogItem[] = [];
    for (const item of filterNsfw(catalog)) {
      const key = `${item.pluginId}:${item.itemId}`;
      if (!seen.has(key)) {
        seen.add(key);
        out.push(item);
      }
    }
    for (const item of filterNsfw(liveCatalogItems)) {
      const key = `${item.pluginId}:${item.itemId}`;
      if (!seen.has(key)) {
        seen.add(key);
        out.push(item);
      }
    }
    return out;
  }, [catalog, liveCatalogItems, debouncedQuery, hideNsfw]);

  const failedGlobalSources = useMemo(() => {
    const out: Array<{
      key: string;
      name: string;
      kind: "provider" | "extension";
      error: string;
    }> = [];
    for (const row of globalProviderResults) {
      if (row.error && row.items.length === 0) {
        out.push({
          key: `provider:${row.provider.id}`,
          name: row.provider.name,
          kind: "provider",
          error: row.error,
        });
      }
    }
    for (const row of rawGlobalExtResults) {
      if (!row.loading && row.error && row.items.length === 0) {
        out.push({
          key: `ext:${row.ext.id}`,
          name: row.ext.name,
          kind: "extension",
          error: row.error,
        });
      }
    }
    return out;
  }, [globalProviderResults, rawGlobalExtResults]);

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
            {activeExtension
              ? visibleExtItems.length
              : activeProvider
                ? visibleProviderItems.length
                : mergedCatalog.length + globalProviderTotal + globalExtTotal}
          </span>
        </div>

        {!activeProvider && !activeExtension && hasFilters && (
          <button
            type="button"
            onClick={resetFilters}
            className="h-8 rounded-lg border border-[#27272a] bg-[#18181b] px-3 text-[12px] font-medium text-[#fafafa] hover:bg-[#1f1f23]"
          >
            Clear filters
          </button>
        )}
      </div>

      {/* Provider & Extension Selector */}
      {(providers.length > 0 || extensions.length > 0) && (
        <div className="scrollbar-none flex items-center gap-2 overflow-x-auto pb-0.5">
          <button
            type="button"
            onClick={() => {
              setSelectedProviderId("catalog");
              closeDetail();
            }}
            className={`h-8 shrink-0 rounded-lg px-3 text-[12px] font-medium transition-colors ${
              selectedProviderId === "catalog"
                ? "border border-indigo-400/50 bg-indigo-600 font-semibold text-white shadow-sm hover:bg-indigo-500"
                : "border border-[#27272a] bg-[#18181b] text-[#a1a1aa] hover:bg-[#1f1f23] hover:text-[#fafafa]"
            }`}
          >
            All Sources
          </button>
          {providers.map((p) => {
            const active = selectedProviderId === p.id;
            return (
              <button
                key={p.id}
                type="button"
                onClick={() => {
                  setSelectedProviderId(p.id);
                  closeDetail();
                }}
                className={`h-8 shrink-0 rounded-lg px-3 text-[12px] font-medium transition-colors ${
                  active
                    ? "border border-indigo-400/50 bg-indigo-600 font-semibold text-white shadow-sm hover:bg-indigo-500"
                    : "border border-[#27272a] bg-[#18181b] text-[#a1a1aa] hover:bg-[#1f1f23] hover:text-[#fafafa]"
                }`}
              >
                {p.name}
              </button>
            );
          })}
          {extensions.map((ext) => {
            const key = `ext:${ext.id}`;
            const active = selectedProviderId === key;
            return (
              <button
                key={key}
                type="button"
                onClick={() => {
                  setSelectedProviderId(key);
                  setExtPage(1);
                  closeDetail();
                }}
                className={`inline-flex h-8 shrink-0 items-center gap-1.5 rounded-lg px-3 text-[12px] font-medium transition-colors ${
                  active
                    ? "border border-indigo-400/50 bg-indigo-600 font-semibold text-white shadow-sm hover:bg-indigo-500"
                    : "border border-[#27272a] bg-[#18181b] text-[#a1a1aa] hover:bg-[#1f1f23] hover:text-[#fafafa]"
                }`}
              >
                <Puzzle className="h-3 w-3" />
                <span>{ext.name}</span>
              </button>
            );
          })}
        </div>
      )}

      {activeExtension ? (
        <div className="space-y-4">
          <div className="flex flex-wrap items-center gap-3">
            <div className="relative w-full max-w-md flex-1">
              <Search className="pointer-events-none absolute top-1/2 left-3 h-4 w-4 -translate-y-1/2 text-[#71717a]" />
              <input
                type="search"
                value={extQuery}
                onChange={(e) => {
                  setExtQuery(e.target.value);
                  setExtPage(1);
                }}
                placeholder={`Search ${activeExtension.name} (leave empty to browse)...`}
                className="h-9 w-full rounded-lg border border-[#27272a] bg-[#18181b] pr-3 pl-9 text-[13px] text-[#fafafa] placeholder:text-[#71717a] focus:border-indigo-500 focus:outline-none focus:ring-2 focus:ring-indigo-500/35"
              />
            </div>

            {extQuery.trim() === "" && (
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={() => {
                    setExtBrowseMode("popular");
                    setExtPage(1);
                  }}
                  className={`h-8 rounded-lg px-3 text-[12px] font-medium transition-colors ${
                    extBrowseMode === "popular"
                      ? "border border-indigo-400/50 bg-indigo-600/90 text-white"
                      : "border border-[#27272a] bg-[#18181b] text-[#a1a1aa] hover:bg-[#1f1f23] hover:text-[#fafafa]"
                  }`}
                >
                  Popular
                </button>
                <button
                  type="button"
                  onClick={() => {
                    setExtBrowseMode("latest");
                    setExtPage(1);
                  }}
                  className={`h-8 rounded-lg px-3 text-[12px] font-medium transition-colors ${
                    extBrowseMode === "latest"
                      ? "border border-indigo-400/50 bg-indigo-600/90 text-white"
                      : "border border-[#27272a] bg-[#18181b] text-[#a1a1aa] hover:bg-[#1f1f23] hover:text-[#fafafa]"
                  }`}
                >
                  Latest
                </button>
              </div>
            )}
          </div>

          {extError && (
            <div className="rounded-xl border border-red-500/35 bg-red-500/10 p-3.5 text-[12px] text-red-300">
              {extError}
            </div>
          )}

          {extLoading ? (
            <MediaGridSkeleton aspectRatio="2:3" />
          ) : visibleExtItems.length === 0 ? (
            <EmptyState
              icon={Puzzle}
              title={`No results from ${activeExtension.name}`}
              description="Try a different search query or check the extension in Extensions."
            />
          ) : (
            <div className="space-y-4">
              <div className="grid grid-cols-[repeat(auto-fill,minmax(160px,1fr))] gap-4">
                {visibleExtItems.map((entry) => (
                  <button
                    key={entry.url}
                    type="button"
                    onClick={() =>
                      openExtensionDetail(activeExtension, entry.url, entry.name, {
                        itemPoster: entry.posterUrl || undefined,
                        backLabel: `Back to ${activeExtension.name}`,
                      })
                    }
                    className="group overflow-hidden rounded-xl border border-[#27272a] bg-[#18181b] text-left transition-transform duration-150 hover:-translate-y-0.5 hover:border-[#3f3f46]"
                  >
                    <div className="relative aspect-[2/3] w-full overflow-hidden bg-[#111114]">
                      {entry.posterUrl ? (
                        <img
                          src={entry.posterUrl}
                          alt={entry.name}
                          loading="lazy"
                          className="h-full w-full object-cover transition-transform duration-200 group-hover:scale-105"
                        />
                      ) : (
                        <div className="flex h-full w-full items-center justify-center text-[#52525b]">
                          <Tv className="h-8 w-8" />
                        </div>
                      )}
                    </div>
                    <div className="p-2.5">
                      <p className="truncate text-[13px] font-semibold text-[#fafafa]">
                        {entry.name}
                      </p>
                      <p className="mt-0.5 text-[11px] text-[#71717a]">{activeExtension.name}</p>
                    </div>
                  </button>
                ))}
              </div>
              {(extPage > 1 || extHasNext) && (
                <div className="flex items-center justify-center gap-2 pt-2">
                  <button
                    type="button"
                    disabled={extPage <= 1}
                    onClick={() => setExtPage((p) => Math.max(1, p - 1))}
                    className="h-8 rounded-lg border border-[#27272a] bg-[#18181b] px-3 text-[12px] text-[#fafafa] disabled:opacity-40"
                  >
                    Previous
                  </button>
                  <span className="text-[12px] text-[#a1a1aa] tabular-nums">Page {extPage}</span>
                  <button
                    type="button"
                    disabled={!extHasNext}
                    onClick={() => setExtPage((p) => p + 1)}
                    className="h-8 rounded-lg border border-[#27272a] bg-[#18181b] px-3 text-[12px] text-[#fafafa] disabled:opacity-40"
                  >
                    Next
                  </button>
                </div>
              )}
            </div>
          )}
        </div>
      ) : !activeProvider ? (
        <div className="space-y-6">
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
                  : ""}
              .
            </p>
          )}

          <LanguageFilterBanner />

          {/* Catalog & Cinemeta Results (shown FIRST so movie/series hits appear above anime extensions) */}
          {debouncedQuery.trim().length >= 2 && liveCatalogLoading && (
            <div className="flex items-center gap-2 text-[12px] text-[#a1a1aa]">
              <Loader2 className="h-3.5 w-3.5 animate-spin text-indigo-400" />
              <span>Searching Cinemeta &amp; catalogs...</span>
            </div>
          )}

          {bootstrapping || catalogLoading ? (
            <MediaGridSkeleton aspectRatio={settings.preferredAspectRatio} />
          ) : mergedCatalog.length > 0 ? (
            <div className="space-y-3">
              {(globalProviderTotal > 0 || globalExtTotal > 0 || liveCatalogItems.length > 0) && (
                <div className="flex items-center gap-2">
                  <h2 className="text-[14px] font-semibold text-[#fafafa]">
                    Catalog &amp; Cinemeta
                  </h2>
                  <span className="rounded-md border border-[#27272a] bg-[#18181b] px-2 py-0.5 text-[11px] font-semibold text-[#a1a1aa] tabular-nums">
                    {mergedCatalog.length}
                  </span>
                </div>
              )}
              <MediaGrid items={mergedCatalog} />
            </div>
          ) : null}

          {/* Unified Provider Results */}
          {debouncedQuery.trim() && globalProvidersLoading && (
            <div className="flex items-center gap-2 text-[12px] text-[#a1a1aa]">
              <Loader2 className="h-3.5 w-3.5 animate-spin text-indigo-400" />
              <span>Searching API providers...</span>
            </div>
          )}

          {debouncedQuery.trim() &&
            !globalProvidersLoading &&
            globalProviderResults.map(({ provider, items }) => {
              if (items.length === 0) return null;
              return (
                <div key={provider.id} className="space-y-3">
                  <div className="flex items-center gap-2">
                    <h2 className="text-[14px] font-semibold text-[#fafafa]">
                      {provider.name}
                    </h2>
                    <span className="rounded-md border border-[#27272a] bg-[#18181b] px-2 py-0.5 text-[11px] font-semibold text-[#a1a1aa] tabular-nums">
                      {items.length}
                    </span>
                  </div>
                  <ProviderCardGrid
                    items={items}
                    keyPrefix={provider.id}
                    onSelect={(item) =>
                      openProviderDetail(provider, item, {
                        backLabel: "Back to Search",
                        relatedItems: items,
                      })
                    }
                  />
                </div>
              );
            })}

          {/* Unified Extension Results */}
          {debouncedQuery.trim() && globalExtLoading && (
            <div className="flex items-center gap-2 text-[12px] text-[#a1a1aa]">
              <Loader2 className="h-3.5 w-3.5 animate-spin text-indigo-400" />
              <span>Searching installed extensions...</span>
            </div>
          )}

          {debouncedQuery.trim() &&
            globalExtResults.map(({ ext, items, loading }) => {
              if (loading || items.length === 0) return null;
              return (
                <div key={`global-ext-${ext.id}`} className="space-y-3">
                  <div className="flex items-center gap-2">
                    <Puzzle className="h-3.5 w-3.5 text-indigo-400" />
                    <h2 className="text-[14px] font-semibold text-[#fafafa]">{ext.name}</h2>
                    <span className="rounded-md border border-[#27272a] bg-[#18181b] px-2 py-0.5 text-[11px] font-semibold text-[#a1a1aa] tabular-nums">
                      {items.length}
                    </span>
                  </div>
                  <div className="grid grid-cols-[repeat(auto-fill,minmax(160px,1fr))] gap-4">
                    {items.map((entry) => (
                      <ExtResultCard
                        key={`${ext.id}-${entry.url}`}
                        entry={entry}
                        sourceName={ext.name}
                        onSelect={() =>
                          openExtensionDetail(ext, entry.url, entry.name, {
                            itemPoster: entry.posterUrl || undefined,
                            backLabel: "Back to Search",
                          })
                        }
                      />
                    ))}
                  </div>
                </div>
              );
            })}

          {debouncedQuery.trim() && failedGlobalSources.length > 0 && (
            <div className="rounded-xl border border-[#27272a] bg-[#111114] px-3.5 py-2.5 text-[12px]">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <p className="min-w-0 truncate text-[#a1a1aa]">
                  <span className="font-medium text-amber-300">
                    {failedGlobalSources.length} source
                    {failedGlobalSources.length === 1 ? "" : "s"} unavailable
                  </span>{" "}
                  ({failedGlobalSources.map((s) => s.name).join(", ")})
                </p>
                <button
                  type="button"
                  onClick={() => setShowFailedSources((prev) => !prev)}
                  className="shrink-0 rounded-md border border-[#27272a] bg-[#18181b] px-2.5 py-1 text-[11px] font-medium text-[#d4d4d8] hover:bg-[#1f1f23] hover:text-[#fafafa]"
                >
                  {showFailedSources ? "Hide details" : "Show details"}
                </button>
              </div>
              {showFailedSources && (
                <div className="mt-2.5 space-y-1.5 border-t border-[#27272a] pt-2.5">
                  {failedGlobalSources.map((src) => (
                    <div
                      key={src.key}
                      className="flex flex-col gap-0.5 rounded-lg border border-[#27272a] bg-[#09090b] px-2.5 py-1.5 text-[11px] sm:flex-row sm:items-baseline sm:gap-2"
                    >
                      <span className="shrink-0 font-semibold text-[#d4d4d8]">
                        {src.name}
                      </span>
                      <span className="min-w-0 break-words [overflow-wrap:anywhere] text-rose-300/90">
                        {src.error}
                      </span>
                    </div>
                  ))}
                  {failedGlobalSources.some((src) => !src.key.startsWith("ext:")) && (
                    <div className="flex justify-end pt-1">
                      <button
                        type="button"
                        onClick={() => setActiveView("plugins")}
                        className="rounded-md border border-[#27272a] bg-[#18181b] px-2.5 py-1 text-[11px] font-medium text-indigo-300 hover:bg-[#1f1f23] hover:text-indigo-200"
                      >
                        Open Plugins / Repos
                      </button>
                    </div>
                  )}
                </div>
              )}
            </div>
          )}

          {!bootstrapping &&
            !catalogLoading &&
            !liveCatalogLoading &&
            mergedCatalog.length === 0 &&
            globalProviderTotal === 0 &&
            globalExtTotal === 0 &&
            !globalProvidersLoading &&
            !globalExtLoading && (
              <EmptyState
                icon={Search}
                title="No matching streams"
                description="No streams in your enabled repositories, API providers, or extensions matched this query."
                actionLabel={hasFilters ? "Reset Filters" : "Focus Search"}
                onAction={() => {
                  if (hasFilters) {
                    resetFilters();
                  } else {
                    searchInputRef.current?.focus();
                  }
                }}
              />
            )}
        </div>
      ) : (
        <div className="space-y-4">
          <div className="flex flex-wrap items-center gap-3">
            <div className="relative w-full max-w-md flex-1">
              <Search className="pointer-events-none absolute top-1/2 left-3 h-4 w-4 -translate-y-1/2 text-[#71717a]" />
              <input
                type="search"
                value={providerQuery}
                onChange={(e) => setProviderQuery(e.target.value)}
                placeholder={`Search ${activeProvider.name}...`}
                className="h-9 w-full rounded-lg border border-[#27272a] bg-[#18181b] pr-3 pl-9 text-[13px] text-[#fafafa] placeholder:text-[#71717a] focus:border-indigo-500 focus:outline-none focus:ring-2 focus:ring-indigo-500/35"
              />
            </div>

            {providerQuery.trim() === "" && availableFeeds.length > 0 && (
              <div className="flex items-center gap-1.5">
                {availableFeeds.map((feed) => {
                  const active = activeFeed === feed;
                  const label =
                    feed === "home" ? "Home" : feed === "movies" ? "Movies" : "Series";
                  return (
                    <button
                      key={feed}
                      type="button"
                      onClick={() => setActiveFeed(feed)}
                      className={`h-8 rounded-lg px-3 text-[12px] font-medium transition-colors ${
                        active
                          ? "border border-indigo-400/50 bg-indigo-600/90 text-white"
                          : "border border-[#27272a] bg-[#18181b] text-[#a1a1aa] hover:bg-[#1f1f23] hover:text-[#fafafa]"
                      }`}
                    >
                      {label}
                    </button>
                  );
                })}
              </div>
            )}
          </div>

          {providerError && (
            <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-red-500/35 bg-red-500/10 p-3.5 text-[12px] text-red-300">
              <span className="min-w-0 flex-1 break-words [overflow-wrap:anywhere]">
                {providerError}
              </span>
              <button
                type="button"
                onClick={() => setActiveView("plugins")}
                className="shrink-0 rounded-lg border border-red-400/35 bg-red-500/15 px-3 py-1.5 text-[11px] font-medium text-red-100 hover:bg-red-500/25"
              >
                Open Plugins / Repos
              </button>
            </div>
          )}

          {providerLoading ? (
            <MediaGridSkeleton aspectRatio="2:3" />
          ) : visibleProviderItems.length === 0 ? (
            <EmptyState
              icon={Search}
              title={
                providerQuery.trim() === "" && availableFeeds.length === 0
                  ? `Search ${activeProvider.name}`
                  : `No results from ${activeProvider.name}`
              }
              description={
                providerQuery.trim() === "" && availableFeeds.length === 0
                  ? "Type a title above to search, or configure a home/movies/series feed in providers.json."
                  : "Try a different search term or check the provider endpoints in Plugins / Repos."
              }
              actionLabel={providerQuery ? "Clear search" : undefined}
              onAction={providerQuery ? () => setProviderQuery("") : undefined}
            />
          ) : (
            <ProviderCardGrid
              items={visibleProviderItems}
              onSelect={(item) =>
                openProviderDetail(activeProvider, item, {
                  backLabel: `Back to ${activeProvider.name}`,
                  relatedItems: visibleProviderItems,
                })
              }
            />
          )}
        </div>
      )}
    </section>
  );
}
