import { Window, getCurrentWindow } from "@tauri-apps/api/window";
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
import { fetchSkipTimes, saveTempSubtitleFile, type SkipInterval } from "../lib/features";
import { formatSeconds } from "../lib/format";
import {
  buildTrackDisplayLabels,
  formatLanguageName,
  formatTrackLabel,
  sortSourcesByAudioPreference,
  trackMatchesLanguageCode,
} from "../lib/languages";
import { useMediaSession } from "../lib/mediaSession";
import {
  MAX_AUTO_FAILOVER_ATTEMPTS,
  extractSourceHost,
  formatShortSourceLabel,
  getMediaItemFailoverScopeKey,
  pickNextFallbackSource,
} from "../lib/sourceFailover";
import { extractChapterSkipIntervals } from "../lib/subtitles";
import {
  DEFAULT_SUBTITLE_STYLE,
  SUBTITLE_BG_OPTIONS,
  SUBTITLE_COLOR_OPTIONS,
  SUBTITLE_EDGE_OPTIONS,
  SUBTITLE_POSITION_OPTIONS,
  SUBTITLE_SIZE_OPTIONS,
  loadSubtitleStyle,
  saveSubtitleStyle,
  toMpvSubtitleStyle,
  type SubtitleStylePrefs,
} from "../lib/subtitleStyle";
import {
  getEmbeddedMpvState,
  handoffEmbeddedMpvExternal,
  onEmbeddedMpvState,
  resolveMediaStreams,
  sendEmbeddedMpvCommand,
  startEmbeddedMpv,
  stopEmbeddedMpv,
  syncEmbeddedMpvBounds,
  toggleEmbeddedMpvFullscreen,
  updateSettings,
} from "../lib/tauri";
import type {
  AudioPreference,
  EmbeddedMpvSnapshot,
  EpisodeDetail,
  StreamSource,
} from "../types/media";
import { PlayerEpisodesMenu } from "./PlayerEpisodesMenu";

type ActiveMenu = "sources" | "audio" | "subtitles" | "speed" | "episodes" | null;

const SPEED_OPTIONS = [0.5, 0.75, 1, 1.25, 1.5, 2];

export function EmbeddedMpvHud() {
  const [snapshot, setSnapshot] = useState<EmbeddedMpvSnapshot | null>(null);
  const [hudVisible, setHudVisible] = useState(true);
  const [activeMenu, setActiveMenu] = useState<ActiveMenu>(null);
  const [osdText, setOsdText] = useState<string | null>(null);
  const [isScrubbing, setIsScrubbing] = useState(false);
  const [scrubPreviewSecs, setScrubPreviewSecs] = useState<number | null>(null);
  const [optimisticTime, setOptimisticTime] = useState<number | null>(null);
  const [hoverTime, setHoverTime] = useState<{ pct: number; secs: number } | null>(null);
  const [switchingAction, setSwitchingAction] = useState(false);
  const [loadingEpisodeKey, setLoadingEpisodeKey] = useState<string | null>(null);
  const [audioModeOverride, setAudioModeOverride] = useState<AudioPreference | null>(null);
  const [isPinned, setIsPinned] = useState(false);
  const [aniskipIntervals, setAniskipIntervals] = useState<SkipInterval[]>([]);
  const [hasStartedPlayback, setHasStartedPlayback] = useState(false);
  const [failedSourceUrls, setFailedSourceUrls] = useState<Set<string>>(() => new Set());
  const [autoFailoverStatus, setAutoFailoverStatus] = useState<string | null>(null);
  const [searchingMoreSources, setSearchingMoreSources] = useState(false);

  const hideTimerRef = useRef<number | null>(null);
  const osdTimerRef = useRef<number | null>(null);
  const optimisticSeekTimerRef = useRef<number | null>(null);
  const scrubBarRef = useRef<HTMLDivElement | null>(null);
  const subFileInputRef = useRef<HTMLInputElement | null>(null);
  const [subStyle, setSubStyle] = useState<SubtitleStylePrefs>(() => loadSubtitleStyle());
  const appliedStyleSessionRef = useRef<string | null>(null);
  const autoSkippedRef = useRef<Set<string>>(new Set());
  const autoAdvancedSessionRef = useRef<string | null>(null);
  const hadPlaybackProgressRef = useRef<boolean>(false);
  const hasStartedPlaybackRef = useRef<boolean>(false);
  const triedSourceUrlsRef = useRef<Set<string>>(new Set());
  const autoFailoverCountRef = useRef<number>(0);
  const failoverHandledSessionRef = useRef<string | null>(null);
  const skipAutoFailoverNextRef = useRef<boolean>(false);
  const autoSearchedMoreRef = useRef<boolean>(false);
  const findMoreSourcesRef = useRef<(isAuto?: boolean) => Promise<void>>(async () => {});
  const selectedAudioTrackRef = useRef<{ id: number; lang?: string; title?: string } | null>(null);
  const pendingRestoreAudioRef = useRef<{
    targetSessionPrevId: string;
    track: { id: number; lang?: string; title?: string };
  } | null>(null);

  const clearOptimisticSeek = useCallback(() => {
    if (optimisticSeekTimerRef.current) {
      window.clearTimeout(optimisticSeekTimerRef.current);
      optimisticSeekTimerRef.current = null;
    }
    setOptimisticTime(null);
  }, []);

  const applyOptimisticSeek = useCallback((targetSecs: number) => {
    setOptimisticTime(targetSecs);
    if (optimisticSeekTimerRef.current) {
      window.clearTimeout(optimisticSeekTimerRef.current);
    }
    optimisticSeekTimerRef.current = window.setTimeout(() => {
      optimisticSeekTimerRef.current = null;
      setOptimisticTime(null);
    }, 700);
  }, []);

  useEffect(() => {
    return () => {
      if (osdTimerRef.current) window.clearTimeout(osdTimerRef.current);
      if (optimisticSeekTimerRef.current) window.clearTimeout(optimisticSeekTimerRef.current);
    };
  }, []);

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
    if (
      snapshot?.playing &&
      !snapshot.buffering &&
      !switchingAction &&
      !activeMenu &&
      !isScrubbing &&
      !snapshot.errorMsg
    ) {
      hideTimerRef.current = window.setTimeout(() => {
        setHudVisible(false);
      }, 2600);
    }
  }, [activeMenu, isScrubbing, snapshot?.buffering, snapshot?.errorMsg, snapshot?.playing, switchingAction]);

  useEffect(() => {
    bumpHud();
    return () => {
      if (hideTimerRef.current) window.clearTimeout(hideTimerRef.current);
    };
  }, [bumpHud]);

  // Hydrate initial snapshot and listen to real-time mpv IPC property updates
  useEffect(() => {
    let cleanup: (() => void) | undefined;
    let cancelled = false;
    let receivedEvent = false;

    void (async () => {
      try {
        const stopListening = await onEmbeddedMpvState((next) => {
          if (!cancelled) {
            receivedEvent = true;
            setSnapshot(next);
          }
        });
        if (cancelled) {
          stopListening();
          return;
        }
        cleanup = stopListening;
        const initial = await getEmbeddedMpvState();
        if (!cancelled && initial && !receivedEvent) {
          setSnapshot(initial);
        }
        if (!cancelled) {
          void syncEmbeddedMpvBounds().catch(() => {});
        }
      } catch {
        // Ignore if HUD closed mid-mount
      }
    })();

    return () => {
      cancelled = true;
      cleanup?.();
    };
  }, []);

  // Fallback poll while buffering or missing duration so the HUD never stays stuck if an IPC event is missed
  const needsStatePoll =
    !snapshot ||
    (!snapshot.errorMsg && (snapshot.buffering || snapshot.duration <= 0));

  useEffect(() => {
    if (!needsStatePoll) return;
    let cancelled = false;
    const timer = window.setInterval(() => {
      void getEmbeddedMpvState()
        .then((next) => {
          if (cancelled || !next) return;
          setSnapshot((prev) => {
            if (!prev) return next;
            if (
              next.sessionId !== prev.sessionId ||
              next.buffering !== prev.buffering ||
              next.duration !== prev.duration ||
              next.currentTime !== prev.currentTime ||
              next.errorMsg !== prev.errorMsg ||
              next.playing !== prev.playing
            ) {
              return next;
            }
            return prev;
          });
        })
        .catch(() => {
          // Ignore transient poll errors while window is closing
        });
    }, 1000);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [needsStatePoll]);

  const nextEpisode = useMemo<EpisodeDetail | null>(
    () => findNextEpisode(snapshot?.episodes ?? [], snapshot?.request.episodeKey),
    [snapshot?.episodes, snapshot?.request.episodeKey]
  );

  const audioLabels = useMemo(
    () => buildTrackDisplayLabels(snapshot?.audioTracks ?? [], "Track"),
    [snapshot?.audioTracks]
  );

  const subtitleLabels = useMemo(
    () => buildTrackDisplayLabels(snapshot?.subtitleTracks ?? [], "Subtitle"),
    [snapshot?.subtitleTracks]
  );

  const sendCmd = useCallback(
    (command: Parameters<typeof sendEmbeddedMpvCommand>[0]) => {
      void sendEmbeddedMpvCommand(command).catch((err) => {
        const msg = err instanceof Error ? err.message : String(err);
        showOsd(msg ? `Player command failed: ${msg.slice(0, 60)}` : "Player command failed");
      });
    },
    [showOsd]
  );

  const applySubStyleToMpv = useCallback(
    (next: SubtitleStylePrefs) => {
      sendCmd({ type: "setSubtitleStyle", ...toMpvSubtitleStyle(next) });
    },
    [sendCmd]
  );

  const updateSubStyle = useCallback(
    (patch: Partial<SubtitleStylePrefs>) => {
      setSubStyle((prev) => {
        const next = { ...prev, ...patch };
        saveSubtitleStyle(next);
        applySubStyleToMpv(next);
        return next;
      });
    },
    [applySubStyleToMpv]
  );

  useEffect(() => {
    const sid = snapshot?.sessionId;
    if (!sid || appliedStyleSessionRef.current === sid) return;
    appliedStyleSessionRef.current = sid;
    applySubStyleToMpv(subStyle);
  }, [applySubStyleToMpv, snapshot?.sessionId, subStyle]);

  const togglePlayPause = useCallback(() => {
    if (!snapshot) return;
    sendCmd({ type: "togglePause" });
    showOsd(snapshot.playing ? "Paused" : "Playing");
    bumpHud();
  }, [bumpHud, sendCmd, showOsd, snapshot]);

  const seekRelative = useCallback(
    (deltaSecs: number) => {
      sendCmd({ type: "seekRelative", deltaSecs });
      showOsd(deltaSecs > 0 ? `+${deltaSecs}s` : `${deltaSecs}s`);
      bumpHud();
    },
    [bumpHud, sendCmd, showOsd]
  );

  const changeVolume = useCallback(
    (nextVol: number) => {
      const clamped = Math.max(0, Math.min(1, nextVol));
      sendCmd({ type: "setVolume", volume: clamped });
      showOsd(`Volume ${Math.round(clamped * 100)}%`);
      bumpHud();
    },
    [bumpHud, sendCmd, showOsd]
  );

  const toggleMute = useCallback(() => {
    if (!snapshot) return;
    sendCmd({ type: "toggleMute" });
    showOsd(
      snapshot.muted ? `Volume ${Math.round(snapshot.volume * 100)}%` : "Muted"
    );
    bumpHud();
  }, [bumpHud, sendCmd, showOsd, snapshot]);

  const handleToggleFullscreen = useCallback(async () => {
    try {
      const next = await toggleEmbeddedMpvFullscreen();
      showOsd(next ? "Fullscreen" : "Windowed");
      bumpHud();
    } catch {
      // Ignore outside Tauri container
    }
  }, [bumpHud, showOsd]);

  const handleClose = useCallback(async () => {
    try {
      await stopEmbeddedMpv();
    } catch {
      // Ignore
    }
  }, []);

  const handleHandoffExternal = useCallback(async () => {
    try {
      await handoffEmbeddedMpvExternal();
    } catch {
      // Ignore
    }
  }, []);

  const handleTogglePin = useCallback(async () => {
    const next = !isPinned;
    try {
      await getCurrentWindow().setAlwaysOnTop(next);
      const mainWin = await Window.getByLabel("main");
      if (mainWin) await mainWin.setAlwaysOnTop(next);
      setIsPinned(next);
      showOsd(next ? "Pinned on top" : "Unpinned");
    } catch {
      // Ignore outside Tauri container
    }
  }, [isPinned, showOsd]);

  const handleLocalSubtitleFile = useCallback(
    async (file: File) => {
      try {
        const text = await file.text();
        const savedPath = await saveTempSubtitleFile(file.name, text);
        sendCmd({ type: "addSubtitleFile", path: savedPath });
        setActiveMenu(null);
        showOsd(`Loaded sub: ${file.name}`);
      } catch (err: unknown) {
        showOsd(err instanceof Error ? err.message : "Subtitle load failed");
      }
    },
    [sendCmd, showOsd]
  );

  // Fetch AniSkip intervals when MAL ID + episode number are available
  const malId = snapshot?.request.externalIds?.malId;
  const epNum = snapshot?.request.episodeNumber;
  const sessionDuration = snapshot?.duration ?? 0;
  const sessionDurationRef = useRef(sessionDuration);
  sessionDurationRef.current = sessionDuration;
  useEffect(() => {
    autoSkippedRef.current.clear();
    setAniskipIntervals([]);
    if (!malId || !epNum) return;
    let cancelled = false;
    const dur = sessionDurationRef.current;
    void fetchSkipTimes(malId, epNum, dur > 10 ? dur : undefined)
      .then((res) => {
        if (!cancelled) setAniskipIntervals(res);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [malId, epNum, snapshot?.sessionId]);

  const skipIntervals = useMemo(() => {
    if (aniskipIntervals.length > 0) return aniskipIntervals;
    return extractChapterSkipIntervals(snapshot?.chapters, snapshot?.duration ?? 0);
  }, [aniskipIntervals, snapshot?.chapters, snapshot?.duration]);

  const currentPlaybackTime = snapshot?.currentTime ?? null;
  const activeSkipInterval = useMemo<SkipInterval | null>(() => {
    if (currentPlaybackTime === null) return null;
    return (
      skipIntervals.find(
        (iv) => currentPlaybackTime >= iv.startSecs && currentPlaybackTime < iv.endSecs - 1.5
      ) ?? null
    );
  }, [skipIntervals, currentPlaybackTime]);

  useEffect(() => {
    if (!activeSkipInterval || !snapshot?.autoSkipIntro || !snapshot.playing) return;
    const key = `${snapshot.sessionId}:${activeSkipInterval.kind}:${activeSkipInterval.startSecs}`;
    if (autoSkippedRef.current.has(key)) return;
    autoSkippedRef.current.add(key);
    sendCmd({ type: "seekAbsolute", positionSecs: activeSkipInterval.endSecs });
    applyOptimisticSeek(activeSkipInterval.endSecs);
    showOsd(activeSkipInterval.label.replace("Skip ", "Skipped "));
  }, [activeSkipInterval, applyOptimisticSeek, sendCmd, showOsd, snapshot?.autoSkipIntro, snapshot?.playing, snapshot?.sessionId]);

  const effectiveAudioMode: AudioPreference =
    audioModeOverride ?? snapshot?.audioPreference ?? "sub";

  // Restore manually chosen audio track after a quality or episode switch spawns a new mpv session
  useEffect(() => {
    const pending = pendingRestoreAudioRef.current;
    if (!pending || !snapshot || snapshot.audioTracks.length === 0) return;
    if (snapshot.sessionId === pending.targetSessionPrevId) return;

    const want = pending.track;
    const byLang = want.lang
      ? snapshot.audioTracks.find((t) => trackMatchesLanguageCode(t, want.lang!))
      : undefined;
    const byTitle = want.title
      ? snapshot.audioTracks.find(
          (t) => t.title?.trim().toLowerCase() === want.title!.trim().toLowerCase()
        )
      : undefined;
    const byId = snapshot.audioTracks.find((t) => t.id === want.id);
    const matched = byLang ?? byTitle ?? byId;
    if (matched) {
      selectedAudioTrackRef.current = {
        id: matched.id,
        lang: matched.lang,
        title: matched.title,
      };
      if (!matched.selected) {
        sendCmd({ type: "setAudioTrack", id: matched.id });
      }
    }
    pendingRestoreAudioRef.current = null;
  }, [sendCmd, snapshot]);

  const handleSwitchAudioMode = useCallback(
    (nextMode: AudioPreference) => {
      if (!snapshot || nextMode === effectiveAudioMode) return;
      setAudioModeOverride(nextMode);
      void updateSettings({ audioPreference: nextMode }).catch(() => {});

      if (nextMode === "dub") {
        const dubAudio = snapshot.audioTracks.find((t) =>
          trackMatchesLanguageCode(t, snapshot.preferredAudioLang)
        );
        if (dubAudio) {
          selectedAudioTrackRef.current = {
            id: dubAudio.id,
            lang: dubAudio.lang,
            title: dubAudio.title,
          };
          if (!dubAudio.selected) {
            sendCmd({ type: "setAudioTrack", id: dubAudio.id });
          }
          sendCmd({ type: "setSubtitleTrack", id: null });
          showOsd("Mode: Dub");
        } else {
          sendCmd({ type: "setSubtitleTrack", id: null });
          showOsd(`Dub (${snapshot.preferredAudioLang.toUpperCase()}) not found · Subtitles Off`);
        }
      } else {
        if (snapshot.audioTracks.length > 1) {
          const isAnime = snapshot.request.category === "anime";
          const jaAudio = isAnime
            ? snapshot.audioTracks.find((t) => trackMatchesLanguageCode(t, "ja"))
            : undefined;
          const originalTagged = snapshot.audioTracks.find((t) =>
            /\borig(?:inal)?\b/i.test(t.title ?? "")
          );
          const nonDubAudio = snapshot.audioTracks.find(
            (t) => !trackMatchesLanguageCode(t, snapshot.preferredAudioLang)
          );
          const targetAudio = jaAudio ?? originalTagged ?? nonDubAudio ?? snapshot.audioTracks[0];
          if (targetAudio) {
            selectedAudioTrackRef.current = {
              id: targetAudio.id,
              lang: targetAudio.lang,
              title: targetAudio.title,
            };
            if (!targetAudio.selected) {
              sendCmd({ type: "setAudioTrack", id: targetAudio.id });
            }
          }
        }
        if (
          snapshot.preferredSubtitleLang !== "off" &&
          snapshot.subtitleTracks.length > 0
        ) {
          const targetSub =
            snapshot.subtitleTracks.find((t) =>
              trackMatchesLanguageCode(t, snapshot.preferredSubtitleLang)
            ) ?? snapshot.subtitleTracks[0];
          if (targetSub && !targetSub.selected) {
            sendCmd({ type: "setSubtitleTrack", id: targetSub.id });
          }
        }
        showOsd("Mode: Sub");
      }
      bumpHud();
    },
    [bumpHud, effectiveAudioMode, sendCmd, showOsd, snapshot]
  );

  const handleSelectSource = useCallback(
    async (src: StreamSource) => {
      if (!snapshot || switchingAction) return;
      const activeAudio =
        selectedAudioTrackRef.current ??
        snapshot.audioTracks.find((t) => t.selected) ??
        null;
      if (activeAudio) {
        pendingRestoreAudioRef.current = {
          targetSessionPrevId: snapshot.sessionId,
          track: { id: activeAudio.id, lang: activeAudio.lang, title: activeAudio.title },
        };
      }
      skipAutoFailoverNextRef.current = true;
      setAutoFailoverStatus(null);
      setActiveMenu(null);
      setSwitchingAction(true);
      try {
        const nextSnap = await startEmbeddedMpv({
          request: {
            ...snapshot.request,
            streamUrl: src.url,
            streamType: src.streamType,
            quality: src.quality,
            headers: src.headers,
            subtitles: src.subtitles,
            resumeSecs:
              snapshot.currentTime >= 10
                ? snapshot.currentTime
                : snapshot.request.resumeSecs,
          },
          sources: snapshot.sources,
          episodes: snapshot.episodes,
          stremioType: snapshot.stremioType,
        });
        setSnapshot(nextSnap);
      } catch (err) {
        const msg = err instanceof Error ? err.message : "";
        showOsd(msg ? `Failed to switch source: ${msg.slice(0, 48)}` : "Failed to switch source");
      } finally {
        setSwitchingAction(false);
      }
    },
    [showOsd, snapshot, switchingAction]
  );

  const handleSelectEpisode = useCallback(
    async (ep: EpisodeDetail) => {
      if (!snapshot || switchingAction) return;
      if (ep.episodeKey === snapshot.request.episodeKey) {
        setActiveMenu(null);
        return;
      }
      const epBadge = formatEpisodeBadge(ep);
      setSwitchingAction(true);
      setLoadingEpisodeKey(ep.episodeKey);
      showOsd(`Loading ${epBadge}...`);
      try {
        let epSources = await resolveEpisodeStreamSources({
          pluginId: snapshot.request.pluginId,
          pluginName: snapshot.request.pluginName,
          itemId: snapshot.request.itemId,
          category: snapshot.request.category,
          episode: ep,
          stremioType: snapshot.stremioType,
        });
        epSources = sortSourcesByAudioPreference(
          epSources,
          effectiveAudioMode,
          snapshot.preferredAudioLang
        );
        const src = epSources[0];
        if (!src) {
          showOsd(`No playable stream for ${epBadge}`);
          return;
        }
        const activeAudio =
          selectedAudioTrackRef.current ??
          snapshot.audioTracks.find((t) => t.selected) ??
          null;
        if (activeAudio) {
          pendingRestoreAudioRef.current = {
            targetSessionPrevId: snapshot.sessionId,
            track: { id: activeAudio.id, lang: activeAudio.lang, title: activeAudio.title },
          };
        }
        setActiveMenu(null);
        await startEmbeddedMpv({
          request: {
            ...snapshot.request,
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
          episodes: snapshot.episodes,
          stremioType: snapshot.stremioType,
        });
      } catch (err) {
        const msg = err instanceof Error ? err.message : "";
        showOsd(msg ? `Failed to load ${epBadge}: ${msg.slice(0, 48)}` : `Failed to load ${epBadge}`);
      } finally {
        setLoadingEpisodeKey(null);
        setSwitchingAction(false);
      }
    },
    [effectiveAudioMode, showOsd, snapshot, switchingAction]
  );

  const handlePlayNextEpisode = useCallback(async () => {
    if (!nextEpisode) return;
    await handleSelectEpisode(nextEpisode);
  }, [handleSelectEpisode, nextEpisode]);

  useMediaSession({
    active: Boolean(snapshot?.active),
    title: snapshot?.request.title ?? "WinStream",
    artist: snapshot?.request.episodeTitle
      ? `${snapshot.request.episodeTitle} · ${snapshot.request.pluginName}`
      : snapshot?.request.pluginName,
    artworkUrl: snapshot?.request.posterUrl,
    playing: Boolean(snapshot?.playing),
    onPlay: () => {
      if (snapshot && !snapshot.playing) togglePlayPause();
    },
    onPause: () => {
      if (snapshot && snapshot.playing) togglePlayPause();
    },
    onSeekBackward: () => seekRelative(-10),
    onSeekForward: () => seekRelative(10),
    onNextTrack: nextEpisode ? () => void handlePlayNextEpisode() : undefined,
    onSeekTo: (secs) => {
      sendCmd({ type: "seekAbsolute", positionSecs: secs });
      applyOptimisticSeek(secs);
    },
  });

  // Track episode auto-advance on EOF cleanly
  useEffect(() => {
    if (!snapshot) return;
    if (snapshot.playing && snapshot.currentTime > 1 && snapshot.duration > 10) {
      if (snapshot.currentTime < snapshot.duration - 2) {
        hadPlaybackProgressRef.current = true;
      }
    }
    const atEof =
      hadPlaybackProgressRef.current &&
      snapshot.duration > 10 &&
      !snapshot.playing &&
      !snapshot.buffering &&
      !snapshot.errorMsg &&
      snapshot.currentTime >= snapshot.duration - 0.8;

    if (atEof && nextEpisode && autoAdvancedSessionRef.current !== snapshot.sessionId) {
      autoAdvancedSessionRef.current = snapshot.sessionId;
      hadPlaybackProgressRef.current = false;
      void handlePlayNextEpisode();
    }
  }, [handlePlayNextEpisode, nextEpisode, snapshot]);

  useEffect(() => {
    hadPlaybackProgressRef.current = false;
    hasStartedPlaybackRef.current = false;
    setHasStartedPlayback(false);
    clearOptimisticSeek();
    setAudioModeOverride(null);
  }, [clearOptimisticSeek, snapshot?.sessionId]);

  const failoverScopeKey = snapshot ? getMediaItemFailoverScopeKey(snapshot.request) : "";

  useEffect(() => {
    triedSourceUrlsRef.current = new Set();
    autoFailoverCountRef.current = 0;
    failoverHandledSessionRef.current = null;
    skipAutoFailoverNextRef.current = false;
    autoSearchedMoreRef.current = false;
    setFailedSourceUrls(new Set());
    setAutoFailoverStatus(null);
  }, [failoverScopeKey]);

  useEffect(() => {
    if (!snapshot) return;
    if (
      !snapshot.errorMsg &&
      !snapshot.buffering &&
      snapshot.playing &&
      (snapshot.duration > 0 || snapshot.currentTime > (snapshot.request.resumeSecs ?? 0) + 0.5)
    ) {
      if (!hasStartedPlaybackRef.current) {
        hasStartedPlaybackRef.current = true;
        setHasStartedPlayback(true);
      }
      setAutoFailoverStatus(null);
    }
  }, [snapshot]);

  useEffect(() => {
    if (!snapshot || !snapshot.errorMsg) return;
    if (failoverHandledSessionRef.current === snapshot.sessionId) return;
    failoverHandledSessionRef.current = snapshot.sessionId;

    const failedUrl = snapshot.request.streamUrl;
    triedSourceUrlsRef.current.add(failedUrl);
    setFailedSourceUrls((prev) => {
      if (prev.has(failedUrl)) return prev;
      const next = new Set(prev);
      next.add(failedUrl);
      return next;
    });

    if (skipAutoFailoverNextRef.current) {
      skipAutoFailoverNextRef.current = false;
      setAutoFailoverStatus(null);
      return;
    }

    if (
      !hasStartedPlaybackRef.current &&
      autoFailoverCountRef.current < MAX_AUTO_FAILOVER_ATTEMPTS &&
      snapshot.sources.length > 1 &&
      !switchingAction
    ) {
      const nextSrc = pickNextFallbackSource(
        snapshot.sources,
        failedUrl,
        triedSourceUrlsRef.current
      );
      if (nextSrc) {
        autoFailoverCountRef.current += 1;
        triedSourceUrlsRef.current.add(nextSrc.url);
        const attemptNum = Math.min(snapshot.sources.length, triedSourceUrlsRef.current.size);
        setAutoFailoverStatus(
          `Source failed — trying ${formatShortSourceLabel(nextSrc)} (${attemptNum}/${snapshot.sources.length})...`
        );
        setSwitchingAction(true);
        void startEmbeddedMpv({
          request: {
            ...snapshot.request,
            streamUrl: nextSrc.url,
            streamType: nextSrc.streamType,
            quality: nextSrc.quality,
            headers: nextSrc.headers,
            subtitles: nextSrc.subtitles,
            resumeSecs: snapshot.request.resumeSecs,
          },
          sources: snapshot.sources,
          episodes: snapshot.episodes,
          stremioType: snapshot.stremioType,
        })
          .then((nextSnap) => {
            setSnapshot(nextSnap);
          })
          .catch(() => {
            setAutoFailoverStatus(null);
          })
          .finally(() => {
            setSwitchingAction(false);
          });
        return;
      }
    }

    if (
      !hasStartedPlaybackRef.current &&
      !autoSearchedMoreRef.current &&
      !switchingAction &&
      !searchingMoreSources
    ) {
      autoSearchedMoreRef.current = true;
      void findMoreSourcesRef.current(true);
      return;
    }

    setAutoFailoverStatus(null);
  }, [searchingMoreSources, snapshot, switchingAction]);

  const nextUntriedSource = useMemo<StreamSource | null>(() => {
    if (!snapshot || snapshot.sources.length <= 1) return null;
    return pickNextFallbackSource(
      snapshot.sources,
      snapshot.request.streamUrl,
      failedSourceUrls
    );
  }, [failedSourceUrls, snapshot]);

  const handleFindMoreSources = useCallback(
    async (isAuto = false) => {
      if (!snapshot || searchingMoreSources || switchingAction) return;
      setSearchingMoreSources(true);
      setAutoFailoverStatus(
        isAuto
          ? "All initial sources failed — searching more plugins..."
          : "Searching other plugins for working streams..."
      );
      try {
        const hostSet = new Set<string>();
        const failedLabels = new Set<string>();
        const allFailedUrls = new Set(triedSourceUrlsRef.current);
        for (const u of failedSourceUrls) allFailedUrls.add(u);
        allFailedUrls.add(snapshot.request.streamUrl);
        for (const u of allFailedUrls) {
          const host = extractSourceHost(u);
          if (host) hostSet.add(host);
        }
        for (const src of snapshot.sources) {
          if (allFailedUrls.has(src.url)) {
            failedLabels.add(src.label);
          }
        }
        const currentEpVideoId = snapshot.request.episodeKey
          ? snapshot.episodes.find((e) => e.episodeKey === snapshot.request.episodeKey)
              ?.stremioVideoId
          : undefined;
        const resolved = await resolveMediaStreams(
          snapshot.request.pluginId,
          snapshot.request.itemId,
          snapshot.request.category,
          currentEpVideoId,
          snapshot.stremioType,
          {
            forceRefresh: true,
            excludeHosts: Array.from(hostSet),
            failedSourceLabels: Array.from(failedLabels),
          }
        );
        const sorted = sortSourcesByAudioPreference(
          resolved.sources,
          effectiveAudioMode,
          snapshot.preferredAudioLang
        );
        const fresh = sorted.filter(
          (s) => !allFailedUrls.has(s.url) && s.url !== snapshot.request.streamUrl
        );
        const firstFresh = fresh[0];
        if (!firstFresh) {
          setAutoFailoverStatus(null);
          if (!isAuto) {
            showOsd("No other working sources found right now");
          }
          return;
        }
        autoFailoverCountRef.current = 0;
        skipAutoFailoverNextRef.current = false;
        failoverHandledSessionRef.current = null;
        setAutoFailoverStatus("Found fresh source — connecting...");
        const nextSnap = await startEmbeddedMpv({
          request: {
            ...snapshot.request,
            streamUrl: firstFresh.url,
            streamType: firstFresh.streamType,
            quality: firstFresh.quality,
            headers: firstFresh.headers,
            subtitles: firstFresh.subtitles,
            resumeSecs:
              snapshot.currentTime >= 10
                ? snapshot.currentTime
                : snapshot.request.resumeSecs,
          },
          sources: fresh,
          episodes: snapshot.episodes,
          stremioType: snapshot.stremioType,
        });
        setSnapshot(nextSnap);
      } catch (err) {
        setAutoFailoverStatus(null);
        if (!isAuto) {
          const msg = err instanceof Error ? err.message : "";
          showOsd(msg ? `Search failed: ${msg.slice(0, 48)}` : "Search failed");
        }
      } finally {
        setSearchingMoreSources(false);
      }
    },
    [
      effectiveAudioMode,
      failedSourceUrls,
      searchingMoreSources,
      showOsd,
      snapshot,
      switchingAction,
    ]
  );

  useEffect(() => {
    findMoreSourcesRef.current = handleFindMoreSources;
  }, [handleFindMoreSources]);

  useEffect(() => {
    if (
      optimisticTime !== null &&
      snapshot &&
      Math.abs(snapshot.currentTime - optimisticTime) <= 1.5
    ) {
      clearOptimisticSeek();
    }
  }, [clearOptimisticSeek, optimisticTime, snapshot]);

  // Player-scoped keyboard shortcuts
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (!snapshot) return;
      if (
        e.key !== "Escape" &&
        (e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement)
      ) {
        return;
      }
      if (e.key === "Escape") {
        e.preventDefault();
        if (activeMenu) {
          setActiveMenu(null);
          return;
        }
        if (snapshot.isFullscreen) {
          void handleToggleFullscreen();
          return;
        }
        void handleClose();
        return;
      }

      switch (e.key.toLowerCase()) {
        case " ":
        case "k":
          e.preventDefault();
          togglePlayPause();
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
          changeVolume(snapshot.volume + 0.05);
          break;
        case "arrowdown":
          e.preventDefault();
          changeVolume(snapshot.volume - 0.05);
          break;
        case "m":
          e.preventDefault();
          toggleMute();
          break;
        case "f":
          e.preventDefault();
          void handleToggleFullscreen();
          break;
        case "c": {
          e.preventDefault();
          if (snapshot.subtitleTracks.length === 0) return;
          const activeSub = snapshot.subtitleTracks.find((t) => t.selected);
          if (activeSub) {
            sendCmd({ type: "setSubtitleTrack", id: null });
            showOsd("Subtitles: Off");
          } else {
            const first = snapshot.subtitleTracks[0];
            if (first) {
              sendCmd({ type: "setSubtitleTrack", id: first.id });
              showOsd(
                `Subtitles: ${subtitleLabels.get(first.id) ?? formatTrackLabel(first, "Subtitle")}`
              );
            }
          }
          break;
        }
      }
    };

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    activeMenu,
    changeVolume,
    handleClose,
    handleToggleFullscreen,
    seekRelative,
    sendCmd,
    showOsd,
    snapshot,
    subtitleLabels,
    toggleMute,
    togglePlayPause,
  ]);

  if (!snapshot || !snapshot.active) {
    return (
      <div className="flex h-screen w-screen flex-col items-center justify-center bg-[#09090b] px-6 text-center">
        <div className="flex h-14 w-14 items-center justify-center rounded-2xl border border-indigo-500/30 bg-indigo-500/10 text-indigo-400">
          <Loader2 className="h-7 w-7 animate-spin" />
        </div>
        <p className="mt-4 text-[13px] font-medium text-indigo-300">
          Connecting to player...
        </p>
      </div>
    );
  }

  const isInitialLoad =
    (snapshot.buffering &&
      snapshot.duration <= 0 &&
      !hasStartedPlayback &&
      !snapshot.errorMsg) ||
    switchingAction ||
    searchingMoreSources ||
    autoFailoverStatus !== null;
  const needsOpaqueBackdrop =
    isInitialLoad || Boolean(snapshot.errorMsg) || !hasStartedPlayback;

  const displayTime =
    isScrubbing && scrubPreviewSecs !== null
      ? scrubPreviewSecs
      : optimisticTime !== null
        ? optimisticTime
        : snapshot.currentTime;
  const duration = snapshot.duration;
  const progressPct = duration > 0 ? Math.min(100, (displayTime / duration) * 100) : 0;
  const bufferedPct =
    duration > 0 ? Math.min(100, (snapshot.bufferedEnd / duration) * 100) : 0;

  const clientXToSeconds = (clientX: number): number | null => {
    const bar = scrubBarRef.current;
    if (!bar || !Number.isFinite(duration) || duration <= 0) return null;
    const rect = bar.getBoundingClientRect();
    if (rect.width <= 0) return null;
    const pct = Math.max(0, Math.min(1, (clientX - rect.left) / rect.width));
    return pct * duration;
  };

  const selectedSub = snapshot.subtitleTracks.find((t) => t.selected);
  const selectedAudio = snapshot.audioTracks.find((t) => t.selected);

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label={`Playing ${snapshot.request.title}`}
      onMouseMove={bumpHud}
      onClick={() => {
        if (activeMenu) {
          setActiveMenu(null);
          return;
        }
        togglePlayPause();
      }}
      onDoubleClick={() => void handleToggleFullscreen()}
      className={`relative flex h-screen w-screen flex-col justify-between overflow-hidden transition-colors duration-200 select-none ${
        needsOpaqueBackdrop ? "bg-[#09090b]" : "bg-black/[0.01]"
      } ${hudVisible ? "cursor-default" : "cursor-none"}`}
    >
      {/* Top HUD */}
      <div
        onClick={(e) => e.stopPropagation()}
        onDoubleClick={(e) => e.stopPropagation()}
        className={`relative z-20 flex items-center justify-between gap-4 bg-gradient-to-b from-black/85 via-black/45 to-transparent px-6 pt-4 pb-8 transition-opacity duration-200 ${
          hudVisible ? "opacity-100" : "pointer-events-none opacity-0"
        }`}
      >
        <div className="flex min-w-0 items-center gap-3">
          <button
            type="button"
            onClick={() => void handleClose()}
            aria-label="Back to catalog"
            className="flex h-10 w-10 shrink-0 items-center justify-center rounded-xl border border-white/15 bg-black/55 text-white backdrop-blur-sm transition-colors hover:bg-white/15 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
          >
            <ArrowLeft className="h-5 w-5" />
          </button>

          <div className="min-w-0">
            <div className="flex items-center gap-2">
              <h2 className="truncate text-[16px] font-semibold text-white drop-shadow">
                {snapshot.request.title}
              </h2>
              {snapshot.request.episodeKey && (
                <span className="shrink-0 rounded-md border border-indigo-400/35 bg-indigo-500/25 px-2 py-0.5 font-mono text-[11px] font-semibold text-indigo-200">
                  {formatEpisodeBadge({
                    episodeKey: snapshot.request.episodeKey,
                    seasonNumber: snapshot.request.seasonNumber,
                    episodeNumber: snapshot.request.episodeNumber,
                    title: snapshot.request.episodeTitle,
                  })}
                </span>
              )}
            </div>
            <p className="truncate text-[12px] text-zinc-300 drop-shadow">
              {snapshot.request.episodeTitle ? `${snapshot.request.episodeTitle} · ` : ""}
              {snapshot.request.pluginName}
            </p>
          </div>
        </div>

        {/* Right HUD menus: Sub/Dub, Sources, Audio tracks, Subtitles, Speed, Pop-out */}
        <div className="relative flex shrink-0 items-center gap-2">
          {(snapshot.audioTracks.length > 1 || snapshot.subtitleTracks.length > 0) && (
            <div
              role="group"
              aria-label="Switch Sub or Dub mode"
              className="inline-flex h-9 items-center rounded-lg border border-white/15 bg-black/60 p-1"
            >
              {(["sub", "dub"] as AudioPreference[]).map((mode) => {
                const active = effectiveAudioMode === mode;
                return (
                  <button
                    key={mode}
                    type="button"
                    aria-pressed={active}
                    onClick={() => handleSwitchAudioMode(mode)}
                    className={`h-7 rounded-md px-2.5 text-[11px] font-semibold uppercase tracking-wide transition-colors ${
                      active
                        ? "bg-[#6366f1] text-white"
                        : "text-zinc-300 hover:text-white"
                    }`}
                  >
                    {mode}
                  </button>
                );
              })}
            </div>
          )}
          {snapshot.sources.length > 1 && (
            <div className="relative">
              <button
                type="button"
                onClick={() =>
                  setActiveMenu((prev) => (prev === "sources" ? null : "sources"))
                }
                className="inline-flex h-9 items-center gap-1.5 rounded-lg border border-white/15 bg-black/60 px-3 text-[12px] font-medium text-white hover:bg-white/15"
              >
                <SlidersHorizontal className="h-3.5 w-3.5 text-indigo-400" />
                <span>{snapshot.request.quality}</span>
              </button>

              {activeMenu === "sources" && (
                <div className="absolute top-11 right-0 z-30 max-h-72 w-64 overflow-y-auto rounded-xl border border-[#27272a] bg-[#18181b]/95 p-2 shadow-2xl backdrop-blur-md">
                  <p className="px-2 py-1 text-[11px] font-semibold uppercase tracking-wider text-[#71717a]">
                    Sources
                  </p>
                  {snapshot.sources.map((src, idx) => (
                    <button
                      key={`${src.label}-${idx}`}
                      type="button"
                      onClick={() => void handleSelectSource(src)}
                      className="flex w-full items-center justify-between gap-2 rounded-lg px-2.5 py-1.5 text-left text-[12px] text-[#fafafa] hover:bg-[#27272a]"
                    >
                      <span className="truncate">{src.label}</span>
                      {src.url === snapshot.request.streamUrl && (
                        <Check className="h-3.5 w-3.5 shrink-0 text-indigo-400" />
                      )}
                    </button>
                  ))}
                </div>
              )}
            </div>
          )}

          {snapshot.audioTracks.length > 0 && (
            <div className="relative">
              <button
                type="button"
                onClick={() => setActiveMenu((prev) => (prev === "audio" ? null : "audio"))}
                aria-label="Audio tracks"
                className="inline-flex h-9 items-center gap-1.5 rounded-lg border border-white/15 bg-black/60 px-3 text-[12px] font-medium text-white hover:bg-white/15"
              >
                <Languages className="h-3.5 w-3.5 text-indigo-400" />
                <span className="max-w-28 truncate">
                  {selectedAudio?.lang ? formatLanguageName(selectedAudio.lang) : "Audio"}
                </span>
              </button>

              {activeMenu === "audio" && (
                <div className="absolute top-11 right-0 z-30 max-h-72 w-56 overflow-y-auto rounded-xl border border-[#27272a] bg-[#18181b]/95 p-2 shadow-2xl backdrop-blur-md">
                  <p className="px-2 py-1 text-[11px] font-semibold uppercase tracking-wider text-[#71717a]">
                    Audio Track
                  </p>
                  {snapshot.audioTracks.map((trk) => {
                    const trackLabel = audioLabels.get(trk.id) ?? formatTrackLabel(trk, "Track");
                    return (
                      <button
                        key={`aid-${trk.id}`}
                        type="button"
                        onClick={() => {
                          selectedAudioTrackRef.current = {
                            id: trk.id,
                            lang: trk.lang,
                            title: trk.title,
                          };
                          sendCmd({ type: "setAudioTrack", id: trk.id });
                          setActiveMenu(null);
                          showOsd(`Audio: ${trackLabel}`);
                        }}
                        className="flex w-full items-center justify-between gap-2 rounded-lg px-2.5 py-1.5 text-left text-[12px] text-[#fafafa] hover:bg-[#27272a]"
                      >
                        <span className="truncate">{trackLabel}</span>
                        {trk.selected && (
                          <Check className="h-3.5 w-3.5 shrink-0 text-indigo-400" />
                        )}
                      </button>
                    );
                  })}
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
              title={
                selectedSub
                  ? `Subtitles: ${subtitleLabels.get(selectedSub.id) ?? formatTrackLabel(selectedSub, "Subtitle")}`
                  : "Subtitles"
              }
              className={`inline-flex h-9 items-center gap-1.5 rounded-lg border px-3 text-[12px] font-medium ${
                selectedSub
                  ? "border-indigo-400/50 bg-indigo-500/30 text-white"
                  : "border-white/15 bg-black/60 text-white hover:bg-white/15"
              }`}
            >
              <Subtitles className="h-3.5 w-3.5" />
              <span>CC</span>
            </button>

            <input
              ref={subFileInputRef}
              type="file"
              accept=".srt,.vtt,.ass,.ssa,.sub"
              className="hidden"
              onChange={(e) => {
                const file = e.target.files?.[0];
                e.target.value = "";
                if (file) void handleLocalSubtitleFile(file);
              }}
            />

            {activeMenu === "subtitles" && (
              <div className="absolute top-11 right-0 z-30 max-h-[75vh] w-72 overflow-y-auto rounded-xl border border-[#27272a] bg-[#18181b]/95 p-2.5 shadow-2xl backdrop-blur-md">
                <p className="px-2 py-1 text-[11px] font-semibold uppercase tracking-wider text-[#71717a]">
                  Subtitles
                </p>
                <button
                  type="button"
                  onClick={() => {
                    sendCmd({ type: "setSubtitleTrack", id: null });
                    setActiveMenu(null);
                    showOsd("Subtitles: Off");
                  }}
                  className="flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-[12px] text-[#fafafa] hover:bg-[#27272a]"
                >
                  <span>Off</span>
                  {!selectedSub && <Check className="h-3.5 w-3.5 text-indigo-400" />}
                </button>
                {snapshot.subtitleTracks.map((trk) => {
                  const subLabel =
                    subtitleLabels.get(trk.id) ?? formatTrackLabel(trk, "Subtitle");
                  return (
                    <button
                      key={`sid-${trk.id}`}
                      type="button"
                      onClick={() => {
                        sendCmd({ type: "setSubtitleTrack", id: trk.id });
                        setActiveMenu(null);
                        showOsd(`Subtitles: ${subLabel}`);
                      }}
                      className="flex w-full items-center justify-between gap-2 rounded-lg px-2.5 py-1.5 text-left text-[12px] text-[#fafafa] hover:bg-[#27272a]"
                    >
                      <span className="truncate">{subLabel}</span>
                      {trk.selected && (
                        <Check className="h-3.5 w-3.5 shrink-0 text-indigo-400" />
                      )}
                    </button>
                  );
                })}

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
                        {(snapshot.subtitleDelay ?? 0).toFixed(1)}s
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
                                : Math.round(((snapshot.subtitleDelay ?? 0) + btn.delta) * 10) / 10;
                            sendCmd({ type: "setSubtitleDelay", delaySecs: next });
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

                  <div className="flex gap-1.5 px-1">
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
                        updateSubStyle({ overrideEmbedded: !subStyle.overrideEmbedded });
                        showOsd(`Override ASS: ${!subStyle.overrideEmbedded ? "On" : "Off"}`);
                      }}
                      className={`h-7 flex-1 rounded text-[11px] font-medium ${
                        subStyle.overrideEmbedded
                          ? "bg-[#6366f1] text-white"
                          : "bg-[#111114] text-[#a1a1aa] hover:bg-[#27272a]"
                      }`}
                    >
                      Override ASS
                    </button>
                  </div>

                  <div className="px-1 pt-0.5">
                    <button
                      type="button"
                      onClick={() => {
                        setSubStyle(DEFAULT_SUBTITLE_STYLE);
                        saveSubtitleStyle(DEFAULT_SUBTITLE_STYLE);
                        applySubStyleToMpv(DEFAULT_SUBTITLE_STYLE);
                        sendCmd({ type: "setSubtitleDelay", delaySecs: 0 });
                        showOsd("Subtitle style reset");
                      }}
                      className="h-7 w-full rounded border border-[#27272a] bg-[#111114] text-[11px] font-medium text-[#d4d4d8] hover:bg-[#27272a]"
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
              className="inline-flex h-9 items-center gap-1.5 rounded-lg border border-white/15 bg-black/60 px-3 text-[12px] font-medium text-white tabular-nums hover:bg-white/15"
            >
              <Gauge className="h-3.5 w-3.5 text-zinc-300" />
              <span>{snapshot.speed}x</span>
            </button>

            {activeMenu === "speed" && (
              <div className="absolute top-11 right-0 z-30 w-36 rounded-xl border border-[#27272a] bg-[#18181b]/95 p-1.5 shadow-2xl backdrop-blur-md">
                {SPEED_OPTIONS.map((spd) => (
                  <button
                    key={spd}
                    type="button"
                    onClick={() => {
                      sendCmd({ type: "setSpeed", rate: spd });
                      setActiveMenu(null);
                      showOsd(`Speed: ${spd}x`);
                    }}
                    className="flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-[12px] text-[#fafafa] tabular-nums hover:bg-[#27272a]"
                  >
                    <span>{spd}x</span>
                    {Math.abs(snapshot.speed - spd) < 0.01 && (
                      <Check className="h-3.5 w-3.5 text-indigo-400" />
                    )}
                  </button>
                ))}
              </div>
            )}
          </div>

          <button
            type="button"
            onClick={() => void handleTogglePin()}
            title={isPinned ? "Unpin always-on-top" : "Pin window always on top"}
            aria-label="Toggle always on top"
            className={`inline-flex h-9 w-9 items-center justify-center rounded-lg border transition-colors ${
              isPinned
                ? "border-indigo-400/50 bg-indigo-500/30 text-white"
                : "border-white/15 bg-black/60 text-zinc-200 hover:bg-white/15"
            }`}
          >
            <Pin className="h-3.5 w-3.5" />
          </button>

          <button
            type="button"
            onClick={() => void handleHandoffExternal()}
            title="Pop out into standalone mpv window"
            className="inline-flex h-9 items-center gap-1.5 rounded-lg border border-white/15 bg-black/60 px-3 text-[12px] font-medium text-white hover:bg-white/15"
          >
            <ExternalLink className="h-3.5 w-3.5 text-indigo-400" />
            <span>Pop-out</span>
          </button>
        </div>
      </div>

      {/* Center overlay */}
      <div className="pointer-events-none relative z-10 flex flex-1 items-center justify-center">
        {snapshot.errorMsg && !autoFailoverStatus && !switchingAction && !searchingMoreSources ? (
          <div
            onClick={(e) => e.stopPropagation()}
            onDoubleClick={(e) => e.stopPropagation()}
            className="pointer-events-auto mx-4 w-full max-w-lg rounded-xl border border-[#27272a] bg-[#18181b]/95 p-6 text-center shadow-2xl backdrop-blur-md"
          >
            <h3 className="text-[15px] font-semibold text-[#fafafa]">Playback Issue</h3>
            <p className="mt-2 break-words [overflow-wrap:anywhere] text-[13px] leading-relaxed text-[#a1a1aa]">
              {snapshot.errorMsg}
            </p>
            {failedSourceUrls.size > 1 && snapshot.sources.length > 1 && (
              <p className="mt-1.5 text-[11px] text-[#71717a] tabular-nums">
                Tried {Math.min(failedSourceUrls.size, snapshot.sources.length)} of{" "}
                {snapshot.sources.length} sources.
              </p>
            )}
            <div className="mt-5 flex flex-wrap items-center justify-center gap-2.5">
              {nextUntriedSource ? (
                <button
                  type="button"
                  onClick={() => void handleSelectSource(nextUntriedSource)}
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
                  setAutoFailoverStatus(null);
                  setSwitchingAction(true);
                  void startEmbeddedMpv({
                    request: snapshot.request,
                    sources: snapshot.sources,
                    episodes: snapshot.episodes,
                    stremioType: snapshot.stremioType,
                  })
                    .then((nextSnap) => {
                      setSnapshot(nextSnap);
                    })
                    .catch((err) => {
                      const msg = err instanceof Error ? err.message : "";
                      showOsd(msg ? `Retry failed: ${msg.slice(0, 48)}` : "Retry failed");
                    })
                    .finally(() => {
                      setSwitchingAction(false);
                    });
                }}
                className="h-9 rounded-lg border border-[#27272a] bg-[#111114] px-4 text-[12px] font-medium text-[#fafafa] hover:bg-[#1f1f23]"
              >
                Retry Stream
              </button>
              <button
                type="button"
                onClick={() => void handleHandoffExternal()}
                className="inline-flex h-9 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#111114] px-4 text-[12px] font-medium text-[#fafafa] hover:bg-[#1f1f23]"
              >
                <ExternalLink className="h-3.5 w-3.5" />
                <span>Open in mpv</span>
              </button>
            </div>
            {snapshot.sources.length > 1 && (
              <div className="mt-5 border-t border-[#27272a] pt-4 text-left">
                <p className="mb-2 text-[11px] font-semibold uppercase tracking-wider text-[#71717a]">
                  Switch Source
                </p>
                <div className="max-h-40 space-y-1 overflow-y-auto pr-1">
                  {snapshot.sources.map((src, idx) => {
                    const isCurrent = src.url === snapshot.request.streamUrl;
                    const isFailed = failedSourceUrls.has(src.url);
                    return (
                      <button
                        key={`${src.label}-${idx}`}
                        type="button"
                        disabled={isCurrent}
                        onClick={() => void handleSelectSource(src)}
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
        ) : isInitialLoad ? (
          <div className="flex flex-col items-center justify-center px-6 text-center">
            <div className="flex h-14 w-14 items-center justify-center rounded-2xl border border-indigo-500/30 bg-indigo-500/10 text-indigo-400 shadow-lg">
              <Loader2 className="h-7 w-7 animate-spin" />
            </div>
            <div className="mt-4 flex max-w-md items-center gap-2">
              <h3 className="truncate text-[17px] font-semibold text-[#fafafa]">
                {snapshot.request.title}
              </h3>
              {snapshot.request.episodeKey && (
                <span className="shrink-0 rounded-md border border-indigo-400/35 bg-indigo-500/20 px-2 py-0.5 font-mono text-[11px] font-semibold text-indigo-200">
                  {formatEpisodeBadge({
                    episodeKey: snapshot.request.episodeKey,
                    seasonNumber: snapshot.request.seasonNumber,
                    episodeNumber: snapshot.request.episodeNumber,
                    title: snapshot.request.episodeTitle,
                  })}
                </span>
              )}
            </div>
            <p className="mt-2 max-w-md text-[13px] font-medium text-indigo-300">
              {autoFailoverStatus
                ? autoFailoverStatus
                : switchingAction && loadingEpisodeKey
                  ? `Loading ${formatEpisodeBadge(
                      snapshot.episodes.find((e) => e.episodeKey === loadingEpisodeKey) ?? {
                        episodeKey: loadingEpisodeKey,
                      }
                    )}...`
                  : "Connecting to stream..."}
            </p>
          </div>
        ) : snapshot.buffering ? (
          <div className="inline-flex items-center gap-2 rounded-full border border-white/15 bg-black/75 px-4 py-2 text-[12px] font-medium text-zinc-100 shadow-lg backdrop-blur-sm">
            <Loader2 className="h-4 w-4 animate-spin text-indigo-400" />
            <span>Buffering...</span>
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
              onDoubleClick={(e) => e.stopPropagation()}
              aria-label="Rewind 10 seconds"
              className="pointer-events-auto flex h-12 w-12 items-center justify-center rounded-full bg-black/55 text-white backdrop-blur-sm transition-transform hover:scale-105 hover:bg-black/75"
            >
              <RotateCcw className="h-5 w-5" />
            </button>

            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation();
                togglePlayPause();
              }}
              onDoubleClick={(e) => e.stopPropagation()}
              aria-label={snapshot.playing ? "Pause" : "Play"}
              className="pointer-events-auto flex h-16 w-16 items-center justify-center rounded-full bg-[#6366f1] text-white shadow-2xl transition-transform hover:scale-105 hover:bg-[#4f46e5]"
            >
              {snapshot.playing ? (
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
              onDoubleClick={(e) => e.stopPropagation()}
              aria-label="Forward 10 seconds"
              className="pointer-events-auto flex h-12 w-12 items-center justify-center rounded-full bg-black/55 text-white backdrop-blur-sm transition-transform hover:scale-105 hover:bg-black/75"
            >
              <RotateCw className="h-5 w-5" />
            </button>
          </div>
        )}

        {osdText && (
          <div className="absolute top-6 rounded-lg border border-white/15 bg-black/80 px-4 py-1.5 text-[13px] font-medium text-white shadow-lg backdrop-blur-sm">
            {osdText}
          </div>
        )}

        {activeSkipInterval && !snapshot.errorMsg && (
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              sendCmd({ type: "seekAbsolute", positionSecs: activeSkipInterval.endSecs });
              applyOptimisticSeek(activeSkipInterval.endSecs);
              showOsd(activeSkipInterval.label);
            }}
            onDoubleClick={(e) => e.stopPropagation()}
            className="pointer-events-auto absolute right-6 bottom-4 inline-flex h-10 items-center gap-2 rounded-lg border border-white/25 bg-black/80 px-4 text-[13px] font-semibold text-white shadow-xl backdrop-blur-sm transition-colors hover:bg-[#6366f1]"
          >
            <SkipForward className="h-4 w-4" />
            <span>{activeSkipInterval.label}</span>
          </button>
        )}
      </div>

      {/* Bottom HUD: interactive seek bar + transport + Next Episode */}
      <div
        onClick={(e) => e.stopPropagation()}
        onDoubleClick={(e) => e.stopPropagation()}
        className={`relative z-20 space-y-2.5 bg-gradient-to-t from-black/90 via-black/55 to-transparent px-6 pt-10 pb-5 transition-opacity duration-200 ${
          hudVisible ? "opacity-100" : "pointer-events-none opacity-0"
        }`}
      >
        {/* Scrub bar */}
        <div
          ref={scrubBarRef}
          onPointerDown={(e) => {
            if (e.button !== 0) return;
            e.stopPropagation();
            try {
              e.currentTarget.setPointerCapture(e.pointerId);
            } catch {
              // Ignore if pointer capture is unavailable
            }
            setIsScrubbing(true);
            const target = clientXToSeconds(e.clientX);
            if (target !== null) {
              setScrubPreviewSecs(target);
            }
            bumpHud();
          }}
          onPointerMove={(e) => {
            const bar = scrubBarRef.current;
            if (!bar || !Number.isFinite(duration) || duration <= 0) return;
            const rect = bar.getBoundingClientRect();
            if (rect.width <= 0) return;
            const pct = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
            setHoverTime({ pct: pct * 100, secs: pct * duration });
            if (isScrubbing) {
              setScrubPreviewSecs(pct * duration);
            }
          }}
          onPointerUp={(e) => {
            if (!isScrubbing) return;
            try {
              if (e.currentTarget.hasPointerCapture(e.pointerId)) {
                e.currentTarget.releasePointerCapture(e.pointerId);
              }
            } catch {
              // Ignore
            }
            setIsScrubbing(false);
            const target = clientXToSeconds(e.clientX) ?? scrubPreviewSecs;
            if (target !== null) {
              sendCmd({ type: "seekAbsolute", positionSecs: target });
              applyOptimisticSeek(target);
              showOsd(formatSeconds(target));
              bumpHud();
            }
            setScrubPreviewSecs(null);
          }}
          onPointerCancel={(e) => {
            try {
              if (e.currentTarget.hasPointerCapture(e.pointerId)) {
                e.currentTarget.releasePointerCapture(e.pointerId);
              }
            } catch {
              // Ignore
            }
            setIsScrubbing(false);
            setScrubPreviewSecs(null);
            setHoverTime(null);
          }}
          onPointerLeave={() => {
            if (!isScrubbing) {
              setHoverTime(null);
            }
          }}
          className="group/bar relative flex h-4 touch-none cursor-pointer items-center"
        >
          {hoverTime && (
            <div
              className="pointer-events-none absolute -top-7 -translate-x-1/2 rounded bg-[#18181b] px-2 py-0.5 font-mono text-[11px] text-white shadow"
              style={{ left: `${hoverTime.pct}%` }}
            >
              {formatSeconds(hoverTime.secs)}
            </div>
          )}
          <div className="relative h-1 w-full overflow-hidden rounded-full bg-white/25 transition-all group-hover/bar:h-1.5">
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
            className="pointer-events-none absolute h-3.5 w-3.5 -translate-x-1/2 rounded-full bg-[#6366f1] opacity-0 shadow ring-2 ring-white transition-opacity group-hover/bar:opacity-100"
            style={{ left: `${progressPct}%` }}
          />
        </div>

        <div className="flex items-center justify-between gap-4">
          <div className="flex items-center gap-3">
            <button
              type="button"
              onClick={togglePlayPause}
              aria-label={snapshot.playing ? "Pause" : "Play"}
              className="flex h-9 w-9 items-center justify-center rounded-lg text-white hover:bg-white/15"
            >
              {snapshot.playing ? (
                <Pause className="h-5 w-5 fill-current" />
              ) : (
                <Play className="h-5 w-5 fill-current" />
              )}
            </button>

            <button
              type="button"
              onClick={() => seekRelative(-10)}
              aria-label="Rewind 10s"
              className="flex h-9 w-9 items-center justify-center rounded-lg text-zinc-200 hover:bg-white/15 hover:text-white"
            >
              <RotateCcw className="h-4 w-4" />
            </button>

            <button
              type="button"
              onClick={() => seekRelative(10)}
              aria-label="Forward 10s"
              className="flex h-9 w-9 items-center justify-center rounded-lg text-zinc-200 hover:bg-white/15 hover:text-white"
            >
              <RotateCw className="h-4 w-4" />
            </button>

            <div className="flex items-center gap-2">
              <button
                type="button"
                onClick={toggleMute}
                aria-label={snapshot.muted ? "Unmute" : "Mute"}
                className="flex h-9 w-9 items-center justify-center rounded-lg text-zinc-200 hover:bg-white/15 hover:text-white"
              >
                {snapshot.muted || snapshot.volume === 0 ? (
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
                value={snapshot.muted ? 0 : snapshot.volume}
                onChange={(e) => changeVolume(Number(e.target.value))}
                aria-label="Volume"
                className="h-1 w-20 cursor-pointer accent-[#6366f1]"
              />
            </div>

            <span className="ml-1 font-mono text-[12px] text-zinc-200 tabular-nums">
              {formatSeconds(displayTime)}
              {duration > 0 ? ` / ${formatSeconds(duration)}` : ""}
            </span>
          </div>

          <div className="flex items-center gap-2">
            {snapshot.episodes.length > 0 && (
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
                      : "border-white/15 bg-black/55 text-white hover:bg-white/15"
                  }`}
                >
                  <ListVideo className="h-3.5 w-3.5 text-indigo-400" />
                  <span>Episodes</span>
                </button>

                {activeMenu === "episodes" && (
                  <PlayerEpisodesMenu
                    episodes={snapshot.episodes}
                    currentEpisodeKey={snapshot.request.episodeKey}
                    loadingEpisodeKey={loadingEpisodeKey}
                    disabled={switchingAction}
                    onSelectEpisode={(ep) => void handleSelectEpisode(ep)}
                    onClose={() => setActiveMenu(null)}
                  />
                )}
              </div>
            )}

            {nextEpisode && (
              <button
                type="button"
                disabled={switchingAction}
                onClick={() => void handlePlayNextEpisode()}
                className="inline-flex h-9 items-center gap-1.5 rounded-lg border border-white/15 bg-black/55 px-3 text-[12px] font-medium text-white hover:bg-white/15 disabled:opacity-60"
              >
                <span>
                  {switchingAction ? "Loading..." : `Next (${formatEpisodeBadge(nextEpisode)})`}
                </span>
                <SkipForward className="h-3.5 w-3.5" />
              </button>
            )}

            <button
              type="button"
              onClick={() => void handleToggleFullscreen()}
              aria-label={snapshot.isFullscreen ? "Exit fullscreen" : "Enter fullscreen"}
              className="flex h-9 w-9 items-center justify-center rounded-lg text-zinc-200 hover:bg-white/15 hover:text-white"
            >
              {snapshot.isFullscreen ? (
                <Minimize className="h-4 w-4" />
              ) : (
                <Maximize className="h-4 w-4" />
              )}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
