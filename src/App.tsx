import { openUrl } from "@tauri-apps/plugin-opener";
import { ArrowUp, Download, Loader2, X } from "lucide-react";
import { Suspense, lazy, useEffect, useRef, useState } from "react";
import { CommandPalette } from "./components/CommandPalette";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { MobileBottomNav } from "./components/MobileBottomNav";
import { Sidebar } from "./components/Sidebar";
import { ToastViewport } from "./components/ToastViewport";
import { TopBar } from "./components/TopBar";
import { checkForUpdates, type UpdateCheckResult } from "./lib/features";
import { isAndroidTvPlatform, moveSpatialFocus } from "./lib/platform";
import {
  STORAGE_DISMISSED_VERSION_KEY,
  STORAGE_LAST_CHECK_KEY,
  isSafeReleaseUrl,
  shouldRunAutoUpdateCheck,
  shouldShowUpdateBanner,
} from "./lib/updateCheck";
import { AppStoreProvider, useAppActivity, useAppStore } from "./store/useAppStore";
import { SyncStoreProvider, useSyncStore } from "./store/useSyncStore";
import { BrowseView } from "./views/BrowseView";

const VideoPlayerOverlay = lazy(() =>
  import("./components/VideoPlayerOverlay").then((m) => ({
    default: m.VideoPlayerOverlay,
  }))
);
const MediaDetailDrawer = lazy(() =>
  import("./components/MediaDetailDrawer").then((m) => ({
    default: m.MediaDetailDrawer,
  }))
);
const AddRepoModal = lazy(() =>
  import("./components/AddRepoModal").then((m) => ({
    default: m.AddRepoModal,
  }))
);
const MpvSetupDialog = lazy(() =>
  import("./components/MpvSetupDialog").then((m) => ({
    default: m.MpvSetupDialog,
  }))
);
const SimklConnectModal = lazy(() =>
  import("./components/SimklConnectModal").then((m) => ({
    default: m.SimklConnectModal,
  }))
);
const ProfileSyncModal = lazy(() =>
  import("./components/ProfileSyncModal").then((m) => ({
    default: m.ProfileSyncModal,
  }))
);
const SearchView = lazy(() =>
  import("./views/SearchView").then((m) => ({
    default: m.SearchView,
  }))
);
const LibraryView = lazy(() =>
  import("./views/LibraryView").then((m) => ({
    default: m.LibraryView,
  }))
);
const HistoryView = lazy(() =>
  import("./views/HistoryView").then((m) => ({
    default: m.HistoryView,
  }))
);
const ExtensionsView = lazy(() =>
  import("./views/ExtensionsView").then((m) => ({
    default: m.ExtensionsView,
  }))
);
const PluginsView = lazy(() =>
  import("./views/PluginsView").then((m) => ({
    default: m.PluginsView,
  }))
);
const SettingsView = lazy(() =>
  import("./views/SettingsView").then((m) => ({
    default: m.SettingsView,
  }))
);
const ProviderDetailPanel = lazy(() =>
  import("./components/ProviderDetailPanel").then((m) => ({
    default: m.ProviderDetailPanel,
  }))
);
const ExtensionDetailPanel = lazy(() =>
  import("./components/ExtensionDetailPanel").then((m) => ({
    default: m.ExtensionDetailPanel,
  }))
);

function ViewFallback() {
  return (
    <div className="flex items-center justify-center py-16">
      <Loader2 className="h-5 w-5 animate-spin text-indigo-400" />
    </div>
  );
}

function AppShell() {
  const {
    activeView,
    setActiveView,
    searchInputRef,
    activePlayback,
    detailTarget,
    secondaryDetailTarget,
    openProviderDetail,
    closeDetail,
    mpvDialogOpen,
    setMpvDialogOpen,
    addRepoModalOpen,
    setAddRepoModalOpen,
    simklModalOpen,
    setSimklModalOpen,
  } = useAppStore();
  const { launchingPlayback } = useAppActivity();
  const { syncModalOpen, setSyncModalOpen } = useSyncStore();

  const isTv = isAndroidTvPlatform();
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [showScrollTop, setShowScrollTop] = useState(false);
  const [availableUpdate, setAvailableUpdate] = useState<UpdateCheckResult | null>(null);
  const mainRef = useRef<HTMLElement | null>(null);
  const savedScrollTopRef = useRef(0);
  const hadDetailRef = useRef(false);
  const hasDetail = Boolean(detailTarget || secondaryDetailTarget);

  useEffect(() => {
    const el = mainRef.current;
    if (!el) return;
    const onScroll = () => {
      setShowScrollTop(el.scrollTop > 600);
    };
    el.addEventListener("scroll", onScroll, { passive: true });
    onScroll();
    return () => el.removeEventListener("scroll", onScroll);
  }, []);

  useEffect(() => {
    setShowScrollTop(false);
  }, [activeView, hasDetail]);

  useEffect(() => {
    let lastCheckRaw: string | null;
    try {
      lastCheckRaw = window.localStorage.getItem(STORAGE_LAST_CHECK_KEY);
    } catch {
      return;
    }
    if (!shouldRunAutoUpdateCheck(Date.now(), lastCheckRaw)) {
      return;
    }
    let cancelled = false;
    const timer = window.setTimeout(() => {
      void (async () => {
        try {
          window.localStorage.setItem(STORAGE_LAST_CHECK_KEY, String(Date.now()));
          const res = await checkForUpdates();
          if (cancelled) return;
          const dismissed = window.localStorage.getItem(STORAGE_DISMISSED_VERSION_KEY);
          if (shouldShowUpdateBanner(res, dismissed)) {
            setAvailableUpdate(res);
          }
        } catch {
          // Silently ignore offline or non-Tauri environments during background check.
        }
      })();
    }, 4000);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, []);

  const handleDismissUpdate = () => {
    const latest = availableUpdate?.latestVersion?.trim();
    if (latest) {
      try {
        window.localStorage.setItem(STORAGE_DISMISSED_VERSION_KEY, latest);
      } catch {
        // Ignore storage errors
      }
    }
    setAvailableUpdate(null);
  };

  useEffect(() => {
    const el = mainRef.current;
    if (!el) return;
    if (hasDetail && !hadDetailRef.current) {
      savedScrollTopRef.current = el.scrollTop;
      el.scrollTop = 0;
    } else if (!hasDetail && hadDetailRef.current) {
      const targetTop = savedScrollTopRef.current;
      window.requestAnimationFrame(() => {
        if (mainRef.current) {
          mainRef.current.scrollTop = targetTop;
        }
      });
    }
    hadDetailRef.current = hasDetail;
  }, [hasDetail]);

  useEffect(() => {
    document.documentElement.classList.toggle("tv-mode", isTv);
    return () => {
      document.documentElement.classList.remove("tv-mode");
    };
  }, [isTv]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (activePlayback) return;
      const target = e.target as HTMLElement | null;
      const inInput =
        target?.tagName === "INPUT" ||
        target?.tagName === "TEXTAREA" ||
        target?.tagName === "SELECT" ||
        target?.isContentEditable;

      if (
        e.key === "Escape" ||
        e.key === "GoBack" ||
        e.key === "BrowserBack" ||
        (e.key === "Backspace" && !inInput)
      ) {
        if (paletteOpen) {
          e.preventDefault();
          setPaletteOpen(false);
          return;
        }
        if (mpvDialogOpen) {
          e.preventDefault();
          setMpvDialogOpen(false);
          return;
        }
        if (addRepoModalOpen) {
          e.preventDefault();
          setAddRepoModalOpen(false);
          return;
        }
        if (simklModalOpen) {
          e.preventDefault();
          setSimklModalOpen(false);
          return;
        }
        if (syncModalOpen) {
          e.preventDefault();
          setSyncModalOpen(false);
          return;
        }
        if (hasDetail) {
          e.preventDefault();
          closeDetail();
          return;
        }
        if (e.key === "Escape" && document.activeElement === searchInputRef.current) {
          searchInputRef.current?.blur();
        }
        return;
      }

      if (!inInput && (isTv || (document.activeElement && document.activeElement !== document.body))) {
        if (e.key === "ArrowUp") {
          if (moveSpatialFocus("up")) e.preventDefault();
          return;
        }
        if (e.key === "ArrowDown") {
          if (moveSpatialFocus("down")) e.preventDefault();
          return;
        }
        if (e.key === "ArrowLeft") {
          if (moveSpatialFocus("left")) e.preventDefault();
          return;
        }
        if (e.key === "ArrowRight") {
          if (moveSpatialFocus("right")) e.preventDefault();
          return;
        }
      }

      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setPaletteOpen((prev) => !prev);
        return;
      }

      if (e.key === "/" && !inInput) {
        e.preventDefault();
        if (activeView !== "browse" && activeView !== "search") {
          setActiveView("search");
        }
        window.setTimeout(() => {
          searchInputRef.current?.focus();
          searchInputRef.current?.select();
        }, 10);
      }
    };

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    activePlayback,
    activeView,
    addRepoModalOpen,
    closeDetail,
    hasDetail,
    isTv,
    mpvDialogOpen,
    paletteOpen,
    searchInputRef,
    setActiveView,
    setAddRepoModalOpen,
    setMpvDialogOpen,
    setSimklModalOpen,
    setSyncModalOpen,
    simklModalOpen,
    syncModalOpen,
  ]);

  useEffect(() => {
    window.__handleAndroidBack = () => {
      if (paletteOpen) {
        setPaletteOpen(false);
        return true;
      }
      if (mpvDialogOpen) {
        setMpvDialogOpen(false);
        return true;
      }
      if (addRepoModalOpen) {
        setAddRepoModalOpen(false);
        return true;
      }
      if (simklModalOpen) {
        setSimklModalOpen(false);
        return true;
      }
      if (syncModalOpen) {
        setSyncModalOpen(false);
        return true;
      }
      if (activePlayback) {
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
        return true;
      }
      if (hasDetail) {
        closeDetail();
        return true;
      }
      const subBackEvt = new CustomEvent("winstream:android-back", { cancelable: true });
      const notCancelled = window.dispatchEvent(subBackEvt);
      if (!notCancelled) {
        return true;
      }
      if (activeView !== "browse") {
        setActiveView("browse");
        return true;
      }
      return false;
    };
    return () => {
      window.__handleAndroidBack = undefined;
    };
  }, [
    activePlayback,
    activeView,
    addRepoModalOpen,
    closeDetail,
    hasDetail,
    mpvDialogOpen,
    paletteOpen,
    setActiveView,
    setAddRepoModalOpen,
    setMpvDialogOpen,
    setSimklModalOpen,
    setSyncModalOpen,
    simklModalOpen,
    syncModalOpen,
  ]);

  return (
    <div className="flex h-full w-full overflow-hidden bg-[#09090b] text-[#fafafa]">
      <Sidebar />

      <div className="flex min-w-0 flex-1 flex-col overflow-hidden">
        <TopBar onOpenPalette={() => setPaletteOpen(true)} />

        <main
          ref={mainRef}
          className={`flex-1 overflow-x-hidden overflow-y-auto p-3 pb-20 sm:p-5 md:pb-6 lg:p-6 ${
            isTv ? "px-10 py-7" : ""
          }`}
        >
          {availableUpdate && !activePlayback && (
            <div
              role="status"
              className="mb-4 flex flex-wrap items-center justify-between gap-2 rounded-xl border border-indigo-500/30 bg-indigo-500/10 px-3.5 py-2.5 text-[12px] text-indigo-100"
            >
              <div className="flex min-w-0 items-center gap-2">
                <Download className="h-4 w-4 shrink-0 text-indigo-300" />
                <span className="truncate">
                  WinStream <strong className="font-semibold">{availableUpdate.latestVersion}</strong> is
                  available{" "}
                  <span className="text-indigo-200/70">(current v{availableUpdate.currentVersion})</span>
                </span>
              </div>
              <div className="flex shrink-0 items-center gap-2">
                <button
                  type="button"
                  onClick={() => {
                    if (isSafeReleaseUrl(availableUpdate.releaseUrl)) {
                      void openUrl(availableUpdate.releaseUrl);
                    } else {
                      setActiveView("settings");
                    }
                  }}
                  className="h-7 rounded-md bg-indigo-500 px-2.5 text-[11px] font-medium text-white hover:bg-indigo-400"
                >
                  View Release
                </button>
                <button
                  type="button"
                  aria-label="Dismiss update notification"
                  onClick={handleDismissUpdate}
                  className="flex h-7 w-7 items-center justify-center rounded-md text-indigo-200 hover:bg-indigo-500/20 hover:text-white"
                >
                  <X className="h-3.5 w-3.5" />
                </button>
              </div>
            </div>
          )}
          <div className={activeView === "browse" && !hasDetail ? "min-w-0 max-w-full" : "hidden"}>
            <ErrorBoundary label="Home" onReset={() => setActiveView("browse")}>
              <BrowseView />
            </ErrorBoundary>
          </div>
          <div className={activeView !== "browse" && !hasDetail ? "min-w-0 max-w-full" : "hidden"}>
            <ErrorBoundary label="View" onReset={() => setActiveView("browse")}>
              <Suspense fallback={<ViewFallback />}>
                {activeView === "search" && <SearchView />}
                {activeView === "library" && <LibraryView />}
                {activeView === "history" && <HistoryView />}
                {activeView === "extensions" && <ExtensionsView />}
                {activeView === "plugins" && <PluginsView />}
                {activeView === "settings" && <SettingsView />}
              </Suspense>
            </ErrorBoundary>
          </div>
          {detailTarget && (
            <ErrorBoundary label="Details" onReset={closeDetail}>
              <Suspense fallback={<ViewFallback />}>
                <MediaDetailDrawer />
              </Suspense>
            </ErrorBoundary>
          )}
          {secondaryDetailTarget?.kind === "provider" && (
            <ErrorBoundary label="Details" onReset={closeDetail}>
              <Suspense fallback={<ViewFallback />}>
                <ProviderDetailPanel
                  provider={secondaryDetailTarget.provider}
                  item={secondaryDetailTarget.item}
                  initialEpisodeKey={secondaryDetailTarget.initialEpisodeKey}
                  backLabel={secondaryDetailTarget.backLabel}
                  relatedItems={secondaryDetailTarget.relatedItems}
                  onSelectRelated={(rel) =>
                    openProviderDetail(secondaryDetailTarget.provider, rel, {
                      backLabel: secondaryDetailTarget.backLabel,
                      relatedItems: secondaryDetailTarget.relatedItems,
                    })
                  }
                  onBack={closeDetail}
                />
              </Suspense>
            </ErrorBoundary>
          )}
          {secondaryDetailTarget?.kind === "extension" && (
            <ErrorBoundary label="Details" onReset={closeDetail}>
              <Suspense fallback={<ViewFallback />}>
                <ExtensionDetailPanel
                  extension={secondaryDetailTarget.extension}
                  itemUrl={secondaryDetailTarget.itemUrl}
                  itemTitle={secondaryDetailTarget.itemTitle}
                  itemPoster={secondaryDetailTarget.itemPoster}
                  initialEpisodeKey={secondaryDetailTarget.initialEpisodeKey}
                  backLabel={secondaryDetailTarget.backLabel}
                  onBack={closeDetail}
                />
              </Suspense>
            </ErrorBoundary>
          )}
        </main>
      </div>

      <MobileBottomNav />

      {showScrollTop && !activePlayback && (
        <button
          type="button"
          aria-label="Back to top"
          onClick={() => mainRef.current?.scrollTo({ top: 0, behavior: "smooth" })}
          className="fixed right-4 bottom-20 z-30 flex h-10 w-10 items-center justify-center rounded-full border border-[#3f3f46] bg-[#18181b]/95 text-[#fafafa] shadow-lg backdrop-blur transition-colors hover:border-indigo-500/60 hover:bg-[#1f1f23] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 md:right-6 md:bottom-6"
        >
          <ArrowUp className="h-4 w-4" />
        </button>
      )}

      {launchingPlayback && !activePlayback && (
        <div
          role="status"
          aria-live="polite"
          className="fixed inset-0 z-50 flex flex-col items-center justify-center bg-[#09090b]/95 px-6 text-center backdrop-blur-md"
        >
          <div className="flex h-14 w-14 items-center justify-center rounded-2xl border border-indigo-500/30 bg-indigo-500/10 text-indigo-400 shadow-lg">
            <Loader2 className="h-7 w-7 animate-spin" />
          </div>
          <h2 className="mt-5 max-w-md truncate text-[18px] font-semibold text-[#fafafa]">
            {launchingPlayback.title}
          </h2>
          {launchingPlayback.subtitle && (
            <p className="mt-1 max-w-md truncate text-[13px] text-[#a1a1aa]">
              {launchingPlayback.subtitle}
            </p>
          )}
          <p className="mt-3 text-[13px] font-medium text-indigo-300">
            {launchingPlayback.stage}
          </p>
          <p className="mt-1 text-[11px] text-[#71717a]">Preparing playback...</p>
        </div>
      )}

      {activePlayback && (
        <ErrorBoundary label="Player">
          <Suspense fallback={null}>
            <VideoPlayerOverlay />
          </Suspense>
        </ErrorBoundary>
      )}
      <Suspense fallback={null}>
        {mpvDialogOpen && <MpvSetupDialog />}
        {addRepoModalOpen && <AddRepoModal />}
        {simklModalOpen && <SimklConnectModal />}
        {syncModalOpen && <ProfileSyncModal />}
      </Suspense>
      <CommandPalette open={paletteOpen} onClose={() => setPaletteOpen(false)} />
      <ToastViewport />
    </div>
  );
}

export default function App() {
  return (
    <AppStoreProvider>
      <SyncStoreProvider>
        <AppShell />
      </SyncStoreProvider>
    </AppStoreProvider>
  );
}
