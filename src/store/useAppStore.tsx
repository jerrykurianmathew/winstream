import {
  createContext,
  startTransition,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { cs3SetDnsMode } from "../lib/cloudstreamAndroid";
import {
  hasNativeAndroidPlayer,
  launchNativeAndroidPlayer,
  type AndroidPlayerPayload,
} from "../lib/androidPlayer";
import {
  formatEpisodeBadge,
  mapExtVideoToStreamSource,
  normalizeEpisodeOrder,
  parseExtEpisodeNumber,
  providerQualityRank,
  resolveEpisodeStreamSources,
} from "../lib/episodeStreams";
import {
  markEpisodeWatched,
  resolveSkipIntervals,
  sortStreamSourcesByPreferredQuality,
} from "../lib/features";
import { isWindowsPlatform } from "../lib/platform";
import { cleanSearchTitle } from "../lib/contentFilter";
import { parseSeasonEpisodeKey, resolveHistoryDetailTarget } from "../lib/historyDetail";
import {
  getStreams,
  listProviders,
  mapProviderStreamToStreamSource,
  type ProviderInfo,
  type ProviderMediaItem,
} from "../lib/tauriApi";
import {
  extGetDetail,
  extGetVideoList,
  extListInstalled,
  type ExtInstalledEntry,
} from "../types/extensions";
import {
  addRepoFromJson,
  addRepoFromUrl,
  checkMpvStatus,
  clearWatchHistory,
  enrichCatalogLanguages,
  getBootstrapState,
  getLibrarySnapshot,
  getMediaDetail,
  launchMpv,
  listHistory,
  loadDefaultCatalog as loadDefaultCatalogCmd,
  onDefaultCatalogSeeded,
  onEmbeddedMpvClosed,
  onHistoryUpdated,
  onLanguageScanProgress,
  onMpvEnded,
  onMpvProgress,
  onSimklSyncStatus,
  parseIpcError,
  queryCatalog,
  recordPlaybackStart,
  refreshRepo,
  removeHistoryEntry,
  removeRepo,
  reportPlaybackProgress,
  resolveMediaStreams,
  simklDisconnect,
  simklSyncNow,
  simklUpdateListStatus,
  startEmbeddedMpv,
  toggleFavorite,
  toggleRepo,
  updateSettings,
} from "../lib/tauri";
import {
  collectAvailableLanguages,
  countUntaggedItems,
  filterItemsByLanguage,
  sortSourcesByAudioPreference,
  type LanguageFilterOption,
} from "../lib/languages";
import { useToastActions } from "./ToastContext";
import type {
  ActivePlaybackSession,
  AppSettings,
  AppSettingsPatch,
  CatalogItem,
  CategoryFilter,
  EpisodeDetail,
  ExternalIds,
  LanguageScanProgressEvent,
  LibrarySnapshot,
  MediaCategory,
  MpvStatus,
  NavView,
  PlayRequest,
  RepositorySummary,
  SimklAccountStatus,
  SimklStatus,
  StorageDiagnostics,
  StreamSource,
  ToastAction,
  ToastItem,
  WatchHistoryEntry,
} from "../types/media";

export interface CatalogDetailTarget {
  pluginId: string;
  itemId: string;
  episodeKey?: string;
  backLabel?: string;
}

export interface OpenDetailOptions {
  episodeKey?: string;
  backLabel?: string;
}

export type GlobalSecondaryDetail =
  | {
      kind: "provider";
      provider: ProviderInfo;
      item: ProviderMediaItem;
      initialEpisodeKey?: string;
      backLabel: string;
      relatedItems?: ProviderMediaItem[];
    }
  | {
      kind: "extension";
      extension: ExtInstalledEntry;
      itemUrl: string;
      itemTitle: string;
      itemPoster?: string;
      initialEpisodeKey?: string;
      backLabel: string;
    };

export interface OpenProviderDetailOptions {
  initialEpisodeKey?: string;
  backLabel?: string;
  relatedItems?: ProviderMediaItem[];
}

export interface OpenExtensionDetailOptions {
  itemPoster?: string;
  initialEpisodeKey?: string;
  backLabel?: string;
}

export interface LaunchingPlaybackState {
  title: string;
  subtitle?: string;
  stage: string;
}

export interface AppActivityContextValue {
  playingItemId: string | null;
  launchingPlayback: LaunchingPlaybackState | null;
  languageScanProgress: LanguageScanProgressEvent | null;
  simklSyncState: "idle" | "syncing" | "error" | "offline";
  setLaunchingPlayback: (state: LaunchingPlaybackState | null) => void;
}

interface PlayOptions {
  forceExternal?: boolean;
  sources?: StreamSource[];
  episodes?: EpisodeDetail[];
  stremioType?: string;
}

interface SearchInputContextValue {
  searchInput: string;
  setSearchInput: (value: string) => void;
  searchInputRef: React.RefObject<HTMLInputElement | null>;
}

interface AppStoreValue {
  bootstrapping: boolean;
  catalogLoading: boolean;
  activeView: NavView;
  sidebarCollapsed: boolean;
  debouncedQuery: string;
  categoryFilter: CategoryFilter;
  languageFilter: string;
  availableLanguages: LanguageFilterOption[];
  untaggedLanguageCount: number;
  includeUntaggedInLanguageFilter: boolean;
  repositories: RepositorySummary[];
  catalog: CatalogItem[];
  history: WatchHistoryEntry[];
  library: LibrarySnapshot;
  settings: AppSettings;
  mpvStatus: MpvStatus;
  simklStatus: SimklAccountStatus;
  diagnostics: StorageDiagnostics;
  activePlayback: ActivePlaybackSession | null;
  detailTarget: CatalogDetailTarget | null;
  secondaryDetailTarget: GlobalSecondaryDetail | null;
  mpvDialogOpen: boolean;
  addRepoModalOpen: boolean;
  simklModalOpen: boolean;
  searchInputRef: React.RefObject<HTMLInputElement | null>;

  setActiveView: (view: NavView) => void;
  setSidebarCollapsed: (collapsed: boolean) => void;
  setSearchInput: (value: string) => void;
  setCategoryFilter: (cat: CategoryFilter) => void;
  setLanguageFilter: (lang: string) => void;
  setIncludeUntaggedInLanguageFilter: (include: boolean) => void;
  setProviderLanguageItems: (items: CatalogItem[]) => void;
  resetFilters: () => void;
  searchAcrossSources: (rawTitle: string) => void;
  detectCatalogLanguages: () => Promise<void>;
  openDetail: (pluginId: string, itemId: string, options?: OpenDetailOptions) => void;
  openProviderDetail: (
    provider: ProviderInfo,
    item: ProviderMediaItem,
    options?: OpenProviderDetailOptions
  ) => void;
  openExtensionDetail: (
    extension: ExtInstalledEntry,
    itemUrl: string,
    itemTitle: string,
    options?: OpenExtensionDetailOptions
  ) => void;
  openHistoryDetail: (entry: WatchHistoryEntry, backLabel: string) => Promise<void>;
  closeDetail: () => void;
  openBuiltInPlayer: (session: ActivePlaybackSession) => void;
  closeBuiltInPlayer: () => void;
  handoffToExternalMpv: (currentSecs?: number) => Promise<void>;
  setMpvDialogOpen: (open: boolean) => void;
  setAddRepoModalOpen: (open: boolean) => void;
  setSimklModalOpen: (open: boolean) => void;
  pushToast: (
    variant: ToastItem["variant"],
    title: string,
    detail?: string,
    action?: ToastAction
  ) => void;
  dismissToast: (id: string) => void;

  refreshAll: () => Promise<void>;
  patchCatalogItemAudio: (pluginId: string, itemId: string, audioLanguages: string[]) => void;
  playCatalogItem: (item: CatalogItem, forceExternal?: boolean) => Promise<void>;
  playStreamRequest: (request: PlayRequest, options?: PlayOptions) => Promise<void>;
  resumeHistoryItem: (entry: WatchHistoryEntry) => Promise<void>;
  markHistoryItemWatched: (entry: WatchHistoryEntry) => Promise<void>;
  deleteHistoryItem: (historyId: string) => Promise<void>;
  clearAllHistory: () => Promise<void>;
  toggleItemFavorite: (pluginId: string, itemId: string) => Promise<boolean>;

  addRepositoryByUrl: (url: string) => Promise<RepositorySummary>;
  addRepositoryByJson: (rawJson: string) => Promise<RepositorySummary>;
  toggleRepository: (repoId: string, enabled: boolean) => Promise<void>;
  refreshRepository: (repoId: string) => Promise<void>;
  removeRepository: (repoId: string) => Promise<void>;
  loadDefaultCatalog: () => Promise<RepositorySummary | null>;

  recheckMpv: (customPath?: string) => Promise<MpvStatus>;
  saveSettings: (patch: AppSettingsPatch) => Promise<AppSettings>;
  syncSimkl: () => Promise<void>;
  disconnectSimkl: () => Promise<void>;
  updateSimklItemStatus: (
    ids: ExternalIds,
    title: string,
    year: number | undefined,
    category: MediaCategory,
    status: SimklStatus
  ) => Promise<void>;
}

const DEFAULT_SETTINGS: AppSettings = {
  customMpvPath: "",
  preferredAspectRatio: "16:9",
  scrobbleThreshold: 85,
  autoSyncSimkl: true,
  simklClientId: "",
  defaultPlayer: "builtin",
  audioPreference: "sub",
  preferredAudioLang: "en",
  preferredSubtitleLang: "en",
  preferredQuality: "auto",
  autoSkipIntro: false,
  manualSkipSecs: 85,
  dnsMode: "system",
};

const DEFAULT_MPV: MpvStatus = {
  found: false,
  customPathInvalid: false,
  installCommand: "winget install --id shinchiro.mpv -e",
};

const DEFAULT_SIMKL: SimklAccountStatus = {
  connected: false,
  queuedCount: 0,
  hasClientId: false,
};

const DEFAULT_DIAG: StorageDiagnostics = {
  dbPath: "",
  portableMode: false,
  repoCount: 0,
  catalogCount: 0,
  historyCount: 0,
};

const AppStoreContext = createContext<AppStoreValue | null>(null);
const AppActivityContext = createContext<AppActivityContextValue | null>(null);
const SearchInputContext = createContext<SearchInputContextValue | null>(null);

export function AppStoreProvider({ children }: { children: ReactNode }) {
  const [bootstrapping, setBootstrapping] = useState(true);
  const [catalogLoading, setCatalogLoading] = useState(false);
  const [activeView, setActiveViewState] = useState<NavView>("browse");
  const [sidebarCollapsed, setSidebarCollapsed] = useState(false);
  const [searchInput, setSearchInputState] = useState("");
  const [debouncedQuery, setDebouncedQuery] = useState("");
  const [categoryFilter, setCategoryFilterState] = useState<CategoryFilter>("all");
  const [languageFilter, setLanguageFilterState] = useState<string>("all");
  const [includeUntaggedInLanguageFilter, setIncludeUntaggedInLanguageFilter] = useState(false);
  const [languageScanProgress, setLanguageScanProgress] =
    useState<LanguageScanProgressEvent | null>(null);

  const [repositories, setRepositories] = useState<RepositorySummary[]>([]);
  const [rawCatalog, setRawCatalog] = useState<CatalogItem[]>([]);
  const [providerLanguageItems, setProviderLanguageItems] = useState<CatalogItem[]>([]);
  const [history, setHistory] = useState<WatchHistoryEntry[]>([]);
  const [library, setLibrary] = useState<LibrarySnapshot>({ favorites: [], simklItems: [] });
  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [mpvStatus, setMpvStatus] = useState<MpvStatus>(DEFAULT_MPV);
  const [simklStatus, setSimklStatus] = useState<SimklAccountStatus>(DEFAULT_SIMKL);
  const [simklSyncState, setSimklSyncState] = useState<"idle" | "syncing" | "error" | "offline">(
    "idle"
  );
  const [diagnostics, setDiagnostics] = useState<StorageDiagnostics>(DEFAULT_DIAG);

  const [playingItemId, setPlayingItemId] = useState<string | null>(null);
  const [launchingPlayback, setLaunchingPlayback] = useState<LaunchingPlaybackState | null>(null);
  const [activePlayback, setActivePlayback] = useState<ActivePlaybackSession | null>(null);
  const [detailTarget, setDetailTarget] = useState<CatalogDetailTarget | null>(null);
  const [secondaryDetailTarget, setSecondaryDetailTarget] =
    useState<GlobalSecondaryDetail | null>(null);
  const [mpvDialogOpen, setMpvDialogOpen] = useState(false);
  const [addRepoModalOpen, setAddRepoModalOpen] = useState(false);
  const [simklModalOpen, setSimklModalOpen] = useState(false);
  const { pushToast, dismissToast } = useToastActions();

  const searchInputRef = useRef<HTMLInputElement | null>(null);
  const queryRef = useRef(debouncedQuery);
  const categoryRef = useRef(categoryFilter);
  const historyRef = useRef(history);
  const rawCatalogRef = useRef(rawCatalog);
  const repositoriesRef = useRef(repositories);
  const libraryRef = useRef(library);
  queryRef.current = debouncedQuery;
  categoryRef.current = categoryFilter;
  historyRef.current = history;
  rawCatalogRef.current = rawCatalog;
  repositoriesRef.current = repositories;
  libraryRef.current = library;

  const refreshCatalog = useCallback(async (q: string, cat: CategoryFilter) => {
    setCatalogLoading(true);
    try {
      const page = await queryCatalog(q, cat, 3000, 0);
      setRawCatalog(page.items);
    } catch (err) {
      const parsed = parseIpcError(err);
      pushToast("error", "Catalog query failed", parsed.message);
    } finally {
      setCatalogLoading(false);
    }
  }, [pushToast]);

  const refreshAll = useCallback(async () => {
    try {
      const state = await getBootstrapState();
      setRepositories(state.repositories);
      const enabledRepoIds = new Set(
        state.repositories.filter((r) => r.enabled).map((r) => r.id)
      );
      setDetailTarget((cur) =>
        cur && !enabledRepoIds.has(cur.pluginId) ? null : cur
      );
      setHistory(state.history);
      setLibrary(state.library);
      setSettings(state.settings);
      setMpvStatus(state.mpvStatus);
      setSimklStatus(state.simklStatus);
      setDiagnostics(state.diagnostics);

      if (queryRef.current || categoryRef.current !== "all") {
        const page = await queryCatalog(queryRef.current, categoryRef.current, 3000, 0);
        startTransition(() => {
          setRawCatalog(page.items);
        });
      } else {
        startTransition(() => {
          setRawCatalog(state.catalog);
        });
      }
    } catch (err) {
      const parsed = parseIpcError(err);
      pushToast("error", "Failed to load WinStream state", parsed.message);
    }
  }, [pushToast]);

  // Initial hydration
  useEffect(() => {
    let active = true;
    (async () => {
      try {
        const state = await getBootstrapState();
        if (!active) return;
        setRepositories(state.repositories);
        setRawCatalog(state.catalog);
        setHistory(state.history);
        setLibrary(state.library);
        setSettings(state.settings);
        void cs3SetDnsMode(state.settings.dnsMode ?? "system");
        setMpvStatus(state.mpvStatus);
        setSimklStatus(state.simklStatus);
        setDiagnostics(state.diagnostics);
      } catch (err) {
        if (!active) return;
        const parsed = parseIpcError(err);
        pushToast("error", "Startup failed", parsed.message);
      } finally {
        if (active) setBootstrapping(false);
      }
    })();
    return () => {
      active = false;
    };
  }, [pushToast]);

  // Debounced search query -> SQLite FTS5
  useEffect(() => {
    const timer = window.setTimeout(() => {
      startTransition(() => {
        setDebouncedQuery(searchInput.trim());
      });
    }, 180);
    return () => window.clearTimeout(timer);
  }, [searchInput]);

  useEffect(() => {
    if (bootstrapping) return;
    void refreshCatalog(debouncedQuery, categoryFilter);
  }, [bootstrapping, debouncedQuery, categoryFilter, refreshCatalog]);

  // Live backend events (mpv Named Pipe IPC & Simkl background sync)
  useEffect(() => {
    let unlistenProgress: (() => void) | undefined;
    let unlistenEnded: (() => void) | undefined;
    let unlistenEmbeddedClosed: (() => void) | undefined;
    let unlistenSimkl: (() => void) | undefined;
    let unlistenLanguageScan: (() => void) | undefined;
    let unlistenHistoryUpdated: (() => void) | undefined;
    let unlistenCatalogSeeded: (() => void) | undefined;

    (async () => {
      try {
        unlistenProgress = await onMpvProgress((ev) => {
          const evKey = ev.episodeKey ?? "";
          const existsInHistory = historyRef.current.some(
            (h) =>
              h.pluginId === ev.pluginId &&
              h.itemId === ev.itemId &&
              (h.episodeKey ?? "") === evKey
          );
          if (existsInHistory) {
            setHistory((prev) =>
              prev.map((h) =>
                h.pluginId === ev.pluginId &&
                h.itemId === ev.itemId &&
                (h.episodeKey ?? "") === evKey
                  ? {
                      ...h,
                      positionSecs: ev.positionSecs,
                      durationSecs: ev.durationSecs > 0 ? ev.durationSecs : h.durationSecs,
                      completed: ev.completed || h.completed,
                    }
                  : h
              )
            );
          } else {
            void refreshAll();
          }
          setRawCatalog((prev) =>
            prev.map((c) =>
              c.pluginId === ev.pluginId && c.itemId === ev.itemId
                ? {
                    ...c,
                    progressSecs: ev.positionSecs,
                    durationSecs: ev.durationSecs > 0 ? ev.durationSecs : c.durationSecs,
                    completed: ev.completed || c.completed,
                  }
                : c
            )
          );
        });

        unlistenEnded = await onMpvEnded(() => {
          void refreshAll();
          window.dispatchEvent(
            new CustomEvent("winstream:progress-changed", { detail: { immediate: true } })
          );
        });

        unlistenEmbeddedClosed = await onEmbeddedMpvClosed(() => {
          void refreshAll();
          window.dispatchEvent(
            new CustomEvent("winstream:progress-changed", { detail: { immediate: true } })
          );
        });

        unlistenSimkl = await onSimklSyncStatus((ev) => {
          setSimklSyncState(ev.state);
          setSimklStatus((prev) => ({
            ...prev,
            lastSyncedAt: ev.lastSyncedAt ?? prev.lastSyncedAt,
            queuedCount: ev.queuedCount,
          }));
          if (ev.state === "idle") {
            void refreshAll();
          }
        });

        unlistenLanguageScan = await onLanguageScanProgress((ev) => {
          setLanguageScanProgress(ev.done ? null : ev);
        });

        unlistenHistoryUpdated = await onHistoryUpdated(() => {
          void listHistory()
            .then((next) => setHistory(next))
            .catch(() => {});
        });

        unlistenCatalogSeeded = await onDefaultCatalogSeeded(() => {
          void refreshAll();
        });
      } catch {
        // Ignore when running Vite outside Tauri desktop container
      }
    })();

    return () => {
      unlistenProgress?.();
      unlistenEnded?.();
      unlistenEmbeddedClosed?.();
      unlistenSimkl?.();
      unlistenLanguageScan?.();
      unlistenHistoryUpdated?.();
      unlistenCatalogSeeded?.();
    };
  }, [refreshAll]);

  const languageCatalogPool = useMemo(
    () => (providerLanguageItems.length > 0 ? [...rawCatalog, ...providerLanguageItems] : rawCatalog),
    [providerLanguageItems, rawCatalog]
  );
  const availableLanguages = useMemo(
    () => collectAvailableLanguages(languageCatalogPool),
    [languageCatalogPool]
  );
  const untaggedLanguageCount = useMemo(
    () => countUntaggedItems(rawCatalog),
    [rawCatalog]
  );

  const catalog = useMemo(
    () => filterItemsByLanguage(rawCatalog, languageFilter, includeUntaggedInLanguageFilter),
    [rawCatalog, languageFilter, includeUntaggedInLanguageFilter]
  );

  const resetFilters = useCallback(() => {
    setSearchInputState("");
    setDebouncedQuery("");
    setCategoryFilterState("all");
    setLanguageFilterState("all");
    setIncludeUntaggedInLanguageFilter(false);
  }, []);

  const detectCatalogLanguages = useCallback(async () => {
    if (languageScanProgress) return;
    setLanguageScanProgress({ scanned: 0, total: untaggedLanguageCount, enriched: 0, done: false });
    try {
      const summary = await enrichCatalogLanguages();
      await refreshAll();
      if (summary.enriched > 0) {
        pushToast(
          "success",
          `Detected languages for ${summary.enriched} titles`,
          summary.remainingUntagged > 0
            ? `${summary.remainingUntagged} titles still have no external language metadata`
            : "All detectable titles are now tagged"
        );
      } else {
        pushToast(
          "info",
          "All detectable titles already tagged",
          summary.remainingUntagged > 0
            ? `${summary.remainingUntagged} titles had no external metadata match`
            : undefined
        );
      }
    } catch (err) {
      pushToast("error", "Language scan failed", parseIpcError(err).message);
    } finally {
      setLanguageScanProgress(null);
    }
  }, [languageScanProgress, pushToast, refreshAll, untaggedLanguageCount]);

  const openDetail = useCallback(
    (pluginId: string, itemId: string, options?: OpenDetailOptions) => {
      setSecondaryDetailTarget(null);
      setDetailTarget({
        pluginId,
        itemId,
        episodeKey: options?.episodeKey,
        backLabel: options?.backLabel,
      });
    },
    []
  );

  const openHistoryDetail = useCallback(
    async (entry: WatchHistoryEntry, backLabel: string) => {
      let extensions: ExtInstalledEntry[] = [];
      let providers: ProviderInfo[] = [];
      if (entry.pluginId.startsWith("ext:")) {
        try {
          extensions = await extListInstalled();
        } catch {
          extensions = [];
        }
      } else if (entry.pluginId.startsWith("provider:")) {
        try {
          providers = await listProviders();
        } catch {
          providers = [];
        }
      }
      const res = resolveHistoryDetailTarget(entry, {
        extensions,
        providers,
        repositories: repositoriesRef.current,
        catalog: rawCatalogRef.current,
      });
      if (res.kind === "extension") {
        setDetailTarget(null);
        setSecondaryDetailTarget({
          kind: "extension",
          extension: res.extension,
          itemUrl: res.itemUrl,
          itemTitle: res.itemTitle,
          itemPoster: res.itemPoster,
          initialEpisodeKey: res.initialEpisodeKey,
          backLabel,
        });
        return;
      }
      if (res.kind === "provider") {
        setDetailTarget(null);
        setSecondaryDetailTarget({
          kind: "provider",
          provider: res.provider,
          item: res.item,
          initialEpisodeKey: res.initialEpisodeKey,
          backLabel,
        });
        return;
      }
      if (res.kind === "catalog") {
        setSecondaryDetailTarget(null);
        setDetailTarget({
          pluginId: res.pluginId,
          itemId: res.itemId,
          episodeKey: res.episodeKey,
          backLabel,
        });
        return;
      }
      pushToast("info", res.title, res.detail, {
        label: "Search Title",
        onClick: () => {
          setDetailTarget(null);
          setSecondaryDetailTarget(null);
          setSearchInputState(res.searchTitle);
          startTransition(() => {
            setActiveViewState("search");
          });
        },
      });
    },
    [pushToast]
  );

  const closeDetail = useCallback(() => {
    setDetailTarget(null);
    setSecondaryDetailTarget(null);
  }, []);

  const setActiveView = useCallback((view: NavView) => {
    startTransition(() => {
      setDetailTarget(null);
      setSecondaryDetailTarget(null);
      setActiveViewState(view);
    });
  }, []);

  const setSearchInput = useCallback((value: string) => {
    setSearchInputState(value);
    if (value.trim().length > 0) {
      setDetailTarget(null);
      setSecondaryDetailTarget(null);
    }
  }, []);

  const setCategoryFilter = useCallback((cat: CategoryFilter) => {
    setDetailTarget(null);
    setSecondaryDetailTarget(null);
    setCategoryFilterState(cat);
  }, []);

  const setLanguageFilter = useCallback((lang: string) => {
    setDetailTarget(null);
    setSecondaryDetailTarget(null);
    setLanguageFilterState(lang);
  }, []);

  const openBuiltInPlayer = useCallback((session: ActivePlaybackSession) => {
    setActivePlayback(session);
  }, []);

  const closeBuiltInPlayer = useCallback(() => {
    setActivePlayback(null);
    window.setTimeout(() => {
      void refreshAll();
    }, 50);
  }, [refreshAll]);

  const launchExternalMpv = useCallback(
    async (request: PlayRequest): Promise<boolean> => {
      setPlayingItemId(request.itemId);
      try {
        await launchMpv(request);
        const label = request.episodeTitle
          ? `${request.title} â€” ${request.episodeTitle}`
          : request.title;
        pushToast("success", `Launched in mpv â€” ${label}`);
        await refreshAll();
        return true;
      } catch (err) {
        const parsed = parseIpcError(err);
        if (parsed.payload?.code === "MpvNotFound") {
          setMpvStatus((prev) => ({ ...prev, found: false, executablePath: undefined }));
          setMpvDialogOpen(true);
          pushToast(
            "error",
            "mpv player not found",
            "Install mpv via winget or set custom path."
          );
        } else {
          pushToast("error", "Playback failed", parsed.message);
        }
        return false;
      } finally {
        setPlayingItemId(null);
      }
    },
    [pushToast, refreshAll]
  );

  const handoffToExternalMpv = useCallback(
    async (currentSecs?: number) => {
      if (!activePlayback) return;
      const resumeSecs =
        currentSecs !== undefined && currentSecs >= 10
          ? currentSecs
          : activePlayback.request.resumeSecs;
      const ok = await launchExternalMpv({
        ...activePlayback.request,
        resumeSecs,
      });
      if (ok) {
        setActivePlayback(null);
      }
    },
    [activePlayback, launchExternalMpv]
  );

  const playStreamRequest = useCallback(
    async (request: PlayRequest, options?: PlayOptions) => {
      const isDashStream = /\.mpd($|\?)/i.test(request.streamUrl);
      const useExternal = Boolean(
        options?.forceExternal ||
          settings.defaultPlayer === "mpv" ||
          (isDashStream && !hasNativeAndroidPlayer() && !isWindowsPlatform() && mpvStatus.found)
      );
      const currentBadge = request.episodeKey
        ? formatEpisodeBadge({
            episodeKey: request.episodeKey,
            seasonNumber: request.seasonNumber,
            episodeNumber: request.episodeNumber,
            title: request.episodeTitle,
          })
        : null;
      const subtitle = currentBadge
        ? `${currentBadge}${
            request.episodeTitle &&
            request.episodeTitle.trim().toLowerCase() !== currentBadge.toLowerCase()
              ? ` · ${request.episodeTitle}`
              : ""
          }`
        : request.pluginName;

      setPlayingItemId(request.itemId);
      setLaunchingPlayback({
        title: request.title,
        subtitle,
        stage: useExternal ? "Launching external mpv..." : "Starting hardware player...",
      });

      try {
        if (useExternal) {
          await launchExternalMpv(request);
          return;
        }

        if (hasNativeAndroidPlayer()) {
          void recordPlaybackStart(request).catch(() => {});

          let sessionEpisodes = normalizeEpisodeOrder(options?.episodes ?? []);
          const currentEpIdx = request.episodeKey
            ? sessionEpisodes.findIndex((e) => e.episodeKey === request.episodeKey)
            : -1;
          const nextEp =
            currentEpIdx >= 0 && currentEpIdx + 1 < sessionEpisodes.length
              ? sessionEpisodes[currentEpIdx + 1]
              : undefined;

          const sourceList = options?.sources && options.sources.length > 0 ? options.sources : [];
          const payloadSources =
            sourceList.length > 0
              ? sourceList.map((src) => ({
                  url: src.url,
                  label: src.label,
                  quality: src.quality,
                  streamType: src.streamType,
                  headers: src.headers ?? request.headers,
                  subtitles: (
                    src.subtitles && src.subtitles.length > 0
                      ? src.subtitles
                      : (request.subtitles ?? [])
                  ).map((sub) => ({
                    url: sub.url,
                    label: sub.label,
                    lang: sub.lang ?? "",
                  })),
                }))
              : [
                  {
                    url: request.streamUrl,
                    label: request.pluginName,
                    quality: request.quality,
                    streamType: request.streamType,
                    headers: request.headers,
                    subtitles: (request.subtitles ?? []).map((sub) => ({
                      url: sub.url,
                      label: sub.label,
                      lang: sub.lang ?? "",
                    })),
                  },
                ];

          const selectedIdx = Math.max(
            0,
            payloadSources.findIndex((s) => s.url === request.streamUrl)
          );

          setLaunchingPlayback(null);
          setPlayingItemId(null);

          const skipIntervals = await Promise.race([
            resolveSkipIntervals({
              malId: request.externalIds?.malId,
              imdbId: request.externalIds?.imdbId,
              tmdbId: request.externalIds?.tmdbId,
              title: request.title,
              category: request.category,
              seasonNumber: request.seasonNumber,
              episodeNumber: request.episodeNumber,
            }).catch(() => []),
            new Promise<[]>((resolve) => window.setTimeout(() => resolve([]), 1500)),
          ]);

          window.__onAndroidEpisodeProgress = (prog) => {
            const epMatch = sessionEpisodes.find((e) => e.episodeKey === prog.episodeKey);
            sessionEpisodes = sessionEpisodes.map((ep) =>
              ep.episodeKey === prog.episodeKey
                ? {
                    ...ep,
                    positionSecs: Math.max(0, prog.positionSecs),
                    durationSecs: Math.max(ep.durationSecs, Math.max(0, prog.durationSecs)),
                    completed: ep.completed || prog.completed,
                  }
                : ep
            );
            void reportPlaybackProgress({
              pluginId: request.pluginId,
              itemId: request.itemId,
              episodeKey: prog.episodeKey,
              title: request.title,
              category: request.category,
              seasonNumber: epMatch?.seasonNumber ?? request.seasonNumber,
              episodeNumber: epMatch?.episodeNumber ?? request.episodeNumber,
              positionSecs: Math.max(0, prog.positionSecs),
              durationSecs: Math.max(0, prog.durationSecs),
              paused: !prog.completed,
              ended: prog.completed,
              externalIds: request.externalIds,
            }).catch(() => {});
          };

          window.__resolveAndroidEpisodePayload = (reqId: string, targetEpKey: string) => {
            void (async () => {
              const deliver = window.WinStreamAndroid?.deliverEpisodePayload?.bind(
                window.WinStreamAndroid
              );
              if (!deliver) return;
              const epIdx = sessionEpisodes.findIndex((e) => e.episodeKey === targetEpKey);
              const targetEp = epIdx >= 0 ? sessionEpisodes[epIdx] : undefined;
              if (!targetEp) {
                deliver(reqId, false, "Episode not found");
                return;
              }
              try {
                let nextSources = await resolveEpisodeStreamSources({
                  pluginId: request.pluginId,
                  pluginName: request.pluginName,
                  itemId: request.itemId,
                  category: request.category,
                  episode: targetEp,
                  stremioType: options?.stremioType,
                });
                nextSources = sortStreamSourcesByPreferredQuality(
                  sortSourcesByAudioPreference(
                    nextSources,
                    settings.audioPreference,
                    settings.preferredAudioLang
                  ),
                  settings.preferredQuality
                );
                const firstSrc = nextSources[0];
                if (!firstSrc) {
                  deliver(reqId, false, "No playable streams found");
                  return;
                }
                const nextSkipIntervals = await Promise.race([
                  resolveSkipIntervals({
                    malId: request.externalIds?.malId,
                    imdbId: request.externalIds?.imdbId,
                    tmdbId: request.externalIds?.tmdbId,
                    title: request.title,
                    category: request.category,
                    seasonNumber: targetEp.seasonNumber,
                    episodeNumber: targetEp.episodeNumber,
                  }).catch(() => []),
                  new Promise<[]>((resolve) => window.setTimeout(() => resolve([]), 1500)),
                ]);
                const afterEp =
                  epIdx + 1 < sessionEpisodes.length ? sessionEpisodes[epIdx + 1] : undefined;
                const badge = formatEpisodeBadge(targetEp);
                const resume =
                  !targetEp.completed && targetEp.positionSecs >= 10
                    ? targetEp.positionSecs
                    : undefined;
                void recordPlaybackStart({
                  ...request,
                  episodeKey: targetEp.episodeKey,
                  episodeTitle: targetEp.title,
                  seasonNumber: targetEp.seasonNumber,
                  episodeNumber: targetEp.episodeNumber,
                  streamUrl: firstSrc.url,
                  streamType: firstSrc.streamType,
                  quality: firstSrc.quality,
                  headers: firstSrc.headers,
                  subtitles: firstSrc.subtitles,
                  resumeSecs: resume,
                }).catch(() => {});

                const epPayload: AndroidPlayerPayload = {
                  title: request.title,
                  episodeKey: targetEp.episodeKey,
                  episodeBadge: badge,
                  episodeTitle: targetEp.title,
                  pluginName: request.pluginName,
                  resumeSecs: resume,
                  scrobbleThreshold: settings.scrobbleThreshold,
                  hasNextEpisode: Boolean(afterEp),
                  nextEpisodeKey: afterEp?.episodeKey,
                  nextEpisodeLabel: afterEp ? `Next (${formatEpisodeBadge(afterEp)})` : undefined,
                  selectedSourceIndex: 0,
                  preferredAudioLang: settings.preferredAudioLang,
                  preferredSubtitleLang: settings.preferredSubtitleLang,
                  audioPreference: settings.audioPreference,
                  autoSkipIntro: settings.autoSkipIntro,
                  manualSkipSecs: settings.manualSkipSecs,
                  imdbId: request.externalIds?.imdbId,
                  category: request.category,
                  seasonNumber: targetEp.seasonNumber,
                  episodeNumber: targetEp.episodeNumber,
                  skipIntervals: nextSkipIntervals.map((sk) => ({
                    label: sk.label,
                    startSecs: sk.startSecs,
                    endSecs: sk.endSecs,
                  })),
                  sources: nextSources.map((src) => ({
                    url: src.url,
                    label: src.label,
                    quality: src.quality,
                    streamType: src.streamType,
                    headers: src.headers ?? request.headers,
                    subtitles: (src.subtitles ?? []).map((sub) => ({
                      url: sub.url,
                      label: sub.label,
                      lang: sub.lang ?? "",
                    })),
                  })),
                  episodes: sessionEpisodes.map((ep) => ({
                    episodeKey: ep.episodeKey,
                    displayLabel: formatEpisodeBadge(ep),
                    title: ep.title,
                    completed: ep.completed,
                    positionSecs: ep.positionSecs,
                    durationSecs: ep.durationSecs,
                  })),
                };
                deliver(reqId, true, JSON.stringify(epPayload));
              } catch (err) {
                deliver(reqId, false, parseIpcError(err).message);
              }
            })();
          };

          let result;
          try {
            result = await launchNativeAndroidPlayer({
              title: request.title,
              episodeKey: request.episodeKey,
              episodeBadge: currentBadge ?? undefined,
              episodeTitle: request.episodeTitle,
              pluginName: request.pluginName,
              resumeSecs: request.resumeSecs,
              scrobbleThreshold: settings.scrobbleThreshold,
              hasNextEpisode: Boolean(nextEp),
              nextEpisodeKey: nextEp?.episodeKey,
              nextEpisodeLabel: nextEp ? `Next (${formatEpisodeBadge(nextEp)})` : undefined,
              selectedSourceIndex: selectedIdx,
              preferredAudioLang: settings.preferredAudioLang,
              preferredSubtitleLang: settings.preferredSubtitleLang,
              audioPreference: settings.audioPreference,
              autoSkipIntro: settings.autoSkipIntro,
              manualSkipSecs: settings.manualSkipSecs,
              imdbId: request.externalIds?.imdbId,
              category: request.category,
              seasonNumber: request.seasonNumber,
              episodeNumber: request.episodeNumber,
              skipIntervals: skipIntervals.map((sk) => ({
                label: sk.label,
                startSecs: sk.startSecs,
                endSecs: sk.endSecs,
              })),
              sources: payloadSources,
              episodes: sessionEpisodes.map((ep) => ({
                episodeKey: ep.episodeKey,
                displayLabel: formatEpisodeBadge(ep),
                title: ep.title,
                completed: ep.completed,
                positionSecs: ep.positionSecs,
                durationSecs: ep.durationSecs,
              })),
            });
          } finally {
            window.__onAndroidEpisodeProgress = undefined;
            window.__resolveAndroidEpisodePayload = undefined;
          }

          if (result.error) {
            pushToast("error", "Native player error", result.error);
          }

          const finalEpKey = result.finalEpisodeKey || request.episodeKey;
          const finalEpObj = finalEpKey
            ? sessionEpisodes.find((e) => e.episodeKey === finalEpKey)
            : undefined;

          void reportPlaybackProgress({
            pluginId: request.pluginId,
            itemId: request.itemId,
            episodeKey: finalEpKey,
            title: request.title,
            category: request.category,
            seasonNumber: finalEpObj?.seasonNumber ?? request.seasonNumber,
            episodeNumber: finalEpObj?.episodeNumber ?? request.episodeNumber,
            positionSecs: Math.max(0, result.positionSecs),
            durationSecs: Math.max(0, result.durationSecs),
            paused: !result.completed,
            ended: result.completed,
            externalIds: request.externalIds,
          })
            .catch(() => {})
            .finally(() => {
              window.setTimeout(() => void refreshAll(), 60);
            });

          const updatedEpisodes = sessionEpisodes.map((ep) =>
            finalEpKey && ep.episodeKey === finalEpKey
              ? {
                  ...ep,
                  positionSecs: Math.max(0, result.positionSecs),
                  durationSecs: Math.max(ep.durationSecs, Math.max(0, result.durationSecs)),
                  completed: ep.completed || result.completed,
                }
              : ep
          );

          const requestedEp = result.nextEpisodeKey
            ? updatedEpisodes.find((e) => e.episodeKey === result.nextEpisodeKey)
            : undefined;
          if (requestedEp) {
            const reqBadge = formatEpisodeBadge(requestedEp);
            setLaunchingPlayback({
              title: request.title,
              subtitle:
                requestedEp.title &&
                requestedEp.title.trim().toLowerCase() !== reqBadge.toLowerCase()
                  ? `${reqBadge} · ${requestedEp.title}`
                  : reqBadge,
              stage: "Resolving episode...",
            });
            try {
              let nextSources = await resolveEpisodeStreamSources({
                pluginId: request.pluginId,
                pluginName: request.pluginName,
                itemId: request.itemId,
                category: request.category,
                episode: requestedEp,
                stremioType: options?.stremioType,
              });
              nextSources = sortSourcesByAudioPreference(
                nextSources,
                settings.audioPreference,
                settings.preferredAudioLang
              );
              const firstSrc = nextSources[0];
              if (firstSrc) {
                await playStreamRequest(
                  {
                    ...request,
                    episodeKey: requestedEp.episodeKey,
                    episodeTitle: requestedEp.title,
                    seasonNumber: requestedEp.seasonNumber,
                    episodeNumber: requestedEp.episodeNumber,
                    streamUrl: firstSrc.url,
                    streamType: firstSrc.streamType,
                    quality: firstSrc.quality,
                    headers: firstSrc.headers,
                    subtitles: firstSrc.subtitles,
                    resumeSecs:
                      !requestedEp.completed && requestedEp.positionSecs >= 10
                        ? requestedEp.positionSecs
                        : undefined,
                  },
                  {
                    sources: nextSources,
                    episodes: updatedEpisodes,
                    stremioType: options?.stremioType,
                  }
                );
              } else {
                pushToast("info", "No streams found for episode", reqBadge);
              }
            } catch (err) {
              pushToast("error", "Failed to load episode", parseIpcError(err).message);
            } finally {
              setLaunchingPlayback(null);
            }
          }
          return;
        }

        if (isWindowsPlatform() && mpvStatus.found) {
          try {
            await startEmbeddedMpv({
              request,
              sources: options?.sources ?? [],
              episodes: normalizeEpisodeOrder(options?.episodes ?? []),
              stremioType: options?.stremioType,
            });
            void refreshAll();
            return;
          } catch (err) {
            const parsed = parseIpcError(err);
            pushToast(
              "info",
              "Falling back to built-in player",
              parsed.message
            );
          }
        }

        setActivePlayback({
          request,
          sources: options?.sources ?? [],
          episodes: normalizeEpisodeOrder(options?.episodes ?? []),
          stremioType: options?.stremioType,
        });
      } finally {
        setLaunchingPlayback(null);
        setPlayingItemId(null);
      }
    },
    [
      launchExternalMpv,
      mpvStatus.found,
      pushToast,
      refreshAll,
      settings.audioPreference,
      settings.autoSkipIntro,
      settings.defaultPlayer,
      settings.manualSkipSecs,
      settings.preferredAudioLang,
      settings.preferredQuality,
      settings.preferredSubtitleLang,
      settings.scrobbleThreshold,
    ]
  );

  const playCatalogItem = useCallback(
    async (item: CatalogItem, forceExternal = false) => {
      setPlayingItemId(item.itemId);
      try {
        const detail = await getMediaDetail(item.pluginId, item.itemId);
        const allEps = detail.seasons.flatMap((s) => s.episodes);

        if (detail.item.category === "series" || allEps.length > 0) {
          const targetEp =
            (item.episodeKey && allEps.find((e) => e.episodeKey === item.episodeKey)) || allEps[0];
          if (!targetEp) {
            setPlayingItemId(null);
            openDetail(item.pluginId, item.itemId);
            return;
          }

          let epSources = targetEp.sources;
          let skippedP2p = 0;
          let noStreamAddons = false;
          if (epSources.length === 0) {
            const resolved = await resolveMediaStreams(
              item.pluginId,
              item.itemId,
              detail.item.category,
              targetEp.stremioVideoId,
              detail.stremioType
            );
            epSources = resolved.sources;
            skippedP2p = resolved.skippedP2pCount;
            noStreamAddons = Boolean(resolved.noStreamAddonsInstalled);
          }

          epSources = sortSourcesByAudioPreference(
            epSources,
            settings.audioPreference,
            settings.preferredAudioLang
          );
          const src = epSources[0];
          if (!src) {
            setPlayingItemId(null);
            openDetail(item.pluginId, item.itemId);
            pushToast(
              "info",
              noStreamAddons ? "No stream addons installed" : "No direct HTTP stream found",
              skippedP2p > 0
                ? `${skippedP2p} P2P/torrent stream(s) skipped (HTTP/HLS addons required)`
                : noStreamAddons
                  ? "Install an HTTP/HLS stream addon in Plugins / Repos, or add a provider/extension."
                  : "Select an episode or install a Stremio HTTP stream addon"
            );
            return;
          }

          const resumeSecs =
            !targetEp.completed && targetEp.positionSecs >= 10 ? targetEp.positionSecs : undefined;
          setPlayingItemId(null);
          await playStreamRequest(
            {
              pluginId: item.pluginId,
              pluginName: item.pluginName,
              itemId: item.itemId,
              title: item.title,
              episodeKey: targetEp.episodeKey,
              episodeTitle: targetEp.title,
              seasonNumber: targetEp.seasonNumber,
              episodeNumber: targetEp.episodeNumber,
              category: detail.item.category,
              streamUrl: src.url,
              streamType: src.streamType,
              quality: src.quality,
              posterUrl: detail.item.posterUrl,
              headers: src.headers,
              subtitles: src.subtitles,
              resumeSecs,
              externalIds: detail.item.externalIds,
            },
            {
              forceExternal,
              sources: epSources,
              episodes: allEps,
              stremioType: detail.stremioType,
            }
          );
          return;
        }

        let resolvedSources = detail.sources;
        let skippedP2p = 0;
        let noStreamAddons = Boolean(detail.noStreamAddonsInstalled);

        if (resolvedSources.length === 0 && !item.streamUrl) {
          const resolved = await resolveMediaStreams(
            item.pluginId,
            item.itemId,
            detail.item.category,
            undefined,
            detail.stremioType
          );
          resolvedSources = resolved.sources;
          skippedP2p = resolved.skippedP2pCount;
          noStreamAddons = Boolean(resolved.noStreamAddonsInstalled);
        }

        resolvedSources = sortSourcesByAudioPreference(
          resolvedSources,
          settings.audioPreference,
          settings.preferredAudioLang
        );
        const primarySource = resolvedSources[0];
        const finalUrl = primarySource?.url ?? item.streamUrl;
        if (!finalUrl) {
          setPlayingItemId(null);
          openDetail(item.pluginId, item.itemId);
          pushToast(
            "info",
            noStreamAddons ? "No stream addons installed" : "No playable HTTP stream found",
            skippedP2p > 0
              ? `${skippedP2p} P2P/torrent stream(s) skipped (HTTP/HLS addons required)`
              : noStreamAddons
                ? "Install an HTTP/HLS stream addon in Plugins / Repos, or add a provider/extension."
                : "Install a Stremio HTTP stream addon to stream this title"
          );
          return;
        }

        const resumeSecs =
          !item.completed && (item.progressSecs ?? 0) >= 10 ? item.progressSecs : undefined;
        setPlayingItemId(null);
        await playStreamRequest(
          {
            pluginId: item.pluginId,
            pluginName: item.pluginName,
            itemId: item.itemId,
            title: item.title,
            category: detail.item.category,
            streamUrl: finalUrl,
            streamType: primarySource?.streamType ?? item.streamType,
            quality: primarySource?.quality ?? item.quality,
            posterUrl: detail.item.posterUrl,
            headers: primarySource?.headers,
            subtitles: primarySource?.subtitles,
            resumeSecs,
            externalIds: detail.item.externalIds,
          },
          {
            forceExternal,
            sources: resolvedSources,
            stremioType: detail.stremioType,
          }
        );
      } catch (err) {
        setPlayingItemId(null);
        pushToast("error", "Failed to start playback", parseIpcError(err).message);
      }
    },
    [openDetail, playStreamRequest, pushToast, settings.audioPreference, settings.preferredAudioLang]
  );

  const resumeHistoryItem = useCallback(
    async (entry: WatchHistoryEntry) => {
      const resumeSecs = !entry.completed && entry.positionSecs >= 10 ? entry.positionSecs : undefined;
      let sources: StreamSource[] = [];
      let episodes: EpisodeDetail[] = [];
      let matchedSource: StreamSource | undefined;
      let stremioType: string | undefined;
      let posterUrl = entry.posterUrl;
      setLaunchingPlayback({
        title: entry.title,
        subtitle: entry.episodeKey
          ? formatEpisodeBadge({
              episodeKey: entry.episodeKey,
              title: entry.episodeTitle,
            })
          : entry.pluginName,
        stage: "Resolving stream...",
      });

      try {
        if (entry.pluginId.startsWith("ext:")) {
          const extId = entry.pluginId.slice("ext:".length);
          const detail = await extGetDetail(extId, entry.itemId).catch(() => null);
          if (detail) {
            posterUrl = detail.posterUrl || entry.posterUrl;
            episodes = normalizeEpisodeOrder(
              detail.episodes.map((ep, idx) => ({
                seasonNumber: 1,
                episodeNumber: parseExtEpisodeNumber(ep.name, idx),
                episodeKey: ep.url,
                title: ep.name,
                sources: [],
                positionSecs: 0,
                durationSecs: 0,
                completed: false,
              }))
            );
          }
          if (entry.episodeKey) {
            const videos = await extGetVideoList(extId, entry.episodeKey);
            sources = [...videos]
              .sort((a, b) => providerQualityRank(b.quality) - providerQualityRank(a.quality))
              .map(mapExtVideoToStreamSource);
            sources = sortSourcesByAudioPreference(
              sources,
              settings.audioPreference,
              settings.preferredAudioLang
            );
            matchedSource = sources.find((s) => s.url === entry.streamUrl) ?? sources[0];
          }
        } else if (entry.pluginId.startsWith("provider:")) {
          const providerId = entry.pluginId.slice("provider:".length);
          const resolved = await getStreams(providerId, entry.itemId, entry.episodeKey);
          sources = resolved.map((s) => mapProviderStreamToStreamSource(s, entry.pluginName));
          matchedSource = sources.find((s) => s.url === entry.streamUrl) ?? sources[0];
        } else {
          const detail = await getMediaDetail(entry.pluginId, entry.itemId);
          stremioType = detail.stremioType;
          posterUrl = detail.item.posterUrl ?? entry.posterUrl;
          episodes = detail.seasons.flatMap((s) => s.episodes);
          if (entry.episodeKey) {
            const ep = episodes.find((e) => e.episodeKey === entry.episodeKey);
            sources = ep?.sources ?? [];
            if (sources.length === 0) {
              const resolved = await resolveMediaStreams(
                entry.pluginId,
                entry.itemId,
                detail.item.category,
                ep?.stremioVideoId,
                detail.stremioType
              );
              sources = resolved.sources;
            }
          } else {
            sources = detail.sources;
            if (sources.length === 0) {
              const resolved = await resolveMediaStreams(
                entry.pluginId,
                entry.itemId,
                detail.item.category,
                undefined,
                detail.stremioType
              );
              sources = resolved.sources;
            }
          }
          sources = sortSourcesByAudioPreference(
            sources,
            settings.audioPreference,
            settings.preferredAudioLang
          );
          matchedSource = sources.find((s) => s.url === entry.streamUrl) ?? sources[0];
        }
      } catch {
        // Entry may belong to a removed repo; fall back directly to saved streamUrl
      }

      await playStreamRequest(
        {
          pluginId: entry.pluginId,
          pluginName: entry.pluginName,
          itemId: entry.itemId,
          title: entry.title,
          episodeKey: entry.episodeKey,
          episodeTitle: entry.episodeTitle,
          category: entry.category,
          streamUrl: matchedSource?.url ?? entry.streamUrl,
          streamType: matchedSource?.streamType ?? entry.streamType,
          quality: matchedSource?.quality ?? entry.quality,
          posterUrl,
          headers: matchedSource?.headers,
          subtitles: matchedSource?.subtitles,
          resumeSecs,
        },
        { sources, episodes, stremioType }
      );
    },
    [playStreamRequest, settings.audioPreference, settings.preferredAudioLang]
  );

  const openProviderDetail = useCallback(
    (
      provider: ProviderInfo,
      item: ProviderMediaItem,
      options?: OpenProviderDetailOptions
    ) => {
      setDetailTarget(null);
      setSecondaryDetailTarget({
        kind: "provider",
        provider,
        item,
        initialEpisodeKey: options?.initialEpisodeKey,
        backLabel: options?.backLabel ?? "Back",
        relatedItems: options?.relatedItems,
      });
    },
    []
  );

  const openExtensionDetail = useCallback(
    (
      extension: ExtInstalledEntry,
      itemUrl: string,
      itemTitle: string,
      options?: OpenExtensionDetailOptions
    ) => {
      setDetailTarget(null);
      setSecondaryDetailTarget({
        kind: "extension",
        extension,
        itemUrl,
        itemTitle,
        itemPoster: options?.itemPoster,
        initialEpisodeKey: options?.initialEpisodeKey,
        backLabel: options?.backLabel ?? "Back",
      });
    },
    []
  );

  const searchAcrossSources = useCallback(
    (rawTitle: string) => {
      const cleaned = cleanSearchTitle(rawTitle);
      setDetailTarget(null);
      setSecondaryDetailTarget(null);
      setSearchInput(cleaned);
      setActiveView("search");
    },
    [setActiveView, setSearchInput]
  );

  const markHistoryItemWatched = useCallback(
    async (entry: WatchHistoryEntry) => {
      try {
        const parsedEp = parseSeasonEpisodeKey(entry.episodeKey);
        const synced = await markEpisodeWatched({
          pluginId: entry.pluginId,
          itemId: entry.itemId,
          episodeKey: entry.episodeKey,
          title: entry.title,
          episodeTitle: entry.episodeTitle,
          category: entry.category,
          seasonNumber: parsedEp?.season,
          episodeNumber: parsedEp?.episode,
          posterUrl: entry.posterUrl,
        });
        const nextHistory = await listHistory();
        setHistory(nextHistory);
        pushToast(
          "success",
          "Marked as watched",
          synced ? `${entry.title} · Synced to Simkl` : entry.title
        );
      } catch (err) {
        pushToast("error", "Failed to mark watched", parseIpcError(err).message);
      }
    },
    [pushToast]
  );

  const deleteHistoryItem = useCallback(
    async (historyId: string) => {
      try {
        await removeHistoryEntry(historyId);
        await refreshAll();
        window.dispatchEvent(
          new CustomEvent("winstream:progress-changed", { detail: { immediate: true } })
        );
        pushToast("info", "Removed from history");
      } catch (err) {
        pushToast("error", "Failed to remove entry", parseIpcError(err).message);
      }
    },
    [pushToast, refreshAll]
  );

  const clearAllHistory = useCallback(async () => {
    try {
      await clearWatchHistory();
      await refreshAll();
      window.dispatchEvent(
        new CustomEvent("winstream:progress-changed", { detail: { immediate: true } })
      );
      pushToast("info", "Watch history cleared");
    } catch (err) {
      pushToast("error", "Failed to clear history", parseIpcError(err).message);
    }
  }, [pushToast, refreshAll]);

  const patchCatalogItemAudio = useCallback(
    (pluginId: string, itemId: string, audioLanguages: string[]) => {
      if (audioLanguages.length === 0) return;
      startTransition(() => {
        setRawCatalog((prev) =>
          prev.map((c) =>
            c.pluginId === pluginId && c.itemId === itemId ? { ...c, audioLanguages } : c
          )
        );
      });
    },
    []
  );

  const toggleItemFavorite = useCallback(
    async (pluginId: string, itemId: string) => {
      const nowFav = await toggleFavorite(pluginId, itemId);
      startTransition(() => {
        setRawCatalog((prev) =>
          prev.map((c) =>
            c.pluginId === pluginId && c.itemId === itemId ? { ...c, isFavorite: nowFav } : c
          )
        );
      });

      const item =
        rawCatalogRef.current.find((c) => c.pluginId === pluginId && c.itemId === itemId) ??
        libraryRef.current.favorites.find((c) => c.pluginId === pluginId && c.itemId === itemId);
      window.dispatchEvent(
        new CustomEvent("winstream:favorite-toggled", {
          detail: {
            pluginId,
            itemId,
            nowFav,
            title: item?.title,
            posterUrl: item?.posterUrl ?? null,
            mediaType: item?.category,
          },
        })
      );

      void getLibrarySnapshot()
        .then((snap) => setLibrary(snap))
        .catch(() => {});
      pushToast("info", nowFav ? "Added to Favorites" : "Removed from Favorites");
      return nowFav;
    },
    [pushToast]
  );

  const addRepositoryByUrl = useCallback(
    async (url: string) => {
      const summary = await addRepoFromUrl(url);
      await refreshAll();
      pushToast("success", `Repository added (${summary.itemCount} items)`, summary.name);
      return summary;
    },
    [pushToast, refreshAll]
  );

  const addRepositoryByJson = useCallback(
    async (rawJson: string) => {
      const summary = await addRepoFromJson(rawJson);
      await refreshAll();
      pushToast("success", `Repository added (${summary.itemCount} items)`, summary.name);
      return summary;
    },
    [pushToast, refreshAll]
  );

  const loadDefaultCatalog = useCallback(async () => {
    try {
      const summary = await loadDefaultCatalogCmd();
      await refreshAll();
      pushToast("success", `Default catalog loaded (${summary.itemCount} items)`, summary.name);
      return summary;
    } catch (err) {
      pushToast("error", "Failed to load default catalog", parseIpcError(err).message);
      return null;
    }
  }, [pushToast, refreshAll]);

  const toggleRepository = useCallback(
    async (repoId: string, enabled: boolean) => {
      try {
        await toggleRepo(repoId, enabled);
        await refreshAll();
        pushToast("info", enabled ? "Repository enabled" : "Repository disabled");
      } catch (err) {
        pushToast("error", "Failed to toggle repository", parseIpcError(err).message);
      }
    },
    [pushToast, refreshAll]
  );

  const refreshRepository = useCallback(
    async (repoId: string) => {
      try {
        const summary = await refreshRepo(repoId);
        await refreshAll();
        pushToast("success", `Refreshed ${summary.name}`, `${summary.itemCount} items loaded`);
      } catch (err) {
        pushToast("error", "Repository refresh failed", parseIpcError(err).message);
      }
    },
    [pushToast, refreshAll]
  );

  const removeRepository = useCallback(
    async (repoId: string) => {
      try {
        await removeRepo(repoId);
        await refreshAll();
        pushToast("info", "Repository removed");
      } catch (err) {
        pushToast("error", "Failed to remove repository", parseIpcError(err).message);
      }
    },
    [pushToast, refreshAll]
  );

  const recheckMpv = useCallback(
    async (customPath?: string) => {
      const status = await checkMpvStatus(customPath);
      setMpvStatus(status);
      return status;
    },
    []
  );

  const saveSettings = useCallback(
    async (patch: AppSettingsPatch) => {
      const updated = await updateSettings(patch);
      setSettings(updated);
      if (patch.dnsMode !== undefined) {
        void cs3SetDnsMode(updated.dnsMode ?? "system");
      }
      const mpv = await checkMpvStatus(updated.customMpvPath || undefined);
      setMpvStatus(mpv);
      await refreshAll();
      return updated;
    },
    [refreshAll]
  );

  const syncSimkl = useCallback(async () => {
    setSimklSyncState("syncing");
    try {
      const summary = await simklSyncNow();
      await refreshAll();
      pushToast(
        "success",
        "Synced Simkl library",
        `${summary.itemCount} items (${summary.flushedQueueCount} queued flushed)`
      );
    } catch (err) {
      setSimklSyncState("error");
      pushToast("error", "Simkl sync failed", parseIpcError(err).message);
    }
  }, [pushToast, refreshAll]);

  const disconnectSimkl = useCallback(async () => {
    try {
      await simklDisconnect();
      await refreshAll();
      pushToast("info", "Disconnected Simkl account");
    } catch (err) {
      pushToast("error", "Failed to disconnect Simkl", parseIpcError(err).message);
    }
  }, [pushToast, refreshAll]);

  const updateSimklItemStatus = useCallback(
    async (
      ids: ExternalIds,
      title: string,
      year: number | undefined,
      category: MediaCategory,
      status: SimklStatus
    ) => {
      try {
        await simklUpdateListStatus(ids, title, year, category, status);
        await refreshAll();
        pushToast("success", "Updated Simkl list");
      } catch (err) {
        const parsed = parseIpcError(err);
        if (parsed.payload?.code === "TrackerNetworkError" && parsed.payload.details.queued) {
          await refreshAll();
          pushToast("info", "Queued offline for Simkl sync");
          return;
        }
        pushToast("error", "Failed to update Simkl list", parsed.message);
      }
    },
    [pushToast, refreshAll]
  );

  const value = useMemo<AppStoreValue>(
    () => ({
      bootstrapping,
      catalogLoading,
      activeView,
      sidebarCollapsed,
      debouncedQuery,
      categoryFilter,
      languageFilter,
      availableLanguages,
      untaggedLanguageCount,
      includeUntaggedInLanguageFilter,
      repositories,
      catalog,
      history,
      library,
      settings,
      mpvStatus,
      simklStatus,
      diagnostics,
      activePlayback,
      detailTarget,
      secondaryDetailTarget,
      mpvDialogOpen,
      addRepoModalOpen,
      simklModalOpen,
      searchInputRef,

      setActiveView,
      setSidebarCollapsed,
      setSearchInput,
      setCategoryFilter,
      setLanguageFilter,
      setIncludeUntaggedInLanguageFilter,
      setProviderLanguageItems,
      resetFilters,
      searchAcrossSources,
      detectCatalogLanguages,
      openDetail,
      openProviderDetail,
      openExtensionDetail,
      openHistoryDetail,
      closeDetail,
      openBuiltInPlayer,
      closeBuiltInPlayer,
      handoffToExternalMpv,
      setMpvDialogOpen,
      setAddRepoModalOpen,
      setSimklModalOpen,
      pushToast,
      dismissToast,

      refreshAll,
      patchCatalogItemAudio,
      playCatalogItem,
      playStreamRequest,
      resumeHistoryItem,
      markHistoryItemWatched,
      deleteHistoryItem,
      clearAllHistory,
      toggleItemFavorite,

      addRepositoryByUrl,
      addRepositoryByJson,
      toggleRepository,
      refreshRepository,
      removeRepository,
      loadDefaultCatalog,

      recheckMpv,
      saveSettings,
      syncSimkl,
      disconnectSimkl,
      updateSimklItemStatus,
    }),
    [
      bootstrapping,
      catalogLoading,
      activeView,
      sidebarCollapsed,
      debouncedQuery,
      categoryFilter,
      languageFilter,
      availableLanguages,
      untaggedLanguageCount,
      includeUntaggedInLanguageFilter,
      repositories,
      catalog,
      history,
      library,
      settings,
      mpvStatus,
      simklStatus,
      diagnostics,
      activePlayback,
      detailTarget,
      secondaryDetailTarget,
      mpvDialogOpen,
      addRepoModalOpen,
      simklModalOpen,
      setActiveView,
      setSearchInput,
      setCategoryFilter,
      setLanguageFilter,
      resetFilters,
      searchAcrossSources,
      detectCatalogLanguages,
      openDetail,
      openProviderDetail,
      openExtensionDetail,
      openHistoryDetail,
      closeDetail,
      openBuiltInPlayer,
      closeBuiltInPlayer,
      handoffToExternalMpv,
      pushToast,
      dismissToast,
      refreshAll,
      patchCatalogItemAudio,
      playCatalogItem,
      playStreamRequest,
      resumeHistoryItem,
      markHistoryItemWatched,
      deleteHistoryItem,
      clearAllHistory,
      toggleItemFavorite,
      addRepositoryByUrl,
      addRepositoryByJson,
      toggleRepository,
      refreshRepository,
      removeRepository,
      loadDefaultCatalog,
      recheckMpv,
      saveSettings,
      syncSimkl,
      disconnectSimkl,
      updateSimklItemStatus,
    ]
  );

  const activityValue = useMemo<AppActivityContextValue>(
    () => ({
      playingItemId,
      launchingPlayback,
      languageScanProgress,
      simklSyncState,
      setLaunchingPlayback,
    }),
    [playingItemId, launchingPlayback, languageScanProgress, simklSyncState]
  );

  const searchInputValue = useMemo<SearchInputContextValue>(
    () => ({
      searchInput,
      setSearchInput,
      searchInputRef,
    }),
    [searchInput, setSearchInput]
  );

  return (
    <SearchInputContext.Provider value={searchInputValue}>
      <AppActivityContext.Provider value={activityValue}>
        <AppStoreContext.Provider value={value}>{children}</AppStoreContext.Provider>
      </AppActivityContext.Provider>
    </SearchInputContext.Provider>
  );
}

export function useAppActivity(): AppActivityContextValue {
  const ctx = useContext(AppActivityContext);
  if (!ctx) {
    throw new Error("useAppActivity must be used inside AppStoreProvider");
  }
  return ctx;
}

export function useSearchInput(): SearchInputContextValue {
  const ctx = useContext(SearchInputContext);
  if (!ctx) {
    throw new Error("useSearchInput must be used inside AppStoreProvider");
  }
  return ctx;
}

export function useAppStore(): AppStoreValue {
  const ctx = useContext(AppStoreContext);
  if (!ctx) {
    throw new Error("useAppStore must be used inside AppStoreProvider");
  }
  return ctx;
}
