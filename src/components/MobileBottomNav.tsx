import { Bookmark, Clock, Compass, FolderGit2, Search, Settings } from "lucide-react";
import { useAppStore } from "../store/useAppStore";
import type { NavView } from "../types/media";

const NAV_ITEMS: {
  id: NavView;
  label: string;
  icon: React.ComponentType<{ className?: string }>;
}[] = [
  { id: "browse", label: "Home", icon: Compass },
  { id: "search", label: "Search", icon: Search },
  { id: "library", label: "Library", icon: Bookmark },
  { id: "history", label: "History", icon: Clock },
  { id: "plugins", label: "Plugins", icon: FolderGit2 },
  { id: "settings", label: "Settings", icon: Settings },
];

export function MobileBottomNav() {
  const { activeView, detailTarget, secondaryDetailTarget, setActiveView } = useAppStore();

  return (
    <nav
      aria-label="Mobile navigation"
      className="pb-safe fixed right-0 bottom-0 left-0 z-30 flex items-center justify-around border-t border-[#27272a] bg-[#111114]/95 backdrop-blur-md md:hidden"
    >
      {NAV_ITEMS.map((item) => {
        const Icon = item.icon;
        const active = !detailTarget && !secondaryDetailTarget && activeView === item.id;
        return (
          <button
            key={item.id}
            type="button"
            onClick={() => setActiveView(item.id)}
            aria-current={active ? "page" : undefined}
            className={`flex min-h-[52px] min-w-[44px] flex-1 flex-col items-center justify-center gap-0.5 px-1 text-[10px] font-medium transition-all duration-100 active:scale-95 active:bg-[#1f1f23] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-indigo-500 ${
              active ? "text-indigo-400" : "text-[#a1a1aa] hover:text-[#fafafa]"
            }`}
          >
            <Icon className="h-5 w-5" />
            <span className="truncate">{item.label}</span>
          </button>
        );
      })}
    </nav>
  );
}
