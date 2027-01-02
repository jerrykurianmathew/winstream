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
  X,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { openInExternalAndroidPlayer } from "../lib/androidPlayer";
import { isCloudStreamExtension } from "../lib/cloudstreamAndroid";
import {
  inferAndroidExtStreamType,
  inferExtStreamType,
  mapExtVideoToStreamSource,
  normalizeEpisodeOrder,
  parseExtSeasonEpisode,
  providerQualityRank,
} from "../lib/episodeStreams";
import {
  enrichTitleMetadata,
  markEpisodeWatched,
  pickPreferredQualityUrl,
  probeStreamHealth,
  startDownload,
  type EnrichedMetadata,
  type StreamHealthProbeResult,
} from "../lib/features";
import { formatProgressPct, formatSeconds, formatSimklStatusLabel } from "../lib/format";
import { isAndroidPlatform } from "../lib/platform";
import { parseProviderYear } from "../lib/providerHelpers";
import {
  extGetDetail,
  extGetVideoList,
  type ExtDetail,
  type ExtEpisode,
  type ExtInstalledEntry,
  type ExtVideoSource,
} from "../types/extensions";
import type { MediaCategory, SimklStatus, StreamSource } from "../types/media";
import { useAppStore } from "../store/useAppStore";
import { useSyncStore } from "../store/useSyncStore";
import { CrossSourceFallbackBox } from "./CrossSourceFallbackBox";
import { PlaylistPickerButton } from "./PlaylistPickerButton";

const SIMKL_STATUS_OPTIONS: SimklStatus[] = [
  "watching",
  "plantowatch",
  "completed",
  "hold",
  "dropped",
];

interface ExtensionDetailPanelProps {
  extension: ExtInstalledEntry;
  itemUrl: string;
  itemTitle: string;
  itemPoster?: string;
  initialEpisodeKey?: string;
  backLabel?: string;
  onBack: () => void;
}

export function ExtensionDetailPanel({
  extension,
  itemUrl,
  itemTitle,
  itemPoster,
  initialEpisodeKey,
  backLabel = "Back",
  onBack,
}: ExtensionDetailPanelProps) {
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

  const pluginId = `ext:${extension.id}`;

  const [detail, setDetail] = useState<ExtDetail | null>(null);
  const [enriched, setEnriched] = useState<EnrichedMetadata | null>(null);
  const [simklSelectedStatus, setSimklSelectedStatus] = useState<SimklStatus | "">("");
  const [loadingDetail, setLoadingDetail] = useState(true);
  const [detailError, setDetailError] = useState<string | null>(null);

  const [selectedEpisode, setSelectedEpisode] = useState<ExtEpisode | null>(null);
  const [selectedDubTab, setSelectedDubTab] = useState<"sub" | "dub">(() =>
    settings.audioPreference === "dub" ? "dub" : "sub"
  );
  const [selectedSeason, setSelectedSeason] = useState<number>(1);
  const [episodeQuery, setEpisodeQuery] = useState("");
  const [videos, setVideos] = useState<ExtVideoSource[]>([]);
  const [loadingVideos, setLoadingVideos] = useState(false);
  const [videoError, setVideoError] = useState<string | null>(null);
  const [probingLinks, setProbingLinks] = useState(false);
  const [probeMap, setProbeMap] = useState<Record<string, StreamHealthProbeResult>>({});
  const [downloadingUrl, setDownloadingUrl] = useState<string | null>(null);
  const videoReqSeqRef = useRef(0);

  const resolvedCategory = useMemo<MediaCategory>(() => {
    const raw = detail?.mediaType?.toLowerCase();
    if (raw === "movie" || raw === "movies") return "movies";
    if (raw === "series" || raw === "tv") return "series";
    if (raw === "live") return "live";
    if (raw === "anime") return "anime";
    if (
      isCloudStreamExtension(extension) &&
      detail?.episodes.length === 1 &&
      detail.episodes[0]?.name.trim().toLowerCase() === "movie"
    ) {
      return "movies";
    }
    if (detail?.episodes.some((ep) => /\bs0*\d+\s*e0*\d+\b/i.test(ep.name))) {
      return "series";
    }
    return "anime";
  }, [detail?.episodes, detail?.mediaType, extension]);

  const preferredVideo = useMemo<ExtVideoSource | null>(() => {
    if (videos.length === 0) return null;
    const prefUrl = pickPreferredQualityUrl(videos, settings.preferredQuality ?? "auto");
    return videos.find((v) => v.url === prefUrl) ?? videos[0] ?? null;
  }, [settings.preferredQuality, videos]);

  useEffect(() => {
    let active = true;
    videoReqSeqRef.current += 1;
    setLoadingDetail(true);
    setDetailError(null);
    setDetail(null);
    setEnriched(null);
    setSimklSelectedStatus("");
    setSelectedEpisode(null);
    setEpisodeQuery("");
    setVideos([]);
    setVideoError(null);
    setProbeMap({});

    void extGetDetail(extension.id, itemUrl)
      .then((res) => {
        if (!active) return;
        setDetail(res);
        const hintType =
          res.mediaType === "movie"
            ? "movie"
            : res.mediaType === "series"
              ? "series"
              : "anime";
        // Enrich metadata for Simkl/IMDb ID linking & AniSkip
        void enrichTitleMetadata(res.name || itemTitle, undefined, hintType)
          .then((meta) => {
            if (active) setEnriched(meta);
          })
          .catch(() => {});

        if (res.episodes.length > 0) {
          const wantDub = settings.audioPreference === "dub" ? "dub" : "sub";
          const hasSub = res.episodes.some((e) => e.dubStatus === "sub");
          const hasDub = res.episodes.some((e) => e.dubStatus === "dub");
          const chosenTab: "sub" | "dub" =
            wantDub === "dub" && hasDub ? "dub" : hasSub ? "sub" : hasDub ? "dub" : wantDub;
          setSelectedDubTab(chosenTab);

          const initial =
            (initialEpisodeKey
              ? res.episodes.find((ep) => ep.url === initialEpisodeKey)
              : undefined) ??
            res.episodes.find((ep) => !ep.dubStatus || ep.dubStatus === chosenTab) ??
            res.episodes[0];
          if (initial) {
            if (initial.dubStatus === "sub" || initial.dubStatus === "dub") {
              setSelectedDubTab(initial.dubStatus);
            }
            const initIdx = res.episodes.indexOf(initial);
            const initSe = parseExtSeasonEpisode(initial.name, Math.max(0, initIdx));
            setSelectedSeason(initial.season ?? initSe.season ?? 1);
            handleSelectEpisode(initial, true);
          }
        }
      })
      .catch((err: unknown) => {
        if (active) {
          setDetailError(err instanceof Error ? err.message : String(err));
        }
      })
      .finally(() => {
        if (active) setLoadingDetail(false);
      });

    return () => {
      active = false;
      videoReqSeqRef.current += 1;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [extension.id, itemUrl, initialEpisodeKey]);

  const handleSelectEpisode = (ep: ExtEpisode, silent = false) => {
    const seq = ++videoReqSeqRef.current;
    setSelectedEpisode(ep);
    setLoadingVideos(true);
    setVideoError(null);
    setVideos([]);
    setProbeMap({});
    void extGetVideoList(extension.id, ep.url, (partial) => {
      if (videoReqSeqRef.current !== seq || !Array.isArray(partial) || partial.length === 0) {
        return;
      }
      const sortedPartial = [...partial].sort(
        (a, b) => providerQualityRank(b.quality) - providerQualityRank(a.quality)
      );
      setVideos(sortedPartial);
    })
      .then((list) => {
        if (videoReqSeqRef.current !== seq) return;
        const sorted = [...list].sort(
          (a, b) => providerQualityRank(b.quality) - providerQualityRank(a.quality)
        );
        setVideos(sorted);
        if (sorted.length === 0 && !silent) {
          pushToast("info", "No playable streams returned for this episode");
        }
      })
      .catch((err: unknown) => {
        if (videoReqSeqRef.current !== seq) return;
        const msg = err instanceof Error ? err.message : String(err);
        setVideoError(msg);
        if (!silent) pushToast("error", "Stream resolve failed", msg);
      })
      .finally(() => {
        if (videoReqSeqRef.current === seq) {
          setLoadingVideos(false);
        }
      });
  };

  const selectedEpHistory = useMemo(() => {
    if (!selectedEpisode) return null;
    return (
      history.find(
        (h) =>
          h.pluginId === pluginId &&
          h.itemId === itemUrl &&
          (h.episodeKey ?? "") === selectedEpisode.url
      ) ?? null
    );
  }, [history, itemUrl, pluginId, selectedEpisode]);

  const resumeSecs =
    selectedEpHistory && !selectedEpHistory.completed && selectedEpHistory.positionSecs >= 10
      ? selectedEpHistory.positionSecs
      : undefined;

  const displayTitle = detail?.name || itemTitle;
  const displayPoster = detail?.posterUrl || itemPoster || enriched?.backdropUrl;

  const hasBothSubAndDub = useMemo(() => {
    const eps = detail?.episodes ?? [];
    return eps.some((e) => e.dubStatus === "sub") && eps.some((e) => e.dubStatus === "dub");
  }, [detail?.episodes]);

  const dubFilteredEpisodes = useMemo(() => {
    const eps = detail?.episodes ?? [];
    if (!hasBothSubAndDub) return eps;
    return eps.filter((e) => !e.dubStatus || e.dubStatus === selectedDubTab);
  }, [detail?.episodes, hasBothSubAndDub, selectedDubTab]);

  const episodesWithSeason = useMemo(() => {
    return dubFilteredEpisodes.map((ep, idx) => {
      const parsed = parseExtSeasonEpisode(ep.name, idx);
      return {
        ep,
        idx,
        season: ep.season ?? parsed.season ?? 1,
        episodeNum: ep.episode ?? parsed.episode,
      };
    });
  }, [dubFilteredEpisodes]);

  const seasonNumbers = useMemo(() => {
    if (resolvedCategory === "movies" || resolvedCategory === "live") return [];
    const set = new Set<number>();
    for (const row of episodesWithSeason) {
      set.add(row.season);
    }
    return Array.from(set).sort((a, b) => a - b);
  }, [episodesWithSeason, resolvedCategory]);

  const visibleEpisodes = useMemo(() => {
    const bySeason =
      seasonNumbers.length > 1
        ? episodesWithSeason.filter((r) => r.season === selectedSeason)
        : episodesWithSeason;
    const q = episodeQuery.trim().toLowerCase();
    if (!q) return bySeason;
    return bySeason.filter(
      (r) =>
        r.ep.name.toLowerCase().includes(q) ||
        String(r.episodeNum).includes(q)
    );
  }, [episodeQuery, episodesWithSeason, seasonNumbers.length, selectedSeason]);

  const handleCheckLinks = async () => {
    if (videos.length === 0 || probingLinks) return;
    setProbingLinks(true);
    try {
      const results = await probeStreamHealth(
        videos.slice(0, 12).map((v) => ({ url: v.url, headers: v.headers }))
      );
      const next: Record<string, StreamHealthProbeResult> = {};
      for (const r of results) {
        next[r.url] = r;
      }
      setProbeMap(next);
      const aliveCount = results.filter((r) => r.alive).length;
      pushToast("info", `Link check: ${aliveCount}/${results.length} reachable`);
    } catch (err: unknown) {
      pushToast(
        "error",
        "Link check failed",
        err instanceof Error ? err.message : String(err)
      );
    } finally {
      setProbingLinks(false);
    }
  };

  const handleStartDownload = async (source: ExtVideoSource) => {
    if (downloadingUrl) return;
    setDownloadingUrl(source.url);
    try {
      await startDownload({
        pluginId,
        pluginName: extension.name,
        itemId: itemUrl,
        episodeKey: selectedEpisode?.url,
        title: displayTitle,
        episodeTitle: selectedEpisode?.name,
        category: resolvedCategory,
        posterUrl: displayPoster || undefined,
        sourceUrl: source.url,
        headers: Object.keys(source.headers).length > 0 ? source.headers : undefined,
      });
      pushToast("success", "Download started", `${displayTitle} (${source.quality})`);
    } catch (err: unknown) {
      pushToast(
        "error",
        "Download could not start",
        err instanceof Error ? err.message : String(err)
      );
    } finally {
      setDownloadingUrl(null);
    }
  };

  const handleMarkEpisodeWatched = async (ep: ExtEpisode, idx: number) => {
    try {
      const isMovieOrLive = resolvedCategory === "movies" || resolvedCategory === "live";
      const parsedSe = parseExtSeasonEpisode(ep.name, idx);
      const synced = await markEpisodeWatched({
        pluginId,
        itemId: itemUrl,
        episodeKey: ep.url,
        title: displayTitle,
        episodeTitle: ep.name,
        category: resolvedCategory,
        seasonNumber: isMovieOrLive ? undefined : ep.season ?? parsedSe.season ?? 1,
        episodeNumber: isMovieOrLive ? undefined : ep.episode ?? parsedSe.episode,
        posterUrl: displayPoster || undefined,
        externalIds: enriched?.imdbId ? { imdbId: enriched.imdbId } : undefined,
      });
      await refreshAll();
      pushToast(
        "success",
        `Marked ${ep.name} watched`,
        synced ? "Synced to Simkl" : "Saved locally"
      );
    } catch (err: unknown) {
      pushToast(
        "error",
        "Failed to mark watched",
        err instanceof Error ? err.message : String(err)
      );
    }
  };

  const handlePlay = async (source: ExtVideoSource, forceExternal = false) => {
    const mappedSources: StreamSource[] = videos.map(mapExtVideoToStreamSource);
    const sourceMapped = mapExtVideoToStreamSource(source);
    const isMovieOrLive = resolvedCategory === "movies" || resolvedCategory === "live";

    const mappedEpisodes = isMovieOrLive
      ? []
      : normalizeEpisodeOrder(
          dubFilteredEpisodes.map((ep, idx) => {
            const h = history.find(
              (entry) =>
                entry.pluginId === pluginId &&
                entry.itemId === itemUrl &&
                (entry.episodeKey ?? "") === ep.url
            );
            const parsedSe = parseExtSeasonEpisode(ep.name, idx);
            return {
              seasonNumber: ep.season ?? parsedSe.season ?? 1,
              episodeNumber: ep.episode ?? parsedSe.episode,
              episodeKey: ep.url,
              title: ep.name,
              sources: [],
              positionSecs: h?.positionSecs ?? 0,
              durationSecs: h?.durationSecs ?? 0,
              completed: h?.completed ?? false,
            };
          })
        );

    const epIdx = selectedEpisode
      ? dubFilteredEpisodes.findIndex((e) => e.url === selectedEpisode.url)
      : -1;
    const parsedSelected =
      !isMovieOrLive && selectedEpisode && epIdx >= 0
        ? parseExtSeasonEpisode(selectedEpisode.name, epIdx)
        : null;

    try {
      await playStreamRequest(
        {
          pluginId,
          pluginName: extension.name,
          itemId: itemUrl,
          title: displayTitle,
          episodeKey: selectedEpisode?.url,
          episodeTitle: selectedEpisode?.name,
          seasonNumber: parsedSelected
            ? selectedEpisode?.season ?? parsedSelected.season ?? 1
            : undefined,
          episodeNumber: selectedEpisode?.episode ?? parsedSelected?.episode,
          category: resolvedCategory,
          streamUrl: sourceMapped.url,
          streamType: sourceMapped.streamType,
          quality: sourceMapped.quality,
          posterUrl: detail?.posterUrl || itemPoster,
          resumeSecs,
          headers: sourceMapped.headers,
          subtitles: sourceMapped.subtitles,
          externalIds: enriched?.imdbId ? { imdbId: enriched.imdbId } : {},
        },
        {
          forceExternal,
          sources: mappedSources,
          episodes: mappedEpisodes,
        }
      );
    } catch (err: unknown) {
      pushToast("error", "Playback failed", err instanceof Error ? err.message : String(err));
    }
  };

  const selectedEpIdx = selectedEpisode
    ? (detail?.episodes ?? []).findIndex((e) => e.url === selectedEpisode.url)
    : -1;
  const parsedSelectedEp =
    resolvedCategory !== "movies" &&
    resolvedCategory !== "live" &&
    selectedEpisode &&
    selectedEpIdx >= 0
      ? parseExtSeasonEpisode(selectedEpisode.name, selectedEpIdx)
      : null;

  const handlePlayAlternativeSource = async (
    source: StreamSource,
    allSources: StreamSource[],
    forceExternal = false
  ) => {
    try {
      await playStreamRequest(
        {
          pluginId,
          pluginName: extension.name,
          itemId: itemUrl,
          title: displayTitle,
          episodeKey: selectedEpisode?.url,
          episodeTitle: selectedEpisode?.name,
          seasonNumber: parsedSelectedEp ? parsedSelectedEp.season ?? 1 : undefined,
          episodeNumber: parsedSelectedEp?.episode,
          category: resolvedCategory,
          streamUrl: source.url,
          streamType: source.streamType,
          quality: source.quality,
          posterUrl: detail?.posterUrl || itemPoster,
          resumeSecs,
          headers: source.headers,
          subtitles: source.subtitles,
          externalIds: enriched?.imdbId ? { imdbId: enriched.imdbId } : {},
        },
        {
          forceExternal,
          sources: allSources,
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
          entry.provider_id === pluginId &&
          entry.media_id === itemUrl
      ) ?? null,
    [activeProfilePlaylists, itemUrl, pluginId]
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
        provider_id: pluginId,
        media_id: itemUrl,
        title: displayTitle,
        poster_url: detail?.posterUrl || itemPoster || null,
        media_type: resolvedCategory,
      });
      pushToast("success", "Saved to Favorites");
    }
  };

  return (
    <div className="min-w-0 max-w-full space-y-5">
      <button
        type="button"
        onClick={onBack}
        className="inline-flex h-9 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#18181b] px-3 text-[12px] font-medium text-[#fafafa] hover:border-[#3f3f46] hover:bg-[#1f1f23] sm:h-8"
      >
        <ArrowLeft className="h-3.5 w-3.5" />
        <span>{backLabel}</span>
      </button>

      <div className="flex flex-col gap-5 overflow-hidden rounded-2xl border border-[#27272a] bg-[#111114] p-4 sm:flex-row sm:p-5">
        <div className="aspect-[2/3] w-36 shrink-0 overflow-hidden rounded-xl border border-white/15 bg-[#18181b] sm:w-44">
          {displayPoster ? (
            <img
              src={displayPoster}
              alt={displayTitle}
              className="h-full w-full object-cover"
            />
          ) : (
            <div className="flex h-full w-full items-center justify-center text-[#52525b]">
              <Tv className="h-8 w-8" />
            </div>
          )}
        </div>

        <div className="min-w-0 flex-1 space-y-3">
          <div>
            <h2 className="text-[22px] font-bold text-[#fafafa]">{displayTitle}</h2>
            <div className="mt-1 flex flex-wrap items-center gap-2 text-[12px] text-[#a1a1aa]">
              <span>
                {extension.name} · {extension.lang.toUpperCase()} · v{extension.version}
              </span>
              {enriched?.year && <span className="tabular-nums">· {enriched.year}</span>}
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
          </div>

          {detail?.genres && detail.genres.length > 0 && (
            <div className="flex flex-wrap gap-1.5">
              {detail.genres.map((g) => (
                <span
                  key={g}
                  className="rounded-md border border-[#27272a] bg-[#18181b] px-2 py-0.5 text-[11px] text-[#d4d4d8]"
                >
                  {g}
                </span>
              ))}
            </div>
          )}

          {loadingDetail && (
            <div className="flex items-center gap-2 text-[13px] text-[#a1a1aa]">
              <Loader2 className="h-4 w-4 animate-spin text-indigo-400" />
              <span>Loading details...</span>
            </div>
          )}

          {detailError && (
            <div className="rounded-lg border border-rose-500/35 bg-rose-500/10 p-3 text-[12px] text-rose-300">
              {detailError}
            </div>
          )}

          {(detail?.description || enriched?.description) && (
            <p className="whitespace-pre-line text-[13px] leading-relaxed text-[#d4d4d8]">
              {detail?.description || enriched?.description}
            </p>
          )}

          <div className="flex flex-wrap items-center gap-2.5 pt-1">
            {preferredVideo && (
              <>
                <button
                  type="button"
                  onClick={() => void handlePlay(preferredVideo, false)}
                  className="inline-flex min-h-10 max-w-full items-center gap-2 rounded-lg bg-[#6366f1] px-4 py-2 text-[13px] font-semibold text-white hover:bg-[#4f46e5]"
                >
                  <Play className="h-4 w-4 shrink-0 fill-current" />
                  <span className="truncate">
                    {resumeSecs ? `Resume (${formatSeconds(resumeSecs)})` : "Play"}
                  </span>
                </button>
                {isAndroidPlatform() ? (
                  <button
                    type="button"
                    onClick={() => {
                      const ok = openInExternalAndroidPlayer(
                        preferredVideo.url,
                        displayTitle,
                        inferAndroidExtStreamType(preferredVideo.url, preferredVideo.streamType),
                        preferredVideo.headers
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
                    onClick={() => void handlePlay(preferredVideo, true)}
                    title="Open stream directly in external mpv window"
                    className="inline-flex h-10 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#18181b] px-3.5 text-[12px] font-medium text-[#fafafa] hover:border-[#3f3f46] hover:bg-[#1f1f23]"
                  >
                    <ExternalLink className="h-3.5 w-3.5" />
                    <span>Open in mpv</span>
                  </button>
                )}
                <button
                  type="button"
                  disabled={downloadingUrl !== null}
                  onClick={() => void handleStartDownload(preferredVideo)}
                  className="inline-flex h-10 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#18181b] px-3.5 text-[12px] font-medium text-[#fafafa] hover:border-[#3f3f46] hover:bg-[#1f1f23] disabled:opacity-50"
                >
                  {downloadingUrl === preferredVideo.url ? (
                    <Loader2 className="h-3.5 w-3.5 animate-spin text-indigo-400" />
                  ) : (
                    <Download className="h-3.5 w-3.5 text-indigo-300" />
                  )}
                  <span>Download</span>
                </button>
                <button
                  type="button"
                  disabled={probingLinks}
                  onClick={() => void handleCheckLinks()}
                  className="inline-flex h-10 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#18181b] px-3.5 text-[12px] font-medium text-[#fafafa] hover:border-[#3f3f46] hover:bg-[#1f1f23] disabled:opacity-50"
                >
                  {probingLinks ? (
                    <Loader2 className="h-3.5 w-3.5 animate-spin text-indigo-400" />
                  ) : (
                    <Activity className="h-3.5 w-3.5 text-emerald-300" />
                  )}
                  <span>Check Links</span>
                </button>
              </>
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
              providerId={pluginId}
              mediaId={itemUrl}
              title={displayTitle}
              posterUrl={detail?.posterUrl || itemPoster || null}
              mediaType={resolvedCategory}
            />
            <button
              type="button"
              onClick={() => searchAcrossSources(displayTitle)}
              title="Search for this title across other providers and extensions"
              className="inline-flex h-10 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#18181b] px-3.5 text-[12px] font-medium text-[#fafafa] hover:border-[#3f3f46] hover:bg-[#1f1f23]"
            >
              <Search className="h-3.5 w-3.5 text-indigo-300" />
              <span>Other Sources</span>
            </button>
            {hasBothSubAndDub && (
              <div
                role="group"
                aria-label="Audio track version"
                className="inline-flex h-10 items-center rounded-lg border border-[#27272a] bg-[#18181b] p-1"
              >
                {(["sub", "dub"] as const).map((mode) => {
                  const active = selectedDubTab === mode;
                  return (
                    <button
                      key={mode}
                      type="button"
                      onClick={() => {
                        if (selectedDubTab === mode) return;
                        setSelectedDubTab(mode);
                        const matching = (detail?.episodes ?? []).filter(
                          (e) => !e.dubStatus || e.dubStatus === mode
                        );
                        const currentNum = selectedEpisode?.episode;
                        const nextEp =
                          (currentNum !== undefined
                            ? matching.find((e) => e.episode === currentNum)
                            : undefined) ?? matching[0];
                        if (nextEp) handleSelectEpisode(nextEp, true);
                      }}
                      className={`h-8 rounded-md px-3 text-[11px] font-bold uppercase transition-colors ${
                        active
                          ? "bg-[#6366f1] text-white"
                          : "text-[#a1a1aa] hover:text-[#fafafa]"
                      }`}
                    >
                      {mode}
                    </button>
                  );
                })}
              </div>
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
                        displayTitle,
                        parseProviderYear(enriched.year),
                        resolvedCategory,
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
          </div>
        </div>
      </div>

      {selectedEpisode && (
        <div className="space-y-2.5 rounded-xl border border-[#27272a] bg-[#18181b] p-4">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <h3 className="min-w-0 text-[13px] font-semibold text-[#fafafa]">
              Streams · {selectedEpisode.name}
            </h3>
            {loadingVideos && (
              <div className="flex shrink-0 items-center gap-1.5 text-[11px] font-medium text-indigo-300">
                <span>
                  {videos.length > 0 ? "Finding more mirrors..." : "Loading streams..."}
                </span>
                <Loader2 className="h-3.5 w-3.5 animate-spin text-indigo-400" />
              </div>
            )}
          </div>

          {videoError && (
            <div className="rounded-lg border border-rose-500/35 bg-rose-500/10 p-2.5 text-[12px] text-rose-300">
              {videoError}
            </div>
          )}

          {!loadingVideos && videos.length === 0 && !videoError && (
            <p className="text-[12px] text-[#71717a]">No streams returned.</p>
          )}

          {videos.length > 0 && (
            <div className="space-y-2">
              {videos.map((src, idx) => {
                const headerCount = Object.keys(src.headers).length;
                const probe = probeMap[src.url];
                return (
                  <div
                    key={`${src.url}-${idx}`}
                    className="flex flex-col gap-3 rounded-lg border border-[#27272a] bg-[#111114] p-3 sm:flex-row sm:items-center sm:justify-between"
                  >
                    <div className="min-w-0 flex-1 space-y-1.5">
                      <div className="flex items-start gap-2">
                        <Film className="mt-0.5 h-3.5 w-3.5 shrink-0 text-indigo-400" />
                        <span className="min-w-0 break-words text-[13px] leading-snug font-medium text-[#fafafa]">
                          {src.quality}
                        </span>
                      </div>
                      <div className="flex flex-wrap items-center gap-1.5">
                        <span className="rounded border border-[#27272a] bg-[#18181b] px-1.5 py-0.5 font-mono text-[10px] uppercase text-[#a1a1aa]">
                          {inferExtStreamType(src.url, src.streamType)}
                        </span>
                        {headerCount > 0 && (
                          <span className="rounded border border-indigo-500/35 bg-indigo-500/15 px-1.5 py-0.5 text-[10px] font-medium text-indigo-200">
                            {headerCount} custom header{headerCount === 1 ? "" : "s"}
                          </span>
                        )}
                        {probe && (
                          <span
                            className={`rounded border px-1.5 py-0.5 font-mono text-[10px] font-semibold ${
                              probe.alive
                                ? "border-emerald-500/35 bg-emerald-500/15 text-emerald-300"
                                : "border-rose-500/35 bg-rose-500/15 text-rose-300"
                            }`}
                          >
                            {probe.alive
                              ? `OK · ${probe.latencyMs}ms`
                              : probe.error ?? "Dead"}
                          </span>
                        )}
                      </div>
                      <p className="truncate font-mono text-[11px] text-[#71717a]">
                        {src.url}
                      </p>
                    </div>
                    <div className="flex items-center gap-2 sm:shrink-0">
                      <button
                        type="button"
                        onClick={() => void handlePlay(src, false)}
                        className="inline-flex h-9 flex-1 items-center justify-center gap-1.5 rounded-lg bg-[#6366f1] px-3.5 text-[12px] font-semibold text-white hover:bg-[#4f46e5] sm:h-8 sm:flex-none"
                      >
                        <Play className="h-3.5 w-3.5 fill-current" />
                        <span>Play</span>
                      </button>
                      <button
                        type="button"
                        disabled={downloadingUrl !== null}
                        onClick={() => void handleStartDownload(src)}
                        title="Download stream"
                        aria-label={`Download ${src.quality}`}
                        className="inline-flex h-9 w-9 shrink-0 items-center justify-center rounded-lg border border-[#27272a] bg-[#18181b] text-[#fafafa] hover:border-[#3f3f46] hover:bg-[#1f1f23] disabled:opacity-50 sm:h-8 sm:w-8"
                      >
                        {downloadingUrl === src.url ? (
                          <Loader2 className="h-3.5 w-3.5 animate-spin text-indigo-400" />
                        ) : (
                          <Download className="h-3.5 w-3.5" />
                        )}
                      </button>
                      <button
                        type="button"
                        onClick={() => {
                          if (isAndroidPlatform()) {
                            const ok = openInExternalAndroidPlayer(
                              src.url,
                              displayTitle,
                              inferAndroidExtStreamType(src.url, src.streamType),
                              src.headers
                            );
                            if (!ok) {
                              pushToast("info", "No external player app handled this stream");
                            }
                          } else {
                            void handlePlay(src, true);
                          }
                        }}
                        title={
                          isAndroidPlatform()
                            ? "Open in external Android player"
                            : "Open directly in external mpv window"
                        }
                        className="inline-flex h-9 shrink-0 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#18181b] px-3 text-[12px] font-medium text-[#fafafa] hover:border-[#3f3f46] hover:bg-[#1f1f23] sm:h-8"
                      >
                        <ExternalLink className="h-3.5 w-3.5" />
                        <span>{isAndroidPlatform() ? "External" : "mpv"}</span>
                      </button>
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </div>
      )}

      {!loadingDetail && (
        <CrossSourceFallbackBox
          excludePluginId={pluginId}
          title={displayTitle}
          year={parseProviderYear(enriched?.year)}
          category={resolvedCategory}
          imdbId={enriched?.imdbId ?? undefined}
          season={parsedSelectedEp ? parsedSelectedEp.season ?? 1 : undefined}
          episode={parsedSelectedEp?.episode}
          highlightReason={
            !loadingVideos && selectedEpisode && videos.length === 0 ? "empty" : null
          }
          resetKey={`${extension.id}:${itemUrl}:${selectedEpisode?.url ?? ""}`}
          onPlaySource={handlePlayAlternativeSource}
          onSearchOtherSources={() => searchAcrossSources(displayTitle)}
        />
      )}

      {detail && dubFilteredEpisodes.length > 0 && (
        <div className="space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2.5">
            <h3 className="text-[12px] font-semibold uppercase tracking-wider text-[#71717a]">
              Episodes ({visibleEpisodes.length}
              {visibleEpisodes.length !== dubFilteredEpisodes.length
                ? ` / ${dubFilteredEpisodes.length}`
                : ""})
            </h3>
            {dubFilteredEpisodes.length > 16 && (
              <div className="relative w-full max-w-xs">
                <Search className="pointer-events-none absolute left-2.5 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-[#71717a]" />
                <input
                  type="search"
                  value={episodeQuery}
                  onChange={(e) => setEpisodeQuery(e.target.value)}
                  placeholder="Filter episodes..."
                  aria-label="Filter episodes"
                  className="h-8 w-full rounded-lg border border-[#27272a] bg-[#18181b] pl-8 pr-7 text-[12px] text-[#fafafa] placeholder:text-[#52525b] focus:border-indigo-500 focus:outline-none"
                />
                {episodeQuery && (
                  <button
                    type="button"
                    onClick={() => setEpisodeQuery("")}
                    aria-label="Clear episode filter"
                    className="absolute right-2 top-1/2 -translate-y-1/2 text-[#71717a] hover:text-[#fafafa]"
                  >
                    <X className="h-3.5 w-3.5" />
                  </button>
                )}
              </div>
            )}
          </div>

          {seasonNumbers.length > 1 && (
            <div className="scrollbar-none flex items-center gap-1.5 overflow-x-auto pb-0.5">
              {seasonNumbers.map((sn) => {
                const active = selectedSeason === sn;
                const count = episodesWithSeason.filter((r) => r.season === sn).length;
                return (
                  <button
                    key={`season-${sn}`}
                    type="button"
                    onClick={() => setSelectedSeason(sn)}
                    className={`inline-flex h-8 shrink-0 items-center gap-1.5 rounded-lg px-3 text-[12px] font-medium transition-colors ${
                      active
                        ? "bg-[#6366f1] font-semibold text-white"
                        : "border border-[#27272a] bg-[#18181b] text-[#a1a1aa] hover:border-[#3f3f46] hover:text-[#fafafa]"
                    }`}
                  >
                    <span>{sn === 0 ? "Specials" : `Season ${sn}`}</span>
                    <span
                      className={`text-[10px] tabular-nums ${
                        active ? "text-indigo-100/80" : "text-[#71717a]"
                      }`}
                    >
                      {count}
                    </span>
                  </button>
                );
              })}
            </div>
          )}

          <div className="space-y-1.5">
            {visibleEpisodes.map(({ ep, idx }) => {
              const active = selectedEpisode?.url === ep.url;
              const h = history.find(
                (entry) =>
                  entry.pluginId === pluginId &&
                  entry.itemId === itemUrl &&
                  (entry.episodeKey ?? "") === ep.url
              );
              const pct =
                h && h.durationSecs > 0 ? formatProgressPct(h.positionSecs, h.durationSecs) : 0;
              return (
                <div
                  key={ep.url}
                  className={`flex items-center gap-2 rounded-lg border px-3 py-2 transition-colors ${
                    active
                      ? "border-indigo-500/50 bg-indigo-500/12 text-[#fafafa]"
                      : "border-[#27272a] bg-[#18181b] text-[#d4d4d8] hover:border-[#3f3f46] hover:text-[#fafafa]"
                  }`}
                >
                  <button
                    type="button"
                    onClick={() => handleSelectEpisode(ep)}
                    className="min-w-0 flex-1 space-y-1 text-left"
                  >
                    <div className="flex items-center gap-2">
                      <span className="truncate text-[13px] font-medium">{ep.name}</span>
                      {h?.completed && (
                        <span className="rounded bg-emerald-500/15 px-1.5 py-0.5 text-[10px] font-semibold text-emerald-300">
                          Watched
                        </span>
                      )}
                      {!h?.completed && h && h.positionSecs >= 10 && (
                        <span className="text-[11px] text-indigo-300 tabular-nums">
                          {formatSeconds(h.positionSecs)}
                        </span>
                      )}
                    </div>
                    {pct > 0 && !h?.completed && (
                      <div className="h-1 w-full max-w-xs overflow-hidden rounded-full bg-[#27272a]">
                        <div className="h-full bg-[#6366f1]" style={{ width: `${pct}%` }} />
                      </div>
                    )}
                  </button>

                  <button
                    type="button"
                    onClick={() => void handleMarkEpisodeWatched(ep, idx)}
                    title={h?.completed ? "Watched" : "Mark as watched"}
                    aria-label={`Mark ${ep.name} watched`}
                    className={`flex h-9 w-9 shrink-0 items-center justify-center rounded-md border transition-colors sm:h-7 sm:w-7 ${
                      h?.completed
                        ? "border-emerald-500/40 bg-emerald-500/15 text-emerald-300"
                        : "border-[#27272a] bg-[#111114] text-[#71717a] hover:border-emerald-500/40 hover:text-emerald-300"
                    }`}
                  >
                    <Check className="h-3.5 w-3.5" />
                  </button>

                  <button
                    type="button"
                    onClick={() => handleSelectEpisode(ep)}
                    aria-label={`Load ${ep.name}`}
                    className="flex h-9 w-9 shrink-0 items-center justify-center rounded-md bg-indigo-500/15 text-indigo-300 hover:bg-indigo-500/25 sm:h-7 sm:w-7"
                  >
                    <Play className="h-3.5 w-3.5 fill-current" />
                  </button>
                </div>
              );
            })}
          </div>
        </div>
      )}
    </div>
  );
}
