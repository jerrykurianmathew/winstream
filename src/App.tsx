import { Loader2 } from "lucide-react";
import { Suspense, lazy, useEffect, useRef } from "react";
import { AddRepoModal } from "./components/AddRepoModal";
import { MediaDetailDrawer } from "./components/MediaDetailDrawer";
import { MobileBottomNav } from "./components/MobileBottomNav";
import { MpvSetupDialog } from "./components/MpvSetupDialog";
import { Sidebar } from "./components/Sidebar";
import { SimklConnectModal } from "./components/SimklConnectModal";
import { ToastViewport } from "./components/ToastViewport";
import { TopBar } from "./components/TopBar";
import { isAndroidTvPlatform, moveSpatialFocus } from "./lib/platform";

const VideoPlayerOverlay = lazy(() =>
  import("./components/VideoPlayerOverlay").then((m) => ({
    default: m.VideoPlayerOverlay,
  }))
);
import { AppStoreProvider, useAppStore } from "./store/useAppStore";
import { BrowseView } from "./views/BrowseView";
import { HistoryView } from "./views/HistoryView";
import { LibraryView } from "./views/LibraryView";
import { PluginsView } from "./views/PluginsView";
import { SearchView } from "./views/SearchView";
import { SettingsView } from "./views/SettingsView";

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

  const isTv = isAndroidTvPlatform();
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

      if ((e.key === "/" && !inInput) || ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k")) {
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
    searchInputRef,
    setActiveView,
    setAddRepoModalOpen,
    setMpvDialogOpen,
    setSimklModalOpen,
    simklModalOpen,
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
            <BrowseView />
          </div>
          <div className={activeView !== "browse" && !detailTarget ? "" : "hidden"}>
            {activeView === "search" && <SearchView />}
            {activeView === "library" && <LibraryView />}
            {activeView === "history" && <HistoryView />}
            {activeView === "plugins" && <PluginsView />}
            {activeView === "settings" && <SettingsView />}
          </div>
          {detailTarget && <MediaDetailDrawer />}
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
        <Suspense fallback={null}>
          <VideoPlayerOverlay />
        </Suspense>
      )}
      <MpvSetupDialog />
      <AddRepoModal />
      <SimklConnectModal />
      <ToastViewport />
    </div>
  );
}

export default function App() {
  return (
    <AppStoreProvider>
      <AppShell />
    </AppStoreProvider>
  );
}
