import { getCurrentWindow } from "@tauri-apps/api/window";
import type Hls from "hls.js";
import type { ErrorData, Level } from "hls.js";
import {
  ArrowLeft,
  Check,
  ExternalLink,
  Gauge,
  Languages,
  ListVideo,
  Loader2,
  Maximize,
  Minimize,
  Pause,
  Pin,
  Play,
  RotateCcw,
  RotateCw,
  SkipForward,
  SlidersHorizontal,
  Subtitles,
  Upload,
  Volume2,
  VolumeX,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  findNextEpisode,
  formatEpisodeBadge,
  resolveEpisodeStreamSources,
} from "../lib/episodeStreams";
import { fetchSkipTimes, type SkipInterval } from "../lib/features";
import { formatSeconds } from "../lib/format";
import { sortSourcesByAudioPreference } from "../lib/languages";
import { useMediaSession } from "../lib/mediaSession";
import {
  isAndroidPlatform,
  isIosPlatform,
  isMacPlatform,
  isMobilePlatform,
} from "../lib/platform";
import {
  MAX_AUTO_FAILOVER_ATTEMPTS,
  extractSourceHost,
  formatShortSourceLabel,
  getMediaItemFailoverScopeKey,
  pickNextFallbackSource,
} from "../lib/sourceFailover";
import { convertSrtToVtt } from "../lib/subtitles";
import {
  DEFAULT_SUBTITLE_STYLE,
  SUBTITLE_BG_OPTIONS,
  SUBTITLE_COLOR_OPTIONS,
  SUBTITLE_EDGE_OPTIONS,
  SUBTITLE_POSITION_OPTIONS,
  SUBTITLE_SIZE_OPTIONS,
  buildWebCueCss,
  getVttCueLinePct,
  loadSubtitleStyle,
  saveSubtitleStyle,
  type SubtitleStylePrefs,
} from "../lib/subtitleStyle";
import {
  createStreamProxy,
  parseIpcError,
  recordPlaybackStart,
  reportPlaybackProgress,
  resolveMediaStreams,
} from "../lib/tauri";
import { useAppStore } from "../store/useAppStore";
import type { EpisodeDetail, PlayRequest, StreamSource } from "../types/media";
import { PlayerEpisodesMenu } from "./PlayerEpisodesMenu";

type ActiveMenu = "quality" | "audio" | "subtitles" | "speed" | "episodes" | null;

interface ResolvedTrack {
  id: string;
  label: string;
  lang?: string;
  url: string;
}

const SPEED_OPTIONS = [0.5, 0.75, 1, 1.25, 1.5, 2];

export function VideoPlayerOverlay() {
  const {
    activePlayback,
    settings,
    openBuiltInPlayer,
    closeBuiltInPlayer,
    handoffToExternalMpv,
  } = useAppStore();

  const videoRef = useRef<HTMLVideoElement | null>(null);
  const hlsRef = useRef<Hls | null>(null);
  const hideTimerRef = useRef<number | null>(null);
  const osdTimerRef = useRef<number | null>(null);
  const scrubBarRef = useRef<HTMLDivElement | null>(null);
  const lastReportRef = useRef<number>(0);
  const lastTapRef = useRef<{ time: number; side: "left" | "right" }>({
    time: 0,
    side: "left",
  });

  const [resolvedSource, setResolvedSource] = useState<{
    url: string;
    viaProxy: boolean;
  } | null>(null);
  const [useProxyFallback, setUseProxyFallback] = useState(false);
  const [engineOverride, setEngineOverride] = useState<"auto" | "native" | "hls">("auto");
  const [retryNonce, setRetryNonce] = useState(0);
  const [resolvedSubs, setResolvedSubs] = useState<ResolvedTrack[]>([]);
  const [activeExtSubIdx, setActiveExtSubIdx] = useState<number>(-1);
  const [hlsSubTracks, setHlsSubTracks] = useState<{ id: number; name: string }[]>([]);
  const [activeHlsSubIdx, setActiveHlsSubIdx] = useState<number>(-1);
  const [hlsAudioTracks, setHlsAudioTracks] = useState<{ id: number; name: string }[]>([]);
  const [activeHlsAudioIdx, setActiveHlsAudioIdx] = useState<number>(-1);

  const [hlsLevels, setHlsLevels] = useState<{ index: number; label: string; height: number }[]>([]);
  const [selectedHlsLevel, setSelectedHlsLevel] = useState<number>(-1); // -1 = Auto
  const [activeAbrHeight, setActiveAbrHeight] = useState<number | null>(null);

  const [playing, setPlaying] = useState(false);
  const [buffering, setBuffering] = useState(true);
  const [upNextCountdown, setUpNextCountdown] = useState<number | null>(null);
  const [currentTime, setCurrentTime] = useState(0);
  const [duration, setDuration] = useState(0);
  const [bufferedEnd, setBufferedEnd] = useState(0);
  const [volume, setVolume] = useState(1);
  const [muted, setMuted] = useState(false);
  const [playbackRate, setPlaybackRate] = useState(1);
  const [isFullscreen, setIsFullscreen] = useState(false);
  const [hudVisible, setHudVisible] = useState(true);
  const [activeMenu, setActiveMenu] = useState<ActiveMenu>(null);
  const [osdText, setOsdText] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [hoverTime, setHoverTime] = useState<{ pct: number; secs: number } | null>(null);
  const [isScrubbing, setIsScrubbing] = useState(false);
  const [loadingEpisodeKey, setLoadingEpisodeKey] = useState<string | null>(null);
  const [isPinned, setIsPinned] = useState(false);
  const [subDelaySecs, setSubDelaySecs] = useState(0);
  const [subStyle, setSubStyle] = useState<SubtitleStylePrefs>(() => loadSubtitleStyle());
  const updateSubStyle = useCallback((patch: Partial<SubtitleStylePrefs>) => {
    setSubStyle((prev) => {
      const next = { ...prev, ...patch };
      saveSubtitleStyle(next);
      return next;
    });
  }, []);
  const [aniskipIntervals, setAniskipIntervals] = useState<SkipInterval[]>([]);
  const subFileInputRef = useRef<HTMLInputElement | null>(null);
  const appliedSubDelayRef = useRef(0);
  const autoSkippedRef = useRef<Set<string>>(new Set());
  const localBlobUrlsRef = useRef<string[]>([]);
  const [liveEpProgress, setLiveEpProgress] = useState<
    Record<string, { positionSecs: number; durationSecs: number; completed: boolean }>
  >({});
  const [failedSourceUrls, setFailedSourceUrls] = useState<Set<string>>(() => new Set());
  const [searchingMoreSources, setSearchingMoreSources] = useState(false);
  const hasStartedPlaybackRef = useRef(false);
  const triedSourceUrlsRef = useRef<Set<string>>(new Set());
  const autoFailoverCountRef = useRef(0);
  const failoverHandledUrlRef = useRef<string | null>(null);
  const skipAutoFailoverNextRef = useRef(false);
  const autoSearchedMoreRef = useRef(false);
  const findMoreSourcesRef = useRef<(isAuto?: boolean) => Promise<void>>(async () => {});

  const request = activePlayback?.request ?? null;
  const sources = useMemo(() => activePlayback?.sources ?? [], [activePlayback?.sources]);
  const episodes = useMemo(
    () => activePlayback?.episodes ?? [],
    [activePlayback?.episodes]
  );
  const requestRef = useRef(request);
  requestRef.current = request;
  const durationRef = useRef(duration);
  durationRef.current = duration;

  // Overlay live per-episode progress so menus reflect >= threshold completion immediately
  const mergedEpisodes = useMemo<EpisodeDetail[]>(
    () =>
      episodes.map((ep) => {
        const live = liveEpProgress[ep.episodeKey];
        return live
          ? {
              ...ep,
              positionSecs: live.positionSecs,
              durationSecs: live.durationSecs > 0 ? live.durationSecs : ep.durationSecs,
              completed: ep.completed || live.completed,
            }
          : ep;
      }),
    [episodes, liveEpProgress]
  );

  useEffect(() => {
    setLiveEpProgress({});
    setUpNextCountdown(null);
  }, [request?.pluginId, request?.itemId, request?.episodeKey]);

  const nextEpisode = useMemo<EpisodeDetail | null>(
    () => findNextEpisode(episodes, request?.episodeKey),
    [episodes, request?.episodeKey]
  );

  const showOsd = useCallback((text: string) => {
    setOsdText(text);
    if (osdTimerRef.current) window.clearTimeout(osdTimerRef.current);
    osdTimerRef.current = window.setTimeout(() => {
      setOsdText(null);
    }, 900);
  }, []);

  const bumpHud = useCallback(() => {
    setHudVisible(true);
    if (hideTimerRef.current) window.clearTimeout(hideTimerRef.current);
    if (playing && !activeMenu && !isScrubbing && !errorMsg) {
      hideTimerRef.current = window.setTimeout(() => {
        setHudVisible(false);
      }, 2600);
    }
  }, [activeMenu, errorMsg, isScrubbing, playing]);

  useEffect(() => {
    bumpHud();
    return () => {
      if (hideTimerRef.current) window.clearTimeout(hideTimerRef.current);
    };
  }, [bumpHud]);

  // Flush final state & cleanup fullscreen when closing
  const flushProgress = useCallback(
    async (opts: { paused?: boolean; ended?: boolean; forcePos?: number }) => {
      if (!request) return;
      const vid = videoRef.current;
      const pos = opts.forcePos ?? vid?.currentTime ?? currentTime;
      const dur = vid && Number.isFinite(vid.duration) ? vid.duration : duration;
      const epKey = request.episodeKey;
      if (epKey) {
        const reachedThreshold =
          Boolean(opts.ended) || (dur > 0 && (pos / dur) * 100 >= settings.scrobbleThreshold);
        setLiveEpProgress((prev) => ({
          ...prev,
          [epKey]: {
            positionSecs: Math.max(0, pos),
            durationSecs: Math.max(0, dur),
            completed: Boolean(prev[epKey]?.completed) || reachedThreshold,
          },
        }));
      }
      try {
        await reportPlaybackProgress({
          pluginId: request.pluginId,
          itemId: request.itemId,
          episodeKey: request.episodeKey,
          title: request.title,
          category: request.category,
          seasonNumber: request.seasonNumber,
          episodeNumber: request.episodeNumber,
          positionSecs: Math.max(0, pos),
          durationSecs: Math.max(0, dur),
          paused: opts.paused,
          ended: Boolean(opts.ended),
          externalIds: request.externalIds,
        });
      } catch {
        // Non-blocking progress flush
      }
    },
    [currentTime, duration, request, settings.scrobbleThreshold]
  );

  const handleClose = useCallback(() => {
    const vid = videoRef.current;
    const pos = vid?.currentTime ?? currentTime;
    const dur = vid && Number.isFinite(vid.duration) ? vid.duration : duration;
    const isFinished = dur > 0 && (pos / dur) * 100 >= settings.scrobbleThreshold;
    void flushProgress({ paused: true, ended: isFinished, forcePos: pos });
    setIsFullscreen(false);
    closeBuiltInPlayer();
    void (async () => {
      try {
        const win = getCurrentWindow();
        if (await win.isFullscreen()) {
          await win.setFullscreen(false);
        }
      } catch {
        // Ignore outside Tauri container
      }
    })();
  }, [closeBuiltInPlayer, currentTime, duration, flushProgress, settings.scrobbleThreshold]);

  const handleHandoffMpv = useCallback(async () => {
    const pos = videoRef.current?.currentTime ?? currentTime;
    await flushProgress({ paused: true, forcePos: pos });
    try {
      const win = getCurrentWindow();
      if (await win.isFullscreen()) {
        await win.setFullscreen(false);
      }
    } catch {
      // Ignore
    }
    setIsFullscreen(false);
    await handoffToExternalMpv(pos);
  }, [currentTime, flushProgress, handoffToExternalMpv]);

  const toggleFullscreen = useCallback(async () => {
    try {
      const win = getCurrentWindow();
      const next = !(await win.isFullscreen());
      await win.setFullscreen(next);
      setIsFullscreen(next);
      showOsd(next ? "Fullscreen" : "Windowed");
    } catch {
      // Fallback for non-Tauri preview
      if (!document.fullscreenElement) {
        await document.documentElement.requestFullscreen?.();
        setIsFullscreen(true);
      } else {
        await document.exitFullscreen?.();
        setIsFullscreen(false);
      }
    }
  }, [showOsd]);

  // Reset proxy fallback & menus when stream changes
  useEffect(() => {
    hasStartedPlaybackRef.current = false;
    setResolvedSource(null);
    setUseProxyFallback(false);
    setEngineOverride("auto");
    setRetryNonce(0);
    setErrorMsg(null);
    setBuffering(true);
    setActiveMenu(null);
    setHlsLevels([]);
    setSelectedHlsLevel(-1);
    setActiveAbrHeight(null);
    setHlsSubTracks([]);
    setActiveHlsSubIdx(-1);
    setHlsAudioTracks([]);
    setActiveHlsAudioIdx(-1);
    setActiveExtSubIdx(-1);
    setCurrentTime(requestRef.current?.resumeSecs ?? 0);
    setDuration(0);
    setBufferedEnd(0);
  }, [request?.streamUrl, request?.episodeKey]);

  const failoverScopeKey = request ? getMediaItemFailoverScopeKey(request) : "";

  useEffect(() => {
    triedSourceUrlsRef.current = new Set();
    autoFailoverCountRef.current = 0;
    failoverHandledUrlRef.current = null;
    skipAutoFailoverNextRef.current = false;
    autoSearchedMoreRef.current = false;
    setFailedSourceUrls(new Set());
  }, [failoverScopeKey]);

  useEffect(() => {
    if (!request || !errorMsg) return;
    if (failoverHandledUrlRef.current === request.streamUrl) return;
    failoverHandledUrlRef.current = request.streamUrl;

    const failedUrl = request.streamUrl;
    triedSourceUrlsRef.current.add(failedUrl);
    setFailedSourceUrls((prev) => {
      if (prev.has(failedUrl)) return prev;
      const next = new Set(prev);
      next.add(failedUrl);
      return next;
    });

    if (skipAutoFailoverNextRef.current) {
      skipAutoFailoverNextRef.current = false;
      return;
    }

    if (
      !hasStartedPlaybackRef.current &&
      autoFailoverCountRef.current < MAX_AUTO_FAILOVER_ATTEMPTS &&
      sources.length > 1
    ) {
      const nextSrc = pickNextFallbackSource(
        sources,
        failedUrl,
        triedSourceUrlsRef.current
      );
      if (nextSrc) {
        autoFailoverCountRef.current += 1;
        triedSourceUrlsRef.current.add(nextSrc.url);
        showOsd(`Source failed — trying ${formatShortSourceLabel(nextSrc)}...`);
        openBuiltInPlayer({
          request: {
            ...request,
            streamUrl: nextSrc.url,
            streamType: nextSrc.streamType,
            quality: nextSrc.quality,
            headers: nextSrc.headers,
            subtitles: nextSrc.subtitles,
            resumeSecs: request.resumeSecs,
          },
          sources,
          episodes,
          stremioType: activePlayback?.stremioType,
        });
        return;
      }
    }

    if (!hasStartedPlaybackRef.current && !autoSearchedMoreRef.current && !searchingMoreSources) {
      autoSearchedMoreRef.current = true;
      void findMoreSourcesRef.current(true);
    }
  }, [
    activePlayback?.stremioType,
    episodes,
    errorMsg,
    openBuiltInPlayer,
    request,
    searchingMoreSources,
    showOsd,
    sources,
  ]);

  const nextUntriedSource = useMemo<StreamSource | null>(() => {
    if (!request || sources.length <= 1) return null;
    return pickNextFallbackSource(sources, request.streamUrl, failedSourceUrls);
  }, [failedSourceUrls, request, sources]);

  const handleFindMoreSources = useCallback(
    async (isAuto = false) => {
      if (!request || searchingMoreSources) return;
      setSearchingMoreSources(true);
      setErrorMsg(null);
      setBuffering(true);
      showOsd(
        isAuto
          ? "All initial sources failed — searching more plugins..."
          : "Searching other plugins for working streams..."
      );
      try {
        const hostSet = new Set<string>();
        const failedLabels = new Set<string>();
        const allFailedUrls = new Set(triedSourceUrlsRef.current);
        for (const u of failedSourceUrls) allFailedUrls.add(u);
        allFailedUrls.add(request.streamUrl);
        for (const u of allFailedUrls) {
          const host = extractSourceHost(u);
          if (host) hostSet.add(host);
        }
        for (const src of sources) {
          if (allFailedUrls.has(src.url)) {
            failedLabels.add(src.label);
          }
        }
        const currentEpVideoId = request.episodeKey
          ? episodes.find((e) => e.episodeKey === request.episodeKey)?.stremioVideoId
          : undefined;
        const resolved = await resolveMediaStreams(
          request.pluginId,
          request.itemId,
          request.category,
          currentEpVideoId,
          activePlayback?.stremioType,
          {
            forceRefresh: true,
            excludeHosts: Array.from(hostSet),
            failedSourceLabels: Array.from(failedLabels),
          }
        );
        const sorted = sortSourcesByAudioPreference(
          resolved.sources,
          settings.audioPreference,
          settings.preferredAudioLang
        );
        const fresh = sorted.filter(
          (s) => !allFailedUrls.has(s.url) && s.url !== request.streamUrl
        );
        const firstFresh = fresh[0];
        if (!firstFresh) {
          setBuffering(false);
          setErrorMsg("No other working sources found right now. Try Retry Stream or another title.");
          if (!isAuto) {
            showOsd("No other working sources found right now");
          }
          return;
        }
        autoFailoverCountRef.current = 0;
        skipAutoFailoverNextRef.current = false;
        failoverHandledUrlRef.current = null;
        openBuiltInPlayer({
          request: {
            ...request,
            streamUrl: firstFresh.url,
            streamType: firstFresh.streamType,
            quality: firstFresh.quality,
            headers: firstFresh.headers,
            subtitles: firstFresh.subtitles,
            resumeSecs: currentTime >= 10 ? currentTime : request.resumeSecs,
          },
          sources: fresh,
          episodes,
          stremioType: activePlayback?.stremioType,
        });
      } catch (err) {
        setBuffering(false);
        setErrorMsg(parseIpcError(err).message);
      } finally {
        setSearchingMoreSources(false);
      }
    },
    [
      activePlayback?.stremioType,
      currentTime,
      episodes,
      failedSourceUrls,
      openBuiltInPlayer,
      request,
      searchingMoreSources,
      settings.audioPreference,
      settings.preferredAudioLang,
      showOsd,
      sources,
    ]
  );

  useEffect(() => {
    findMoreSourcesRef.current = handleFindMoreSources;
  }, [handleFindMoreSources]);

  // Record launch in watch history + Simkl scrobble start
  useEffect(() => {
    const req = requestRef.current;
    if (!req) return;
    void recordPlaybackStart(req).catch(() => {});
  }, [request?.pluginId, request?.itemId, request?.episodeKey, request?.streamUrl]);

  // Resolve playback URL (direct first unless custom HTTP headers require proxy)
  useEffect(() => {
    if (!request) {
      setResolvedSource(null);
      return;
    }

    let cancelled = false;
    const needsHeadersProxy = Boolean(
      request.headers && Object.keys(request.headers).length > 0
    );

    if (!needsHeadersProxy && !useProxyFallback) {
      setResolvedSource({ url: request.streamUrl, viaProxy: false });
      return;
    }

    // Clear stale direct/previous URL immediately so hls.js waits for the proxy session
    setResolvedSource(null);
    setBuffering(true);

    (async () => {
      try {
        const proxied = await createStreamProxy(request.streamUrl, request.headers, false);
        if (!cancelled) {
          setResolvedSource({ url: proxied, viaProxy: true });
        }
      } catch (err) {
        if (!cancelled) {
          setErrorMsg(parseIpcError(err).message);
          setBuffering(false);
        }
      }
    })();

    return () => {
      cancelled = true;
    };
  }, [request, useProxyFallback, retryNonce]);

  // Resolve external subtitle tracks through local CORS/SRT-to-VTT proxy
  useEffect(() => {
    if (!request?.subtitles || request.subtitles.length === 0) {
      setResolvedSubs([]);
      return;
    }
    let cancelled = false;
    (async () => {
      const tracks: ResolvedTrack[] = [];
      for (let i = 0; i < (request.subtitles?.length ?? 0); i++) {
        const sub = request.subtitles?.[i];
        if (!sub) continue;
        try {
          const isSrt = sub.url.toLowerCase().includes(".srt");
          const proxied = await createStreamProxy(sub.url, request.headers, isSrt);
          tracks.push({
            id: `ext-${i}`,
            label: sub.label,
            lang: sub.lang,
            url: proxied,
          });
        } catch {
          // Skip invalid subtitle track cleanly
        }
      }
      if (!cancelled) {
        setResolvedSubs(tracks);
        if (tracks.length > 0) setActiveExtSubIdx(0);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [request?.subtitles, request?.headers]);

  // Mount hls.js or native <video> source cleanly and destroy on unmount
  useEffect(() => {
    const video = videoRef.current;
    if (!video || !request || !resolvedSource) return;

    setErrorMsg(null);
    setBuffering(true);

    const isHls =
      engineOverride === "hls"
        ? true
        : engineOverride === "native"
          ? false
          : request.streamType === "hls" || /\.m3u8?($|\?)/i.test(request.streamUrl);

    if (hlsRef.current) {
      hlsRef.current.destroy();
      hlsRef.current = null;
    }

    const startPos = request.resumeSecs && request.resumeSecs >= 10 ? request.resumeSecs : -1;
    let cancelled = false;

    const mountNative = () => {
      if (cancelled) return;
      video.src = resolvedSource.url;
      if (startPos > 0) {
        const onMeta = () => {
          if (Number.isFinite(video.duration) && startPos < video.duration) {
            video.currentTime = startPos;
          }
          video.removeEventListener("loadedmetadata", onMeta);
        };
        video.addEventListener("loadedmetadata", onMeta);
      }
      void video.play().catch(() => {
        setBuffering(false);
      });
    };

    if (isHls) {
      void (async () => {
        try {
          const { default: HlsCtor } = await import("hls.js/light");
          if (cancelled) return;
          if (!HlsCtor.isSupported()) {
            mountNative();
            return;
          }
          const hls = new HlsCtor({
            enableWorker: true,
            lowLatencyMode: request.category === "live",
            startPosition: startPos,
            backBufferLength: 30,
            maxBufferLength: 30,
          });
          hlsRef.current = hls;

          hls.on(HlsCtor.Events.MANIFEST_PARSED, (_evt, data) => {
            const uniqueHeights = new Map<
              number,
              { index: number; label: string; height: number }
            >();
            data.levels.forEach((lvl: Level, idx: number) => {
              const h = lvl.height || Math.round((lvl.bitrate || 0) / 1000);
              const label = lvl.height
                ? `${lvl.height}p`
                : `${Math.round(lvl.bitrate / 1000)} kbps`;
              uniqueHeights.set(h, { index: idx, label, height: lvl.height || 0 });
            });
            const sorted = Array.from(uniqueHeights.values()).sort(
              (a, b) => b.height - a.height
            );
            setHlsLevels(sorted);
            setHlsSubTracks(
              hls.subtitleTracks.map((t, idx) => ({
                id: idx,
                name: t.name || t.lang || `Subtitle ${idx + 1}`,
              }))
            );
            setHlsAudioTracks(
              hls.audioTracks.map((t, idx) => ({
                id: idx,
                name: t.name || t.lang || `Audio ${idx + 1}`,
              }))
            );
            setActiveHlsAudioIdx(hls.audioTrack);
            void video.play().catch(() => {
              setBuffering(false);
            });
          });

          hls.on(HlsCtor.Events.LEVEL_SWITCHED, (_evt, data) => {
            const lvl = hls.levels[data.level];
            if (lvl?.height) {
              setActiveAbrHeight(lvl.height);
            }
          });

          hls.on(HlsCtor.Events.SUBTITLE_TRACKS_UPDATED, (_evt, data) => {
            setHlsSubTracks(
              data.subtitleTracks.map((t, idx) => ({
                id: idx,
                name: t.name || t.lang || `Subtitle ${idx + 1}`,
              }))
            );
          });

          hls.on(HlsCtor.Events.AUDIO_TRACKS_UPDATED, (_evt, data) => {
            setHlsAudioTracks(
              data.audioTracks.map((t, idx) => ({
                id: idx,
                name: t.name || t.lang || `Audio ${idx + 1}`,
              }))
            );
            setActiveHlsAudioIdx(hls.audioTrack);
          });

          hls.on(HlsCtor.Events.AUDIO_TRACK_SWITCHED, (_evt, data) => {
            setActiveHlsAudioIdx(data.id);
          });

          hls.on(HlsCtor.Events.ERROR, (_evt, data: ErrorData) => {
            if (!data.fatal) return;
            const looksLikeExtensionlessNonM3u8 =
              !/\.m3u8?($|\?)/i.test(request.streamUrl) &&
              (data.details === HlsCtor.ErrorDetails.MANIFEST_PARSING_ERROR ||
                data.details === HlsCtor.ErrorDetails.MANIFEST_INCOMPATIBLE_CODECS_ERROR);
            if (looksLikeExtensionlessNonM3u8 && engineOverride === "auto") {
              setEngineOverride("native");
              return;
            }
            if (data.type === HlsCtor.ErrorTypes.MEDIA_ERROR) {
              hls.recoverMediaError();
              return;
            }
            if (data.type === HlsCtor.ErrorTypes.NETWORK_ERROR && !resolvedSource.viaProxy) {
              setUseProxyFallback(true);
              return;
            }
            setBuffering(false);
            const statusHint = data.response?.code ? `, HTTP ${data.response.code}` : "";
            const modeHint = resolvedSource.viaProxy ? " via local proxy" : "";
            const rawDiag =
              resolvedSource.viaProxy && data.networkDetails instanceof XMLHttpRequest
                ? data.networkDetails.responseText.replace(/\s+/g, " ").trim()
                : "";
            const diagHint =
              rawDiag && !rawDiag.startsWith("<") ? ` — ${rawDiag.slice(0, 180)}.` : ".";
            const retryHint = isMobilePlatform()
              ? "Try another source or Retry Stream."
              : "Try Open in mpv for native codec support.";
            setErrorMsg(
              `Stream error (${data.details}${statusHint}${modeHint})${diagHint} ${retryHint}`
            );
          });

          hls.loadSource(resolvedSource.url);
          hls.attachMedia(video);
        } catch {
          if (!cancelled) mountNative();
        }
      })();
    } else {
      mountNative();
    }

    return () => {
      cancelled = true;
      if (hlsRef.current) {
        hlsRef.current.destroy();
        hlsRef.current = null;
      }
      video.pause();
      video.removeAttribute("src");
      video.load();
    };
  }, [engineOverride, request, resolvedSource, retryNonce]);

  // Sync HTML5 textTrack visibility cleanly when external subtitle selection changes
  useEffect(() => {
    const video = videoRef.current;
    if (!video) return;
    const tracks = video.textTracks;
    for (let i = 0; i < tracks.length; i++) {
      const track = tracks[i];
      if (!track) continue;
      if (activeHlsSubIdx === -1 && i === activeExtSubIdx) {
        track.mode = "showing";
      } else {
        track.mode = "disabled";
      }
    }
  }, [activeExtSubIdx, activeHlsSubIdx, resolvedSubs]);

  // Cleanup any created local subtitle blob URLs on unmount
  useEffect(() => {
    return () => {
      for (const u of localBlobUrlsRef.current) {
        URL.revokeObjectURL(u);
      }
      localBlobUrlsRef.current = [];
    };
  }, []);

  // Reset subtitle timing offset on stream change
  useEffect(() => {
    setSubDelaySecs(0);
    appliedSubDelayRef.current = 0;
    autoSkippedRef.current.clear();
  }, [request?.streamUrl, request?.episodeKey]);

  // Apply live cue time shift when user adjusts subtitle delay
  useEffect(() => {
    const delta = subDelaySecs - appliedSubDelayRef.current;
    if (Math.abs(delta) < 0.001) return;
    const video = videoRef.current;
    if (!video) return;
    for (let i = 0; i < video.textTracks.length; i++) {
      const cues = video.textTracks[i]?.cues;
      if (!cues) continue;
      for (let j = 0; j < cues.length; j++) {
        const cue = cues[j];
        if (cue) {
          cue.startTime = Math.max(0, cue.startTime + delta);
          cue.endTime = Math.max(0, cue.endTime + delta);
        }
      }
    }
    appliedSubDelayRef.current = subDelaySecs;
  }, [subDelaySecs, resolvedSubs]);

  // Apply vertical subtitle position to active VTT/HLS cues & newly parsed cues
  useEffect(() => {
    const video = videoRef.current;
    if (!video) return;
    const lineValue = getVttCueLinePct(subStyle.position);
    const applyTrackPosition = (track: TextTrack) => {
      const cues = track.cues;
      if (!cues) return;
      for (let i = 0; i < cues.length; i++) {
        const cue = cues[i] as VTTCue | undefined;
        if (!cue || !("line" in cue)) continue;
        try {
          cue.snapToLines = lineValue === "auto";
          cue.line = lineValue;
        } catch {
          // Ignore immutable cue implementations
        }
      }
    };
    const tracks = video.textTracks;
    const onCueChange = () => {
      for (let i = 0; i < tracks.length; i++) {
        const track = tracks[i];
        if (track) applyTrackPosition(track);
      }
    };
    for (let i = 0; i < tracks.length; i++) {
      const track = tracks[i];
      if (!track) continue;
      applyTrackPosition(track);
      track.addEventListener("cuechange", onCueChange);
    }
    return () => {
      for (let i = 0; i < tracks.length; i++) {
        tracks[i]?.removeEventListener("cuechange", onCueChange);
      }
    };
  }, [subStyle.position, resolvedSubs, activeExtSubIdx, activeHlsSubIdx]);

  // Fetch AniSkip intervals when MAL ID + episode number exist
  const reqMalId = request?.externalIds?.malId;
  const reqEpNum = request?.episodeNumber;
  useEffect(() => {
    setAniskipIntervals([]);
    if (!reqMalId || !reqEpNum) return;
    let cancelled = false;
    const dur = durationRef.current;
    void fetchSkipTimes(reqMalId, reqEpNum, dur > 10 ? dur : undefined)
      .then((res) => {
        if (!cancelled) setAniskipIntervals(res);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [reqMalId, reqEpNum, request?.streamUrl]);

  const activeSkipInterval = useMemo<SkipInterval | null>(() => {
    return (
      aniskipIntervals.find(
        (iv) => currentTime >= iv.startSecs && currentTime < iv.endSecs - 1.5
      ) ?? null
    );
  }, [aniskipIntervals, currentTime]);

  useEffect(() => {
    if (!activeSkipInterval || !settings.autoSkipIntro || !playing || !request) return;
    const key = `${request.streamUrl}:${activeSkipInterval.kind}:${activeSkipInterval.startSecs}`;
    if (autoSkippedRef.current.has(key)) return;
    autoSkippedRef.current.add(key);
    const v = videoRef.current;
    if (v) {
      v.currentTime = activeSkipInterval.endSecs;
      setCurrentTime(activeSkipInterval.endSecs);
      showOsd(activeSkipInterval.label.replace("Skip ", "Skipped "));
    }
  }, [activeSkipInterval, playing, request, settings.autoSkipIntro, showOsd]);

  const handleTogglePin = useCallback(async () => {
    if (isMobilePlatform()) return;
    try {
      const next = !isPinned;
      await getCurrentWindow().setAlwaysOnTop(next);
      setIsPinned(next);
      showOsd(next ? "Pinned on top" : "Unpinned");
    } catch {
      // Ignore outside Tauri
    }
  }, [isPinned, showOsd]);

  const handleLocalSubtitleFile = useCallback(
    async (file: File) => {
      try {
        const raw = await file.text();
        const vtt = convertSrtToVtt(raw);
        const blobUrl = URL.createObjectURL(new Blob([vtt], { type: "text/vtt" }));
        localBlobUrlsRef.current.push(blobUrl);
        setResolvedSubs((prev) => {
          const next = [
            ...prev,
            { id: `local-${Date.now()}`, label: file.name, lang: "en", url: blobUrl },
          ];
          setActiveExtSubIdx(next.length - 1);
          setActiveHlsSubIdx(-1);
          return next;
        });
        setActiveMenu(null);
        showOsd(`Loaded sub: ${file.name}`);
      } catch {
        showOsd("Subtitle load failed");
      }
    },
    [showOsd]
  );

  // Sync playbackRate & volume
  useEffect(() => {
    const video = videoRef.current;
    if (!video) return;
    video.playbackRate = playbackRate;
  }, [playbackRate]);

  const togglePlayPause = useCallback(() => {
    const video = videoRef.current;
    if (!video) return;
    if (video.paused) {
      void video.play();
      showOsd("Playing");
    } else {
      video.pause();
      showOsd("Paused");
    }
    bumpHud();
  }, [bumpHud, showOsd]);

  const seekRelative = useCallback(
    (deltaSecs: number) => {
      const video = videoRef.current;
      if (!video) return;
      const maxDur = Number.isFinite(video.duration) ? video.duration : video.currentTime + 30;
      const next = Math.max(0, Math.min(maxDur, video.currentTime + deltaSecs));
      video.currentTime = next;
      setCurrentTime(next);
      showOsd(deltaSecs > 0 ? `+${deltaSecs}s` : `${deltaSecs}s`);
      bumpHud();
    },
    [bumpHud, showOsd]
  );

  const changeVolume = useCallback(
    (nextVol: number) => {
      const video = videoRef.current;
      if (!video) return;
      const clamped = Math.max(0, Math.min(1, nextVol));
      video.volume = clamped;
      video.muted = clamped === 0;
      setVolume(clamped);
      setMuted(clamped === 0);
      showOsd(`Volume ${Math.round(clamped * 100)}%`);
      bumpHud();
    },
    [bumpHud, showOsd]
  );

  const toggleMute = useCallback(() => {
    const video = videoRef.current;
    if (!video) return;
    const nextMuted = !video.muted;
    video.muted = nextMuted;
    setMuted(nextMuted);
    showOsd(nextMuted ? "Muted" : `Volume ${Math.round(video.volume * 100)}%`);
    bumpHud();
  }, [bumpHud, showOsd]);

  const handleSelectSource = (src: StreamSource) => {
    if (!request) return;
    skipAutoFailoverNextRef.current = true;
    const curPos = videoRef.current?.currentTime ?? currentTime;
    const nextReq: PlayRequest = {
      ...request,
      streamUrl: src.url,
      streamType: src.streamType,
      quality: src.quality,
      headers: src.headers,
      subtitles: src.subtitles,
      resumeSecs: curPos >= 10 ? curPos : request.resumeSecs,
    };
    setActiveMenu(null);
    openBuiltInPlayer({
      request: nextReq,
      sources,
      episodes,
      stremioType: activePlayback?.stremioType,
    });
  };

  const handleSelectAbrLevel = (levelIndex: number) => {
    const hls = hlsRef.current;
    if (!hls) return;
    hls.currentLevel = levelIndex;
    setSelectedHlsLevel(levelIndex);
    setActiveMenu(null);
    const chosen = hlsLevels.find((l) => l.index === levelIndex);
    showOsd(levelIndex === -1 ? "Quality: Auto" : `Quality: ${chosen?.label ?? ""}`);
  };

  const handleSelectEpisode = useCallback(
    async (ep: EpisodeDetail, endedPrev = false) => {
      if (!request || loadingEpisodeKey !== null) return;
      if (!endedPrev && ep.episodeKey === request.episodeKey) {
        setActiveMenu(null);
        return;
      }
      setLoadingEpisodeKey(ep.episodeKey);
      const epBadge = formatEpisodeBadge(ep);
      if (!endedPrev) {
        showOsd(`Loading ${epBadge}...`);
      }
      try {
        let epSources = await resolveEpisodeStreamSources({
          pluginId: request.pluginId,
          pluginName: request.pluginName,
          itemId: request.itemId,
          category: request.category,
          episode: ep,
          stremioType: activePlayback?.stremioType,
        });
        epSources = sortSourcesByAudioPreference(
          epSources,
          settings.audioPreference,
          settings.preferredAudioLang
        );
        const src = epSources[0];
        if (!src) {
          if (!endedPrev) {
            showOsd(`No playable stream for ${epBadge}`);
          }
          return;
        }
        void flushProgress({
          ended: endedPrev,
          forcePos: endedPrev ? duration : undefined,
        });
        setActiveMenu(null);
        openBuiltInPlayer({
          request: {
            ...request,
            episodeKey: ep.episodeKey,
            episodeTitle: ep.title,
            seasonNumber: ep.seasonNumber,
            episodeNumber: ep.episodeNumber,
            streamUrl: src.url,
            streamType: src.streamType,
            quality: src.quality,
            headers: src.headers,
            subtitles: src.subtitles,
            resumeSecs: undefined,
          },
          sources: epSources,
          episodes: mergedEpisodes,
          stremioType: activePlayback?.stremioType,
        });
      } catch {
        if (!endedPrev) {
          showOsd(`Failed to load ${epBadge}`);
        }
      } finally {
        setLoadingEpisodeKey(null);
      }
    },
    [
      activePlayback?.stremioType,
      duration,
      flushProgress,
      loadingEpisodeKey,
      mergedEpisodes,
      openBuiltInPlayer,
      request,
      settings.audioPreference,
      settings.preferredAudioLang,
      showOsd,
    ]
  );

  const handlePlayNextEpisode = useCallback(async () => {
    if (!nextEpisode) return;
    await handleSelectEpisode(nextEpisode, false);
  }, [handleSelectEpisode, nextEpisode]);

  useEffect(() => {
    if (upNextCountdown === null) return;
    if (upNextCountdown <= 0) {
      setUpNextCountdown(null);
      if (nextEpisode) {
        void handlePlayNextEpisode();
      }
      return;
    }
    const timer = window.setTimeout(() => {
      setUpNextCountdown((prev) => (prev === null ? null : prev - 1));
    }, 1000);
    return () => window.clearTimeout(timer);
  }, [upNextCountdown, nextEpisode, handlePlayNextEpisode]);

  useMediaSession({
    active: Boolean(request),
    title: request?.title ?? "WinStream",
    artist: request?.episodeTitle
      ? `${request.episodeTitle} · ${request.pluginName}`
      : request?.pluginName,
    artworkUrl: request?.posterUrl,
    playing,
    onPlay: () => {
      if (videoRef.current?.paused) togglePlayPause();
    },
    onPause: () => {
      if (videoRef.current && !videoRef.current.paused) togglePlayPause();
    },
    onSeekBackward: () => seekRelative(-10),
    onSeekForward: () => seekRelative(10),
    onNextTrack: nextEpisode ? () => void handlePlayNextEpisode() : undefined,
    onSeekTo: (secs) => {
      const v = videoRef.current;
      if (v) {
        v.currentTime = secs;
        setCurrentTime(secs);
      }
    },
  });

  // Player-scoped keyboard shortcuts
  useEffect(() => {
    if (!request) return;

    const onKeyDown = (e: KeyboardEvent) => {
      if (
        e.key !== "Escape" &&
        (e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement)
      ) {
        return;
      }
      if (e.key === "Escape" || e.key === "GoBack" || e.key === "BrowserBack") {
        e.preventDefault();
        if (activeMenu) {
          setActiveMenu(null);
          return;
        }
        if (isFullscreen) {
          void toggleFullscreen();
          return;
        }
        void handleClose();
        return;
      }

      switch (e.key.toLowerCase()) {
        case " ":
        case "k":
        case "mediaplaypause":
          e.preventDefault();
          togglePlayPause();
          break;
        case "mediaplay":
          e.preventDefault();
          if (!playing) togglePlayPause();
          break;
        case "mediapause":
          e.preventDefault();
          if (playing) togglePlayPause();
          break;
        case "mediarewind":
          e.preventDefault();
          seekRelative(-10);
          break;
        case "mediafastforward":
          e.preventDefault();
          seekRelative(10);
          break;
        case "arrowleft":
          e.preventDefault();
          seekRelative(-5);
          break;
        case "arrowright":
          e.preventDefault();
          seekRelative(5);
          break;
        case "j":
          e.preventDefault();
          seekRelative(-10);
          break;
        case "l":
          e.preventDefault();
          seekRelative(10);
          break;
        case "arrowup":
          e.preventDefault();
          changeVolume((videoRef.current?.volume ?? volume) + 0.05);
          break;
        case "arrowdown":
          e.preventDefault();
          changeVolume((videoRef.current?.volume ?? volume) - 0.05);
          break;
        case "m":
          e.preventDefault();
          toggleMute();
          break;
        case "f":
          e.preventDefault();
          void toggleFullscreen();
          break;
        case "c": {
          e.preventDefault();
          const hasAnySubs = hlsSubTracks.length > 0 || resolvedSubs.length > 0;
          if (!hasAnySubs) return;
          if (activeHlsSubIdx !== -1 || activeExtSubIdx !== -1) {
            if (hlsRef.current) hlsRef.current.subtitleTrack = -1;
            setActiveHlsSubIdx(-1);
            setActiveExtSubIdx(-1);
            showOsd("Subtitles: Off");
          } else if (hlsSubTracks.length > 0 && hlsRef.current) {
            hlsRef.current.subtitleTrack = 0;
            setActiveHlsSubIdx(0);
            setActiveExtSubIdx(-1);
            showOsd(`Subtitles: ${hlsSubTracks[0]?.name ?? "On"}`);
          } else if (resolvedSubs.length > 0) {
            setActiveExtSubIdx(0);
            setActiveHlsSubIdx(-1);
            showOsd(`Subtitles: ${resolvedSubs[0]?.label ?? "On"}`);
          }
          break;
        }
      }
    };

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    activeExtSubIdx,
    activeHlsSubIdx,
    activeMenu,
    changeVolume,
    handleClose,
    hlsSubTracks,
    isFullscreen,
    playing,
    request,
    resolvedSubs,
    seekRelative,
    showOsd,
    toggleFullscreen,
    toggleMute,
    togglePlayPause,
    volume,
  ]);

  if (!request) {
    return null;
  }

  const seekToClientX = (clientX: number) => {
    const bar = scrubBarRef.current;
    const video = videoRef.current;
    if (!bar || !video || !Number.isFinite(video.duration) || video.duration <= 0) return;
    const rect = bar.getBoundingClientRect();
    const pct = Math.max(0, Math.min(1, (clientX - rect.left) / rect.width));
    const target = pct * video.duration;
    video.currentTime = target;
    setCurrentTime(target);
  };

  const progressPct = duration > 0 ? Math.min(100, (currentTime / duration) * 100) : 0;
  const bufferedPct = duration > 0 ? Math.min(100, (bufferedEnd / duration) * 100) : 0;
  const currentQualityLabel =
    selectedHlsLevel === -1
      ? activeAbrHeight
        ? `Auto (${activeAbrHeight}p)`
        : request.quality
      : hlsLevels.find((l) => l.index === selectedHlsLevel)?.label ?? request.quality;

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label={`Playing ${request.title}`}
      onMouseMove={bumpHud}
      onClick={() => {
        if (activeMenu) setActiveMenu(null);
      }}
      className={`fixed inset-0 z-50 flex flex-col justify-between overflow-hidden bg-black select-none ${
        hudVisible ? "cursor-default" : "cursor-none"
      }`}
    >
      {/* Hardware-accelerated video layer */}
      <style>{buildWebCueCss(subStyle)}</style>
      <video
        ref={videoRef}
        playsInline
        crossOrigin="anonymous"
        onClick={(e) => {
          e.stopPropagation();
          if (activeMenu) {
            setActiveMenu(null);
            return;
          }
          togglePlayPause();
        }}
        onDoubleClick={(e) => {
          e.stopPropagation();
          void toggleFullscreen();
        }}
        onTouchEnd={(e) => {
          const touch = e.changedTouches[0];
          if (!touch) return;
          const rect = e.currentTarget.getBoundingClientRect();
          const side: "left" | "right" =
            touch.clientX - rect.left < rect.width / 2 ? "left" : "right";
          const now = Date.now();
          if (now - lastTapRef.current.time < 300 && lastTapRef.current.side === side) {
            e.preventDefault();
            seekRelative(side === "left" ? -10 : 10);
            lastTapRef.current = { time: 0, side };
          } else {
            lastTapRef.current = { time: now, side };
          }
        }}
        onPlay={() => {
          setPlaying(true);
          void flushProgress({ paused: false });
        }}
        onPause={() => {
          setPlaying(false);
          void flushProgress({ paused: true });
        }}
        onWaiting={() => setBuffering(true)}
        onPlaying={() => {
          setBuffering(false);
          if (!errorMsg) {
            hasStartedPlaybackRef.current = true;
          }
        }}
        onCanPlay={() => setBuffering(false)}
        onLoadedMetadata={(e) => {
          const v = e.currentTarget;
          if (Number.isFinite(v.duration)) setDuration(v.duration);
        }}
        onTimeUpdate={(e) => {
          const v = e.currentTarget;
          setCurrentTime(v.currentTime);
          if (Number.isFinite(v.duration)) setDuration(v.duration);
          if (v.buffered.length > 0) {
            setBufferedEnd(v.buffered.end(v.buffered.length - 1));
          }
          const now = Date.now();
          if (now - lastReportRef.current >= 5000) {
            lastReportRef.current = now;
            void flushProgress({});
          }
        }}
        onEnded={() => {
          setPlaying(false);
          void flushProgress({ ended: true, forcePos: duration });
          if (nextEpisode) {
            setUpNextCountdown(5);
          }
        }}
        onError={(e) => {
          if (hlsRef.current) {
            return;
          }
          const code = e.currentTarget.error?.code;
          if (resolvedSource && !resolvedSource.viaProxy) {
            setUseProxyFallback(true);
            return;
          }
          if (
            engineOverride === "auto" &&
            code === 4 &&
            !/\.(mp4|m4v|webm|mkv)($|\?)/i.test(request.streamUrl)
          ) {
            setEngineOverride("hls");
            return;
          }
          setBuffering(false);
          const isMobile = isMobilePlatform();
          const engineName = isAndroidPlatform()
            ? "Android WebView"
            : isIosPlatform()
              ? "iOS WebKit"
              : isMacPlatform()
                ? "macOS WebKit"
                : "WebView2";
          const actionHint = isMobile
            ? "Try another source or Retry Stream."
            : "Click Open in mpv for full hardware codec support.";
          if (code === 3) {
            setErrorMsg(
              `${engineName} could not decode this stream's video/audio codec (e.g. HEVC/H.265 or Dolby AC3/EAC3). ${actionHint}`
            );
          } else if (code === 4) {
            setErrorMsg(
              isMobile
                ? `Unsupported container or codec in ${engineName} (e.g. MKV, HEVC, or EAC3). Try another source or Retry Stream.`
                : `Unsupported container or codec in ${engineName} (e.g. MKV, HEVC, or EAC3). Click Open in mpv for native playback.`
            );
          } else if (code === 2) {
            setErrorMsg(
              isMobile
                ? "Network error while streaming media (MEDIA_ERR_NETWORK). Try Retry Stream or another source."
                : "Network error while streaming media (MEDIA_ERR_NETWORK). Try Retry Stream or Open in mpv."
            );
          } else {
            setErrorMsg(
              `Unable to play this stream in ${engineName} (MediaError ${code ?? "unknown"}). ${actionHint}`
            );
          }

          if ((code === 3 || code === 4) && resolvedSource?.viaProxy) {
            const probeUrl = resolvedSource.url;
            void fetch(probeUrl, { method: "HEAD" })
              .then((res) => {
                if (res.status >= 400) {
                  setErrorMsg(
                    `Upstream stream returned HTTP ${res.status} via local proxy. Click Open in mpv or Retry Stream.`
                  );
                } else {
                  const ct = res.headers.get("content-type")?.trim();
                  if (ct) {
                    setErrorMsg(
                      `Unsupported container or codec in ${engineName} (${ct}). ${actionHint}`
                    );
                  }
                }
              })
              .catch(() => {
                // Keep initial MediaError fallback message cleanly
              });
          }
        }}
        className="ws-player-video absolute inset-0 h-full w-full object-contain"
      >
        {resolvedSubs.map((sub, idx) => (
          <track
            key={sub.id}
            kind="subtitles"
            label={sub.label}
            srcLang={sub.lang ?? "en"}
            src={sub.url}
            default={idx === 0}
          />
        ))}
      </video>

      {/* Top HUD */}
      <div
        onClick={(e) => e.stopPropagation()}
        className={`relative z-20 flex items-center justify-between gap-4 bg-gradient-to-b from-black/85 via-black/45 to-transparent px-6 pt-4 pb-8 transition-opacity duration-200 ${
          hudVisible ? "opacity-100" : "pointer-events-none opacity-0"
        }`}
      >
        <div className="flex min-w-0 items-center gap-3">
          <button
            type="button"
            onClick={() => void handleClose()}
            aria-label="Back to catalog"
            className="flex h-10 w-10 shrink-0 items-center justify-center rounded-xl border border-white/15 bg-black/50 text-white backdrop-blur-sm transition-all active:scale-95 hover:bg-white/15 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
          >
            <ArrowLeft className="h-5 w-5" />
          </button>

          <div className="min-w-0">
            <div className="flex items-center gap-2">
              <h2 className="truncate text-[16px] font-semibold text-white">{request.title}</h2>
              {request.episodeKey && (
                <span className="shrink-0 rounded-md border border-indigo-400/35 bg-indigo-500/20 px-2 py-0.5 font-mono text-[11px] font-semibold text-indigo-200">
                  {formatEpisodeBadge({
                    episodeKey: request.episodeKey,
                    seasonNumber: request.seasonNumber,
                    episodeNumber: request.episodeNumber,
                    title: request.episodeTitle,
                  })}
                </span>
              )}
            </div>
            <p className="truncate text-[12px] text-zinc-300">
              {request.episodeTitle ? `${request.episodeTitle} · ` : ""}
              {request.pluginName}
            </p>
          </div>
        </div>

        {/* Top right quick settings + mpv handoff */}
        <div className="relative flex shrink-0 items-center gap-2">
          {(sources.length > 1 || hlsLevels.length > 0) && (
            <div className="relative">
              <button
                type="button"
                onClick={() =>
                  setActiveMenu((prev) => (prev === "quality" ? null : "quality"))
                }
                className="inline-flex h-9 items-center gap-1.5 rounded-lg border border-white/15 bg-black/55 px-3 text-[12px] font-medium text-white hover:bg-white/15"
              >
                <SlidersHorizontal className="h-3.5 w-3.5 text-indigo-400" />
                <span className="tabular-nums">{currentQualityLabel}</span>
              </button>

              {activeMenu === "quality" && (
                <div className="absolute top-11 right-0 z-30 w-60 rounded-xl border border-[#27272a] bg-[#18181b] p-2 shadow-2xl">
                  {hlsLevels.length > 0 && (
                    <div className="space-y-1">
                      <p className="px-2 py-1 text-[11px] font-semibold uppercase tracking-wider text-[#71717a]">
                        Stream Quality
                      </p>
                      <button
                        type="button"
                        onClick={() => handleSelectAbrLevel(-1)}
                        className="flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-[12px] text-[#fafafa] hover:bg-[#27272a]"
                      >
                        <span>Auto (Adaptive)</span>
                        {selectedHlsLevel === -1 && (
                          <Check className="h-3.5 w-3.5 text-indigo-400" />
                        )}
                      </button>
                      {hlsLevels.map((lvl) => (
                        <button
                          key={lvl.index}
                          type="button"
                          onClick={() => handleSelectAbrLevel(lvl.index)}
                          className="flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-[12px] text-[#fafafa] tabular-nums hover:bg-[#27272a]"
                        >
                          <span>{lvl.label}</span>
                          {selectedHlsLevel === lvl.index && (
                            <Check className="h-3.5 w-3.5 text-indigo-400" />
                          )}
                        </button>
                      ))}
                    </div>
                  )}

                  {sources.length > 1 && (
                    <div
                      className={`space-y-1 ${
                        hlsLevels.length > 0 ? "mt-2 border-t border-[#27272a] pt-2" : ""
                      }`}
                    >
                      <p className="px-2 py-1 text-[11px] font-semibold uppercase tracking-wider text-[#71717a]">
                        Sources
                      </p>
                      {sources.map((src, idx) => (
                        <button
                          key={`${src.label}-${idx}`}
                          type="button"
                          onClick={() => handleSelectSource(src)}
                          className="flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-left text-[12px] text-[#fafafa] hover:bg-[#27272a]"
                        >
                          <span className="truncate">{src.label}</span>
                          {src.url === request.streamUrl && (
                            <Check className="h-3.5 w-3.5 shrink-0 text-indigo-400" />
                          )}
                        </button>
                      ))}
                    </div>
                  )}
                </div>
              )}
            </div>
          )}

          {hlsAudioTracks.length > 0 && (
            <div className="relative">
              <button
                type="button"
                onClick={() =>
                  setActiveMenu((prev) => (prev === "audio" ? null : "audio"))
                }
                aria-label="Audio tracks"
                className="inline-flex h-9 items-center gap-1.5 rounded-lg border border-white/15 bg-black/55 px-3 text-[12px] font-medium text-white hover:bg-white/15"
              >
                <Languages className="h-3.5 w-3.5 text-indigo-400" />
                <span className="max-w-28 truncate">
                  {hlsAudioTracks.find((t) => t.id === activeHlsAudioIdx)?.name ?? "Audio"}
                </span>
              </button>

              {activeMenu === "audio" && (
                <div className="absolute top-11 right-0 z-30 max-h-72 w-52 overflow-y-auto rounded-xl border border-[#27272a] bg-[#18181b] p-2 shadow-2xl">
                  <p className="px-2 py-1 text-[11px] font-semibold uppercase tracking-wider text-[#71717a]">
                    Audio Track
                  </p>
                  {hlsAudioTracks.map((t) => (
                    <button
                      key={`hls-audio-${t.id}`}
                      type="button"
                      onClick={() => {
                        if (hlsRef.current) hlsRef.current.audioTrack = t.id;
                        setActiveHlsAudioIdx(t.id);
                        setActiveMenu(null);
                        showOsd(`Audio: ${t.name}`);
                      }}
                      className="flex w-full items-center justify-between gap-2 rounded-lg px-2.5 py-1.5 text-left text-[12px] text-[#fafafa] hover:bg-[#27272a]"
                    >
                      <span className="truncate">{t.name}</span>
                      {activeHlsAudioIdx === t.id && (
                        <Check className="h-3.5 w-3.5 shrink-0 text-indigo-400" />
                      )}
                    </button>
                  ))}
                </div>
              )}
            </div>
          )}

          <div className="relative">
            <button
              type="button"
              onClick={() =>
                setActiveMenu((prev) => (prev === "subtitles" ? null : "subtitles"))
              }
              aria-label="Subtitles"
              className={`inline-flex h-9 items-center gap-1.5 rounded-lg border px-3 text-[12px] font-medium ${
                activeHlsSubIdx !== -1 || activeExtSubIdx !== -1
                  ? "border-indigo-400/50 bg-indigo-500/25 text-white"
                  : "border-white/15 bg-black/55 text-white hover:bg-white/15"
              }`}
            >
              <Subtitles className="h-3.5 w-3.5" />
              <span>CC</span>
            </button>

            <input
              ref={subFileInputRef}
              type="file"
              accept=".srt,.vtt"
              className="hidden"
              onChange={(e) => {
                const file = e.target.files?.[0];
                e.target.value = "";
                if (file) void handleLocalSubtitleFile(file);
              }}
            />

            {activeMenu === "subtitles" && (
              <div className="absolute top-11 right-0 z-30 max-h-[75vh] w-72 overflow-y-auto rounded-xl border border-[#27272a] bg-[#18181b] p-2.5 shadow-2xl">
                <p className="px-2 py-1 text-[11px] font-semibold uppercase tracking-wider text-[#71717a]">
                  Subtitles
                </p>
                <button
                  type="button"
                  onClick={() => {
                    if (hlsRef.current) hlsRef.current.subtitleTrack = -1;
                    setActiveHlsSubIdx(-1);
                    setActiveExtSubIdx(-1);
                    setActiveMenu(null);
                  }}
                  className="flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-[12px] text-[#fafafa] hover:bg-[#27272a]"
                >
                  <span>Off</span>
                  {activeHlsSubIdx === -1 && activeExtSubIdx === -1 && (
                    <Check className="h-3.5 w-3.5 text-indigo-400" />
                  )}
                </button>

                {hlsSubTracks.map((t) => (
                  <button
                    key={`hls-sub-${t.id}`}
                    type="button"
                    onClick={() => {
                      if (hlsRef.current) hlsRef.current.subtitleTrack = t.id;
                      setActiveHlsSubIdx(t.id);
                      setActiveExtSubIdx(-1);
                      setActiveMenu(null);
                    }}
                    className="flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-[12px] text-[#fafafa] hover:bg-[#27272a]"
                  >
                    <span className="truncate">{t.name}</span>
                    {activeHlsSubIdx === t.id && (
                      <Check className="h-3.5 w-3.5 text-indigo-400" />
                    )}
                  </button>
                ))}

                {resolvedSubs.map((sub, idx) => (
                  <button
                    key={sub.id}
                    type="button"
                    onClick={() => {
                      if (hlsRef.current) hlsRef.current.subtitleTrack = -1;
                      setActiveHlsSubIdx(-1);
                      setActiveExtSubIdx(idx);
                      setActiveMenu(null);
                    }}
                    className="flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-[12px] text-[#fafafa] hover:bg-[#27272a]"
                  >
                    <span className="truncate">{sub.label}</span>
                    {activeExtSubIdx === idx && activeHlsSubIdx === -1 && (
                      <Check className="h-3.5 w-3.5 text-indigo-400" />
                    )}
                  </button>
                ))}

                <div className="mt-2 space-y-2 border-t border-[#27272a] pt-2">
                  <button
                    type="button"
                    onClick={() => subFileInputRef.current?.click()}
                    className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-[12px] font-medium text-indigo-300 hover:bg-[#27272a]"
                  >
                    <Upload className="h-3.5 w-3.5" />
                    <span>Load Local .srt / .vtt</span>
                  </button>

                  <div className="px-1">
                    <div className="mb-1 flex items-center justify-between text-[11px] text-[#71717a]">
                      <span>Timing Delay</span>
                      <span className="font-mono text-[#d4d4d8] tabular-nums">
                        {subDelaySecs.toFixed(1)}s
                      </span>
                    </div>
                    <div className="flex gap-1">
                      {[
                        { label: "-0.5", delta: -0.5 },
                        { label: "-0.1", delta: -0.1 },
                        { label: "0", delta: null },
                        { label: "+0.1", delta: 0.1 },
                        { label: "+0.5", delta: 0.5 },
                      ].map((btn) => (
                        <button
                          key={btn.label}
                          type="button"
                          onClick={() => {
                            const next =
                              btn.delta === null
                                ? 0
                                : Math.round((subDelaySecs + btn.delta) * 10) / 10;
                            setSubDelaySecs(next);
                            showOsd(`Sub delay: ${next.toFixed(1)}s`);
                          }}
                          className={`h-7 flex-1 rounded text-[11px] tabular-nums hover:bg-[#27272a] ${
                            btn.delta === null
                              ? "bg-[#111114] text-[#a1a1aa] hover:text-[#fafafa]"
                              : "bg-[#111114] text-[#fafafa]"
                          }`}
                        >
                          {btn.label}
                        </button>
                      ))}
                    </div>
                  </div>

                  <div className="px-1">
                    <span className="mb-1 block text-[11px] text-[#71717a]">Font Size</span>
                    <div className="grid grid-cols-6 gap-1">
                      {SUBTITLE_SIZE_OPTIONS.map((sz) => (
                        <button
                          key={sz.id}
                          type="button"
                          onClick={() => {
                            updateSubStyle({ size: sz.id });
                            showOsd(`Sub size: ${sz.label}`);
                          }}
                          className={`h-7 rounded text-[10px] font-medium ${
                            subStyle.size === sz.id
                              ? "bg-[#6366f1] text-white"
                              : "bg-[#111114] text-[#a1a1aa] hover:bg-[#27272a]"
                          }`}
                        >
                          {sz.label}
                        </button>
                      ))}
                    </div>
                  </div>

                  <div className="px-1">
                    <span className="mb-1 block text-[11px] text-[#71717a]">Background</span>
                    <div className="grid grid-cols-4 gap-1">
                      {SUBTITLE_BG_OPTIONS.map((bg) => (
                        <button
                          key={bg.id}
                          type="button"
                          onClick={() => {
                            updateSubStyle({ background: bg.id });
                            showOsd(`Sub BG: ${bg.label}`);
                          }}
                          className={`h-7 rounded text-[11px] font-medium ${
                            subStyle.background === bg.id
                              ? "bg-[#6366f1] text-white"
                              : "bg-[#111114] text-[#a1a1aa] hover:bg-[#27272a]"
                          }`}
                        >
                          {bg.label}
                        </button>
                      ))}
                    </div>
                  </div>

                  <div className="px-1">
                    <span className="mb-1 block text-[11px] text-[#71717a]">Text Color</span>
                    <div className="flex items-center gap-1.5">
                      {SUBTITLE_COLOR_OPTIONS.map((c) => (
                        <button
                          key={c.id}
                          type="button"
                          title={c.label}
                          aria-label={`Subtitle color ${c.label}`}
                          onClick={() => {
                            updateSubStyle({ color: c.id });
                            showOsd(`Sub color: ${c.label}`);
                          }}
                          className={`h-7 flex-1 rounded border text-[10px] font-semibold ${
                            subStyle.color === c.id
                              ? "border-indigo-400 ring-1 ring-indigo-400"
                              : "border-[#27272a] hover:border-[#3f3f46]"
                          }`}
                          style={{ backgroundColor: c.hex }}
                        />
                      ))}
                    </div>
                  </div>

                  <div className="px-1">
                    <span className="mb-1 block text-[11px] text-[#71717a]">Edge Style</span>
                    <div className="grid grid-cols-3 gap-1">
                      {SUBTITLE_EDGE_OPTIONS.map((edge) => (
                        <button
                          key={edge.id}
                          type="button"
                          onClick={() => {
                            updateSubStyle({ edge: edge.id });
                            showOsd(`Sub edge: ${edge.label}`);
                          }}
                          className={`h-7 rounded text-[11px] font-medium ${
                            subStyle.edge === edge.id
                              ? "bg-[#6366f1] text-white"
                              : "bg-[#111114] text-[#a1a1aa] hover:bg-[#27272a]"
                          }`}
                        >
                          {edge.label}
                        </button>
                      ))}
                    </div>
                  </div>

                  <div className="px-1">
                    <span className="mb-1 block text-[11px] text-[#71717a]">Position</span>
                    <div className="grid grid-cols-4 gap-1">
                      {SUBTITLE_POSITION_OPTIONS.map((pos) => (
                        <button
                          key={pos.id}
                          type="button"
                          onClick={() => {
                            updateSubStyle({ position: pos.id });
                            showOsd(`Sub position: ${pos.label}`);
                          }}
                          className={`h-7 rounded text-[10px] font-medium ${
                            subStyle.position === pos.id
                              ? "bg-[#6366f1] text-white"
                              : "bg-[#111114] text-[#a1a1aa] hover:bg-[#27272a]"
                          }`}
                        >
                          {pos.label}
                        </button>
                      ))}
                    </div>
                  </div>

                  <div className="flex gap-1.5 px-1 pt-0.5">
                    <button
                      type="button"
                      onClick={() => {
                        updateSubStyle({ bold: !subStyle.bold });
                        showOsd(`Sub bold: ${!subStyle.bold ? "On" : "Off"}`);
                      }}
                      className={`h-7 flex-1 rounded text-[11px] font-semibold ${
                        subStyle.bold
                          ? "bg-[#6366f1] text-white"
                          : "bg-[#111114] text-[#a1a1aa] hover:bg-[#27272a]"
                      }`}
                    >
                      Bold
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        setSubStyle(DEFAULT_SUBTITLE_STYLE);
                        saveSubtitleStyle(DEFAULT_SUBTITLE_STYLE);
                        setSubDelaySecs(0);
                        showOsd("Subtitle style reset");
                      }}
                      className="h-7 flex-1 rounded border border-[#27272a] bg-[#111114] text-[11px] font-medium text-[#d4d4d8] hover:bg-[#27272a]"
                    >
                      Reset Style
                    </button>
                  </div>
                </div>
              </div>
            )}
          </div>

          <div className="relative">
            <button
              type="button"
              onClick={() => setActiveMenu((prev) => (prev === "speed" ? null : "speed"))}
              className="inline-flex h-9 items-center gap-1.5 rounded-lg border border-white/15 bg-black/55 px-3 text-[12px] font-medium text-white tabular-nums hover:bg-white/15"
            >
              <Gauge className="h-3.5 w-3.5 text-zinc-300" />
              <span>{playbackRate}x</span>
            </button>

            {activeMenu === "speed" && (
              <div className="absolute top-11 right-0 z-30 w-36 rounded-xl border border-[#27272a] bg-[#18181b] p-1.5 shadow-2xl">
                {SPEED_OPTIONS.map((spd) => (
                  <button
                    key={spd}
                    type="button"
                    onClick={() => {
                      setPlaybackRate(spd);
                      setActiveMenu(null);
                      showOsd(`Speed: ${spd}x`);
                    }}
                    className="flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-[12px] text-[#fafafa] tabular-nums hover:bg-[#27272a]"
                  >
                    <span>{spd}x</span>
                    {playbackRate === spd && (
                      <Check className="h-3.5 w-3.5 text-indigo-400" />
                    )}
                  </button>
                ))}
              </div>
            )}
          </div>

          {!isMobilePlatform() && (
            <>
              <button
                type="button"
                onClick={() => void handleTogglePin()}
                title={isPinned ? "Unpin always-on-top" : "Pin window always on top"}
                aria-label="Toggle always on top"
                className={`inline-flex h-9 w-9 items-center justify-center rounded-lg border transition-colors ${
                  isPinned
                    ? "border-indigo-400/50 bg-indigo-500/25 text-white"
                    : "border-white/15 bg-black/55 text-white hover:bg-white/15"
                }`}
              >
                <Pin className="h-3.5 w-3.5" />
              </button>

              <button
                type="button"
                onClick={() => void handleHandoffMpv()}
                title="Hand off playback to external mpv at current timestamp"
                className="inline-flex h-9 items-center gap-1.5 rounded-lg border border-white/15 bg-black/55 px-3 text-[12px] font-medium text-white hover:bg-white/15"
              >
                <ExternalLink className="h-3.5 w-3.5 text-indigo-400" />
                <span>Open in mpv</span>
              </button>
            </>
          )}
        </div>
      </div>

      {/* Center overlay: spinner, OSD pill, center transport, or error recovery */}
      <div className="pointer-events-none relative z-10 flex flex-1 items-center justify-center">
        {errorMsg && !searchingMoreSources ? (
          <div
            onClick={(e) => e.stopPropagation()}
            className="pointer-events-auto mx-4 w-full max-w-lg rounded-xl border border-[#27272a] bg-[#18181b]/95 p-6 text-center shadow-2xl"
          >
            <h3 className="text-[15px] font-semibold text-[#fafafa]">Playback Issue</h3>
            <p className="mt-2 break-words [overflow-wrap:anywhere] text-[13px] leading-relaxed text-[#a1a1aa]">
              {errorMsg}
            </p>
            {failedSourceUrls.size > 1 && sources.length > 1 && (
              <p className="mt-1.5 text-[11px] text-[#71717a] tabular-nums">
                Tried {Math.min(failedSourceUrls.size, sources.length)} of {sources.length}{" "}
                sources.
              </p>
            )}
            <div className="mt-5 flex flex-wrap items-center justify-center gap-2.5">
              {nextUntriedSource ? (
                <button
                  type="button"
                  onClick={() => handleSelectSource(nextUntriedSource)}
                  className="h-9 rounded-lg bg-[#6366f1] px-4 text-[12px] font-semibold text-white hover:bg-[#4f46e5]"
                >
                  Try Next Source
                </button>
              ) : (
                <button
                  type="button"
                  onClick={() => void handleFindMoreSources()}
                  className="h-9 rounded-lg bg-[#6366f1] px-4 text-[12px] font-semibold text-white hover:bg-[#4f46e5]"
                >
                  Find More Sources
                </button>
              )}
              <button
                type="button"
                onClick={() => {
                  skipAutoFailoverNextRef.current = true;
                  failoverHandledUrlRef.current = null;
                  setErrorMsg(null);
                  setBuffering(true);
                  setEngineOverride("auto");
                  setUseProxyFallback(true);
                  setRetryNonce((n) => n + 1);
                }}
                className="h-9 rounded-lg border border-[#27272a] bg-[#111114] px-4 text-[12px] font-medium text-[#fafafa] hover:bg-[#1f1f23]"
              >
                Retry Stream
              </button>
              {!isMobilePlatform() && (
                <button
                  type="button"
                  onClick={() => void handleHandoffMpv()}
                  className="inline-flex h-9 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#111114] px-4 text-[12px] font-medium text-[#fafafa] hover:bg-[#1f1f23]"
                >
                  <ExternalLink className="h-3.5 w-3.5" />
                  <span>Open in mpv</span>
                </button>
              )}
            </div>
            {sources.length > 1 && (
              <div className="mt-5 border-t border-[#27272a] pt-4 text-left">
                <p className="mb-2 text-[11px] font-semibold uppercase tracking-wider text-[#71717a]">
                  Switch Source
                </p>
                <div className="max-h-40 space-y-1 overflow-y-auto pr-1">
                  {sources.map((src, idx) => {
                    const isCurrent = src.url === request.streamUrl;
                    const isFailed = failedSourceUrls.has(src.url);
                    return (
                      <button
                        key={`${src.label}-${idx}`}
                        type="button"
                        disabled={isCurrent}
                        onClick={() => handleSelectSource(src)}
                        className={`flex w-full items-center justify-between gap-2 rounded-lg border px-2.5 py-2 text-left text-[12px] transition-colors ${
                          isCurrent
                            ? "border-indigo-500/40 bg-indigo-500/10 text-indigo-200"
                            : "border-[#27272a] bg-[#111114] text-[#fafafa] hover:bg-[#27272a]"
                        }`}
                      >
                        <span className="min-w-0 truncate">{src.label}</span>
                        <span className="flex shrink-0 items-center gap-1.5">
                          <span className="rounded bg-[#27272a] px-1.5 py-0.5 font-mono text-[10px] text-[#d4d4d8]">
                            {src.quality}
                          </span>
                          {isCurrent ? (
                            <span className="rounded bg-indigo-500/20 px-1.5 py-0.5 text-[10px] font-medium text-indigo-300">
                              Current
                            </span>
                          ) : isFailed ? (
                            <span className="rounded bg-red-500/15 px-1.5 py-0.5 text-[10px] font-medium text-red-300">
                              Failed
                            </span>
                          ) : null}
                        </span>
                      </button>
                    );
                  })}
                </div>
              </div>
            )}
          </div>
        ) : buffering ? (
          <div className="flex h-14 w-14 items-center justify-center rounded-full bg-black/60 text-indigo-400 backdrop-blur-sm">
            <Loader2 className="h-7 w-7 animate-spin" />
          </div>
        ) : (
          <div
            className={`flex items-center gap-6 transition-opacity duration-200 ${
              hudVisible ? "opacity-100" : "opacity-0"
            }`}
          >
            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation();
                seekRelative(-10);
              }}
              aria-label="Rewind 10 seconds"
              className="pointer-events-auto flex h-12 w-12 items-center justify-center rounded-full bg-black/50 text-white transition-transform hover:scale-105 hover:bg-black/75"
            >
              <RotateCcw className="h-5 w-5" />
            </button>

            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation();
                togglePlayPause();
              }}
              aria-label={playing ? "Pause" : "Play"}
              className="pointer-events-auto flex h-16 w-16 items-center justify-center rounded-full bg-[#6366f1] text-white shadow-2xl transition-transform hover:scale-105 hover:bg-[#4f46e5]"
            >
              {playing ? (
                <Pause className="h-7 w-7 fill-current" />
              ) : (
                <Play className="ml-0.5 h-7 w-7 fill-current" />
              )}
            </button>

            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation();
                seekRelative(10);
              }}
              aria-label="Forward 10 seconds"
              className="pointer-events-auto flex h-12 w-12 items-center justify-center rounded-full bg-black/50 text-white transition-transform hover:scale-105 hover:bg-black/75"
            >
              <RotateCw className="h-5 w-5" />
            </button>
          </div>
        )}

        {osdText && (
          <div className="absolute top-6 rounded-lg border border-white/15 bg-black/70 px-3.5 py-1.5 text-[12px] font-semibold text-white tabular-nums backdrop-blur-sm">
            {osdText}
          </div>
        )}

        {activeSkipInterval && !errorMsg && (
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              const v = videoRef.current;
              if (v) {
                v.currentTime = activeSkipInterval.endSecs;
                setCurrentTime(activeSkipInterval.endSecs);
                showOsd(activeSkipInterval.label);
              }
            }}
            className="pointer-events-auto absolute right-6 bottom-4 inline-flex h-10 items-center gap-2 rounded-lg border border-white/25 bg-black/80 px-4 text-[13px] font-semibold text-white shadow-xl backdrop-blur-sm transition-colors hover:bg-[#6366f1]"
          >
            <SkipForward className="h-4 w-4" />
            <span>{activeSkipInterval.label}</span>
          </button>
        )}
      </div>

      {/* Bottom HUD: custom progress scrubber + transport controls */}
      <div
        onClick={(e) => e.stopPropagation()}
        className={`relative z-20 space-y-2 bg-gradient-to-t from-black/90 via-black/60 to-transparent px-6 pt-8 pb-4 transition-opacity duration-200 ${
          hudVisible ? "opacity-100" : "pointer-events-none opacity-0"
        }`}
      >
        {/* Scrubbable progress track */}
        <div
          ref={scrubBarRef}
          role="slider"
          aria-label="Seek timeline"
          aria-valuemin={0}
          aria-valuemax={Math.floor(duration)}
          aria-valuenow={Math.floor(currentTime)}
          tabIndex={0}
          onMouseMove={(e) => {
            const rect = e.currentTarget.getBoundingClientRect();
            const pct = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
            setHoverTime({ pct: pct * 100, secs: pct * duration });
            if (isScrubbing) seekToClientX(e.clientX);
          }}
          onMouseLeave={() => setHoverTime(null)}
          onMouseDown={(e) => {
            setIsScrubbing(true);
            seekToClientX(e.clientX);
          }}
          onMouseUp={() => setIsScrubbing(false)}
          className="group relative flex h-5 cursor-pointer items-center"
        >
          {hoverTime && duration > 0 && (
            <span
              style={{ left: `${hoverTime.pct}%` }}
              className="pointer-events-none absolute -top-7 -translate-x-1/2 rounded border border-[#27272a] bg-[#18181b] px-2 py-0.5 font-mono text-[11px] text-white tabular-nums shadow-lg"
            >
              {formatSeconds(hoverTime.secs)}
            </span>
          )}
          <div className="relative h-1 w-full overflow-hidden rounded-full bg-white/20 transition-[height] duration-150 group-hover:h-1.5">
            <div
              className="absolute inset-y-0 left-0 bg-white/30"
              style={{ width: `${bufferedPct}%` }}
            />
            <div
              className="absolute inset-y-0 left-0 bg-[#6366f1]"
              style={{ width: `${progressPct}%` }}
            />
          </div>
          <div
            style={{ left: `${progressPct}%` }}
            className="pointer-events-none absolute h-3.5 w-3.5 -translate-x-1/2 rounded-full bg-[#6366f1] opacity-0 ring-2 ring-white transition-opacity group-hover:opacity-100"
          />
        </div>

        {/* Transport & utility row */}
        <div className="flex items-center justify-between gap-4">
          <div className="flex items-center gap-3">
            <button
              type="button"
              onClick={togglePlayPause}
              aria-label={playing ? "Pause" : "Play"}
              className="flex h-9 w-9 items-center justify-center rounded-lg text-white hover:bg-white/15"
            >
              {playing ? (
                <Pause className="h-4.5 w-4.5 fill-current" />
              ) : (
                <Play className="h-4.5 w-4.5 fill-current" />
              )}
            </button>

            <button
              type="button"
              onClick={() => seekRelative(-10)}
              aria-label="Rewind 10 seconds"
              className="flex h-9 w-9 items-center justify-center rounded-lg text-zinc-200 hover:bg-white/15 hover:text-white"
            >
              <RotateCcw className="h-4 w-4" />
            </button>

            <button
              type="button"
              onClick={() => seekRelative(10)}
              aria-label="Forward 10 seconds"
              className="flex h-9 w-9 items-center justify-center rounded-lg text-zinc-200 hover:bg-white/15 hover:text-white"
            >
              <RotateCw className="h-4 w-4" />
            </button>

            {/* Volume */}
            <div className="flex items-center gap-2">
              <button
                type="button"
                onClick={toggleMute}
                aria-label={muted ? "Unmute" : "Mute"}
                className="flex h-9 w-9 items-center justify-center rounded-lg text-zinc-200 hover:bg-white/15 hover:text-white"
              >
                {muted || volume === 0 ? (
                  <VolumeX className="h-4 w-4" />
                ) : (
                  <Volume2 className="h-4 w-4" />
                )}
              </button>
              <input
                type="range"
                min={0}
                max={1}
                step={0.02}
                aria-label="Volume"
                value={muted ? 0 : volume}
                onChange={(e) => changeVolume(Number(e.target.value))}
                className="h-1.5 w-20 cursor-pointer accent-[#6366f1]"
              />
            </div>

            <span className="ml-1 font-mono text-[12px] text-zinc-200 tabular-nums">
              {formatSeconds(currentTime)}
              {duration > 0 ? ` / ${formatSeconds(duration)}` : ""}
            </span>
          </div>

          <div className="flex items-center gap-2">
            {episodes.length > 0 && (
              <div className="relative">
                <button
                  type="button"
                  onClick={() =>
                    setActiveMenu((prev) => (prev === "episodes" ? null : "episodes"))
                  }
                  aria-expanded={activeMenu === "episodes"}
                  className={`inline-flex h-9 items-center gap-1.5 rounded-lg border px-3 text-[12px] font-medium transition-colors ${
                    activeMenu === "episodes"
                      ? "border-indigo-400/50 bg-indigo-500/30 text-white"
                      : "border-white/15 bg-white/10 text-white hover:bg-white/20"
                  }`}
                >
                  <ListVideo className="h-3.5 w-3.5 text-indigo-400" />
                  <span>Episodes</span>
                </button>

                {activeMenu === "episodes" && (
                  <PlayerEpisodesMenu
                    episodes={mergedEpisodes}
                    currentEpisodeKey={request.episodeKey}
                    loadingEpisodeKey={loadingEpisodeKey}
                    disabled={loadingEpisodeKey !== null}
                    onSelectEpisode={(ep) => void handleSelectEpisode(ep, false)}
                    onClose={() => setActiveMenu(null)}
                  />
                )}
              </div>
            )}

            {nextEpisode && (
              <button
                type="button"
                disabled={loadingEpisodeKey !== null}
                onClick={() => void handlePlayNextEpisode()}
                className="inline-flex h-9 items-center gap-1.5 rounded-lg border border-white/15 bg-white/10 px-3 text-[12px] font-medium text-white hover:bg-white/20 disabled:opacity-60"
              >
                <span>
                  {loadingEpisodeKey === nextEpisode.episodeKey
                    ? "Loading..."
                    : `Next (${formatEpisodeBadge(nextEpisode)})`}
                </span>
                <SkipForward className="h-3.5 w-3.5" />
              </button>
            )}

            <button
              type="button"
              onClick={() => void toggleFullscreen()}
              aria-label={isFullscreen ? "Exit fullscreen" : "Enter fullscreen"}
              className="flex h-9 w-9 items-center justify-center rounded-lg text-zinc-200 hover:bg-white/15 hover:text-white"
            >
              {isFullscreen ? (
                <Minimize className="h-4.5 w-4.5" />
              ) : (
                <Maximize className="h-4.5 w-4.5" />
              )}
            </button>
          </div>
        </div>
      </div>
      {upNextCountdown !== null && nextEpisode && (
        <div
          role="dialog"
          aria-label="Up next episode"
          className="pointer-events-auto absolute right-5 bottom-24 z-30 flex max-w-sm items-center gap-3 rounded-xl border border-indigo-500/40 bg-[#111114]/95 p-3.5 shadow-2xl backdrop-blur-md"
        >
          <div className="min-w-0 flex-1">
            <p className="text-[11px] font-semibold uppercase tracking-wider text-indigo-300">
              Up Next in {upNextCountdown}s
            </p>
            <p className="mt-0.5 truncate text-[13px] font-medium text-[#fafafa]">
              {nextEpisode.title || formatEpisodeBadge(nextEpisode)}
            </p>
          </div>
          <button
            type="button"
            onClick={() => setUpNextCountdown(null)}
            className="h-8 rounded-lg border border-[#27272a] bg-[#18181b] px-2.5 text-[11px] font-medium text-[#a1a1aa] hover:text-[#fafafa]"
          >
            Cancel
          </button>
          <button
            type="button"
            onClick={() => {
              setUpNextCountdown(null);
              void handlePlayNextEpisode();
            }}
            className="h-8 rounded-lg bg-[#6366f1] px-3 text-[11px] font-semibold text-white hover:bg-[#4f46e5]"
          >
            Play Now
          </button>
        </div>
      )}
    </div>
  );
}
