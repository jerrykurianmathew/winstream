import { ArrowLeft, Film, Loader2, Play, Search, Tv } from "lucide-react";
import { useCallback, useEffect, useMemo, useState } from "react";
import { EmptyState } from "../components/EmptyState";
import { LanguageFilterBanner } from "../components/LanguageFilterBanner";
import { MediaGrid } from "../components/MediaGrid";
import { MediaGridSkeleton } from "../components/Skeletons";
import { UNTAGGED_LANGUAGE_FILTER } from "../lib/languages";
import {
  PROVIDERS_UPDATED_EVENT,
  getMediaDetails,
  getProviderFeed,
  getStreams,
  listProviders,
  playProviderStream,
  searchMedia,
  type ProviderEpisode,
  type ProviderFeedKind,
  type ProviderInfo,
  type ProviderMediaDetails,
  type ProviderMediaItem,
  type ProviderStreamSource,
} from "../lib/tauriApi";
import { useAppStore } from "../store/useAppStore";

function qualityScore(q: string): number {
  const lower = q.toLowerCase();
  if (lower.includes("2160") || lower.includes("4k")) return 2160;
  if (lower.includes("1440") || lower.includes("2k")) return 1440;
  if (lower.includes("1080")) return 1080;
  if (lower.includes("720")) return 720;
  if (lower.includes("480")) return 480;
  if (lower.includes("360")) return 360;
  return 500;
}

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
    pushToast,
  } = useAppStore();

  const [providers, setProviders] = useState<ProviderInfo[]>([]);
  const [selectedProviderId, setSelectedProviderId] = useState<string>("catalog");
  const [providerQuery, setProviderQuery] = useState("");
  const [activeFeed, setActiveFeed] = useState<ProviderFeedKind>("home");
  const [providerItems, setProviderItems] = useState<ProviderMediaItem[]>([]);
  const [providerLoading, setProviderLoading] = useState(false);
  const [providerError, setProviderError] = useState<string | null>(null);

  const [globalProviderResults, setGlobalProviderResults] = useState<
    Array<{ provider: ProviderInfo; items: ProviderMediaItem[]; error: string | null }>
  >([]);
  const [globalProvidersLoading, setGlobalProvidersLoading] = useState(false);

  const [openedProvider, setOpenedProvider] = useState<ProviderInfo | null>(null);
  const [selectedItem, setSelectedItem] = useState<ProviderMediaItem | null>(null);
  const [details, setDetails] = useState<ProviderMediaDetails | null>(null);
  const [detailsLoading, setDetailsLoading] = useState(false);
  const [detailsError, setDetailsError] = useState<string | null>(null);
  const [selectedSeason, setSelectedSeason] = useState<number>(1);
  const [selectedEpisode, setSelectedEpisode] = useState<ProviderEpisode | null>(null);
  const [streams, setStreams] = useState<ProviderStreamSource[]>([]);
  const [streamsLoading, setStreamsLoading] = useState(false);
  const [selectedStreamUrl, setSelectedStreamUrl] = useState<string>("");
  const [playingStream, setPlayingStream] = useState(false);

  const loadProviders = useCallback(async () => {
    try {
      const list = await listProviders();
      setProviders(list);
      setSelectedProviderId((prev) =>
        prev !== "catalog" && !list.some((p) => p.id === prev) ? "catalog" : prev
      );
    } catch {
      // Keep local catalog available even if provider registry failed
    }
  }, []);

  useEffect(() => {
    void loadProviders();
    const onUpdated = () => {
      void loadProviders();
    };
    window.addEventListener(PROVIDERS_UPDATED_EVENT, onUpdated);
    return () => window.removeEventListener(PROVIDERS_UPDATED_EVENT, onUpdated);
  }, [loadProviders]);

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

  // Sync top-bar search query into provider query when typing in top bar
  useEffect(() => {
    if (selectedProviderId !== "catalog" && debouncedQuery) {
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

  // Unified global search across all enabled providers when on "All Sources"
  useEffect(() => {
    if (selectedProviderId !== "catalog" || providers.length === 0) {
      setGlobalProviderResults([]);
      setGlobalProvidersLoading(false);
      return;
    }
    const trimmed = debouncedQuery.trim();
    if (!trimmed) {
      setGlobalProviderResults([]);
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
            const filtered = res.value.items.filter((item) => {
              const lower = item.mediaType.toLowerCase();
              if (categoryFilter === "movies") return lower === "movie";
              if (categoryFilter === "series") return lower === "tv" || lower === "series";
              return true;
            });
            return { provider: res.value.provider, items: filtered, error: null };
          }
          return {
            provider: fallbackProvider ?? { id: String(idx), name: "Provider", kind: "json_rest" },
            items: [],
            error: res.reason instanceof Error ? res.reason.message : String(res.reason),
          };
        });
        setGlobalProviderResults(mapped);
      })
      .finally(() => {
        if (active) setGlobalProvidersLoading(false);
      });

    return () => {
      active = false;
    };
  }, [selectedProviderId, providers, debouncedQuery, categoryFilter]);

  const detailProvider = openedProvider ?? activeProvider;

  const globalProviderTotal = useMemo(
    () => globalProviderResults.reduce((sum, entry) => sum + entry.items.length, 0),
    [globalProviderResults]
  );

  const openProviderItem = async (item: ProviderMediaItem, providerOverride?: ProviderInfo) => {
    const targetProvider = providerOverride ?? activeProvider;
    if (!targetProvider) return;
    setOpenedProvider(targetProvider);
    setSelectedItem(item);
    setDetails(null);
    setDetailsError(null);
    setStreams([]);
    setSelectedStreamUrl("");
    setSelectedEpisode(null);
    setDetailsLoading(true);
    try {
      const res = await getMediaDetails(targetProvider.id, item.id);
      setDetails(res);
      if (res.episodes.length > 0) {
        const firstSeason = res.episodes[0]?.season ?? 1;
        setSelectedSeason(firstSeason);
      } else {
        setStreamsLoading(true);
        try {
          const found = await getStreams(targetProvider.id, item.id);
          const sorted = [...found].sort((a, b) => qualityScore(b.quality) - qualityScore(a.quality));
          setStreams(sorted);
          if (sorted[0]) setSelectedStreamUrl(sorted[0].url);
        } finally {
          setStreamsLoading(false);
        }
      }
    } catch (err: unknown) {
      setDetailsError(err instanceof Error ? err.message : String(err));
    } finally {
      setDetailsLoading(false);
    }
  };

  const selectEpisode = async (ep: ProviderEpisode) => {
    if (!detailProvider || !selectedItem) return;
    setSelectedEpisode(ep);
    setStreams([]);
    setSelectedStreamUrl("");
    setStreamsLoading(true);
    try {
      const found = await getStreams(detailProvider.id, selectedItem.id, ep.id);
      const sorted = [...found].sort((a, b) => qualityScore(b.quality) - qualityScore(a.quality));
      setStreams(sorted);
      if (sorted[0]) setSelectedStreamUrl(sorted[0].url);
    } catch (err: unknown) {
      pushToast("error", "Failed to load streams", err instanceof Error ? err.message : String(err));
    } finally {
      setStreamsLoading(false);
    }
  };

  const handlePlay = async (source: ProviderStreamSource) => {
    if (!detailProvider || !selectedItem) return;
    setPlayingStream(true);
    try {
      const result = await playProviderStream(source, {
        title: details?.title ?? selectedItem.title,
        pluginName: detailProvider.name,
        episodeKey: selectedEpisode?.id,
        episodeTitle: selectedEpisode?.title,
        allSources: streams,
        scrobbleThreshold: settings.scrobbleThreshold,
        preferredAudioLang: settings.preferredAudioLang,
        preferredSubtitleLang: settings.preferredSubtitleLang,
        audioPreference: settings.audioPreference,
      });
      if (result.mode === "mpv") {
        pushToast("success", "Launched in mpv", `${selectedItem.title} (${source.quality})`);
      }
    } catch (err: unknown) {
      pushToast("error", "Playback failed", err instanceof Error ? err.message : String(err));
    } finally {
      setPlayingStream(false);
    }
  };

  const seasons = useMemo(() => {
    if (!details || details.episodes.length === 0) return [];
    const set = new Set<number>();
    details.episodes.forEach((e) => set.add(e.season));
    return Array.from(set).sort((a, b) => a - b);
  }, [details]);

  const seasonEpisodes = useMemo(
    () => (details ? details.episodes.filter((e) => e.season === selectedSeason) : []),
    [details, selectedSeason]
  );

  const selectedStream = streams.find((s) => s.url === selectedStreamUrl) ?? streams[0] ?? null;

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
            {activeProvider ? providerItems.length : catalog.length + globalProviderTotal}
          </span>
        </div>

        {!activeProvider && hasFilters && (
          <button
            type="button"
            onClick={resetFilters}
            className="h-8 rounded-lg border border-[#27272a] bg-[#18181b] px-3 text-[12px] font-medium text-[#fafafa] hover:bg-[#1f1f23]"
          >
            Clear filters
          </button>
        )}
      </div>

      {/* Provider Selector */}
      {providers.length > 0 && (
        <div className="scrollbar-none flex items-center gap-2 overflow-x-auto pb-0.5">
          <button
            type="button"
            onClick={() => {
              setSelectedProviderId("catalog");
              setOpenedProvider(null);
              setSelectedItem(null);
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
                  setOpenedProvider(null);
                  setSelectedItem(null);
                  setDetails(null);
                  setStreams([]);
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
        </div>
      )}

      {selectedItem && detailProvider ? (
        <div className="space-y-5">
          <button
            type="button"
            onClick={() => {
              setSelectedItem(null);
              setOpenedProvider(null);
              setDetails(null);
              setStreams([]);
              setSelectedEpisode(null);
            }}
            className="inline-flex h-9 items-center gap-2 rounded-lg border border-[#27272a] bg-[#18181b] px-3.5 text-[13px] font-medium text-[#fafafa] hover:bg-[#1f1f23]"
          >
            <ArrowLeft className="h-4 w-4" />
            <span>Back to {activeProvider ? activeProvider.name : "All Sources"}</span>
          </button>

          <div className="flex flex-col gap-5 rounded-2xl border border-[#27272a] bg-[#111114] p-5 md:flex-row">
            <div className="aspect-[2/3] w-36 shrink-0 overflow-hidden rounded-xl border border-[#27272a] bg-[#18181b] sm:w-44">
              {selectedItem.poster ? (
                <img
                  src={selectedItem.poster}
                  alt={selectedItem.title}
                  className="h-full w-full object-cover"
                />
              ) : (
                <div className="flex h-full w-full items-center justify-center text-[#52525b]">
                  {selectedItem.mediaType === "tv" || selectedItem.mediaType === "series" ? (
                    <Tv className="h-8 w-8" />
                  ) : (
                    <Film className="h-8 w-8" />
                  )}
                </div>
              )}
            </div>

            <div className="min-w-0 flex-1 space-y-3">
              <div>
                <h2 className="text-[22px] font-bold text-[#fafafa]">
                  {details?.title ?? selectedItem.title}
                </h2>
                <p className="mt-1 text-[12px] text-[#a1a1aa]">
                  {detailProvider.name} ·{" "}
                  {(details?.mediaType ?? selectedItem.mediaType) === "tv" ||
                  (details?.mediaType ?? selectedItem.mediaType) === "series"
                    ? "Series"
                    : "Movie"}
                  {selectedItem.year ? ` · ${selectedItem.year}` : ""}
                </p>
              </div>

              {detailsLoading && (
                <div className="flex items-center gap-2 text-[13px] text-[#a1a1aa]">
                  <Loader2 className="h-4 w-4 animate-spin text-indigo-400" />
                  <span>Loading details...</span>
                </div>
              )}

              {detailsError && (
                <div className="rounded-lg border border-red-500/35 bg-red-500/10 p-3 text-[12px] text-red-300">
                  {detailsError}
                </div>
              )}

              {details?.description && (
                <p className="max-w-3xl text-[13px] leading-relaxed text-[#d4d4d8]">
                  {details.description}
                </p>
              )}

              {/* Stream Quality Picker + Play */}
              {streamsLoading ? (
                <div className="flex items-center gap-2 pt-1 text-[12px] text-[#a1a1aa]">
                  <Loader2 className="h-3.5 w-3.5 animate-spin text-indigo-400" />
                  <span>Resolving streams...</span>
                </div>
              ) : streams.length > 0 ? (
                <div className="flex flex-wrap items-center gap-2.5 pt-2">
                  {streams.length > 1 && (
                    <select
                      aria-label="Select stream quality"
                      value={selectedStream?.url ?? ""}
                      onChange={(e) => setSelectedStreamUrl(e.target.value)}
                      className="h-10 rounded-lg border border-[#27272a] bg-[#18181b] px-3 text-[12px] font-medium text-[#fafafa] focus:border-indigo-500 focus:outline-none"
                    >
                      {streams.map((s, idx) => (
                        <option key={`${s.url}-${idx}`} value={s.url}>
                          {s.quality}
                          {s.subtitles.length > 0 ? ` (${s.subtitles.length} subs)` : ""}
                        </option>
                      ))}
                    </select>
                  )}

                  {selectedStream && (
                    <>
                      <button
                        type="button"
                        disabled={playingStream}
                        onClick={() => void handlePlay(selectedStream)}
                        className="inline-flex h-10 items-center gap-2 rounded-lg bg-[#6366f1] px-5 text-[13px] font-semibold text-white hover:bg-[#4f46e5] disabled:opacity-60"
                      >
                        <Play className="h-4 w-4 fill-current" />
                        <span>
                          {playingStream
                            ? "Launching..."
                            : `Play (${selectedStream.quality})`}
                        </span>
                      </button>
                      {selectedStream.subtitles.length > 0 && (
                        <span className="inline-flex h-8 items-center rounded-lg border border-indigo-400/30 bg-indigo-500/15 px-2.5 text-[11px] font-medium text-indigo-200">
                          CC · {selectedStream.subtitles.length} subs
                        </span>
                      )}
                    </>
                  )}
                </div>
              ) : (
                !detailsLoading &&
                (seasons.length === 0 || selectedEpisode !== null) && (
                  <p className="text-[12px] text-[#71717a]">
                    No playable streams returned for this selection.
                  </p>
                )
              )}
            </div>
          </div>

          {seasons.length > 0 && (
            <div className="space-y-3">
              <div className="flex flex-wrap items-center gap-2">
                {seasons.map((s) => (
                  <button
                    key={s}
                    type="button"
                    onClick={() => setSelectedSeason(s)}
                    className={`h-8 rounded-lg px-3 text-[12px] font-medium ${
                      selectedSeason === s
                        ? "bg-[#6366f1] text-white"
                        : "border border-[#27272a] bg-[#18181b] text-[#a1a1aa] hover:bg-[#1f1f23]"
                    }`}
                  >
                    Season {s}
                  </button>
                ))}
              </div>

              <div className="grid gap-2 sm:grid-cols-2 lg:grid-cols-3">
                {seasonEpisodes.map((ep) => {
                  const active = selectedEpisode?.id === ep.id;
                  return (
                    <button
                      key={ep.id}
                      type="button"
                      onClick={() => void selectEpisode(ep)}
                      className={`flex items-center justify-between gap-3 rounded-xl border p-3 text-left transition-colors ${
                        active
                          ? "border-indigo-500/60 bg-indigo-500/15 text-[#fafafa]"
                          : "border-[#27272a] bg-[#18181b] text-[#d4d4d8] hover:border-[#3f3f46] hover:bg-[#1f1f23]"
                      }`}
                    >
                      <div className="min-w-0">
                        <span className="font-mono text-[11px] font-semibold text-indigo-300">
                          E{String(ep.episode).padStart(2, "0")}
                        </span>
                        <p className="truncate text-[13px] font-medium">{ep.title}</p>
                      </div>
                      <Play className="h-4 w-4 shrink-0 text-indigo-400" />
                    </button>
                  );
                })}
              </div>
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

          {/* Unified Provider Results */}
          {debouncedQuery.trim() && globalProvidersLoading && (
            <div className="flex items-center gap-2 text-[12px] text-[#a1a1aa]">
              <Loader2 className="h-3.5 w-3.5 animate-spin text-indigo-400" />
              <span>Searching API providers...</span>
            </div>
          )}

          {debouncedQuery.trim() &&
            !globalProvidersLoading &&
            globalProviderResults.map(({ provider, items, error }) => {
              if (items.length === 0 && !error) return null;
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
                  {error && (
                    <div className="rounded-xl border border-red-500/35 bg-red-500/10 p-3 text-[12px] text-red-300">
                      {error}
                    </div>
                  )}
                  {items.length > 0 && (
                    <div className="grid grid-cols-[repeat(auto-fill,minmax(160px,1fr))] gap-4">
                      {items.map((item) => (
                        <button
                          key={`${provider.id}-${item.id}`}
                          type="button"
                          onClick={() => void openProviderItem(item, provider)}
                          className="group overflow-hidden rounded-xl border border-[#27272a] bg-[#18181b] text-left transition-transform duration-150 hover:-translate-y-0.5 hover:border-[#3f3f46]"
                        >
                          <div className="relative aspect-[2/3] w-full overflow-hidden bg-[#111114]">
                            {item.poster ? (
                              <img
                                src={item.poster}
                                alt={item.title}
                                loading="lazy"
                                className="h-full w-full object-cover transition-transform duration-200 group-hover:scale-105"
                              />
                            ) : (
                              <div className="flex h-full w-full items-center justify-center text-[#52525b]">
                                {item.mediaType === "tv" || item.mediaType === "series" ? (
                                  <Tv className="h-8 w-8" />
                                ) : (
                                  <Film className="h-8 w-8" />
                                )}
                              </div>
                            )}
                          </div>
                          <div className="p-2.5">
                            <p className="truncate text-[13px] font-semibold text-[#fafafa]">
                              {item.title}
                            </p>
                            <p className="mt-0.5 text-[11px] text-[#71717a]">
                              {item.mediaType === "tv" || item.mediaType === "series"
                                ? "Series"
                                : "Movie"}
                              {item.year ? ` · ${item.year}` : ""}
                            </p>
                          </div>
                        </button>
                      ))}
                    </div>
                  )}
                </div>
              );
            })}

          {/* Local Catalog Results */}
          {bootstrapping || catalogLoading ? (
            <MediaGridSkeleton aspectRatio={settings.preferredAspectRatio} />
          ) : catalog.length === 0 ? (
            globalProviderTotal === 0 && !globalProvidersLoading ? (
              <EmptyState
                icon={Search}
                title="No matching streams"
                description="No streams in your enabled repositories or API providers matched this query."
                actionLabel={hasFilters ? "Reset Filters" : "Focus Search"}
                onAction={() => {
                  if (hasFilters) {
                    resetFilters();
                  } else {
                    searchInputRef.current?.focus();
                  }
                }}
              />
            ) : null
          ) : (
            <div className="space-y-3">
              {globalProviderTotal > 0 && (
                <div className="flex items-center gap-2">
                  <h2 className="text-[14px] font-semibold text-[#fafafa]">Local Catalog</h2>
                  <span className="rounded-md border border-[#27272a] bg-[#18181b] px-2 py-0.5 text-[11px] font-semibold text-[#a1a1aa] tabular-nums">
                    {catalog.length}
                  </span>
                </div>
              )}
              <MediaGrid items={catalog} />
            </div>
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
            <div className="rounded-xl border border-red-500/35 bg-red-500/10 p-3.5 text-[12px] text-red-300">
              {providerError}
            </div>
          )}

          {providerLoading ? (
            <MediaGridSkeleton aspectRatio="2:3" />
          ) : providerItems.length === 0 ? (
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
            <div className="grid grid-cols-[repeat(auto-fill,minmax(160px,1fr))] gap-4">
              {providerItems.map((item) => (
                <button
                  key={item.id}
                  type="button"
                  onClick={() => void openProviderItem(item)}
                  className="group overflow-hidden rounded-xl border border-[#27272a] bg-[#18181b] text-left transition-transform duration-150 hover:-translate-y-0.5 hover:border-[#3f3f46]"
                >
                  <div className="relative aspect-[2/3] w-full overflow-hidden bg-[#111114]">
                    {item.poster ? (
                      <img
                        src={item.poster}
                        alt={item.title}
                        loading="lazy"
                        className="h-full w-full object-cover transition-transform duration-200 group-hover:scale-105"
                      />
                    ) : (
                      <div className="flex h-full w-full items-center justify-center text-[#52525b]">
                        {item.mediaType === "tv" || item.mediaType === "series" ? (
                          <Tv className="h-8 w-8" />
                        ) : (
                          <Film className="h-8 w-8" />
                        )}
                      </div>
                    )}
                  </div>
                  <div className="p-2.5">
                    <p className="line-clamp-1 text-[13px] font-semibold text-[#fafafa]">
                      {item.title}
                    </p>
                    <p className="mt-0.5 text-[11px] text-[#71717a]">
                      {item.mediaType === "tv" || item.mediaType === "series" ? "Series" : "Movie"}
                      {item.year ? ` · ${item.year}` : ""}
                    </p>
                  </div>
                </button>
              ))}
            </div>
          )}
        </div>
      )}
    </section>
  );
}
