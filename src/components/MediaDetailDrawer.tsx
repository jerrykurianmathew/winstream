import {
  ArrowLeft,
  Bookmark,
  Check,
  Download,
  ExternalLink,
  Film,
  Loader2,
  Play,
  Puzzle,
  RefreshCw,
  RotateCcw,
  Search,
  Sparkles,
  Star,
  Subtitles,
  Tv,
  Volume2,
  X,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { sortStreamSourcesByPreferredQuality, startDownload } from "../lib/features";
import { formatProgressPct, formatSeconds, formatSimklStatusLabel } from "../lib/format";
import { matchSeasonEpisodeIndex } from "../lib/historyDetail";
import { PlaylistPickerButton } from "./PlaylistPickerButton";
import {
  classifyStreamSubDub,
  extractAudioLanguagesFromSourceLabel,
  formatCompactAudioBadge,
  resolveItemAudioLanguages,
  sortSourcesByAudioPreference,
} from "../lib/languages";
import { openInExternalAndroidPlayer } from "../lib/androidPlayer";
import {
  hasNativeCloudStreamHost,
  resolveCs3StreamsForTitle,
} from "../lib/cloudstreamAndroid";
import { getMediaDetail, parseIpcError, resolveMediaStreams } from "../lib/tauri";
import { isAndroidPlatform } from "../lib/platform";
import { useAppActivity, useAppStore } from "../store/useAppStore";
import type {
  AudioPreference,
  EpisodeDetail,
  MediaDetail,
  SeasonDetail,
  SimklStatus,
  WatchHistoryEntry,
} from "../types/media";

const SIMKL_STATUS_OPTIONS: SimklStatus[] = [
  "watching",
  "plantowatch",
  "completed",
  "hold",
  "dropped",
];

export function MediaDetailDrawer() {
  const {
    detailTarget,
    closeDetail,
    setActiveView,
    searchAcrossSources,
    playStreamRequest,
    catalog,
    history,
    settings,
    saveSettings,
    patchCatalogItemAudio,
    pushToast,
    toggleItemFavorite,
    simklStatus,
    setSimklModalOpen,
    updateSimklItemStatus,
  } = useAppStore();
  const { setLaunchingPlayback, playingItemId } = useAppActivity();

  const [detail, setDetail] = useState<MediaDetail | null>(null);
  const [loading, setLoading] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [selectedSourceIdx, setSelectedSourceIdx] = useState(0);
  const [sourceLangFilter, setSourceLangFilter] = useState<string>("all");
  const [selectedSeasonIdx, setSelectedSeasonIdx] = useState(0);
  const [resolvingEpKey, setResolvingEpKey] = useState<string | null>(null);
  const [resolvingPrimary, setResolvingPrimary] = useState(false);
  const [retryingSources, setRetryingSources] = useState(false);
  const [episodeFilter, setEpisodeFilter] = useState("");
  const rootRef = useRef<HTMLDivElement | null>(null);
  const scrolledToTargetEpRef = useRef<string | null>(null);
  const catalogRef = useRef(catalog);
  catalogRef.current = catalog;

  useEffect(() => {
    setResolvingEpKey(null);
    setResolvingPrimary(false);
    setRetryingSources(false);
    setEpisodeFilter("");
    scrolledToTargetEpRef.current = null;
    if (!detailTarget) {
      setDetail(null);
      setErrorMsg(null);
      return;
    }

    rootRef.current?.closest("main")?.scrollTo({ top: 0 });
    let active = true;
    setLoading(true);
    setErrorMsg(null);
    setSelectedSourceIdx(0);
    setSourceLangFilter("all");
    setSelectedSeasonIdx(0);

    (async () => {
      try {
        const res = await getMediaDetail(detailTarget.pluginId, detailTarget.itemId);
        if (active) {
          setDetail(res);
          const targeted = matchSeasonEpisodeIndex(res.seasons, detailTarget.episodeKey);
          const firstRegularIdx = res.seasons.findIndex((s) => s.seasonNumber >= 1);
          setSelectedSeasonIdx(
            targeted ? targeted.seasonIndex : firstRegularIdx >= 0 ? firstRegularIdx : 0
          );
          const fetchedLangs = res.item.audioLanguages ?? [];
          if (fetchedLangs.length > 0) {
            const existing = catalogRef.current.find(
              (c) => c.pluginId === res.item.pluginId && c.itemId === res.item.itemId
            );
            const prevLangs = existing?.audioLanguages ?? [];
            if (
              fetchedLangs.length !== prevLangs.length ||
              fetchedLangs.some((l, i) => prevLangs[i] !== l)
            ) {
              patchCatalogItemAudio(res.item.pluginId, res.item.itemId, fetchedLangs);
            }
          }
        }
      } catch (err) {
        if (active) setErrorMsg(parseIpcError(err).message);
      } finally {
        if (active) setLoading(false);
      }
    })();

    return () => {
      active = false;
    };
  }, [detailTarget, patchCatalogItemAudio]);

  const orderedSources = useMemo(() => {
    if (!detail?.sources) return [];
    const byAudio = sortSourcesByAudioPreference(
      detail.sources,
      settings.audioPreference,
      settings.preferredAudioLang
    );
    return sortStreamSourcesByPreferredQuality(
      byAudio,
      settings.preferredQuality ?? "auto"
    );
  }, [
    detail?.sources,
    settings.audioPreference,
    settings.preferredAudioLang,
    settings.preferredQuality,
  ]);

  const sourceLangMeta = useMemo(() => {
    const counts = new Map<string, number>();
    const langsByIdx = orderedSources.map((src) => {
      const langs = extractAudioLanguagesFromSourceLabel(src.label);
      for (const l of langs) {
        counts.set(l, (counts.get(l) ?? 0) + 1);
      }
      return langs;
    });
    const available = Array.from(counts.entries())
      .map(([lang, count]) => ({ lang, count }))
      .sort((a, b) => b.count - a.count || a.lang.localeCompare(b.lang));
    return { available, langsByIdx };
  }, [orderedSources]);

  const visibleSources = useMemo(() => {
    if (sourceLangFilter === "all") return orderedSources;
    return orderedSources.filter((_, idx) =>
      (sourceLangMeta.langsByIdx[idx] ?? []).some(
        (l) => l.toLowerCase() === sourceLangFilter.toLowerCase()
      )
    );
  }, [orderedSources, sourceLangFilter, sourceLangMeta.langsByIdx]);

  // Most recent history entries for this title (history is sorted newest-first)
  const itemHistory = useMemo<WatchHistoryEntry[]>(
    () =>
      detail
        ? history.filter(
            (h) => h.pluginId === detail.item.pluginId && h.itemId === detail.item.itemId
          )
        : [],
    [detail, history]
  );

  // Merge live watch progress into episode rows so bars/badges update while the drawer is open
  const mergedSeasons = useMemo<SeasonDetail[]>(() => {
    if (!detail) return [];
    const progress = new Map<string, WatchHistoryEntry>();
    for (const h of itemHistory) {
      if (h.episodeKey && !progress.has(h.episodeKey)) {
        progress.set(h.episodeKey, h);
      }
    }
    if (progress.size === 0) return detail.seasons;
    return detail.seasons.map((s) => ({
      ...s,
      episodes: s.episodes.map((ep) => {
        const h = progress.get(ep.episodeKey);
        return h
          ? {
              ...ep,
              positionSecs: h.positionSecs,
              durationSecs: h.durationSecs > 0 ? h.durationSecs : ep.durationSecs,
              completed: h.completed,
            }
          : ep;
      }),
    }));
  }, [detail, itemHistory]);

  // Smart target: explicit target episode from History/Continue Watching, else resume in-progress, next after completed, or first unwatched
  const targetedEpisodeKey = useMemo(() => {
    if (!detailTarget?.episodeKey) return null;
    return matchSeasonEpisodeIndex(mergedSeasons, detailTarget.episodeKey)?.episode.episodeKey ?? null;
  }, [detailTarget?.episodeKey, mergedSeasons]);

  useEffect(() => {
    if (!detail || !targetedEpisodeKey || scrolledToTargetEpRef.current === targetedEpisodeKey) {
      return;
    }
    const safeKey = targetedEpisodeKey.replace(/\\/g, "\\\\").replace(/"/g, '\\"');
    const el = rootRef.current?.querySelector(`[data-episode-key="${safeKey}"]`);
    if (el instanceof HTMLElement) {
      scrolledToTargetEpRef.current = targetedEpisodeKey;
      el.scrollIntoView({ behavior: "smooth", block: "center" });
    }
  }, [detail, selectedSeasonIdx, targetedEpisodeKey]);

  const primaryEpisode = useMemo<EpisodeDetail | null>(() => {
    const all = mergedSeasons.flatMap((s) => s.episodes);
    if (all.length === 0) return null;
    if (targetedEpisodeKey) {
      const explicit = all.find((e) => e.episodeKey === targetedEpisodeKey);
      if (explicit) return explicit;
    }
    const lastKey = itemHistory.find((h) => h.episodeKey)?.episodeKey;
    if (lastKey) {
      const idx = all.findIndex((e) => e.episodeKey === lastKey);
      const lastEp = idx >= 0 ? all[idx] : undefined;
      if (lastEp) {
        if (!lastEp.completed) return lastEp;
        const nextEp = all[idx + 1];
        if (nextEp) return nextEp;
      }
    }
    const regularEps = all.filter((e) => e.seasonNumber >= 1);
    return (
      regularEps.find((e) => !e.completed) ??
      regularEps[0] ??
      all.find((e) => !e.completed) ??
      all[0] ??
      null
    );
  }, [itemHistory, mergedSeasons, targetedEpisodeKey]);

  const fallbackItem = useMemo(
    () =>
      detailTarget
        ? catalog.find(
            (c) => c.pluginId === detailTarget.pluginId && c.itemId === detailTarget.itemId
          )
        : undefined,
    [catalog, detailTarget]
  );

  if (!detailTarget) {
    return null;
  }

  const item = detail?.item ?? fallbackItem;
  const activeSource = visibleSources[selectedSourceIdx] ?? visibleSources[0];
  const activeSeason = mergedSeasons[selectedSeasonIdx] ?? mergedSeasons[0];
  const isLaunching = item ? playingItemId === item.itemId : false;
  const isBusy = isLaunching || resolvingEpKey !== null || resolvingPrimary || retryingSources;

  const hasExternalIds = Boolean(
    item &&
      (item.externalIds.simklId ||
        item.externalIds.imdbId ||
        item.externalIds.tmdbId ||
        item.externalIds.malId)
  );

  const hasEpisodes = mergedSeasons.length > 0;
  const allMergedEpisodes = mergedSeasons.flatMap((s) => s.episodes);
  const watchedCount = allMergedEpisodes.filter((e) => e.completed).length;

  const handlePrimaryPlay = async (forceExternal = false) => {
    if (!detail || !item) return;

    if (hasEpisodes || item.category === "series") {
      const firstEp = primaryEpisode ?? activeSeason?.episodes[0];
      if (firstEp) {
        await handlePlayEpisode(firstEp, forceExternal);
      } else {
        pushToast("info", "No episodes available for this series yet");
      }
      return;
    }

    let src = activeSource;
    let sourcesList = orderedSources;
    let url = src?.url ?? item.streamUrl;
    let skippedP2p = 0;
    let noStreamAddons = Boolean(detail.noStreamAddonsInstalled);

    if (!url) {
      setResolvingPrimary(true);
      setLaunchingPlayback({
        title: item.title,
        subtitle: item.pluginName,
        stage: "Finding playable stream...",
      });
      try {
        const resolved = await resolveMediaStreams(
          item.pluginId,
          item.itemId,
          item.category,
          undefined,
          detail.stremioType
        );
        skippedP2p = resolved.skippedP2pCount;
        noStreamAddons = Boolean(resolved.noStreamAddonsInstalled);
        if (resolved.sources.length > 0) {
          sourcesList = sortStreamSourcesByPreferredQuality(
            sortSourcesByAudioPreference(
              resolved.sources,
              settings.audioPreference,
              settings.preferredAudioLang
            ),
            settings.preferredQuality ?? "auto"
          );
          src = sourcesList[0];
          url = src?.url;
          setSelectedSourceIdx(0);
          setDetail((prev) =>
            prev && prev.item.itemId === item.itemId
              ? {
                  ...prev,
                  sources: sourcesList,
                  skippedP2pCount: 0,
                  noStreamAddonsInstalled: false,
                }
              : prev
          );
        } else if (hasNativeCloudStreamHost()) {
          setLaunchingPlayback({
            title: item.title,
            subtitle: item.pluginName,
            stage: "Checking CloudStream plugins...",
          });
          const cs3Sources = await resolveCs3StreamsForTitle({
            title: item.title,
            year: item.year,
            category: item.category,
          }).catch(() => []);
          if (cs3Sources.length > 0) {
            sourcesList = sortStreamSourcesByPreferredQuality(
              sortSourcesByAudioPreference(
                cs3Sources,
                settings.audioPreference,
                settings.preferredAudioLang
              ),
              settings.preferredQuality ?? "auto"
            );
            src = sourcesList[0];
            url = src?.url;
            setSelectedSourceIdx(0);
            setDetail((prev) =>
              prev && prev.item.itemId === item.itemId
                ? {
                    ...prev,
                    sources: sourcesList,
                    skippedP2pCount: 0,
                    noStreamAddonsInstalled: false,
                  }
                : prev
            );
          } else {
            setDetail((prev) =>
              prev && prev.item.itemId === item.itemId
                ? {
                    ...prev,
                    skippedP2pCount: skippedP2p,
                    noStreamAddonsInstalled: noStreamAddons,
                  }
                : prev
            );
          }
        } else {
          setDetail((prev) =>
            prev && prev.item.itemId === item.itemId
              ? {
                  ...prev,
                  skippedP2pCount: skippedP2p,
                  noStreamAddonsInstalled: noStreamAddons,
                }
              : prev
          );
        }
      } catch (err) {
        setLaunchingPlayback(null);
        pushToast("error", "Failed to resolve stream", parseIpcError(err).message);
        return;
      } finally {
        setResolvingPrimary(false);
      }
    }

    if (!url) {
      setLaunchingPlayback(null);
      pushToast(
        "info",
        noStreamAddons ? "No stream addons installed" : "No HTTP stream source found",
        skippedP2p > 0
          ? `${skippedP2p} P2P/torrent stream(s) skipped (HTTP/HLS addons required)`
          : noStreamAddons
            ? "Install an HTTP/HLS stream addon in Plugins / Repos, or add a REST provider / JS extension."
            : "Install a Stremio HTTP stream addon in Plugins / Repos to stream this title."
      );
      return;
    }

    const resumeSecs =
      !item.completed && (item.progressSecs ?? 0) >= 10 ? item.progressSecs : undefined;

    await playStreamRequest(
      {
        pluginId: item.pluginId,
        pluginName: item.pluginName,
        itemId: item.itemId,
        title: item.title,
        category: item.category,
        streamUrl: url,
        streamType: src?.streamType ?? item.streamType,
        quality: src?.quality ?? item.quality,
        posterUrl: item.posterUrl,
        headers: src?.headers,
        subtitles: src?.subtitles,
        resumeSecs,
        externalIds: item.externalIds,
      },
      { forceExternal, sources: sourcesList, stremioType: detail.stremioType }
    );
  };

  const handlePlayEpisode = async (ep: EpisodeDetail, forceExternal = false) => {
    if (!item) return;

    let epSources = ep.sources;
    let skippedP2p = 0;
    let noStreamAddons = Boolean(detail?.noStreamAddonsInstalled);
    if (epSources.length === 0) {
      setResolvingEpKey(ep.episodeKey);
      setLaunchingPlayback({
        title: item.title,
        subtitle: `${ep.episodeKey} · ${ep.title}`,
        stage: "Finding playable stream...",
      });
      try {
        const resolved = await resolveMediaStreams(
          item.pluginId,
          item.itemId,
          item.category,
          ep.stremioVideoId,
          detail?.stremioType
        );
        epSources = resolved.sources;
        skippedP2p = resolved.skippedP2pCount;
        noStreamAddons = Boolean(resolved.noStreamAddonsInstalled);
        if (epSources.length === 0 && hasNativeCloudStreamHost()) {
          setLaunchingPlayback({
            title: item.title,
            subtitle: `${ep.episodeKey} · ${ep.title}`,
            stage: "Checking CloudStream plugins...",
          });
          epSources = await resolveCs3StreamsForTitle({
            title: item.title,
            year: item.year,
            category: item.category,
            season: ep.seasonNumber,
            episode: ep.episodeNumber,
          }).catch(() => []);
        }
      } catch (err) {
        setLaunchingPlayback(null);
        pushToast("error", "Failed to resolve episode stream", parseIpcError(err).message);
        return;
      } finally {
        setResolvingEpKey(null);
      }
    }

    epSources = sortStreamSourcesByPreferredQuality(
      sortSourcesByAudioPreference(
        epSources,
        settings.audioPreference,
        settings.preferredAudioLang
      ),
      settings.preferredQuality ?? "auto"
    );
    const src = epSources[0];
    if (!src) {
      setLaunchingPlayback(null);
      pushToast(
        "info",
        noStreamAddons ? "No stream addons installed" : "No HTTP stream available",
        skippedP2p > 0
          ? `${skippedP2p} P2P/torrent stream(s) skipped (HTTP/HLS addons required)`
          : noStreamAddons
            ? "Install an HTTP/HLS stream addon in Plugins / Repos, or add a REST provider / JS extension."
            : "No installed Stremio stream addon returned an HTTP stream for this episode"
      );
      return;
    }

    const allEps = allMergedEpisodes;
    const resumeSecs = !ep.completed && ep.positionSecs >= 10 ? ep.positionSecs : undefined;

    await playStreamRequest(
      {
        pluginId: item.pluginId,
        pluginName: item.pluginName,
        itemId: item.itemId,
        title: item.title,
        episodeKey: ep.episodeKey,
        episodeTitle: ep.title,
        seasonNumber: ep.seasonNumber,
        episodeNumber: ep.episodeNumber,
        category: item.category,
        streamUrl: src.url,
        streamType: src.streamType,
        quality: src.quality,
        posterUrl: item.posterUrl,
        headers: src.headers,
        subtitles: src.subtitles,
        resumeSecs,
        externalIds: item.externalIds,
      },
      {
        forceExternal,
        sources: epSources,
        episodes: allEps,
        stremioType: detail?.stremioType,
      }
    );
  };

  const handleToggleFavorite = async () => {
    if (!item) return;
    const nextFav = await toggleItemFavorite(item.pluginId, item.itemId);
    setDetail((prev) =>
      prev ? { ...prev, item: { ...prev.item, isFavorite: nextFav } } : prev
    );
  };

  const handleRetrySources = async () => {
    if (!detail || !item || retryingSources) return;
    setRetryingSources(true);
    try {
      const resolved = await resolveMediaStreams(
        item.pluginId,
        item.itemId,
        item.category,
        undefined,
        detail.stremioType,
        { forceRefresh: true }
      );
      let foundSources = resolved.sources;
      if (foundSources.length === 0 && hasNativeCloudStreamHost()) {
        foundSources = await resolveCs3StreamsForTitle({
          title: item.title,
          year: item.year,
          category: item.category,
        }).catch(() => []);
      }
      if (foundSources.length > 0) {
        const sorted = sortStreamSourcesByPreferredQuality(
          sortSourcesByAudioPreference(
            foundSources,
            settings.audioPreference,
            settings.preferredAudioLang
          ),
          settings.preferredQuality ?? "auto"
        );
        setSelectedSourceIdx(0);
        setDetail((prev) =>
          prev && prev.item.itemId === item.itemId
            ? {
                ...prev,
                sources: sorted,
                skippedP2pCount: 0,
                noStreamAddonsInstalled: false,
              }
            : prev
        );
        pushToast("success", `Found ${sorted.length} playable source(s)`);
      } else {
        const noStreamAddons = Boolean(resolved.noStreamAddonsInstalled);
        setDetail((prev) =>
          prev && prev.item.itemId === item.itemId
            ? {
                ...prev,
                skippedP2pCount: resolved.skippedP2pCount,
                noStreamAddonsInstalled: noStreamAddons,
              }
            : prev
        );
        pushToast(
          "info",
          noStreamAddons ? "No stream addons installed" : "No playable HTTP/HLS streams found",
          resolved.skippedP2pCount > 0
            ? `${resolved.skippedP2pCount} P2P/torrent stream(s) skipped (HTTP/HLS addons required)`
            : noStreamAddons
              ? "Install an HTTP/HLS stream addon in Plugins / Repos, or add a REST provider / JS extension."
              : "This title may not have HTTP stream links available yet."
        );
      }
    } catch (err) {
      pushToast("error", "Retry failed", parseIpcError(err).message);
    } finally {
      setRetryingSources(false);
    }
  };

  const handleOpenExternalAndroid = async () => {
    if (!detail || !item) return;
    if (hasEpisodes || item.category === "series") {
      const targetEp = primaryEpisode ?? activeSeason?.episodes[0];
      if (!targetEp) {
        pushToast("info", "No episodes available yet");
        return;
      }
      let epSources = targetEp.sources;
      if (epSources.length === 0) {
        setResolvingEpKey(targetEp.episodeKey);
        try {
          const resolved = await resolveMediaStreams(
            item.pluginId,
            item.itemId,
            item.category,
            targetEp.stremioVideoId,
            detail.stremioType
          );
          epSources = resolved.sources;
          if (epSources.length === 0 && hasNativeCloudStreamHost()) {
            epSources = await resolveCs3StreamsForTitle({
              title: item.title,
              year: item.year,
              category: item.category,
              season: targetEp.seasonNumber,
              episode: targetEp.episodeNumber,
            }).catch(() => []);
          }
        } catch (err) {
          pushToast("error", "Stream resolve failed", parseIpcError(err).message);
          return;
        } finally {
          setResolvingEpKey(null);
        }
      }
      epSources = sortStreamSourcesByPreferredQuality(
        sortSourcesByAudioPreference(
          epSources,
          settings.audioPreference,
          settings.preferredAudioLang
        ),
        settings.preferredQuality ?? "auto"
      );
      const src = epSources[0];
      if (!src) {
        pushToast("info", "No direct HTTP stream found for this episode");
        return;
      }
      const opened = openInExternalAndroidPlayer(
        src.url,
        `${item.title} ${targetEp.episodeKey}`,
        src.streamType,
        src.headers
      );
      if (!opened) {
        pushToast("error", "External player unavailable");
      }
      return;
    }

    const src = activeSource;
    let url = src?.url ?? item.streamUrl;
    let streamType = src?.streamType;
    let headers = src?.headers;
    if (!url) {
      setResolvingPrimary(true);
      try {
        const resolved = await resolveMediaStreams(
          item.pluginId,
          item.itemId,
          item.category,
          undefined,
          detail.stremioType
        );
        let foundSources = resolved.sources;
        if (foundSources.length === 0 && hasNativeCloudStreamHost()) {
          foundSources = await resolveCs3StreamsForTitle({
            title: item.title,
            year: item.year,
            category: item.category,
          }).catch(() => []);
        }
        const sorted = sortStreamSourcesByPreferredQuality(
          sortSourcesByAudioPreference(
            foundSources,
            settings.audioPreference,
            settings.preferredAudioLang
          ),
          settings.preferredQuality ?? "auto"
        );
        url = sorted[0]?.url;
        streamType = sorted[0]?.streamType;
        headers = sorted[0]?.headers;
      } catch (err) {
        pushToast("error", "Stream resolve failed", parseIpcError(err).message);
        return;
      } finally {
        setResolvingPrimary(false);
      }
    }
    if (!url) {
      pushToast("info", "No playable stream URL found yet");
      return;
    }
    const opened = openInExternalAndroidPlayer(url, item.title, streamType, headers);
    if (!opened) {
      pushToast("error", "External player unavailable");
    }
  };

  const handleSimklStatusChange = async (nextStatus: SimklStatus) => {
    if (!item) return;
    await updateSimklItemStatus(
      item.externalIds,
      item.title,
      item.year,
      item.category,
      nextStatus
    );
    setDetail((prev) => (prev ? { ...prev, simklStatus: nextStatus } : prev));
  };

  const primaryResumeSecs =
    item && !item.completed && (item.progressSecs ?? 0) >= 10 ? item.progressSecs : undefined;
  const primaryEpIsResume = Boolean(
    primaryEpisode && !primaryEpisode.completed && primaryEpisode.positionSecs >= 10
  );
  const primaryEpLabel = primaryEpisode
    ? primaryEpIsResume
      ? `Resume ${primaryEpisode.episodeKey} (${formatSeconds(primaryEpisode.positionSecs)})`
      : `Play ${primaryEpisode.episodeKey}`
    : null;
  const showResumeIcon = hasEpisodes ? primaryEpIsResume : Boolean(primaryResumeSecs);
  const hasKnownStream = Boolean(
    item?.streamUrl ||
      (detail?.sources.length ?? 0) > 0 ||
      detail?.seasons.some((s) => s.episodes.some((ep) => ep.sources.length > 0))
  );
  const posterQualityBadge = activeSource?.quality ?? (hasKnownStream ? item?.quality : null);
  const handleOpenPlugins = () => {
    closeDetail();
    setActiveView("plugins");
  };
  const audioLangs = item ? resolveItemAudioLanguages(item, detail?.sources) : [];
  const audioBannerBadge = formatCompactAudioBadge(audioLangs);
  const heroBackdrop = item?.backdropUrl ?? item?.posterUrl;
  const seasonEpisodes = activeSeason?.episodes ?? [];
  const trimmedEpFilter = episodeFilter.trim().toLowerCase();
  const visibleEpisodes = trimmedEpFilter
    ? seasonEpisodes.filter(
        (ep) =>
          ep.episodeKey.toLowerCase().includes(trimmedEpFilter) ||
          String(ep.episodeNumber).includes(trimmedEpFilter) ||
          ep.title.toLowerCase().includes(trimmedEpFilter)
      )
    : seasonEpisodes;

  return (
    <div
      ref={rootRef}
      aria-label={item ? item.title : "Media details"}
      className="min-w-0 w-full max-w-full space-y-6 pb-8"
    >
      {/* Top navigation bar */}
      <div className="flex items-center justify-between gap-4">
        <button
          type="button"
          onClick={closeDetail}
          aria-label={detailTarget.backLabel ?? "Back to catalog"}
          className="inline-flex h-9 items-center gap-2 rounded-lg border border-[#27272a] bg-[#18181b] px-3.5 text-[13px] font-medium text-[#fafafa] transition-colors hover:border-[#3f3f46] hover:bg-[#1f1f23] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
        >
          <ArrowLeft className="h-4 w-4" />
          <span>{detailTarget.backLabel ?? "Back"}</span>
        </button>

        <span className="truncate text-[12px] font-medium uppercase tracking-wider text-[#71717a]">
          {item ? `${item.pluginName} · ${item.category}` : "Loading details"}
        </span>
      </div>

      {loading && !item && (
        <div className="space-y-6">
          <div className="flex flex-col gap-6 rounded-2xl border border-[#27272a] bg-[#111114] p-6 md:flex-row lg:p-8">
            <div className="aspect-[2/3] w-40 shrink-0 animate-pulse rounded-xl bg-[#18181b] sm:w-44 lg:w-52" />
            <div className="flex-1 space-y-4 py-2">
              <div className="h-8 w-1/2 animate-pulse rounded-lg bg-[#18181b]" />
              <div className="h-4 w-1/3 animate-pulse rounded bg-[#18181b]" />
              <div className="h-20 w-full max-w-2xl animate-pulse rounded-lg bg-[#18181b]" />
              <div className="flex gap-2.5 pt-2">
                <div className="h-10 w-28 animate-pulse rounded-lg bg-[#18181b]" />
                <div className="h-10 w-32 animate-pulse rounded-lg bg-[#18181b]" />
              </div>
            </div>
          </div>
          <div className="h-28 w-full animate-pulse rounded-2xl border border-[#27272a] bg-[#18181b]" />
        </div>
      )}

      {errorMsg && (
        <div className="rounded-xl border border-red-500/35 bg-red-500/10 p-4 text-[13px] text-red-300">
          {errorMsg}
        </div>
      )}

      {item && (
        <div className="space-y-6">
          {/* Full-width cinematic hero */}
          <section className="relative rounded-2xl border border-[#27272a] bg-[#111114]">
            {heroBackdrop && (
              <div
                aria-hidden="true"
                className="pointer-events-none absolute inset-0 overflow-hidden rounded-2xl"
              >
                <img
                  src={heroBackdrop}
                  alt=""
                  className={`h-full w-full object-cover object-center ${
                    item.backdropUrl ? "opacity-40" : "scale-110 opacity-25 blur-2xl"
                  }`}
                />
                <div className="absolute inset-0 bg-gradient-to-t from-[#09090b] via-[#09090b]/80 to-[#09090b]/35" />
                <div className="absolute inset-0 bg-gradient-to-r from-[#09090b]/95 via-[#09090b]/70 to-[#09090b]/45" />
              </div>
            )}

            <div className="relative z-10 flex flex-col gap-6 p-6 md:flex-row lg:gap-8 lg:p-8">
              {/* Crisp poster */}
              <div
                className={`relative shrink-0 self-start overflow-hidden rounded-xl border border-white/15 bg-[#18181b] shadow-2xl ${
                  item.category === "live"
                    ? "aspect-video w-full sm:w-72 lg:w-80"
                    : "aspect-[2/3] w-40 sm:w-44 lg:w-52"
                }`}
              >
                {item.posterUrl ? (
                  <img
                    src={item.posterUrl}
                    alt={item.title}
                    className="h-full w-full object-cover"
                  />
                ) : (
                  <div className="flex h-full w-full items-center justify-center text-[#52525b]">
                    {item.category === "anime" ? (
                      <Sparkles className="h-10 w-10" />
                    ) : item.category === "series" ? (
                      <Tv className="h-10 w-10" />
                    ) : (
                      <Film className="h-10 w-10" />
                    )}
                  </div>
                )}
                {posterQualityBadge && (
                  <span className="absolute top-2.5 left-2.5 rounded-md border border-[#3f3f46] bg-[#09090b]/85 px-2 py-0.5 text-[11px] font-semibold text-[#fafafa]">
                    {posterQualityBadge}
                  </span>
                )}
                {audioBannerBadge && (
                  <span
                    title={`Audio: ${audioLangs.join(", ")}`}
                    className="absolute bottom-2.5 left-2.5 inline-flex max-w-[calc(100%-1.25rem)] items-center gap-1 rounded-md border border-[#3f3f46] bg-[#09090b]/85 px-2 py-0.5 text-[10px] font-semibold text-zinc-100"
                  >
                    <Volume2 className="h-3 w-3 shrink-0 text-indigo-300" />
                    <span className="truncate">{audioBannerBadge}</span>
                  </span>
                )}
              </div>

              {/* Metadata + Actions */}
              <div className="flex min-w-0 flex-1 flex-col justify-end space-y-4">
                <div>
                  <h1 className="text-[26px] leading-tight font-bold tracking-tight text-[#fafafa] lg:text-[32px]">
                    {item.title}
                  </h1>
                  <div className="mt-2 flex flex-wrap items-center gap-2 text-[13px] text-zinc-300">
                    <span>{item.pluginName}</span>
                    {item.year && (
                      <>
                        <span className="text-zinc-500">·</span>
                        <span className="tabular-nums">{item.year}</span>
                      </>
                    )}
                    {item.durationLabel && (
                      <>
                        <span className="text-zinc-500">·</span>
                        <span className="tabular-nums">{item.durationLabel}</span>
                      </>
                    )}
                    {item.rating && (
                      <>
                        <span className="text-zinc-500">·</span>
                        <span className="inline-flex items-center gap-1 font-semibold text-amber-300 tabular-nums">
                          <Star className="h-3.5 w-3.5 fill-current" />
                          {item.rating}
                        </span>
                      </>
                    )}
                  </div>

                  {item.genres && item.genres.length > 0 && (
                    <div className="mt-3 flex flex-wrap gap-1.5">
                      {item.genres.map((genre) => (
                        <span
                          key={genre}
                          className="rounded-md border border-white/15 bg-[#18181b]/80 px-2.5 py-0.5 text-[11px] font-medium text-zinc-200"
                        >
                          {genre}
                        </span>
                      ))}
                    </div>
                  )}

                  {audioLangs.length > 0 && (
                    <div className="mt-3 flex flex-wrap items-center gap-1.5">
                      <span className="inline-flex items-center gap-1 text-[11px] font-medium text-zinc-400">
                        <Volume2 className="h-3.5 w-3.5 text-indigo-400" />
                        <span>Audio:</span>
                      </span>
                      {audioLangs.map((lang) => (
                        <span
                          key={lang}
                          className="rounded-md border border-indigo-400/35 bg-indigo-500/15 px-2 py-0.5 text-[11px] font-medium text-indigo-200"
                        >
                          {lang}
                        </span>
                      ))}
                    </div>
                  )}

                  {item.description && (
                    <p className="mt-3.5 max-w-3xl text-[14px] leading-relaxed text-zinc-300/90">
                      {item.description}
                    </p>
                  )}
                </div>

                {/* Primary CTA + External mpv / External Player + Favorite + Sub/Dub + Simkl */}
                <div className="flex flex-wrap items-center gap-2.5 pt-1">
                  <button
                    type="button"
                    disabled={isBusy || (loading && !detail)}
                    onClick={() => void handlePrimaryPlay(false)}
                    className="inline-flex h-10 items-center gap-2 rounded-lg bg-[#6366f1] px-5 text-[13px] font-semibold text-white shadow-lg transition-colors duration-150 hover:bg-[#4f46e5] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-white disabled:opacity-60"
                  >
                    {loading && !detail ? (
                      <Loader2 className="h-4 w-4 animate-spin" />
                    ) : showResumeIcon ? (
                      <RotateCcw className="h-4 w-4" />
                    ) : (
                      <Play className="h-4 w-4 fill-current" />
                    )}
                    <span>
                      {loading && !detail
                        ? "Loading..."
                        : resolvingEpKey !== null || resolvingPrimary
                          ? "Resolving..."
                          : isLaunching
                            ? "Launching..."
                            : hasEpisodes && primaryEpLabel
                              ? primaryEpLabel
                              : primaryResumeSecs
                                ? `Resume (${formatSeconds(primaryResumeSecs)})`
                                : hasEpisodes || item.category === "series"
                                  ? "Play Episode"
                                  : "Play"}
                    </span>
                  </button>

                  {isAndroidPlatform() ? (
                    <button
                      type="button"
                      disabled={isBusy || (loading && !detail)}
                      onClick={() => void handleOpenExternalAndroid()}
                      title="Open stream in VLC, mpv-android, or MX Player"
                      className="inline-flex h-10 items-center gap-1.5 rounded-lg border border-white/15 bg-[#18181b]/85 px-3.5 text-[12px] font-medium text-[#fafafa] backdrop-blur-sm transition-colors duration-150 hover:border-white/30 hover:bg-[#27272a] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 disabled:opacity-60"
                    >
                      <ExternalLink className="h-3.5 w-3.5" />
                      <span>External Player</span>
                    </button>
                  ) : (
                    <button
                      type="button"
                      disabled={isBusy || (loading && !detail)}
                      onClick={() => void handlePrimaryPlay(true)}
                      title="Open stream directly in external mpv window"
                      className="inline-flex h-10 items-center gap-1.5 rounded-lg border border-white/15 bg-[#18181b]/85 px-3.5 text-[12px] font-medium text-[#fafafa] backdrop-blur-sm transition-colors duration-150 hover:border-white/30 hover:bg-[#27272a] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 disabled:opacity-60"
                    >
                      <ExternalLink className="h-3.5 w-3.5" />
                      <span>Open in mpv</span>
                    </button>
                  )}

                  <button
                    type="button"
                    onClick={() => void handleToggleFavorite()}
                    className={`inline-flex h-10 items-center gap-1.5 rounded-lg border px-3.5 text-[12px] font-medium backdrop-blur-sm transition-colors duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 ${
                      item.isFavorite
                        ? "border-indigo-400/45 bg-indigo-500/20 text-indigo-200"
                        : "border-white/15 bg-[#18181b]/85 text-[#fafafa] hover:border-white/30 hover:bg-[#27272a]"
                    }`}
                  >
                    <Bookmark
                      className={`h-4 w-4 ${item.isFavorite ? "fill-current" : ""}`}
                    />
                    <span>{item.isFavorite ? "Favorited" : "Favorite"}</span>
                  </button>

                  <PlaylistPickerButton
                    providerId={item.pluginId}
                    mediaId={item.itemId}
                    title={item.title}
                    posterUrl={item.posterUrl ?? null}
                    mediaType={item.category}
                  />

                  <button
                    type="button"
                    onClick={() => searchAcrossSources(item.title)}
                    title="Search for this title across other providers and extensions"
                    className="inline-flex h-10 items-center gap-1.5 rounded-lg border border-white/15 bg-[#18181b]/85 px-3.5 text-[12px] font-medium text-[#fafafa] backdrop-blur-sm transition-colors duration-150 hover:border-white/30 hover:bg-[#27272a] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
                  >
                    <Search className="h-3.5 w-3.5 text-indigo-300" />
                    <span>Other Sources</span>
                  </button>

                  {(activeSource?.url ?? item.streamUrl) && (
                    <button
                      type="button"
                      onClick={() => {
                        const url = activeSource?.url ?? item.streamUrl;
                        if (!url) return;
                        void startDownload({
                          pluginId: item.pluginId,
                          pluginName: item.pluginName,
                          itemId: item.itemId,
                          title: item.title,
                          category: item.category,
                          posterUrl: item.posterUrl,
                          sourceUrl: url,
                          headers: activeSource?.headers,
                        })
                          .then(() =>
                            pushToast(
                              "success",
                              "Download started",
                              "Track progress in Library → Downloads"
                            )
                          )
                          .catch((err: unknown) =>
                            pushToast(
                              "error",
                              "Download failed",
                              err instanceof Error ? err.message : String(err)
                            )
                          );
                      }}
                      title="Download direct MP4/MKV for offline viewing"
                      className="inline-flex h-10 items-center gap-1.5 rounded-lg border border-white/15 bg-[#18181b]/85 px-3.5 text-[12px] font-medium text-[#fafafa] backdrop-blur-sm hover:border-white/30 hover:bg-[#27272a]"
                    >
                      <Download className="h-3.5 w-3.5 text-indigo-400" />
                      <span>Download</span>
                    </button>
                  )}

                  <div
                    role="group"
                    aria-label="Sub or Dub preference"
                    className="inline-flex h-10 items-center rounded-lg border border-white/15 bg-[#18181b]/85 p-1 backdrop-blur-sm"
                  >
                    {(["sub", "dub"] as AudioPreference[]).map((mode) => {
                      const active = settings.audioPreference === mode;
                      return (
                        <button
                          key={mode}
                          type="button"
                          aria-pressed={active}
                          onClick={() => {
                            setSelectedSourceIdx(0);
                            void saveSettings({ audioPreference: mode });
                          }}
                          className={`h-8 rounded-md px-2.5 text-[11px] font-semibold uppercase tracking-wide transition-colors ${
                            active
                              ? "bg-[#6366f1] text-white"
                              : "text-zinc-300 hover:text-[#fafafa]"
                          }`}
                        >
                          {mode}
                        </button>
                      );
                    })}
                  </div>

                  {simklStatus.connected ? (
                    hasExternalIds && (
                      <select
                        aria-label="Simkl list status"
                        value={detail?.simklStatus ?? ""}
                        onChange={(e) => {
                          const val = e.target.value as SimklStatus | "";
                          if (val) void handleSimklStatusChange(val);
                        }}
                        className="h-10 min-w-0 max-w-full rounded-lg border border-white/15 bg-[#18181b]/85 px-3 text-[12px] font-medium text-[#fafafa] backdrop-blur-sm focus:border-indigo-500 focus:outline-none focus:ring-2 focus:ring-indigo-500/35"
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
                      className="inline-flex h-10 items-center rounded-lg border border-white/15 bg-[#18181b]/85 px-3.5 text-[12px] font-medium text-zinc-300 backdrop-blur-sm hover:border-white/30 hover:bg-[#27272a] hover:text-[#fafafa] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
                    >
                      Connect Simkl
                    </button>
                  )}
                </div>
              </div>
            </div>
          </section>

          {loading && !detail && (
            <div className="flex items-center gap-3 rounded-xl border border-[#27272a] bg-[#18181b] px-4 py-4 text-[13px] text-[#a1a1aa]">
              <Loader2 className="h-4 w-4 shrink-0 animate-spin text-indigo-400" />
              <span>Loading episodes and stream sources...</span>
            </div>
          )}

          {/* Multi-Source Selector / Empty Source Banner */}
          {detail &&
            ((!hasEpisodes &&
              item.category !== "series" &&
              detail.sources.length === 0 &&
              !item.streamUrl) ||
              ((hasEpisodes || item.category === "series") &&
                detail.noStreamAddonsInstalled &&
                !hasKnownStream)) && (
              <div className="flex flex-col gap-3 rounded-xl border border-[#27272a] bg-[#18181b] p-4 sm:flex-row sm:items-center sm:justify-between sm:gap-4">
                <div className="min-w-0 flex-1 space-y-1">
                  <p className="text-[13px] font-medium text-[#fafafa]">
                    {(detail.skippedP2pCount ?? 0) > 0
                      ? "Only P2P/torrent streams returned"
                      : detail.noStreamAddonsInstalled
                        ? "No stream addons installed"
                        : "No playable HTTP/HLS streams available yet"}
                  </p>
                  <p className="text-[12px] leading-relaxed text-[#a1a1aa]">
                    {(detail.skippedP2pCount ?? 0) > 0
                      ? `${detail.skippedP2pCount} P2P/torrent stream(s) were skipped because WinStream requires HTTP/HLS stream addons for playback.`
                      : detail.noStreamAddonsInstalled
                        ? "Your installed Stremio addons only provide catalogs. Install an HTTP/HLS stream addon in Plugins / Repos, or configure a REST provider / JS extension, to play this title."
                        : "No playable HTTP/HLS streams were returned by your installed addons for this title. Catalogs can list upcoming, theatrical-only, or currently unavailable titles before stream links exist."}
                  </p>
                </div>
                <div className="flex shrink-0 flex-wrap items-center gap-2">
                  <button
                    type="button"
                    onClick={() => searchAcrossSources(item.title)}
                    className="inline-flex h-9 items-center gap-1.5 rounded-lg border border-[#3f3f46] bg-[#111114] px-3.5 text-[12px] font-medium text-[#fafafa] transition-colors hover:border-indigo-500/50 hover:bg-[#1f1f23] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
                  >
                    <Search className="h-3.5 w-3.5 text-indigo-300" />
                    <span>Other Sources</span>
                  </button>
                  {detail.noStreamAddonsInstalled && (
                    <button
                      type="button"
                      onClick={handleOpenPlugins}
                      className="inline-flex h-9 items-center gap-1.5 rounded-lg bg-[#6366f1] px-3.5 text-[12px] font-medium text-white transition-colors hover:bg-[#4f46e5] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-400"
                    >
                      <Puzzle className="h-3.5 w-3.5" />
                      <span>Open Plugins / Repos</span>
                    </button>
                  )}
                  {!hasEpisodes && item.category !== "series" && (
                    <button
                      type="button"
                      disabled={retryingSources}
                      onClick={() => void handleRetrySources()}
                      className="inline-flex h-9 shrink-0 items-center gap-1.5 rounded-lg border border-[#3f3f46] bg-[#111114] px-3.5 text-[12px] font-medium text-[#fafafa] transition-colors hover:border-indigo-500/50 hover:bg-[#1f1f23] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 disabled:opacity-60"
                    >
                      <RefreshCw className={`h-3.5 w-3.5 ${retryingSources ? "animate-spin" : ""}`} />
                      <span>{retryingSources ? "Checking..." : "Retry Sources"}</span>
                    </button>
                  )}
                </div>
              </div>
            )}

          {orderedSources.length > 0 && !hasEpisodes && item.category !== "series" && (
            <section className="space-y-3">
              <div className="flex flex-wrap items-center justify-between gap-2.5">
                <h2 className="text-[12px] font-semibold uppercase tracking-wider text-[#71717a]">
                  Available Sources ({visibleSources.length}
                  {sourceLangFilter !== "all" ? ` / ${orderedSources.length}` : ""})
                </h2>

                {sourceLangMeta.available.length > 0 && (
                  <div className="flex flex-wrap items-center gap-1.5">
                    <button
                      type="button"
                      onClick={() => {
                        setSourceLangFilter("all");
                        setSelectedSourceIdx(0);
                      }}
                      className={`h-7 rounded-md px-2.5 text-[11px] font-semibold transition-colors ${
                        sourceLangFilter === "all"
                          ? "bg-[#6366f1] text-white"
                          : "border border-[#27272a] bg-[#18181b] text-[#a1a1aa] hover:text-[#fafafa]"
                      }`}
                    >
                      All ({orderedSources.length})
                    </button>
                    {sourceLangMeta.available.map(({ lang, count }) => {
                      const active = sourceLangFilter === lang;
                      return (
                        <button
                          key={lang}
                          type="button"
                          onClick={() => {
                            setSourceLangFilter(lang);
                            setSelectedSourceIdx(0);
                          }}
                          className={`h-7 rounded-md px-2.5 text-[11px] font-semibold transition-colors ${
                            active
                              ? "bg-[#6366f1] text-white"
                              : "border border-[#27272a] bg-[#18181b] text-[#a1a1aa] hover:text-[#fafafa]"
                          }`}
                        >
                          {lang} ({count})
                        </button>
                      );
                    })}
                  </div>
                )}
              </div>

              <div className="grid grid-cols-1 gap-2.5 lg:grid-cols-2">
                {visibleSources.map((src, idx) => {
                  const active = idx === selectedSourceIdx;
                  const subDubTag = classifyStreamSubDub(src);
                  const srcLangs = extractAudioLanguagesFromSourceLabel(src.label);
                  return (
                    <button
                      key={`${src.url}-${idx}`}
                      type="button"
                      title={src.label}
                      onClick={() => setSelectedSourceIdx(idx)}
                      className={`flex w-full items-start justify-between gap-3 rounded-xl border px-3.5 py-3 text-left text-[13px] transition-colors duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 ${
                        active
                          ? "border-indigo-500/45 bg-indigo-500/10 text-[#fafafa]"
                          : "border-[#27272a] bg-[#18181b] text-[#a1a1aa] hover:bg-[#1f1f23] hover:text-[#fafafa]"
                      }`}
                    >
                      <div className="min-w-0 flex-1 space-y-1.5">
                        <p className="line-clamp-2 text-[12.5px] leading-snug font-medium">
                          {src.label}
                        </p>
                        {srcLangs.length > 0 && (
                          <div className="flex flex-wrap items-center gap-1">
                            {srcLangs.map((lang) => (
                              <span
                                key={lang}
                                className="inline-flex items-center gap-1 rounded border border-indigo-500/30 bg-indigo-500/10 px-1.5 py-0.5 text-[10px] font-semibold text-indigo-200"
                              >
                                <Volume2 className="h-2.5 w-2.5 shrink-0" />
                                {lang}
                              </span>
                            ))}
                          </div>
                        )}
                      </div>
                      <span className="flex shrink-0 items-center gap-1.5 pt-0.5 text-[11px] font-semibold">
                        {subDubTag !== "unknown" && (
                          <span
                            className={`rounded border px-1.5 py-0.5 text-[10px] font-semibold uppercase ${
                              subDubTag === "dub"
                                ? "border-emerald-500/35 bg-emerald-500/10 text-emerald-300"
                                : subDubTag === "dual"
                                  ? "border-indigo-500/35 bg-indigo-500/15 text-indigo-300"
                                  : "border-[#3f3f46] bg-[#111114] text-[#a1a1aa]"
                            }`}
                          >
                            {subDubTag}
                          </span>
                        )}
                        {src.subtitles && src.subtitles.length > 0 && (
                          <span className="inline-flex items-center gap-1 rounded border border-[#27272a] bg-[#111114] px-1.5 py-0.5 text-[#a1a1aa]">
                            <Subtitles className="h-3 w-3" />
                            {src.subtitles.length}
                          </span>
                        )}
                        <span className="rounded border border-[#3f3f46] bg-[#111114] px-1.5 py-0.5 text-[#fafafa]">
                          {src.quality}
                        </span>
                      </span>
                    </button>
                  );
                })}
              </div>
            </section>
          )}

          {/* Series Seasons & Episodes */}
          {mergedSeasons.length > 0 && (
            <section className="space-y-4">
              <div className="flex flex-wrap items-center justify-between gap-3">
                <div className="flex flex-wrap items-center gap-2.5">
                  <h2 className="text-[12px] font-semibold uppercase tracking-wider text-[#71717a]">
                    Episodes
                  </h2>
                  {watchedCount > 0 && (
                    <span className="rounded-md border border-emerald-500/30 bg-emerald-500/10 px-2 py-0.5 text-[11px] font-semibold text-emerald-300 tabular-nums">
                      {watchedCount} / {allMergedEpisodes.length} watched
                    </span>
                  )}
                </div>

                <div className="flex flex-wrap items-center gap-2">
                  {seasonEpisodes.length > 20 && (
                    <div className="relative flex items-center">
                      <Search className="pointer-events-none absolute left-2.5 h-3.5 w-3.5 text-[#71717a]" />
                      <input
                        type="text"
                        value={episodeFilter}
                        onChange={(e) => setEpisodeFilter(e.target.value)}
                        placeholder="Filter episode # or title..."
                        aria-label="Filter episodes"
                        className="h-8 w-52 rounded-lg border border-[#27272a] bg-[#18181b] pr-7 pl-8 text-[12px] text-[#fafafa] placeholder-[#71717a] focus:border-indigo-500 focus:outline-none"
                      />
                      {episodeFilter && (
                        <button
                          type="button"
                          onClick={() => setEpisodeFilter("")}
                          aria-label="Clear episode filter"
                          className="absolute right-2 flex h-4 w-4 items-center justify-center rounded text-[#71717a] hover:text-white"
                        >
                          <X className="h-3 w-3" />
                        </button>
                      )}
                    </div>
                  )}

                  <div className="flex flex-wrap gap-1.5">
                    {mergedSeasons.map((season, idx) => (
                      <button
                        key={season.seasonNumber}
                        type="button"
                        onClick={() => {
                          setSelectedSeasonIdx(idx);
                          setEpisodeFilter("");
                        }}
                        className={`h-8 rounded-lg px-3 text-[12px] font-medium transition-colors ${
                          idx === selectedSeasonIdx
                            ? "bg-[#6366f1] text-white"
                            : "border border-[#27272a] bg-[#18181b] text-[#a1a1aa] hover:text-[#fafafa]"
                        }`}
                      >
                        {season.title ?? `Season ${season.seasonNumber}`}
                      </button>
                    ))}
                  </div>
                </div>
              </div>

              {visibleEpisodes.length === 0 ? (
                <div className="rounded-xl border border-[#27272a] bg-[#18181b] p-6 text-center text-[13px] text-[#71717a]">
                  No matching episodes
                </div>
              ) : (
                <div className="grid grid-cols-1 gap-2.5 xl:grid-cols-2">
                  {visibleEpisodes.map((ep) => {
                    const pct =
                      ep.durationSecs > 0
                        ? formatProgressPct(ep.positionSecs, ep.durationSecs)
                        : 0;
                    const inProgress = !ep.completed && (pct > 0 || ep.positionSecs >= 10);
                    const isNextUp = primaryEpisode?.episodeKey === ep.episodeKey;
                    const isTargeted = targetedEpisodeKey === ep.episodeKey;
                    return (
                      <div
                        key={ep.episodeKey}
                        data-episode-key={ep.episodeKey}
                        className={`flex items-center justify-between gap-3 rounded-xl border p-3.5 ${
                          isTargeted
                            ? "border-indigo-500/60 bg-indigo-500/[0.08] ring-1 ring-indigo-400/70"
                            : isNextUp
                              ? "border-indigo-500/40 bg-indigo-500/[0.06]"
                              : "border-[#27272a] bg-[#18181b]"
                        }`}
                      >
                        <div className="min-w-0 flex-1">
                          <div className="flex items-center gap-2">
                            <span className="font-mono text-[11px] font-semibold text-[#71717a] tabular-nums">
                              {ep.episodeKey}
                            </span>
                            <span
                              className={`truncate text-[13px] font-medium ${
                                ep.completed ? "text-[#a1a1aa]" : "text-[#fafafa]"
                              }`}
                            >
                              {ep.title}
                            </span>
                            {ep.completed && (
                              <span className="inline-flex shrink-0 items-center gap-1 rounded border border-emerald-500/30 bg-emerald-500/10 px-1.5 py-0.5 text-[10px] font-semibold text-emerald-300">
                                <Check className="h-3 w-3" />
                                Watched
                              </span>
                            )}
                          </div>
                          {inProgress && (
                            <p className="mt-1 font-mono text-[11px] text-[#a1a1aa] tabular-nums">
                              {formatSeconds(ep.positionSecs)}
                              {ep.durationSecs > 0
                                ? ` / ${formatSeconds(ep.durationSecs)} · ${pct}%`
                                : ""}
                            </p>
                          )}
                          {(ep.completed || pct > 0) && (
                            <div className="mt-2 h-1 w-full overflow-hidden rounded-full bg-[#27272a]">
                              <div
                                className={`h-full ${ep.completed ? "bg-emerald-500" : "bg-[#6366f1]"}`}
                                style={{ width: `${ep.completed ? 100 : pct}%` }}
                              />
                            </div>
                          )}
                        </div>
                        <button
                          type="button"
                          disabled={isBusy}
                          onClick={() => void handlePlayEpisode(ep)}
                          className="inline-flex h-8 shrink-0 items-center gap-1 rounded-lg bg-[#6366f1] px-3 text-[12px] font-medium text-white hover:bg-[#4f46e5] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 disabled:opacity-60"
                        >
                          <Play className="h-3 w-3 fill-current" />
                          <span>
                            {resolvingEpKey === ep.episodeKey
                              ? "Resolving..."
                              : !ep.completed && ep.positionSecs >= 10
                                ? "Resume"
                                : ep.completed
                                  ? "Rewatch"
                                  : "Play"}
                          </span>
                        </button>
                      </div>
                    );
                  })}
                </div>
              )}
            </section>
          )}
        </div>
      )}
    </div>
  );
}
