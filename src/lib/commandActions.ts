import type { NavView } from "../types/media";

export const OPEN_PROVIDER_DETAIL_EVENT = "winstream:open-provider-detail";
export const OPEN_EXT_DETAIL_EVENT = "winstream:open-ext-detail";

export interface QuickAction {
  id: string;
  label: string;
  subtitle: string;
  keywords: string[];
  actionType: "nav" | "add_repo" | "toggle_sidebar";
  targetView?: NavView;
}

export const QUICK_ACTIONS: QuickAction[] = [
  {
    id: "nav-browse",
    label: "Go to Home / Browse",
    subtitle: "Browse catalog and provider feeds",
    keywords: ["home", "browse", "discover", "catalog"],
    actionType: "nav",
    targetView: "browse",
  },
  {
    id: "nav-search",
    label: "Go to Search",
    subtitle: "Search across catalog, providers, and extensions",
    keywords: ["search", "find", "providers"],
    actionType: "nav",
    targetView: "search",
  },
  {
    id: "nav-library",
    label: "Go to Library",
    subtitle: "Favorites, playlists, and Simkl lists",
    keywords: ["library", "favorites", "watchlist", "simkl", "playlists"],
    actionType: "nav",
    targetView: "library",
  },
  {
    id: "nav-history",
    label: "Go to History",
    subtitle: "Recently watched titles and resume points",
    keywords: ["history", "recent", "continue", "resume"],
    actionType: "nav",
    targetView: "history",
  },
  {
    id: "nav-extensions",
    label: "Go to Extensions",
    subtitle: "Manage JS extension repositories and sources",
    keywords: ["extensions", "mangayomi", "js", "anime"],
    actionType: "nav",
    targetView: "extensions",
  },
  {
    id: "nav-plugins",
    label: "Go to Plugins / Repos",
    subtitle: "Manage native providers, JSON REST APIs, and addons",
    keywords: ["plugins", "repos", "addons", "stremio", "providers", "native"],
    actionType: "nav",
    targetView: "plugins",
  },
  {
    id: "nav-settings",
    label: "Go to Settings",
    subtitle: "Player, audio/subtitles, backups, and updates",
    keywords: ["settings", "preferences", "mpv", "backup", "updates"],
    actionType: "nav",
    targetView: "settings",
  },
  {
    id: "action-add-repo",
    label: "Add Addon / Repository",
    subtitle: "Install a Stremio addon, M3U playlist, or JSON repo",
    keywords: ["add source", "add repo", "install", "addon", "m3u", "manifest"],
    actionType: "add_repo",
  },
  {
    id: "action-toggle-sidebar",
    label: "Toggle Sidebar",
    subtitle: "Expand or collapse navigation sidebar",
    keywords: ["sidebar", "collapse", "expand", "menu"],
    actionType: "toggle_sidebar",
  },
];

export function filterQuickActions(query: string): QuickAction[] {
  const needle = query.trim().toLowerCase();
  if (!needle) return QUICK_ACTIONS;
  return QUICK_ACTIONS.filter(
    (action) =>
      action.label.toLowerCase().includes(needle) ||
      action.subtitle.toLowerCase().includes(needle) ||
      action.keywords.some((kw) => kw.toLowerCase().includes(needle))
  );
}
