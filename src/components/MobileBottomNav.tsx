import { Bookmark, Clock, Compass, Puzzle, Search, Settings } from "lucide-react";
import { useEffect, useState } from "react";
import { hasNativeCloudStreamHost } from "../lib/cloudstreamAndroid";
import { EXT_UPDATE_COUNT_EVENT, getExtensionUpdateCount } from "../lib/homePreferences";
import { useAppStore } from "../store/useAppStore";
import type { NavView } from "../types/media";

export function MobileBottomNav() {
  const { activeView, detailTarget, secondaryDetailTarget, setActiveView } = useAppStore();
  const [lastSourcesView, setLastSourcesView] = useState<"extensions" | "plugins">(() =>
    hasNativeCloudStreamHost() ? "extensions" : "plugins"
  );
  const [updateCount, setUpdateCount] = useState<number>(() => getExtensionUpdateCount());

  useEffect(() => {
    if (activeView === "extensions" || activeView === "plugins") {
      setLastSourcesView(activeView);
    }
  }, [activeView]);

  useEffect(() => {
    const syncCount = () => setUpdateCount(getExtensionUpdateCount());
    window.addEventListener(EXT_UPDATE_COUNT_EVENT, syncCount);
    return () => window.removeEventListener(EXT_UPDATE_COUNT_EVENT, syncCount);
  }, []);

  const navItems: {
    id: NavView;
    label: string;
    icon: React.ComponentType<{ className?: string }>;
    matchViews?: NavView[];
    badge?: number;
  }[] = [
    { id: "browse", label: "Home", icon: Compass },
    { id: "search", label: "Search", icon: Search },
    { id: "library", label: "Library", icon: Bookmark },
    { id: "history", label: "History", icon: Clock },
    {
      id: lastSourcesView,
      label: "Sources",
      icon: Puzzle,
      matchViews: ["extensions", "plugins"],
      badge: updateCount,
    },
    { id: "settings", label: "Settings", icon: Settings },
  ];

  return (
    <nav
      aria-label="Mobile navigation"
      className="pb-safe fixed right-0 bottom-0 left-0 z-30 flex items-center justify-around border-t border-[#27272a] bg-[#111114]/95 backdrop-blur-md md:hidden"
    >
      {navItems.map((item) => {
        const Icon = item.icon;
        const active =
          !detailTarget &&
          !secondaryDetailTarget &&
          (item.matchViews ? item.matchViews.includes(activeView) : activeView === item.id);
        return (
          <button
            key={item.label}
            type="button"
            onClick={() => setActiveView(item.id)}
            aria-current={active ? "page" : undefined}
            className={`relative flex min-h-[52px] min-w-[44px] flex-1 flex-col items-center justify-center gap-0.5 px-1 text-[10px] font-medium transition-all duration-100 active:scale-95 active:bg-[#1f1f23] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-indigo-500 ${
              active ? "text-indigo-400" : "text-[#a1a1aa] hover:text-[#fafafa]"
            }`}
          >
            <span className="relative">
              <Icon className="h-5 w-5" />
              {item.badge !== undefined && item.badge > 0 && (
                <span className="absolute -top-1.5 -right-2.5 flex h-4 min-w-4 items-center justify-center rounded-full bg-indigo-500 px-1 text-[9px] font-bold text-white tabular-nums">
                  {item.badge > 99 ? "99+" : item.badge}
                </span>
              )}
            </span>
            <span className="truncate">{item.label}</span>
          </button>
        );
      })}
    </nav>
  );
}
