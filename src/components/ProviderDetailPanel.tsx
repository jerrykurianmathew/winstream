import { openUrl } from "@tauri-apps/plugin-opener";
import {
  Activity,
  ArrowLeft,
  Bookmark,
  Check,
  Download,
  ExternalLink,
  Film,
  Loader2,
  Play,
  Search,
  Star,
  Tv,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { openInExternalAndroidPlayer } from "../lib/androidPlayer";
import {
  enrichTitleMetadata,
  markEpisodeWatched,
  pickPreferredQualityUrl,
  probeStreamHealth,
  startDownload,
  type EnrichedMetadata,
  type StreamHealthProbeResult,
} from "../lib/features";
import { formatSeconds, formatSimklStatusLabel } from "../lib/format";
import { isAndroidPlatform } from "../lib/platform";
import { parseProviderYear } from "../lib/providerHelpers";
import {
  buildProviderPlayRequest,
  getMediaDetails,
  getStreams,
  mapProviderStreamToStreamSource,
  type ProviderEpisode,
  type ProviderInfo,
  type ProviderMediaDetails,
  type ProviderMediaItem,
  type ProviderStreamSource,
} from "../lib/tauriApi";
import { useAppStore } from "../store/useAppStore";
import { useSyncStore } from "../store/useSyncStore";
import type { EpisodeDetail, SimklStatus, StreamSource } from "../types/media";
import { CrossSourceFallbackBox } from "./CrossSourceFallbackBox";
import { PlaylistPickerButton } from "./PlaylistPickerButton";

const SIMKL_STATUS_OPTIONS: SimklStatus[] = [
  "watching",
  "plantowatch",
  "completed",
  "hold",
  "dropped",
];

function qualityScore(q: string): number {
  const lower = q.toLowerCase();
  if (lower.includes("2160") || lower.includes("4k") || lower.includes("uhd") || lower.includes("8k")) {
    return 2160;
  }
  if (lower.includes("1440") || lower.includes("2k") || lower.includes("qhd")) return 1440;
  if (lower.includes("1080") || lower.includes("fhd")) return 1080;
  if (lower.includes("720") || /\bhd\b/.test(lower)) return 720;
  if (lower.includes("480") || /\bsd\b/.test(lower)) return 480;
  if (lower.includes("360")) return 360;
  return 500;
}

interface ProviderDetailPanelProps {
  provider: ProviderInfo;
  item: ProviderMediaItem;
  initialEpisodeKey?: string;
  backLabel?: string;
  relatedItems?: ProviderMediaItem[];
  onSelectRelated?: (item: ProviderMediaItem) => void;
  onBack: () => void;
}

export function ProviderDetailPanel({
  provider,
  item,
  initialEpisodeKey,
  backLabel = "Back to Home",
  relatedItems = [],
  onSelectRelated,
  onBack,
}: ProviderDetailPanelProps) {
  const {
    history,
    settings,
    simklStatus,
    setSimklModalOpen,
    updateSimklItemStatus,
    playStreamRequest,
    searchAcrossSources,
    refreshAll,
    pushToast,
  } = useAppStore();
  const {
    activeSyncProfile,
    activeProfilePlaylists,
    upsertSyncedPlaylistItem,
    softDeleteSyncedPlaylistItem,
    setSyncModalOpen,
  } = useSyncStore();

  const [activeMediaId, setActiveMediaId] = useState(item.id);
  const [simklSelectedStatus, setSimklSelectedStatus] = useState<SimklStatus | "">("");
  const [details, setDetails] = useState<ProviderMediaDetails | null>(null);
  const [detailsLoading, setDetailsLoading] = useState(true);
  const [detailsError, setDetailsError] = useState<string | null>(null);
  const [enriched, setEnriched] = useState<EnrichedMetadata | null>(null);
  const [selectedSeason, setSelectedSeason] = useState<number>(1);
  const [selectedEpisode, setSelectedEpisode] = useState<ProviderEpisode | null>(null);
  const [streams, setStreams] = useState<ProviderStreamSource[]>([]);
  const [streamsLoading, setStreamsLoading] = useState(false);
  const [selectedStreamUrl, setSelectedStreamUrl] = useState<string>("");
  const [playingStream, setPlayingStream] = useState(false);
  const [probing, setProbing] = useState(false);
  const [healthMap, setHealthMap] = useState<Record<string, StreamHealthProbeResult>>({});
  const [startingDownload, setStartingDownload] = useState(false);

  const detailReqIdRef = useRef(0);
  const streamReqIdRef = useRef(0);
  const pendingEpMatchRef = useRef<{ season: number; episode: number } | null>(null);
  const preferredQualityRef = useRef(settings.preferredQuality ?? "auto");
  preferredQualityRef.current = settings.preferredQuality ?? "auto";

  useEffect(() => {
    pendingEpMatchRef.current = null;
    setActiveMediaId(item.id);
    setEnriched(null);
    setSimklSelectedStatus("");
  }, [item.id, provider.id]);

  useEffect(() => {
    const reqId = ++detailReqIdRef.current;
    streamReqIdRef.current += 1;
    setDetails(null);
    setDetailsError(null);
    setStreams([]);
    setStreamsLoading(false);
    setSelectedStreamUrl("");
    setSelectedEpisode(null);
    setHealthMap({});
    setDetailsLoading(true);

    void (async () => {
      try {
        const res = await getMediaDetails(provider.id, activeMediaId);
        if (detailReqIdRef.current !== reqId) return;
        setDetails(res);

        // Kick off cached Cinemeta metadata enrichment in background for Simkl IDs + rich UI
        void enrichTitleMetadata(res.title || item.title, item.year, res.mediaType || item.mediaType)
          .then((meta) => {
            if (detailReqIdRef.current === reqId) {
              setEnriched(meta);
            }
          })
          .catch(() => {
            // Optional enrichment failure stays non-blocking
          });

        if (res.episodes.length > 0) {
          const pendingMatch = pendingEpMatchRef.current;
          pendingEpMatchRef.current = null;
          const matchedEp = pendingMatch
            ? res.episodes.find(
                (e) =>
                  e.season === pendingMatch.season && e.episode === pendingMatch.episode
              )
            : initialEpisodeKey
              ? res.episodes.find((e) => e.id === initialEpisodeKey)
              : undefined;
          if (matchedEp) {
            setSelectedSeason(matchedEp.season);
            setSelectedEpisode(matchedEp);
            setStreamsLoading(true);
            try {
              const found = await getStreams(provider.id, activeMediaId, matchedEp.id);
              if (detailReqIdRef.current !== reqId) return;
              const sorted = [...found].sort(
                (a, b) => qualityScore(b.quality) - qualityScore(a.quality)
              );
              setStreams(sorted);
              setSelectedStreamUrl(
                pickPreferredQualityUrl(sorted, preferredQualityRef.current)
              );
            } catch (err: unknown) {
              if (detailReqIdRef.current === reqId) {
                pushToast(
                  "error",
                  "Failed to load streams",
                  err instanceof Error ? err.message : String(err)
                );
              }
            } finally {
              if (detailReqIdRef.current === reqId) setStreamsLoading(false);
            }
          } else {
            const firstSeason = res.episodes[0]?.season ?? 1;
            setSelectedSeason(firstSeason);
          }
        } else {
          pendingEpMatchRef.current = null;
          setStreamsLoading(true);
          try {
            const found = await getStreams(provider.id, activeMediaId);
            if (detailReqIdRef.current !== reqId) return;
            const sorted = [...found].sort(
              (a, b) => qualityScore(b.quality) - qualityScore(a.quality)
            );
            setStreams(sorted);
            setSelectedStreamUrl(
              pickPreferredQualityUrl(sorted, preferredQualityRef.current)
            );
          } catch (err: unknown) {
            if (detailReqIdRef.current === reqId) {
              pushToast(
                "error",
                "Failed to load streams",
                err instanceof Error ? err.message : String(err)
              );
            }
          } finally {
            if (detailReqIdRef.current === reqId) setStreamsLoading(false);
          }
        }
      } catch (err: unknown) {
        if (detailReqIdRef.current === reqId) {
          setDetailsError(err instanceof Error ? err.message : String(err));
        }
      } finally {
        if (detailReqIdRef.current === reqId) setDetailsLoading(false);
      }
    })();

    return () => {
      detailReqIdRef.current += 1;
      streamReqIdRef.current += 1;
    };
  }, [provider.id, activeMediaId, initialEpisodeKey, item.mediaType, item.title, item.year, pushToast]);

  const selectEpisode = async (ep: ProviderEpisode) => {
    const reqId = ++streamReqIdRef.current;
    setSelectedEpisode(ep);
    setStreams([]);
    setSelectedStreamUrl("");
    setHealthMap({});
    setStreamsLoading(true);
    try {
      const found = await getStreams(provider.id, activeMediaId, ep.id);
      if (streamReqIdRef.current !== reqId) return;
      const sorted = [...found].sort(
        (a, b) => qualityScore(b.quality) - qualityScore(a.quality)
      );
      setStreams(sorted);
      setSelectedStreamUrl(pickPreferredQualityUrl(sorted, preferredQualityRef.current));
    } catch (err: unknown) {
      if (streamReqIdRef.current === reqId) {
        pushToast(
          "error",
          "Failed to load streams",
          err instanceof Error ? err.message : String(err)
        );
      }
    } finally {
      if (streamReqIdRef.current === reqId) setStreamsLoading(false);
    }
  };

  const matchingHistory = useMemo(() => {
    const pluginId = `provider:${provider.id}`;
    return (
      history.find(
        (entry) =>
          entry.pluginId === pluginId &&
          entry.itemId === activeMediaId &&
          (entry.episodeKey ?? "") === (selectedEpisode?.id ?? "")
      ) ?? null
    );
  }, [activeMediaId, history, provider.id, selectedEpisode?.id]);

  const resumeSecs =
    matchingHistory && !matchingHistory.completed && matchingHistory.positionSecs >= 10
      ? matchingHistory.positionSecs
      : undefined;

  const mappedEpisodes = useMemo<EpisodeDetail[]>(() => {
    if (!details || details.episodes.length === 0) return [];
    const pluginId = `provider:${provider.id}`;
    return details.episodes.map((ep) => {
      const h = history.find(
        (entry) =>
          entry.pluginId === pluginId &&
          entry.itemId === activeMediaId &&
          (entry.episodeKey ?? "") === ep.id
      );
      return {
        seasonNumber: ep.season,
        episodeNumber: ep.episode,
        episodeKey: ep.id,
        title: ep.title,
        sources: [],
        positionSecs: h?.positionSecs ?? 0,
        durationSecs: h?.durationSecs ?? 0,
        completed: h?.completed ?? false,
      };
    });
  }, [activeMediaId, details, history, provider.id]);

  const handlePlay = async (source: ProviderStreamSource, forceExternal = false) => {
    setPlayingStream(true);
    try {
      const { request } = buildProviderPlayRequest({
        provider,
        item: { ...item, id: activeMediaId },
        source,
        title: details?.title ?? item.title,
        posterUrl: details?.poster ?? item.poster,
        episode: selectedEpisode,
        resumeSecs,
        externalIds: enriched?.imdbId ? { imdbId: enriched.imdbId } : undefined,
      });
      const mappedSources = streams.map((s) =>
        mapProviderStreamToStreamSource(s, provider.name)
      );
      await playStreamRequest(request, {
        forceExternal,
        sources: mappedSources,
        episodes: mappedEpisodes,
      });
    } catch (err: unknown) {
      pushToast("error", "Playback failed", err instanceof Error ? err.message : String(err));
    } finally {
      setPlayingStream(false);
    }
  };

  const handlePlayAlternativeSource = async (
    source: StreamSource,
    allSources: StreamSource[],
    forceExternal = false
  ) => {
    try {
      await playStreamRequest(
        {
          pluginId: `provider:${provider.id}`,
          pluginName: provider.name,
          itemId: activeMediaId,
          title: details?.title ?? item.title,
          episodeKey: selectedEpisode?.id,
          episodeTitle: selectedEpisode?.title,
          seasonNumber: selectedEpisode?.season,
          episodeNumber: selectedEpisode?.episode,
          category: isSeries ? "series" : "movies",
          streamUrl: source.url,
          streamType: source.streamType,
          quality: source.quality,
          posterUrl: details?.poster ?? item.poster,
          resumeSecs,
          headers: source.headers,
          subtitles: source.subtitles,
          externalIds: enriched?.imdbId ? { imdbId: enriched.imdbId } : {},
        },
        {
          forceExternal,
          sources: allSources,
          episodes: mappedEpisodes,
        }
      );
    } catch (err: unknown) {
      pushToast("error", "Playback failed", err instanceof Error ? err.message : String(err));
    }
  };

  const favoriteEntry = useMemo(
    () =>
      activeProfilePlaylists.find(
        (entry) =>
          entry.playlist_name === "Favorites" &&
          entry.provider_id === provider.id &&
          entry.media_id === item.id
      ) ?? null,
    [activeProfilePlaylists, item.id, provider.id]
  );

  const handleToggleFavorite = () => {
    if (!activeSyncProfile) {
      pushToast("info", "Sign in to save favorites");
      setSyncModalOpen(true);
      return;
    }
    if (favoriteEntry) {
      softDeleteSyncedPlaylistItem(favoriteEntry.id);
      pushToast("info", "Removed from Favorites");
    } else {
      upsertSyncedPlaylistItem({
        playlist_name: "Favorites",
        provider_id: provider.id,
        media_id: item.id,
        title: details?.title ?? item.title,
        poster_url: details?.poster ?? item.poster ?? null,
        media_type: isSeries ? "series" : "movies",
      });
      pushToast("success", "Saved to Favorites");
    }
  };

  const handleCheckLinks = async () => {
    if (streams.length === 0 || probing) return;
    setProbing(true);
    try {
      const results = await probeStreamHealth(
        streams.map((s) => {
          const headers: Record<string, string> = { ...(s.headers ?? {}) };
          if (s.referer && !headers["Referer"] && !headers["referer"]) {
            headers["Referer"] = s.referer;
          }
          if (s.userAgent && !headers["User-Agent"] && !headers["user-agent"]) {
            headers["User-Agent"] = s.userAgent;
          }
          return { url: s.url, headers };
        })
      );
      const nextMap: Record<string, StreamHealthProbeResult> = {};
      for (const r of results) {
        nextMap[r.url] = r;
      }
      setHealthMap(nextMap);
      const aliveCount = results.filter((r) => r.alive).length;
      pushToast("info", `Link check complete: ${aliveCount}/${results.length} reachable`);
    } catch (err: unknown) {
      pushToast(
        "error",
        "Link check failed",
        err instanceof Error ? err.message : String(err)
      );
    } finally {
      setProbing(false);
    }
  };

  const handleDownloadStream = async (source: ProviderStreamSource) => {
    if (startingDownload) return;
    setStartingDownload(true);
    try {
      const headers: Record<string, string> = { ...(source.headers ?? {}) };
      if (source.referer && !headers["Referer"] && !headers["referer"]) {
        headers["Referer"] = source.referer;
      }
      if (source.userAgent && !headers["User-Agent"] && !headers["user-agent"]) {
        headers["User-Agent"] = source.userAgent;
      }
      await startDownload({
        pluginId: `provider:${provider.id}`,
        pluginName: provider.name,
        itemId: activeMediaId,
        episodeKey: selectedEpisode?.id,
        title: details?.title ?? item.title,
        episodeTitle: selectedEpisode?.title,
        category: isSeries ? "series" : "movies",
        posterUrl: details?.poster ?? item.poster ?? undefined,
        sourceUrl: source.url,
        headers,
      });
      pushToast("success", "Download started", "Track progress in Library → Downloads");
    } catch (err: unknown) {
      pushToast(
        "error",
        "Download failed",
        err instanceof Error ? err.message : String(err)
      );
    } finally {
      setStartingDownload(false);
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

  const selectedStream =
    streams.find((s) => s.url === selectedStreamUrl) ?? streams[0] ?? null;

  const isSeries =
    (details?.mediaType ?? item.mediaType) === "tv" ||
    (details?.mediaType ?? item.mediaType) === "series";

  const genres = useMemo(
    () => (enriched?.genres?.length ? enriched.genres : (item.genres ?? [])),
    [enriched?.genres, item.genres]
  );

  const moreLikeThis = useMemo(() => {
    if (relatedItems.length === 0) return [];
    const genreSet = new Set(genres.map((g) => g.toLowerCase()));
    const candidates = relatedItems.filter((r) => r.id !== item.id && r.id !== activeMediaId);
    const scored = candidates.map((r) => {
      let score = 0;
      if (r.mediaType === item.mediaType) score += 1;
      for (const g of r.genres ?? []) {
        if (genreSet.has(g.toLowerCase())) score += 3;
      }
      if (item.section && r.section === item.section) score += 2;
      return { item: r, score };
    });
    return scored
      .filter((s) => s.score > 1)
      .sort((a, b) => b.score - a.score)
      .slice(0, 8)
      .map((s) => s.item);
  }, [activeMediaId, genres, item.id, item.mediaType, item.section, relatedItems]);

  const allStreamsArePreview =
    streams.length > 0 && streams.every((s) => /\bpreview\b/i.test(s.quality));
  const fallbackHighlightReason: "empty" | "preview" | null =
    !detailsLoading && !streamsLoading && (seasons.length === 0 || selectedEpisode !== null)
      ? streams.length === 0
        ? "empty"
        : allStreamsArePreview
          ? "preview"
          : null
      : null;

  const backdropUrl = enriched?.backdropUrl ?? details?.poster ?? item.poster;

  return (
    <div className="min-w-0 max-w-full space-y-6 pb-4">
      <button
        type="button"
        onClick={onBack}
        className="inline-flex h-9 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#18181b] px-3 text-[12px] font-medium text-[#fafafa] transition-colors hover:border-[#3f3f46] hover:bg-[#1f1f23] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 sm:h-8"
      >
        <ArrowLeft className="h-3.5 w-3.5" />
        <span>{backLabel}</span>
      </button>

      <div className="relative overflow-hidden rounded-2xl border border-[#27272a] bg-[#111114]">
        {backdropUrl && (
          <div
            aria-hidden="true"
            className="pointer-events-none absolute inset-0 overflow-hidden rounded-2xl"
          >
            <img
              src={backdropUrl}
              alt=""
              className={`h-full w-full object-cover object-center ${
                enriched?.backdropUrl ? "opacity-35" : "scale-110 opacity-20 blur-2xl"
              }`}
            />
            <div className="absolute inset-0 bg-gradient-to-t from-[#09090b] via-[#09090b]/80 to-[#09090b]/40" />
            <div className="absolute inset-0 bg-gradient-to-r from-[#09090b]/95 via-[#09090b]/75 to-[#09090b]/45" />
          </div>
        )}

        <div className="relative z-10 flex flex-col gap-5 p-5 sm:flex-row lg:p-6">
          <div className="aspect-[2/3] w-36 shrink-0 overflow-hidden rounded-xl border border-white/15 bg-[#18181b] shadow-2xl sm:w-44">
            {details?.poster ?? item.poster ? (
              <img
                src={details?.poster ?? item.poster ?? ""}
                alt={details?.title ?? item.title}
                className="h-full w-full object-cover"
              />
            ) : (
              <div className="flex h-full w-full items-center justify-center text-[#52525b]">
                {isSeries ? <Tv className="h-8 w-8" /> : <Film className="h-8 w-8" />}
              </div>
            )}
          </div>

          <div className="min-w-0 flex-1 space-y-3">
            <div>
              <h2 className="text-[22px] font-bold text-[#fafafa] lg:text-[26px]">
                {details?.title ?? item.title}
              </h2>
              <div className="mt-1.5 flex flex-wrap items-center gap-2 text-[12px] text-zinc-300">
                <span>
                  {provider.name} · {isSeries ? "Series" : "Movie"}
                </span>
                {(enriched?.year ?? item.year) && (
                  <span className="tabular-nums">· {enriched?.year ?? item.year}</span>
                )}
                {enriched?.runtime && <span>· {enriched.runtime}</span>}
                {enriched?.rating && (
                  <span className="inline-flex items-center gap-1 font-semibold text-amber-300 tabular-nums">
                    · <Star className="h-3.5 w-3.5 fill-current" />
                    {enriched.rating}
                  </span>
                )}
                {enriched?.imdbId && (
                  <span className="rounded border border-emerald-500/30 bg-emerald-500/10 px-1.5 py-0.5 font-mono text-[10px] text-emerald-300">
                    Simkl ID Linked
                  </span>
                )}
              </div>

              {genres.length > 0 && (
                <div className="mt-2.5 flex flex-wrap gap-1.5">
                  {genres.map((g) => (
                    <span
                      key={g}
                      className="rounded-md border border-white/15 bg-[#18181b]/80 px-2 py-0.5 text-[11px] text-zinc-200"
                    >
                      {g}
                    </span>
                  ))}
                </div>
              )}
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

            {(details?.description || enriched?.description) && (
              <p className="max-w-3xl text-[13px] leading-relaxed text-zinc-300">
                {details?.description || enriched?.description}
              </p>
            )}

            {enriched && (enriched.cast.length > 0 || enriched.directors.length > 0) && (
              <div className="space-y-1 text-[12px] text-[#a1a1aa]">
                {enriched.directors.length > 0 && (
                  <p>
                    <span className="text-[#71717a]">Director: </span>
                    <span className="text-zinc-200">{enriched.directors.join(", ")}</span>
                  </p>
                )}
                {enriched.cast.length > 0 && (
                  <p className="line-clamp-2">
                    <span className="text-[#71717a]">Cast: </span>
                    <span className="text-zinc-200">{enriched.cast.join(", ")}</span>
                  </p>
                )}
              </div>
            )}

            {details?.dubs && details.dubs.length > 1 && (
              <div className="space-y-1.5 pt-1">
                <p className="text-[11px] font-semibold uppercase tracking-wider text-[#71717a]">
                  Audio / Dub Version
                </p>
                <div className="flex flex-wrap gap-1.5">
                  {details.dubs.map((dub) => {
                    const active = dub.id === activeMediaId;
                    return (
                      <button
                        key={dub.id}
                        type="button"
                        onClick={() => {
                          if (dub.id !== activeMediaId) {
                            pendingEpMatchRef.current = selectedEpisode
                              ? {
                                  season: selectedEpisode.season,
                                  episode: selectedEpisode.episode,
                                }
                              : null;
                            setActiveMediaId(dub.id);
                          }
                        }}
                        className={`h-8 rounded-lg px-3 text-[12px] font-medium transition-colors ${
                          active
                            ? "bg-[#6366f1] text-white"
                            : "border border-[#27272a] bg-[#18181b] text-[#a1a1aa] hover:border-[#3f3f46] hover:bg-[#1f1f23] hover:text-[#fafafa]"
                        }`}
                      >
                        {dub.label}
                      </button>
                    );
                  })}
                </div>
              </div>
            )}

            <div className="flex flex-wrap items-center gap-2.5 pt-2">
              {streamsLoading ? (
                <div className="flex items-center gap-2 text-[12px] text-[#a1a1aa]">
                  <Loader2 className="h-3.5 w-3.5 animate-spin text-indigo-400" />
                  <span>Resolving streams...</span>
                </div>
              ) : streams.length > 0 ? (
                <>
                  {streams.length > 1 && (
                    <select
                      aria-label="Select stream quality"
                      value={selectedStream?.url ?? ""}
                      onChange={(e) => setSelectedStreamUrl(e.target.value)}
                      className="h-10 w-full min-w-0 max-w-full truncate rounded-lg border border-[#27272a] bg-[#18181b] px-3 text-[12px] font-medium text-[#fafafa] focus:border-indigo-500 focus:outline-none sm:w-auto sm:max-w-md"
                    >
                      {streams.map((s, idx) => {
                        const probe = healthMap[s.url];
                        const probeSuffix = probe
                          ? probe.alive
                            ? ` · ${probe.latencyMs}ms`
                            : " · dead"
                          : "";
                        return (
                          <option key={`${s.url}-${idx}`} value={s.url}>
                            {s.quality}
                            {s.subtitles.length > 0 ? ` (${s.subtitles.length} subs)` : ""}
                            {probeSuffix}
                          </option>
                        );
                      })}
                    </select>
                  )}

                  {selectedStream && (
                    <>
                      <button
                        type="button"
                        disabled={playingStream}
                        onClick={() => void handlePlay(selectedStream, false)}
                        title={
                          resumeSecs
                            ? `Resume (${selectedStream.quality}) · ${formatSeconds(resumeSecs)}`
                            : `Play (${selectedStream.quality})`
                        }
                        className="inline-flex min-h-10 w-full max-w-full items-center justify-center gap-2 rounded-lg bg-[#6366f1] px-4 py-2 text-[13px] font-semibold text-white hover:bg-[#4f46e5] disabled:opacity-60 sm:w-auto"
                      >
                        <Play className="h-4 w-4 shrink-0 fill-current" />
                        <span className="min-w-0 truncate">
                          {playingStream
                            ? "Launching..."
                            : resumeSecs
                              ? `Resume (${selectedStream.quality}) · ${formatSeconds(resumeSecs)}`
                              : `Play (${selectedStream.quality})`}
                        </span>
                      </button>

                      {isAndroidPlatform() ? (
                        <button
                          type="button"
                          onClick={() => {
                            const mapped = mapProviderStreamToStreamSource(
                              selectedStream,
                              provider.name
                            );
                            const ok = openInExternalAndroidPlayer(
                              selectedStream.url,
                              details?.title ?? item.title,
                              mapped.streamType,
                              mapped.headers
                            );
                            if (!ok) {
                              pushToast("info", "No external player app handled this stream");
                            }
                          }}
                          title="Open stream in VLC, mpv-android, or MX Player"
                          className="inline-flex h-10 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#18181b] px-3.5 text-[12px] font-medium text-[#fafafa] hover:border-[#3f3f46] hover:bg-[#1f1f23]"
                        >
                          <ExternalLink className="h-3.5 w-3.5" />
                          <span>External Player</span>
                        </button>
                      ) : (
                        <button
                          type="button"
                          disabled={playingStream}
                          onClick={() => void handlePlay(selectedStream, true)}
                          title="Open stream directly in external mpv window"
                          className="inline-flex h-10 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#18181b] px-3.5 text-[12px] font-medium text-[#fafafa] hover:border-[#3f3f46] hover:bg-[#1f1f23] disabled:opacity-60"
                        >
                          <ExternalLink className="h-3.5 w-3.5" />
                          <span>Open in mpv</span>
                        </button>
                      )}

                      <button
                        type="button"
                        disabled={startingDownload}
                        onClick={() => void handleDownloadStream(selectedStream)}
                        title="Download direct MP4/MKV for offline viewing"
                        className="inline-flex h-10 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#18181b] px-3.5 text-[12px] font-medium text-[#fafafa] hover:border-[#3f3f46] hover:bg-[#1f1f23] disabled:opacity-50"
                      >
                        <Download className="h-3.5 w-3.5 text-indigo-400" />
                        <span>Download</span>
                      </button>

                      <button
                        type="button"
                        disabled={probing}
                        onClick={() => void handleCheckLinks()}
                        title="Probe stream link health and latency"
                        className="inline-flex h-10 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#18181b] px-3.5 text-[12px] font-medium text-[#fafafa] hover:border-[#3f3f46] hover:bg-[#1f1f23] disabled:opacity-50"
                      >
                        <Activity
                          className={`h-3.5 w-3.5 ${probing ? "animate-pulse text-indigo-400" : "text-[#a1a1aa]"}`}
                        />
                        <span>{probing ? "Checking..." : "Check Links"}</span>
                      </button>

                      {healthMap[selectedStream.url] && (
                        <span
                          className={`inline-flex h-8 items-center rounded-lg border px-2.5 font-mono text-[11px] font-medium tabular-nums ${
                            healthMap[selectedStream.url]!.alive
                              ? healthMap[selectedStream.url]!.latencyMs > 1800
                                ? "border-amber-500/35 bg-amber-500/10 text-amber-300"
                                : "border-emerald-500/35 bg-emerald-500/10 text-emerald-300"
                              : "border-rose-500/35 bg-rose-500/10 text-rose-300"
                          }`}
                        >
                          {healthMap[selectedStream.url]!.alive
                            ? `OK · ${healthMap[selectedStream.url]!.latencyMs}ms`
                            : healthMap[selectedStream.url]!.error ?? "Dead"}
                        </span>
                      )}

                      {selectedStream.subtitles.length > 0 && (
                        <span className="inline-flex h-8 items-center rounded-lg border border-indigo-400/30 bg-indigo-500/15 px-2.5 text-[11px] font-medium text-indigo-200">
                          CC · {selectedStream.subtitles.length} subs
                        </span>
                      )}
                    </>
                  )}
                </>
              ) : (
                !detailsLoading &&
                (seasons.length === 0 || selectedEpisode !== null) && (
                  <p className="text-[12px] text-[#71717a]">
                    No playable streams returned for this selection.
                  </p>
                )
              )}

              <button
                type="button"
                onClick={handleToggleFavorite}
                className={`inline-flex h-10 items-center gap-1.5 rounded-lg border px-3.5 text-[12px] font-medium transition-colors ${
                  favoriteEntry
                    ? "border-indigo-400/45 bg-indigo-500/20 text-indigo-200"
                    : "border-[#27272a] bg-[#18181b] text-[#fafafa] hover:border-[#3f3f46] hover:bg-[#1f1f23]"
                }`}
              >
                <Bookmark className={`h-4 w-4 ${favoriteEntry ? "fill-current" : ""}`} />
                <span>{favoriteEntry ? "Favorited" : "Favorite"}</span>
              </button>

              <PlaylistPickerButton
                providerId={provider.id}
                mediaId={item.id}
                title={details?.title ?? item.title}
                posterUrl={details?.poster ?? item.poster ?? null}
                mediaType={isSeries ? "series" : "movies"}
              />

              <button
                type="button"
                onClick={() => searchAcrossSources(details?.title ?? item.title)}
                title="Search for this title across other providers and extensions"
                className="inline-flex h-10 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#18181b] px-3.5 text-[12px] font-medium text-[#fafafa] hover:border-[#3f3f46] hover:bg-[#1f1f23]"
              >
                <Search className="h-3.5 w-3.5 text-indigo-300" />
                <span>Other Sources</span>
              </button>

              {simklStatus.connected ? (
                enriched?.imdbId && (
                  <select
                    aria-label="Simkl list status"
                    value={simklSelectedStatus}
                    onChange={(e) => {
                      const val = e.target.value as SimklStatus | "";
                      setSimklSelectedStatus(val);
                      if (val && enriched.imdbId) {
                        void updateSimklItemStatus(
                          { imdbId: enriched.imdbId },
                          details?.title ?? item.title,
                          parseProviderYear(enriched.year ?? item.year),
                          isSeries ? "series" : "movies",
                          val
                        );
                      }
                    }}
                    className="h-10 min-w-0 max-w-full rounded-lg border border-[#27272a] bg-[#18181b] px-3 text-[12px] font-medium text-[#fafafa] focus:border-indigo-500 focus:outline-none focus:ring-2 focus:ring-indigo-500/35"
                  >
                    <option value="">Set Simkl Status...</option>
                    {SIMKL_STATUS_OPTIONS.map((st) => (
                      <option key={st} value={st}>
                        Simkl: {formatSimklStatusLabel(st)}
                      </option>
                    ))}
                  </select>
                )
              ) : (
                <button
                  type="button"
                  onClick={() => setSimklModalOpen(true)}
                  className="inline-flex h-10 items-center rounded-lg border border-[#27272a] bg-[#18181b] px-3.5 text-[12px] font-medium text-zinc-300 hover:border-[#3f3f46] hover:bg-[#1f1f23] hover:text-[#fafafa]"
                >
                  Connect Simkl
                </button>
              )}

              {enriched?.trailerUrl && (
                <button
                  type="button"
                  onClick={() => void openUrl(enriched.trailerUrl!)}
                  className="inline-flex h-10 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#18181b] px-3.5 text-[12px] font-medium text-[#fafafa] hover:border-[#3f3f46] hover:bg-[#1f1f23]"
                >
                  <ExternalLink className="h-3.5 w-3.5 text-amber-300" />
                  <span>Trailer</span>
                </button>
              )}
            </div>
          </div>
        </div>
      </div>

      {!detailsLoading && (seasons.length === 0 || selectedEpisode !== null) && (
        <CrossSourceFallbackBox
          excludePluginId={`provider:${provider.id}`}
          title={details?.title ?? item.title}
          year={parseProviderYear(enriched?.year ?? item.year)}
          category={isSeries ? "series" : "movies"}
          imdbId={enriched?.imdbId ?? undefined}
          season={selectedEpisode?.season}
          episode={selectedEpisode?.episode}
          highlightReason={fallbackHighlightReason}
          resetKey={`${provider.id}:${activeMediaId}:${selectedEpisode?.id ?? ""}`}
          onPlaySource={handlePlayAlternativeSource}
          onSearchOtherSources={() => searchAcrossSources(details?.title ?? item.title)}
        />
      )}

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
              const pluginId = `provider:${provider.id}`;
              const watched = history.some(
                (entry) =>
                  entry.pluginId === pluginId &&
                  entry.itemId === activeMediaId &&
                  (entry.episodeKey ?? "") === ep.id &&
                  entry.completed
              );
              return (
                <div
                  key={ep.id}
                  className={`flex items-center justify-between gap-2 rounded-xl border p-3 transition-colors ${
                    active
                      ? "border-indigo-500/60 bg-indigo-500/15 text-[#fafafa]"
                      : "border-[#27272a] bg-[#18181b] text-[#d4d4d8] hover:border-[#3f3f46] hover:bg-[#1f1f23]"
                  }`}
                >
                  <button
                    type="button"
                    onClick={() => void selectEpisode(ep)}
                    className="flex min-w-0 flex-1 items-center gap-2.5 text-left"
                  >
                    <Play className="h-4 w-4 shrink-0 text-indigo-400" />
                    <div className="min-w-0">
                      <span className="font-mono text-[11px] font-semibold text-indigo-300">
                        E{String(ep.episode).padStart(2, "0")}
                      </span>
                      <p className="truncate text-[13px] font-medium">{ep.title}</p>
                    </div>
                  </button>
                  <button
                    type="button"
                    title={watched ? "Watched (click to re-sync to Simkl)" : "Mark episode watched & sync to Simkl"}
                    aria-label={`Mark episode ${ep.episode} watched`}
                    onClick={() => {
                      void markEpisodeWatched({
                        pluginId,
                        itemId: activeMediaId,
                        episodeKey: ep.id,
                        title: details?.title ?? item.title,
                        episodeTitle: ep.title,
                        category: isSeries ? "series" : "movies",
                        seasonNumber: ep.season,
                        episodeNumber: ep.episode,
                        posterUrl: details?.poster ?? item.poster ?? undefined,
                        externalIds: enriched?.imdbId
                          ? { imdbId: enriched.imdbId }
                          : undefined,
                      })
                        .then((syncedToSimkl) => {
                          void refreshAll();
                          pushToast(
                            "success",
                            syncedToSimkl
                              ? `E${String(ep.episode).padStart(2, "0")} marked watched & synced to Simkl`
                              : `E${String(ep.episode).padStart(2, "0")} marked watched locally`
                          );
                        })
                        .catch((err: unknown) =>
                          pushToast(
                            "error",
                            "Failed to mark watched",
                            err instanceof Error ? err.message : String(err)
                          )
                        );
                    }}
                    className={`flex h-9 w-9 shrink-0 items-center justify-center rounded-md border transition-colors sm:h-7 sm:w-7 ${
                      watched
                        ? "border-emerald-500/40 bg-emerald-500/15 text-emerald-300"
                        : "border-[#27272a] bg-[#111114] text-[#71717a] hover:border-indigo-500/40 hover:text-indigo-300"
                    }`}
                  >
                    <Check className="h-3.5 w-3.5" />
                  </button>
                </div>
              );
            })}
          </div>
        </div>
      )}

      {moreLikeThis.length > 0 && onSelectRelated && (
        <div className="space-y-3 pt-2">
          <h3 className="text-[15px] font-semibold text-[#fafafa]">More Like This</h3>
          <div className="scrollbar-none flex gap-3 overflow-x-auto pb-2">
            {moreLikeThis.map((rel) => (
              <button
                key={`rel-${rel.id}`}
                type="button"
                onClick={() => onSelectRelated(rel)}
                className="group w-[140px] shrink-0 overflow-hidden rounded-xl border border-[#27272a] bg-[#18181b] text-left transition-transform duration-150 hover:-translate-y-0.5 hover:border-[#3f3f46]"
              >
                <div className="aspect-[2/3] w-full overflow-hidden bg-[#111114]">
                  {rel.poster ? (
                    <img
                      src={rel.poster}
                      alt={rel.title}
                      loading="lazy"
                      className="h-full w-full object-cover transition-transform duration-200 group-hover:scale-105"
                    />
                  ) : (
                    <div className="flex h-full w-full items-center justify-center text-[#52525b]">
                      <Film className="h-6 w-6" />
                    </div>
                  )}
                </div>
                <div className="p-2">
                  <p className="truncate text-[12px] font-semibold text-[#fafafa]">{rel.title}</p>
                </div>
              </button>
            ))}
          </div>
        </div>
      )}
    </div>
  );
}
