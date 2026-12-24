import { Loader2 } from "lucide-react";
import { Suspense, lazy, useEffect, useRef, useState } from "react";
import { CommandPalette } from "./components/CommandPalette";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { MobileBottomNav } from "./components/MobileBottomNav";
import { Sidebar } from "./components/Sidebar";
import { ToastViewport } from "./components/ToastViewport";
import { TopBar } from "./components/TopBar";
import { isAndroidTvPlatform, moveSpatialFocus } from "./lib/platform";
import { AppStoreProvider, useAppStore } from "./store/useAppStore";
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
    launchingPlayback,
    activePlayback,
    detailTarget,
    closeDetail,
    mpvDialogOpen,
    setMpvDialogOpen,
    addRepoModalOpen,
    setAddRepoModalOpen,
    simklModalOpen,
    setSimklModalOpen,
  } = useAppStore();
  const { syncModalOpen, setSyncModalOpen } = useSyncStore();

  const isTv = isAndroidTvPlatform();
  const [paletteOpen, setPaletteOpen] = useState(false);
  const mainRef = useRef<HTMLElement | null>(null);
  const savedScrollTopRef = useRef(0);
  const hadDetailRef = useRef(false);
  const hasDetail = Boolean(detailTarget);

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
        if (detailTarget) {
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
    detailTarget,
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

  return (
    <div className="flex h-full w-full overflow-hidden bg-[#09090b] text-[#fafafa]">
      <Sidebar />

      <div className="flex min-w-0 flex-1 flex-col overflow-hidden">
        <TopBar />

        <main
          ref={mainRef}
          className={`flex-1 overflow-y-auto p-3 pb-20 sm:p-5 md:pb-6 lg:p-6 ${
            isTv ? "px-10 py-7" : ""
          }`}
        >
          <div className={activeView === "browse" && !detailTarget ? "" : "hidden"}>
            <ErrorBoundary label="Home" onReset={() => setActiveView("browse")}>
              <BrowseView />
            </ErrorBoundary>
          </div>
          <div className={activeView !== "browse" && !detailTarget ? "" : "hidden"}>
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
        </main>
      </div>

      <MobileBottomNav />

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
