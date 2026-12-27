import { Compass, Film, Loader2, Puzzle, Search, Tv, X } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import {
  OPEN_EXT_DETAIL_EVENT,
  OPEN_PROVIDER_DETAIL_EVENT,
  filterQuickActions,
  type QuickAction,
} from "../lib/commandActions";
import { listProviders, searchMedia, type ProviderInfo, type ProviderMediaItem } from "../lib/tauriApi";
import { queryCatalog, searchStremioCatalogs } from "../lib/tauri";
import { useAppStore } from "../store/useAppStore";
import {
  extListInstalled,
  extSearch,
  isNuvioExtension,
  type ExtInstalledEntry,
  type ExtSearchItem,
} from "../types/extensions";
import type { CatalogItem } from "../types/media";

interface CommandPaletteProps {
  open: boolean;
  onClose: () => void;
}

type PaletteEntry =
  | { kind: "action"; key: string; title: string; subtitle: string; action: QuickAction }
  | { kind: "catalog"; key: string; title: string; subtitle: string; item: CatalogItem }
  | {
      kind: "provider";
      key: string;
      title: string;
      subtitle: string;
      provider: ProviderInfo;
      item: ProviderMediaItem;
    }
  | {
      kind: "extension";
      key: string;
      title: string;
      subtitle: string;
      ext: ExtInstalledEntry;
      item: ExtSearchItem;
    };

export function CommandPalette({ open, onClose }: CommandPaletteProps) {
  const {
    openDetail,
    setActiveView,
    setAddRepoModalOpen,
    sidebarCollapsed,
    setSidebarCollapsed,
  } = useAppStore();

  const inputRef = useRef<HTMLInputElement | null>(null);
  const [query, setQuery] = useState("");
  const [loading, setLoading] = useState(false);
  const [catalogHits, setCatalogHits] = useState<CatalogItem[]>([]);
  const [providerHits, setProviderHits] = useState<
    Array<{ provider: ProviderInfo; item: ProviderMediaItem }>
  >([]);
  const [extHits, setExtHits] = useState<
    Array<{ ext: ExtInstalledEntry; item: ExtSearchItem }>
  >([]);
  const [activeIndex, setActiveIndex] = useState(0);

  useEffect(() => {
    if (!open) return;
    setQuery("");
    setCatalogHits([]);
    setProviderHits([]);
    setExtHits([]);
    setActiveIndex(0);
    window.setTimeout(() => inputRef.current?.focus(), 15);
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const trimmed = query.trim();
    if (trimmed.length < 2) {
      setCatalogHits([]);
      setProviderHits([]);
      setExtHits([]);
      setLoading(false);
      return;
    }
    let cancelled = false;
    setLoading(true);
    const timer = window.setTimeout(() => {
      void (async () => {
        try {
          const [catPage, liveCatalog, providers, extensions] = await Promise.all([
            queryCatalog(trimmed, "all", 8, 0).catch(() => ({
              items: [] as CatalogItem[],
              total: 0,
            })),
            searchStremioCatalogs(trimmed, "all", 8).catch(() => [] as CatalogItem[]),
            listProviders().catch(() => [] as ProviderInfo[]),
            extListInstalled().catch(() => [] as ExtInstalledEntry[]),
          ]);
          if (cancelled) return;
          const seenCat = new Set<string>();
          const mergedHits: CatalogItem[] = [];
          for (const item of [...catPage.items, ...liveCatalog]) {
            const key = `${item.pluginId}:${item.itemId}`;
            if (!seenCat.has(key)) {
              seenCat.add(key);
              mergedHits.push(item);
            }
          }
          setCatalogHits(mergedHits.slice(0, 8));

          const activeProviders = providers;
          const activeExts = extensions
            .filter((e) => e.enabled !== false && !isNuvioExtension(e))
            .slice(0, 6);

          const [provResults, extResults] = await Promise.all([
            Promise.all(
              activeProviders.map(async (provider) => {
                try {
                  const res = await searchMedia(provider.id, trimmed);
                  return res.slice(0, 4).map((item) => ({ provider, item }));
                } catch {
                  return [];
                }
              })
            ),
            Promise.all(
              activeExts.map(async (ext) => {
                try {
                  const res = await extSearch(ext.id, trimmed, 1);
                  return res.items.slice(0, 4).map((item) => ({ ext, item }));
                } catch {
                  return [];
                }
              })
            ),
          ]);
          if (cancelled) return;
          setProviderHits(provResults.flat());
          setExtHits(extResults.flat());
          setActiveIndex(0);
        } finally {
          if (!cancelled) setLoading(false);
        }
      })();
    }, 280);

    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [open, query]);

  const entries = useMemo<PaletteEntry[]>(() => {
    const list: PaletteEntry[] = [];
    const trimmed = query.trim();
    const matchedActions = filterQuickActions(trimmed);

    if (trimmed.length < 2) {
      for (const action of matchedActions) {
        list.push({
          kind: "action",
          key: `act:${action.id}`,
          title: action.label,
          subtitle: action.subtitle,
          action,
        });
      }
      return list;
    }

    for (const item of catalogHits) {
      list.push({
        kind: "catalog",
        key: `cat:${item.pluginId}:${item.itemId}`,
        title: item.title,
        subtitle: `Catalog · ${item.pluginName}`,
        item,
      });
    }
    for (const { provider, item } of providerHits) {
      list.push({
        kind: "provider",
        key: `prov:${provider.id}:${item.id}`,
        title: item.title,
        subtitle: `Provider · ${provider.name}${item.year ? ` · ${item.year}` : ""}`,
        provider,
        item,
      });
    }
    for (const { ext, item } of extHits) {
      list.push({
        kind: "extension",
        key: `ext:${ext.id}:${item.url}`,
        title: item.name,
        subtitle: `Extension · ${ext.name} (${ext.lang.toUpperCase()})`,
        ext,
        item,
      });
    }
    for (const action of matchedActions) {
      list.push({
        kind: "action",
        key: `act:${action.id}`,
        title: action.label,
        subtitle: action.subtitle,
        action,
      });
    }
    return list;
  }, [catalogHits, extHits, providerHits, query]);

  const selectEntry = (entry: PaletteEntry) => {
    if (entry.kind === "action") {
      if (entry.action.actionType === "nav" && entry.action.targetView) {
        setActiveView(entry.action.targetView);
      } else if (entry.action.actionType === "add_repo") {
        setAddRepoModalOpen(true);
      } else if (entry.action.actionType === "toggle_sidebar") {
        setSidebarCollapsed(!sidebarCollapsed);
      }
    } else if (entry.kind === "catalog") {
      openDetail(entry.item.pluginId, entry.item.itemId);
    } else if (entry.kind === "provider") {
      window.sessionStorage.setItem(
        "winstream.open_provider_detail",
        JSON.stringify({ provider: entry.provider, item: entry.item })
      );
      setActiveView("search");
      window.dispatchEvent(new CustomEvent(OPEN_PROVIDER_DETAIL_EVENT));
    } else {
      window.sessionStorage.setItem("winstream.active_ext_id", entry.ext.id);
      window.sessionStorage.setItem("winstream.open_ext_detail", JSON.stringify(entry.item));
      setActiveView("search");
      window.dispatchEvent(new CustomEvent(OPEN_EXT_DETAIL_EVENT));
    }
    onClose();
  };

  if (!open) return null;

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="Global quick search"
      onClick={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
      className="fixed inset-0 z-50 flex items-start justify-center bg-black/75 px-4 pt-[12vh] backdrop-blur-sm"
    >
      <div className="flex max-h-[70vh] w-full max-w-xl flex-col overflow-hidden rounded-2xl border border-[#27272a] bg-[#111114] shadow-2xl">
        <div className="flex items-center gap-2.5 border-b border-[#27272a] px-4 py-3">
          <Search className="h-4 w-4 shrink-0 text-indigo-400" />
          <input
            ref={inputRef}
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape") {
                e.preventDefault();
                onClose();
              } else if (e.key === "ArrowDown") {
                e.preventDefault();
                setActiveIndex((prev) => Math.min(prev + 1, Math.max(entries.length - 1, 0)));
              } else if (e.key === "ArrowUp") {
                e.preventDefault();
                setActiveIndex((prev) => Math.max(prev - 1, 0));
              } else if (e.key === "Enter" && entries[activeIndex]) {
                e.preventDefault();
                selectEntry(entries[activeIndex]);
              }
            }}
            placeholder="Search catalog, providers, and extensions..."
            className="flex-1 bg-transparent text-[14px] text-[#fafafa] placeholder:text-[#52525b] focus:outline-none"
          />
          {loading && <Loader2 className="h-4 w-4 animate-spin text-indigo-400" />}
          <button
            type="button"
            onClick={onClose}
            aria-label="Close quick search"
            className="flex h-7 w-7 items-center justify-center rounded-lg text-[#71717a] hover:bg-[#1f1f23] hover:text-[#fafafa]"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="flex-1 overflow-y-auto p-2">
          {entries.length === 0 && !loading ? (
            <p className="px-3 py-8 text-center text-[12px] text-[#71717a]">
              No matches found for &ldquo;{query.trim()}&rdquo;.
            </p>
          ) : (
            <div className="space-y-0.5">
              {query.trim().length < 2 && (
                <p className="px-3 pt-1 pb-1.5 text-[10px] font-semibold tracking-wider text-[#71717a] uppercase">
                  Quick Actions
                </p>
              )}
              {entries.map((entry, idx) => {
                const Icon =
                  entry.kind === "action"
                    ? Compass
                    : entry.kind === "extension"
                      ? Puzzle
                      : entry.kind === "provider"
                        ? Tv
                        : Film;
                return (
                  <button
                    key={entry.key}
                    type="button"
                    onClick={() => selectEntry(entry)}
                    onMouseEnter={() => setActiveIndex(idx)}
                    className={`flex w-full items-center gap-3 rounded-xl px-3 py-2.5 text-left transition-colors ${
                      idx === activeIndex
                        ? "bg-indigo-500/20 text-[#fafafa]"
                        : "text-[#d4d4d8] hover:bg-[#18181b]"
                    }`}
                  >
                    <Icon className="h-4 w-4 shrink-0 text-indigo-400" />
                    <div className="min-w-0 flex-1">
                      <p className="truncate text-[13px] font-medium text-[#fafafa]">{entry.title}</p>
                      <p className="truncate text-[11px] text-[#71717a]">{entry.subtitle}</p>
                    </div>
                  </button>
                );
              })}
            </div>
          )}
        </div>

        <div className="flex items-center justify-between border-t border-[#27272a] px-4 py-2 text-[11px] text-[#71717a]">
          <span>↑↓ Navigate · Enter Select · Esc Close</span>
          <span className="font-mono">Ctrl+K</span>
        </div>
      </div>
    </div>
  );
}
