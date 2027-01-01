import {
  Bookmark,
  ChevronLeft,
  ChevronRight,
  Clock,
  Compass,
  FolderGit2,
  Play,
  Puzzle,
  RefreshCw,
  Search,
  Settings,
  User,
} from "lucide-react";
import { useEffect, useState } from "react";
import { EXT_UPDATE_COUNT_EVENT, getExtensionUpdateCount } from "../lib/homePreferences";
import { isAndroidPlatform } from "../lib/platform";
import { useAppActivity, useAppStore } from "../store/useAppStore";
import { useSyncStore } from "../store/useSyncStore";
import type { NavView } from "../types/media";

interface NavItem {
  id: NavView;
  label: string;
  icon: React.ComponentType<{ className?: string }>;
}

const NAV_ITEMS: NavItem[] = [
  { id: "browse", label: "Home / Browse", icon: Compass },
  { id: "search", label: "Search", icon: Search },
  { id: "library", label: "Library", icon: Bookmark },
  { id: "history", label: "History", icon: Clock },
  { id: "extensions", label: "Extensions", icon: Puzzle },
  { id: "plugins", label: "Plugins / Repos", icon: FolderGit2 },
  { id: "settings", label: "Settings", icon: Settings },
];

export function Sidebar() {
  const {
    activeView,
    detailTarget,
    setActiveView,
    sidebarCollapsed,
    setSidebarCollapsed,
    settings,
    mpvStatus,
    setMpvDialogOpen,
    simklStatus,
    setSimklModalOpen,
    syncSimkl,
  } = useAppStore();
  const { simklSyncState } = useAppActivity();
  const {
    syncSession,
    activeSyncProfile,
    syncStatus,
    setSyncModalOpen,
  } = useSyncStore();
  const [extUpdateCount, setExtUpdateCount] = useState<number>(() => getExtensionUpdateCount());

  useEffect(() => {
    const syncCount = () => setExtUpdateCount(getExtensionUpdateCount());
    window.addEventListener(EXT_UPDATE_COUNT_EVENT, syncCount);
    return () => window.removeEventListener(EXT_UPDATE_COUNT_EVENT, syncCount);
  }, []);

  return (
    <aside
      aria-label="Primary navigation"
      className={`hidden shrink-0 flex-col border-r border-[#27272a] bg-[#111114] transition-[width] duration-150 ease-out md:flex ${
        sidebarCollapsed ? "w-16" : "w-[220px]"
      }`}
    >
      {/* Brand header */}
      <div className="flex h-14 items-center justify-between border-b border-[#27272a] px-3">
        <button
          type="button"
          onClick={() => setActiveView("browse")}
          className="flex items-center gap-2.5 rounded-lg px-1 py-1 text-left focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
          title="WinStream Home"
        >
          <span className="flex h-7 w-7 shrink-0 items-center justify-center rounded-lg border border-[#3f3f46] bg-[#18181b] text-indigo-400">
            <Play className="h-3.5 w-3.5 fill-current" />
          </span>
          {!sidebarCollapsed && (
            <span className="text-[14px] font-semibold tracking-tight text-[#fafafa]">
              WinStream
            </span>
          )}
        </button>

        <button
          type="button"
          onClick={() => setSidebarCollapsed(!sidebarCollapsed)}
          aria-label={sidebarCollapsed ? "Expand sidebar" : "Collapse sidebar"}
          title={sidebarCollapsed ? "Expand sidebar" : "Collapse sidebar"}
          className="flex h-7 w-7 items-center justify-center rounded-md text-[#a1a1aa] transition-colors duration-150 hover:bg-[#1f1f23] hover:text-[#fafafa] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
        >
          {sidebarCollapsed ? (
            <ChevronRight className="h-4 w-4" />
          ) : (
            <ChevronLeft className="h-4 w-4" />
          )}
        </button>
      </div>

      {/* Navigation items */}
      <nav aria-label="Primary" className="flex-1 space-y-1 p-2.5">
        {NAV_ITEMS.map((item) => {
          const Icon = item.icon;
          const active = !detailTarget && activeView === item.id;
          return (
            <button
              key={item.id}
              type="button"
              onClick={() => setActiveView(item.id)}
              aria-current={active ? "page" : undefined}
              title={sidebarCollapsed ? item.label : undefined}
              className={`group flex h-9 w-full items-center gap-2.5 rounded-lg px-2.5 text-[13px] font-medium transition-all duration-100 active:scale-[0.97] active:bg-[#27272a] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 ${
                active
                  ? "border border-indigo-500/35 bg-indigo-500/14 text-[#fafafa]"
                  : "border border-transparent text-[#a1a1aa] hover:bg-[#1f1f23] hover:text-[#fafafa]"
              } ${sidebarCollapsed ? "justify-center px-0" : ""}`}
            >
              <Icon
                className={`h-4 w-4 shrink-0 ${
                  active ? "text-indigo-400" : "text-[#a1a1aa] group-hover:text-[#fafafa]"
                }`}
              />
              {!sidebarCollapsed && <span className="flex-1 truncate text-left">{item.label}</span>}
              {!sidebarCollapsed && item.id === "extensions" && extUpdateCount > 0 && (
                <span className="rounded-full bg-indigo-500 px-1.5 py-0.5 text-[10px] font-bold text-white tabular-nums">
                  {extUpdateCount}
                </span>
              )}
            </button>
          );
        })}
      </nav>

      {/* Profile, Engine & Simkl footer pills */}
      <div className="space-y-1.5 border-t border-[#27272a] p-2.5">
        <button
          type="button"
          onClick={() => setSyncModalOpen(true)}
          title={
            syncSession
              ? `${activeSyncProfile ? activeSyncProfile.name : syncSession.email} (${syncStatus}) — click to manage profiles & sync`
              : "Sign in to sync profiles and playlists"
          }
          className={`relative flex h-9 w-full items-center gap-2 rounded-lg border border-[#27272a] bg-[#18181b] px-2.5 text-[12px] font-medium text-[#a1a1aa] transition-colors duration-150 hover:border-[#3f3f46] hover:text-[#fafafa] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 ${
            sidebarCollapsed ? "justify-center px-0" : ""
          }`}
        >
          {activeSyncProfile ? (
            <span
              className="flex h-5 w-5 shrink-0 items-center justify-center rounded-full text-[10px] font-semibold text-white"
              style={{ backgroundColor: activeSyncProfile.avatar_color }}
            >
              {activeSyncProfile.name.trim().charAt(0).toUpperCase() || "?"}
            </span>
          ) : (
            <User className="h-4 w-4 shrink-0 text-[#a1a1aa]" />
          )}
          {!sidebarCollapsed && (
            <span className="min-w-0 flex-1 truncate text-left">
              {activeSyncProfile
                ? activeSyncProfile.name
                : syncSession
                  ? syncSession.email
                  : "Sign In / Profile"}
            </span>
          )}
          <span
            aria-label={`Sync status: ${syncStatus}`}
            className={`h-2 w-2 shrink-0 rounded-full ${
              sidebarCollapsed ? "absolute top-1.5 right-1.5" : ""
            } ${
              syncStatus === "syncing"
                ? "animate-pulse bg-indigo-400"
                : syncStatus === "synced"
                  ? "bg-emerald-500"
                  : syncStatus === "expired"
                    ? "bg-rose-500"
                    : syncStatus === "offline"
                      ? "bg-amber-400"
                      : "bg-[#52525b]"
            }`}
          />
        </button>

        {!isAndroidPlatform() && (
          <button
            type="button"
            onClick={() => setMpvDialogOpen(true)}
            title={
              mpvStatus.found
                ? `mpv Ready (${mpvStatus.executablePath ?? "PATH"})`
                : "mpv optional fallback not detected — click for setup"
            }
            className={`flex h-9 w-full items-center gap-2 rounded-lg border px-2.5 text-[12px] font-medium transition-colors duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 ${
              mpvStatus.found
                ? "border-[#27272a] bg-[#18181b] text-[#a1a1aa] hover:border-[#3f3f46] hover:text-[#fafafa]"
                : settings.defaultPlayer === "mpv"
                  ? "border-amber-500/35 bg-amber-500/10 text-amber-300 hover:bg-amber-500/15"
                  : "border-[#27272a] bg-[#18181b] text-[#71717a] hover:border-[#3f3f46] hover:text-[#fafafa]"
            } ${sidebarCollapsed ? "justify-center px-0" : ""}`}
          >
            <span
              className={`h-2 w-2 shrink-0 rounded-full ${
                mpvStatus.found
                  ? "bg-emerald-500"
                  : settings.defaultPlayer === "mpv"
                    ? "bg-amber-400"
                    : "bg-[#52525b]"
              }`}
            />
            {!sidebarCollapsed && (
              <span className="truncate">
                {mpvStatus.found
                  ? "mpv Ready"
                  : settings.defaultPlayer === "mpv"
                    ? "mpv Missing"
                    : "mpv Optional"}
              </span>
            )}
          </button>
        )}

        <button
          type="button"
          onClick={() => {
            if (simklStatus.connected) {
              void syncSimkl();
            } else {
              setSimklModalOpen(true);
            }
          }}
          title={
            simklStatus.connected
              ? `Simkl connected as ${simklStatus.username ?? "Member"} — click to sync`
              : "Connect Simkl account"
          }
          className={`flex h-9 w-full items-center gap-2 rounded-lg border border-[#27272a] bg-[#18181b] px-2.5 text-[12px] font-medium text-[#a1a1aa] transition-colors duration-150 hover:border-[#3f3f46] hover:text-[#fafafa] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 ${
            sidebarCollapsed ? "justify-center px-0" : ""
          }`}
        >
          {simklSyncState === "syncing" ? (
            <RefreshCw className="h-3.5 w-3.5 shrink-0 animate-spin text-indigo-400" />
          ) : (
            <span
              className={`h-2 w-2 shrink-0 rounded-full ${
                simklStatus.connected ? "bg-indigo-400" : "bg-[#52525b]"
              }`}
            />
          )}
          {!sidebarCollapsed && (
            <span className="truncate">
              {simklStatus.connected
                ? simklSyncState === "syncing"
                  ? "Syncing Simkl..."
                  : `Simkl: ${simklStatus.username ?? "Connected"}`
                : "Connect Simkl"}
            </span>
          )}
        </button>
      </div>
    </aside>
  );
}
