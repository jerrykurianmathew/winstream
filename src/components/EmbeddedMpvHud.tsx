import { Window, getCurrentWindow } from "@tauri-apps/api/window";
import {
  ArrowLeft,
  Check,
  ExternalLink,
  Languages,
  ListVideo,
  Loader2,
  Maximize,
  Minimize,
  Moon,
  Pause,
  Pin,
  Play,
  RotateCcw,
  RotateCw,
  Search,
  SkipForward,
  SlidersHorizontal,
  Subtitles,
  Volume2,
  VolumeX,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  findNextEpisode,
  formatEpisodeBadge,
  resolveEpisodeStreamSources,
} from "../lib/episodeStreams";
import {
  fetchOnlineSubtitles,
  resolveSkipIntervals,
  saveTempSubtitleFile,
  type SkipInterval,
} from "../lib/features";
import { formatSeconds } from "../lib/format";
import {
  buildTrackDisplayLabels,
  formatLanguageName,
  formatTrackLabel,
  sortSourcesByAudioPreference,
  trackMatchesLanguageCode,
} from "../lib/languages";
import { useMediaSession } from "../lib/mediaSession";
import { resolveInPlayerFallbackSources } from "../lib/playerRecovery";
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
  loadSubtitleStyle,
  saveSubtitleStyle,
  toMpvSubtitleStyle,
  type SubtitleStylePrefs,
} from "../lib/subtitleStyle";
import {
  createStreamProxy,
  getEmbeddedMpvState,
  handoffEmbeddedMpvExternal,
  onEmbeddedMpvState,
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
  SubtitleTrack,
} from "../types/media";
import { PlayerCenterControls, PlayerSkipButton } from "./player/PlayerCenterControls";
import { PlayerEpisodesMenu } from "./PlayerEpisodesMenu";
import { PlayerPlaybackIssueCard } from "./player/PlayerPlaybackIssueCard";
import { PlayerSpeedMenu } from "./player/PlayerSpeedMenu";
import { PlayerSubtitleStyleControls } from "./player/PlayerSubtitleStyleControls";

type ActiveMenu = "sources" | "audio" | "subtitles" | "speed" | "sleep" | "episodes" | null;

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
  const [manualSkipUsed, setManualSkipUsed] = useState(false);
  const [onlineSubs, setOnlineSubs] = useState<SubtitleTrack[]>([]);
  const [onlineSubsLoading, setOnlineSubsLoading] = useState(false);
  const [attachingOnlineUrl, setAttachingOnlineUrl] = useState<string | null>(null);
  const [sleepTimerSecs, setSleepTimerSecs] = useState<number | null>(null);
  const [sleepEndOfEpisode, setSleepEndOfEpisode] = useState(false);
  const preResolvedNextRef = useRef<Map<string, StreamSource[]>>(new Map());
  const preResolvingKeysRef = useRef<Set<string>>(new Set());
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

  // Fetch universal skip intervals (TheIntroDB v2 + AniSkip)
  const malId = snapshot?.request.externalIds?.malId;
  const imdbId = snapshot?.request.externalIds?.imdbId;
  const tmdbId = snapshot?.request.externalIds?.tmdbId;
  const reqTitle = snapshot?.request.title;
  const reqCategory = snapshot?.request.category;
  const seasonNum = snapshot?.request.seasonNumber;
  const epNum = snapshot?.request.episodeNumber;
  const sessionDuration = snapshot?.duration ?? 0;
  const sessionDurationRef = useRef(sessionDuration);
  sessionDurationRef.current = sessionDuration;
  useEffect(() => {
    autoSkippedRef.current.clear();
    setAniskipIntervals([]);
    setManualSkipUsed(false);
    setOnlineSubs([]);
    if (!snapshot?.sessionId || reqCategory === "live") return;
    let cancelled = false;
    const dur = sessionDurationRef.current;
    void resolveSkipIntervals({
      malId,
      imdbId,
      tmdbId,
      title: reqTitle,
      category: reqCategory,
      seasonNumber: seasonNum,
      episodeNumber: epNum,
      durationSecs: dur > 10 ? dur : undefined,
    })
      .then((res) => {
        if (!cancelled) setAniskipIntervals(res);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [epNum, imdbId, malId, reqCategory, reqTitle, seasonNum, snapshot?.sessionId, tmdbId]);

  useEffect(() => {
    if (sleepTimerSecs === null) return;
    if (sleepTimerSecs <= 0) {
      setSleepTimerSecs(null);
      if (snapshot?.playing) {
        sendCmd({ type: "togglePause" });
      }
      showOsd("Sleep timer paused playback");
      return;
    }
    const timer = window.setTimeout(() => {
      setSleepTimerSecs((prev) => (prev === null ? null : prev - 1));
    }, 1000);
    return () => window.clearTimeout(timer);
  }, [sendCmd, showOsd, sleepTimerSecs, snapshot?.playing]);

  // Pre-resolve next episode at 85% progress
  useEffect(() => {
    if (!snapshot || !nextEpisode || snapshot.duration <= 30) return;
    if (snapshot.currentTime / snapshot.duration < 0.85) return;
    const epKey = nextEpisode.episodeKey;
    if (
      preResolvedNextRef.current.has(epKey) ||
      preResolvingKeysRef.current.has(epKey)
    ) {
      return;
    }
    preResolvingKeysRef.current.add(epKey);
    void resolveEpisodeStreamSources({
      pluginId: snapshot.request.pluginId,
      pluginName: snapshot.request.pluginName,
      itemId: snapshot.request.itemId,
      category: snapshot.request.category,
      episode: nextEpisode,
      stremioType: snapshot.stremioType,
    })
      .then((list) => {
        if (list.length > 0) {
          preResolvedNextRef.current.set(epKey, list);
        }
      })
      .catch(() => {})
      .finally(() => {
        preResolvingKeysRef.current.delete(epKey);
      });
  }, [nextEpisode, snapshot]);

  const handleFetchOnlineSubs = useCallback(async () => {
    if (!snapshot || onlineSubsLoading) return;
    setOnlineSubsLoading(true);
    showOsd("Searching OpenSubtitles...");
    try {
      const list = await fetchOnlineSubtitles({
        imdbId: snapshot.request.externalIds?.imdbId,
        title: snapshot.request.title,
        category: snapshot.request.category,
        seasonNumber: snapshot.request.seasonNumber,
        episodeNumber: snapshot.request.episodeNumber,
        preferredLang: snapshot.preferredSubtitleLang,
      });
      setOnlineSubs(list);
      showOsd(
        list.length > 0
          ? `Found ${list.length} online subtitle(s)`
          : "No online subtitles found"
      );
    } catch {
      showOsd("Online subtitle search failed");
    } finally {
      setOnlineSubsLoading(false);
    }
  }, [onlineSubsLoading, showOsd, snapshot]);

  const handleAttachOnlineSubtitle = useCallback(
    async (sub: SubtitleTrack) => {
      if (attachingOnlineUrl) return;
      setAttachingOnlineUrl(sub.url);
      try {
        const proxied = await createStreamProxy(sub.url, undefined, false);
        const resp = await fetch(proxied);
        if (!resp.ok) throw new Error(`HTTP ${resp.status}`);
        const text = await resp.text();
        const safeName = `${(sub.lang ?? "sub").replace(/[^a-z0-9_-]/gi, "")}_online.srt`;
        const savedPath = await saveTempSubtitleFile(safeName, text);
        sendCmd({ type: "addSubtitleFile", path: savedPath });
        setActiveMenu(null);
        showOsd(`Loaded ${sub.label}`);
      } catch {
        showOsd("Failed to download subtitle track");
      } finally {
        setAttachingOnlineUrl(null);
      }
    },
    [attachingOnlineUrl, sendCmd, showOsd]
  );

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
        const cachedNext = preResolvedNextRef.current.get(ep.episodeKey);
        if (cachedNext) preResolvedNextRef.current.delete(ep.episodeKey);
        let epSources =
          cachedNext ??
          (await resolveEpisodeStreamSources({
            pluginId: snapshot.request.pluginId,
            pluginName: snapshot.request.pluginName,
            itemId: snapshot.request.itemId,
            category: snapshot.request.category,
            episode: ep,
            stremioType: snapshot.stremioType,
          }));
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

    if (atEof && autoAdvancedSessionRef.current !== snapshot.sessionId) {
      autoAdvancedSessionRef.current = snapshot.sessionId;
      hadPlaybackProgressRef.current = false;
      if (sleepEndOfEpisode) {
        setSleepEndOfEpisode(false);
        showOsd("Sleep timer: Episode finished");
        return;
      }
      if (nextEpisode) {
        void handlePlayNextEpisode();
      }
    }
  }, [handlePlayNextEpisode, nextEpisode, showOsd, sleepEndOfEpisode, snapshot]);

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
        const fresh = await resolveInPlayerFallbackSources({
          request: snapshot.request,
          stremioVideoId: currentEpVideoId,
          stremioType: snapshot.stremioType,
          excludeHosts: Array.from(hostSet),
          failedSourceLabels: Array.from(failedLabels),
          audioPreference: effectiveAudioMode,
          preferredAudioLang: snapshot.preferredAudioLang,
          excludedUrls: allFailedUrls,
        });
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
          {snapshot.sources.length > 0 && (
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
                  <div className="mt-2 border-t border-[#27272a] pt-2">
                    <button
                      type="button"
                      disabled={searchingMoreSources}
                      onClick={() => {
                        setActiveMenu(null);
                        void handleFindMoreSources(false);
                      }}
                      className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-[12px] font-medium text-indigo-300 hover:bg-[#27272a] disabled:opacity-60"
                    >
                      <Search className="h-3.5 w-3.5 shrink-0" />
                      <span>
                        {searchingMoreSources ? "Searching..." : "Find More Sources"}
                      </span>
                    </button>
                  </div>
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

                <div className="my-1.5 space-y-1 border-t border-[#27272a] pt-1.5">
                  <button
                    type="button"
                    disabled={onlineSubsLoading}
                    onClick={() => void handleFetchOnlineSubs()}
                    className="flex w-full items-center justify-center gap-1.5 rounded-lg border border-indigo-500/35 bg-indigo-500/15 px-2.5 py-1.5 text-[11px] font-semibold text-indigo-200 hover:bg-indigo-500/25 disabled:opacity-50"
                  >
                    {onlineSubsLoading ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <Search className="h-3.5 w-3.5" />
                    )}
                    <span>
                      {onlineSubsLoading
                        ? "Searching OpenSubtitles..."
                        : "Search Online Subtitles"}
                    </span>
                  </button>
                  {onlineSubs.length > 0 && (
                    <div className="max-h-36 space-y-0.5 overflow-y-auto pt-1">
                      {onlineSubs.slice(0, 18).map((sub) => (
                        <button
                          key={sub.url}
                          type="button"
                          disabled={attachingOnlineUrl !== null}
                          onClick={() => void handleAttachOnlineSubtitle(sub)}
                          className="flex w-full items-center justify-between gap-2 rounded-lg px-2.5 py-1 text-left text-[11px] text-indigo-200 hover:bg-[#27272a] disabled:opacity-50"
                        >
                          <span className="truncate">{sub.label}</span>
                          {attachingOnlineUrl === sub.url && (
                            <Loader2 className="h-3 w-3 shrink-0 animate-spin text-indigo-400" />
                          )}
                        </button>
                      ))}
                    </div>
                  )}
                </div>

                <PlayerSubtitleStyleControls
                  delaySecs={snapshot.subtitleDelay ?? 0}
                  subStyle={subStyle}
                  showOverrideAss
                  onLoadLocalClick={() => subFileInputRef.current?.click()}
                  onChangeDelay={(next) => sendCmd({ type: "setSubtitleDelay", delaySecs: next })}
                  onUpdateStyle={updateSubStyle}
                  onResetStyle={() => {
                    setSubStyle(DEFAULT_SUBTITLE_STYLE);
                    saveSubtitleStyle(DEFAULT_SUBTITLE_STYLE);
                    applySubStyleToMpv(DEFAULT_SUBTITLE_STYLE);
                    sendCmd({ type: "setSubtitleDelay", delaySecs: 0 });
                    showOsd("Subtitle style reset");
                  }}
                  onOsd={showOsd}
                />
              </div>
            )}
          </div>

          <PlayerSpeedMenu
            speed={snapshot.speed}
            open={activeMenu === "speed"}
            onToggle={() => setActiveMenu((prev) => (prev === "speed" ? null : "speed"))}
            onSelectSpeed={(spd) => {
              sendCmd({ type: "setSpeed", rate: spd });
              setActiveMenu(null);
              showOsd(`Speed: ${spd}x`);
            }}
            buttonClassName="inline-flex h-9 items-center gap-1.5 rounded-lg border border-white/15 bg-black/60 px-3 text-[12px] font-medium text-white tabular-nums hover:bg-white/15"
          />

          <div className="relative">
            <button
              type="button"
              onClick={() => setActiveMenu((prev) => (prev === "sleep" ? null : "sleep"))}
              title="Sleep timer"
              aria-label="Sleep timer"
              className={`inline-flex h-9 items-center gap-1.5 rounded-lg border px-2.5 text-[12px] font-medium tabular-nums ${
                sleepTimerSecs !== null || sleepEndOfEpisode
                  ? "border-indigo-400/50 bg-indigo-500/30 text-white"
                  : "border-white/15 bg-black/60 text-white hover:bg-white/15"
              }`}
            >
              <Moon className="h-3.5 w-3.5" />
              {sleepEndOfEpisode ? (
                <span>End</span>
              ) : sleepTimerSecs !== null ? (
                <span>{Math.ceil(sleepTimerSecs / 60)}m</span>
              ) : null}
            </button>

            {activeMenu === "sleep" && (
              <div className="absolute top-11 right-0 z-30 w-44 rounded-xl border border-[#27272a] bg-[#18181b] p-2 shadow-2xl">
                <p className="px-2 py-1 text-[11px] font-semibold uppercase tracking-wider text-[#71717a]">
                  Sleep Timer
                </p>
                {[
                  { label: "Off", mins: 0, end: false },
                  { label: "15 Minutes", mins: 15, end: false },
                  { label: "30 Minutes", mins: 30, end: false },
                  { label: "45 Minutes", mins: 45, end: false },
                  { label: "60 Minutes", mins: 60, end: false },
                  ...(nextEpisode ? [{ label: "End of Episode", mins: 0, end: true }] : []),
                ].map((opt) => {
                  const isActive = opt.end
                    ? sleepEndOfEpisode
                    : opt.mins === 0
                      ? sleepTimerSecs === null && !sleepEndOfEpisode
                      : sleepTimerSecs !== null &&
                        Math.ceil(sleepTimerSecs / 60) === opt.mins;
                  return (
                    <button
                      key={opt.label}
                      type="button"
                      onClick={() => {
                        if (opt.end) {
                          setSleepTimerSecs(null);
                          setSleepEndOfEpisode(true);
                          showOsd("Sleep Timer: End of Episode");
                        } else if (opt.mins === 0) {
                          setSleepTimerSecs(null);
                          setSleepEndOfEpisode(false);
                          showOsd("Sleep Timer: Off");
                        } else {
                          setSleepEndOfEpisode(false);
                          setSleepTimerSecs(opt.mins * 60);
                          showOsd(`Sleep Timer: ${opt.mins}m`);
                        }
                        setActiveMenu(null);
                      }}
                      className="flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-[12px] text-[#fafafa] hover:bg-[#27272a]"
                    >
                      <span>{opt.label}</span>
                      {isActive && <Check className="h-3.5 w-3.5 text-indigo-400" />}
                    </button>
                  );
                })}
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
          <PlayerPlaybackIssueCard
            errorMsg={snapshot.errorMsg}
            sources={snapshot.sources}
            currentStreamUrl={snapshot.request.streamUrl}
            failedSourceUrls={failedSourceUrls}
            nextUntriedSource={nextUntriedSource}
            searchingMoreSources={searchingMoreSources}
            showOpenInMpv
            onSelectSource={(src) => void handleSelectSource(src)}
            onFindMoreSources={() => void handleFindMoreSources()}
            onRetry={() => {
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
            onOpenInMpv={() => void handleHandoffExternal()}
          />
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
          <PlayerCenterControls
            playing={snapshot.playing}
            hudVisible={hudVisible}
            onTogglePlayPause={togglePlayPause}
            onSeekRelative={seekRelative}
          />
        )}

        {osdText && (
          <div className="absolute top-6 rounded-lg border border-white/15 bg-black/80 px-4 py-1.5 text-[13px] font-medium text-white shadow-lg backdrop-blur-sm">
            {osdText}
          </div>
        )}

        {activeSkipInterval && !snapshot.errorMsg ? (
          <PlayerSkipButton
            interval={activeSkipInterval}
            onSkip={() => {
              sendCmd({ type: "seekAbsolute", positionSecs: activeSkipInterval.endSecs });
              applyOptimisticSeek(activeSkipInterval.endSecs);
              showOsd(activeSkipInterval.label);
            }}
          />
        ) : !manualSkipUsed &&
          hudVisible &&
          !snapshot.errorMsg &&
          (Boolean(snapshot.request.episodeKey) ||
            snapshot.request.category === "series" ||
            snapshot.request.category === "anime") &&
          displayTime >= 3 &&
          displayTime <= 360 &&
          (duration <= 0 ||
            displayTime + (snapshot.manualSkipSecs || 85) + 15 < duration) ? (
          <PlayerSkipButton
            interval={{
              kind: "manual",
              label: `Skip +${snapshot.manualSkipSecs || 85}s`,
              startSecs: displayTime,
              endSecs: displayTime + (snapshot.manualSkipSecs || 85),
            }}
            onSkip={() => {
              const step = snapshot.manualSkipSecs || 85;
              setManualSkipUsed(true);
              sendCmd({ type: "seekRelative", deltaSecs: step });
              applyOptimisticSeek(displayTime + step);
              showOsd(`Skipped +${step}s`);
            }}
          />
        ) : null}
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
