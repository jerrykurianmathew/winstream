import { getCurrentWindow } from "@tauri-apps/api/window";
import Hls, { type ErrorData, type Level } from "hls.js";
import {
  ArrowLeft,
  Check,
  ExternalLink,
  Gauge,
  ListVideo,
  Loader2,
  Maximize,
  Minimize,
  Pause,
  Play,
  RotateCcw,
  RotateCw,
  SkipForward,
  SlidersHorizontal,
  Subtitles,
  Volume2,
  VolumeX,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { formatSeconds } from "../lib/format";
import { sortSourcesByAudioPreference } from "../lib/languages";
import { isAndroidPlatform } from "../lib/platform";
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

type ActiveMenu = "quality" | "subtitles" | "speed" | "episodes" | null;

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

  const [hlsLevels, setHlsLevels] = useState<{ index: number; label: string; height: number }[]>([]);
  const [selectedHlsLevel, setSelectedHlsLevel] = useState<number>(-1); // -1 = Auto
  const [activeAbrHeight, setActiveAbrHeight] = useState<number | null>(null);

  const [playing, setPlaying] = useState(false);
  const [buffering, setBuffering] = useState(true);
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
  const [liveEpProgress, setLiveEpProgress] = useState<
    Record<string, { positionSecs: number; durationSecs: number; completed: boolean }>
  >({});

  const request = activePlayback?.request ?? null;
  const sources = activePlayback?.sources ?? [];
  const episodes = activePlayback?.episodes ?? [];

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
  }, [request?.pluginId, request?.itemId]);

  const nextEpisode = useMemo<EpisodeDetail | null>(() => {
    if (!request?.episodeKey || episodes.length === 0) return null;
    const idx = episodes.findIndex((e) => e.episodeKey === request.episodeKey);
    if (idx >= 0 && idx + 1 < episodes.length) {
      return episodes[idx + 1] ?? null;
    }
    return null;
  }, [episodes, request?.episodeKey]);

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
    void flushProgress({ paused: true });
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
  }, [closeBuiltInPlayer, flushProgress]);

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
    setActiveExtSubIdx(-1);
    setCurrentTime(request?.resumeSecs ?? 0);
    setDuration(0);
    setBufferedEnd(0);
  }, [request?.streamUrl, request?.episodeKey]);

  // Record launch in watch history + Simkl scrobble start
  useEffect(() => {
    if (!request) return;
    void recordPlaybackStart(request).catch(() => {});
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

    if (isHls && Hls.isSupported()) {
      const hls = new Hls({
        enableWorker: true,
        lowLatencyMode: request.category === "live",
        startPosition: startPos,
        backBufferLength: 30,
        maxBufferLength: 30,
      });
      hlsRef.current = hls;

      hls.on(Hls.Events.MANIFEST_PARSED, (_evt, data) => {
        const uniqueHeights = new Map<number, { index: number; label: string; height: number }>();
        data.levels.forEach((lvl: Level, idx: number) => {
          const h = lvl.height || Math.round((lvl.bitrate || 0) / 1000);
          const label = lvl.height ? `${lvl.height}p` : `${Math.round(lvl.bitrate / 1000)} kbps`;
          uniqueHeights.set(h, { index: idx, label, height: lvl.height || 0 });
        });
        const sorted = Array.from(uniqueHeights.values()).sort((a, b) => b.height - a.height);
        setHlsLevels(sorted);
        setHlsSubTracks(
          hls.subtitleTracks.map((t, idx) => ({
            id: idx,
            name: t.name || t.lang || `Subtitle ${idx + 1}`,
          }))
        );
        void video.play().catch(() => {
          setBuffering(false);
        });
      });

      hls.on(Hls.Events.LEVEL_SWITCHED, (_evt, data) => {
        const lvl = hls.levels[data.level];
        if (lvl?.height) {
          setActiveAbrHeight(lvl.height);
        }
      });

      hls.on(Hls.Events.SUBTITLE_TRACKS_UPDATED, (_evt, data) => {
        setHlsSubTracks(
          data.subtitleTracks.map((t, idx) => ({
            id: idx,
            name: t.name || t.lang || `Subtitle ${idx + 1}`,
          }))
        );
      });

      hls.on(Hls.Events.ERROR, (_evt, data: ErrorData) => {
        if (!data.fatal) return;
        const looksLikeExtensionlessNonM3u8 =
          !/\.m3u8?($|\?)/i.test(request.streamUrl) &&
          (data.details === Hls.ErrorDetails.MANIFEST_PARSING_ERROR ||
            data.details === Hls.ErrorDetails.MANIFEST_INCOMPATIBLE_CODECS_ERROR);
        if (looksLikeExtensionlessNonM3u8 && engineOverride === "auto") {
          setEngineOverride("native");
          return;
        }
        if (data.type === Hls.ErrorTypes.MEDIA_ERROR) {
          hls.recoverMediaError();
          return;
        }
        if (data.type === Hls.ErrorTypes.NETWORK_ERROR && !resolvedSource.viaProxy) {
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
          rawDiag && !rawDiag.startsWith("<")
            ? ` — ${rawDiag.slice(0, 180)}.`
            : ".";
        const retryHint = isAndroidPlatform()
          ? "Try another source or Retry Stream."
          : "Try Open in mpv for native codec support.";
        setErrorMsg(
          `Stream error (${data.details}${statusHint}${modeHint})${diagHint} ${retryHint}`
        );
      });

      hls.loadSource(resolvedSource.url);
      hls.attachMedia(video);
    } else {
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
    }

    return () => {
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
    const curPos = videoRef.current?.currentTime ?? currentTime;
    const nextReq: PlayRequest = {
      ...request,
      streamUrl: src.url,
      streamType: src.streamType,
      quality: src.quality,
      headers: src.headers,
      subtitles: src.subtitles,
      resumeSecs: curPos >= 10 ? curPos : undefined,
    };
    setActiveMenu(null);
    openBuiltInPlayer({
      request: nextReq,
      sources,
      episodes,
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
      if (!endedPrev) {
        showOsd(`Loading ${ep.episodeKey}...`);
      }
      try {
        let epSources = ep.sources;
        if (epSources.length === 0) {
          const res = await resolveMediaStreams(
            request.pluginId,
            request.itemId,
            request.category,
            ep.stremioVideoId,
            activePlayback?.stremioType
          );
          epSources = res.sources;
        }
        epSources = sortSourcesByAudioPreference(
          epSources,
          settings.audioPreference,
          settings.preferredAudioLang
        );
        const src = epSources[0];
        if (!src) {
          if (!endedPrev) {
            showOsd(`No playable stream for ${ep.episodeKey}`);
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
          showOsd(`Failed to load ${ep.episodeKey}`);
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
  const hasSubs = hlsSubTracks.length > 0 || resolvedSubs.length > 0;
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
        onPlaying={() => setBuffering(false)}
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
            void handlePlayNextEpisode();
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
          const isAndroid = isAndroidPlatform();
          const engineName = isAndroid ? "Android WebView" : "WebView2";
          const actionHint = isAndroid
            ? "Try another source or Retry Stream."
            : "Click Open in mpv for full hardware codec support.";
          if (code === 3) {
            setErrorMsg(
              `${engineName} could not decode this stream's video/audio codec (e.g. HEVC/H.265 or Dolby AC3/EAC3). ${actionHint}`
            );
          } else if (code === 4) {
            setErrorMsg(
              isAndroid
                ? `Unsupported container or codec in ${engineName} (e.g. MKV, HEVC, or EAC3). Try another source or Retry Stream.`
                : `Unsupported container or codec in ${engineName} (e.g. MKV, HEVC, or EAC3). Click Open in mpv for native playback.`
            );
          } else if (code === 2) {
            setErrorMsg(
              isAndroid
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
                      `Unsupported container or codec in WebView2 (${ct}). Click Open in mpv for native playback.`
                    );
                  }
                }
              })
              .catch(() => {
                // Keep initial MediaError fallback message cleanly
              });
          }
        }}
        className="absolute inset-0 h-full w-full object-contain"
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
                  {request.episodeKey}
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

          {hasSubs && (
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

              {activeMenu === "subtitles" && (
                <div className="absolute top-11 right-0 z-30 w-52 rounded-xl border border-[#27272a] bg-[#18181b] p-2 shadow-2xl">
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
                </div>
              )}
            </div>
          )}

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

          {!isAndroidPlatform() && (
            <button
              type="button"
              onClick={() => void handleHandoffMpv()}
              title="Hand off playback to external mpv at current timestamp"
              className="inline-flex h-9 items-center gap-1.5 rounded-lg border border-white/15 bg-black/55 px-3 text-[12px] font-medium text-white hover:bg-white/15"
            >
              <ExternalLink className="h-3.5 w-3.5 text-indigo-400" />
              <span>Open in mpv</span>
            </button>
          )}
        </div>
      </div>

      {/* Center overlay: spinner, OSD pill, center transport, or error recovery */}
      <div className="pointer-events-none relative z-10 flex flex-1 items-center justify-center">
        {errorMsg ? (
          <div
            onClick={(e) => e.stopPropagation()}
            className="pointer-events-auto mx-4 max-w-md rounded-xl border border-[#27272a] bg-[#18181b]/95 p-6 text-center shadow-2xl"
          >
            <h3 className="text-[15px] font-semibold text-[#fafafa]">Playback Issue</h3>
            <p className="mt-2 break-words [overflow-wrap:anywhere] text-[13px] leading-relaxed text-[#a1a1aa]">
              {errorMsg}
            </p>
            <div className="mt-5 flex items-center justify-center gap-2.5">
              <button
                type="button"
                onClick={() => {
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
              {!isAndroidPlatform() && (
                <button
                  type="button"
                  onClick={() => void handleHandoffMpv()}
                  className="inline-flex h-9 items-center gap-1.5 rounded-lg bg-[#6366f1] px-4 text-[12px] font-semibold text-white hover:bg-[#4f46e5]"
                >
                  <ExternalLink className="h-3.5 w-3.5" />
                  <span>Open in mpv</span>
                </button>
              )}
            </div>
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
                    : `Next (${nextEpisode.episodeKey})`}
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
    </div>
  );
}
