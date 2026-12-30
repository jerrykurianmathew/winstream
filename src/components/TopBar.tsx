import { ChevronDown, Command, Languages, Search, User, X } from "lucide-react";
import { useState } from "react";
import { UNTAGGED_LANGUAGE_FILTER } from "../lib/languages";
import { useAppStore, useSearchInput } from "../store/useAppStore";
import { useSyncStore } from "../store/useSyncStore";
import type { CategoryFilter } from "../types/media";

interface TopBarProps {
  onOpenPalette?: () => void;
}

const CATEGORY_PILLS: { id: CategoryFilter; label: string }[] = [
  { id: "all", label: "All" },
  { id: "movies", label: "Movies" },
  { id: "series", label: "Series" },
  { id: "anime", label: "Anime" },
  { id: "live", label: "Live" },
];

export function TopBar({ onOpenPalette }: TopBarProps = {}) {
  const { searchInput, setSearchInput, searchInputRef } = useSearchInput();
  const {
    activeView,
    setActiveView,
    categoryFilter,
    setCategoryFilter,
    languageFilter,
    setLanguageFilter,
    availableLanguages,
    untaggedLanguageCount,
  } = useAppStore();
  const { activeSyncProfile, syncStatus, setSyncModalOpen } = useSyncStore();

  const [focused, setFocused] = useState(false);

  const syncDotClass =
    syncStatus === "syncing"
      ? "bg-indigo-400 animate-pulse"
      : syncStatus === "synced"
        ? "bg-emerald-400"
        : syncStatus === "offline"
          ? "bg-amber-400"
          : syncStatus === "expired"
            ? "bg-rose-400"
            : "bg-[#52525b]";

  const handleSearchChange = (value: string) => {
    setSearchInput(value);
    if (value.trim() && activeView !== "search") {
      setActiveView("search");
    }
  };

  const handleCategoryClick = (cat: CategoryFilter) => {
    setCategoryFilter(cat);
    if (activeView !== "browse" && activeView !== "search") {
      setActiveView("browse");
    }
  };

  const handleLanguageChange = (lang: string) => {
    setLanguageFilter(lang);
    if (activeView !== "browse" && activeView !== "search") {
      setActiveView("browse");
    }
  };

  const languageOptions =
    languageFilter !== "all" &&
    languageFilter !== UNTAGGED_LANGUAGE_FILTER &&
    !availableLanguages.some((opt) => opt.name.toLowerCase() === languageFilter.toLowerCase())
      ? [{ name: languageFilter, count: 0 }, ...availableLanguages]
      : availableLanguages;

  return (
    <header className="sticky top-0 z-20 flex min-h-14 w-full max-w-full shrink-0 flex-wrap items-center justify-between gap-x-4 gap-y-2 overflow-x-hidden border-b border-[#27272a] bg-[#111114] px-3 py-2 sm:px-6">
      <div className="flex w-full items-center gap-2 md:w-auto md:max-w-md md:flex-1">
        <div className="relative min-w-[140px] flex-1">
          <Search className="pointer-events-none absolute top-1/2 left-3 h-4 w-4 -translate-y-1/2 text-[#71717a]" />
          <input
            ref={searchInputRef}
            type="search"
            value={searchInput}
            onChange={(e) => handleSearchChange(e.target.value)}
            onFocus={() => setFocused(true)}
            onBlur={() => setFocused(false)}
            placeholder="Search titles, sources, quality..."
            aria-label="Search media catalog"
            className="h-9 w-full rounded-lg border border-[#27272a] bg-[#18181b] pr-14 pl-9 text-[13px] text-[#fafafa] placeholder:text-[#71717a] transition-colors duration-150 focus:border-indigo-500 focus:outline-none focus:ring-2 focus:ring-indigo-500/35 [&::-webkit-search-cancel-button]:hidden"
          />
          {searchInput ? (
            <button
              type="button"
              onClick={() => setSearchInput("")}
              aria-label="Clear search"
              className="absolute top-1/2 right-2 flex h-6 w-6 -translate-y-1/2 items-center justify-center rounded text-[#a1a1aa] hover:bg-[#27272a] hover:text-[#fafafa] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          ) : (
            !focused && (
              <kbd className="pointer-events-none absolute top-1/2 right-2.5 hidden -translate-y-1/2 rounded border border-[#27272a] bg-[#111114] px-1.5 py-0.5 font-mono text-[11px] text-[#71717a] md:inline-block">
                /
              </kbd>
            )
          )}
        </div>

        {onOpenPalette && (
          <button
            type="button"
            onClick={onOpenPalette}
            aria-label="Open quick command palette"
            title="Quick search & actions (Ctrl+K)"
            className="hidden h-9 shrink-0 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#18181b] px-2.5 text-[11px] font-medium text-[#a1a1aa] transition-colors hover:border-[#3f3f46] hover:bg-[#1f1f23] hover:text-[#fafafa] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 sm:inline-flex"
          >
            <Command className="h-3.5 w-3.5 text-indigo-400" />
            <kbd className="font-mono text-[10px]">Ctrl+K</kbd>
          </button>
        )}

        <button
          type="button"
          onClick={() => setSyncModalOpen(true)}
          aria-label={
            activeSyncProfile
              ? `Profile ${activeSyncProfile.name} (${syncStatus})`
              : "Sign in or manage profiles"
          }
          title={activeSyncProfile ? `Profile: ${activeSyncProfile.name}` : "Sign In / Profile"}
          className="relative flex h-9 w-9 shrink-0 items-center justify-center rounded-lg border border-[#27272a] bg-[#18181b] text-[#fafafa] transition-colors hover:border-[#3f3f46] hover:bg-[#1f1f23] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 md:hidden"
        >
          {activeSyncProfile ? (
            <span
              className="flex h-6 w-6 items-center justify-center rounded-full text-[11px] font-semibold text-white"
              style={{ backgroundColor: activeSyncProfile.avatar_color }}
            >
              {activeSyncProfile.name.trim().charAt(0).toUpperCase() || "?"}
            </span>
          ) : (
            <User className="h-4 w-4 text-[#a1a1aa]" />
          )}
          <span
            aria-hidden="true"
            className={`absolute right-0.5 bottom-0.5 h-2 w-2 rounded-full ring-2 ring-[#18181b] ${syncDotClass}`}
          />
        </button>
      </div>

      <div className="scrollbar-none flex w-full min-w-0 items-center gap-2.5 overflow-x-auto md:w-auto md:max-w-full md:shrink-0">
        <div
          role="group"
          aria-label="Filter by category"
          className="flex shrink-0 items-center gap-1.5"
        >
          {CATEGORY_PILLS.map((pill) => {
            const active = categoryFilter === pill.id;
            return (
              <button
                key={pill.id}
                type="button"
                aria-pressed={active}
                onClick={() => handleCategoryClick(pill.id)}
                className={`h-8 rounded-lg px-3 text-[12px] font-medium transition-colors duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 ${
                  active
                    ? "bg-[#6366f1] text-white hover:bg-[#4f46e5]"
                    : "border border-[#27272a] bg-[#18181b] text-[#a1a1aa] hover:bg-[#1f1f23] hover:text-[#fafafa]"
                }`}
              >
                {pill.label}
              </button>
            );
          })}
        </div>

        <span aria-hidden="true" className="h-5 w-px shrink-0 bg-[#27272a]" />

        <div className="relative shrink-0">
          <Languages
            className={`pointer-events-none absolute top-1/2 left-2.5 h-3.5 w-3.5 -translate-y-1/2 ${
              languageFilter !== "all" ? "text-indigo-300" : "text-[#71717a]"
            }`}
          />
          <select
            aria-label="Filter by language"
            value={languageFilter}
            onChange={(e) => handleLanguageChange(e.target.value)}
            className={`h-8 max-w-[175px] appearance-none rounded-lg border pr-7 pl-8 text-[12px] font-medium [color-scheme:dark] transition-colors duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 ${
              languageFilter !== "all"
                ? "border-indigo-500/50 bg-indigo-500/15 text-indigo-200 hover:bg-indigo-500/20"
                : "border-[#27272a] bg-[#18181b] text-[#a1a1aa] hover:bg-[#1f1f23] hover:text-[#fafafa]"
            }`}
          >
            <option value="all" className="bg-[#18181b] text-[#fafafa]">
              All Languages
            </option>
            {languageOptions.map((opt) => (
              <option
                key={opt.name}
                value={opt.name}
                className="bg-[#18181b] text-[#fafafa]"
              >
                {opt.count > 0 ? `${opt.name} (${opt.count})` : opt.name}
              </option>
            ))}
            {(untaggedLanguageCount > 0 || languageFilter === UNTAGGED_LANGUAGE_FILTER) && (
              <option value={UNTAGGED_LANGUAGE_FILTER} className="bg-[#18181b] text-[#a1a1aa]">
                Untagged ({untaggedLanguageCount})
              </option>
            )}
          </select>
          <ChevronDown className="pointer-events-none absolute top-1/2 right-2 h-3.5 w-3.5 -translate-y-1/2 text-[#71717a]" />
        </div>
      </div>
    </header>
  );
}
