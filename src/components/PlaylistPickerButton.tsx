import { Bookmark, Check, ListPlus, Plus } from "lucide-react";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useAppStore } from "../store/useAppStore";
import { useSyncStore } from "../store/useSyncStore";

const DEFAULT_PLAYLISTS = ["Favorites", "Watchlist"];
const MENU_WIDTH = 256; // Tailwind w-64
const MENU_EST_HEIGHT = 280;
const VIEWPORT_MARGIN = 8;

interface MenuPosition {
  top?: number;
  bottom?: number;
  left: number;
  maxHeight: number;
}

interface PlaylistPickerButtonProps {
  providerId: string;
  mediaId: string;
  title: string;
  posterUrl?: string | null;
  mediaType: string;
  compact?: boolean;
}

export function PlaylistPickerButton({
  providerId,
  mediaId,
  title,
  posterUrl = null,
  mediaType,
  compact = false,
}: PlaylistPickerButtonProps) {
  const { pushToast } = useAppStore();
  const {
    activeSyncProfile,
    activeProfilePlaylists,
    setSyncModalOpen,
    upsertSyncedPlaylistItem,
    softDeleteSyncedPlaylistItem,
  } = useSyncStore();

  const [open, setOpen] = useState(false);
  const [menuPos, setMenuPos] = useState<MenuPosition | null>(null);
  const [newListName, setNewListName] = useState("");
  const buttonRef = useRef<HTMLButtonElement | null>(null);
  const menuRef = useRef<HTMLDivElement | null>(null);

  const updateMenuPosition = useCallback(() => {
    const btn = buttonRef.current;
    if (!btn) return;
    const rect = btn.getBoundingClientRect();
    const vh = window.innerHeight;
    const vw = window.innerWidth;

    if (rect.bottom < 0 || rect.top > vh) {
      setOpen(false);
      return;
    }

    const gap = 8;
    const spaceBelow = vh - rect.bottom - gap - VIEWPORT_MARGIN;
    const spaceAbove = rect.top - gap - VIEWPORT_MARGIN;
    const openUpward = spaceBelow < MENU_EST_HEIGHT && spaceAbove > spaceBelow;
    const left = Math.max(
      VIEWPORT_MARGIN,
      Math.min(rect.left, vw - MENU_WIDTH - VIEWPORT_MARGIN)
    );

    if (openUpward) {
      setMenuPos({
        bottom: vh - rect.top + gap,
        left,
        maxHeight: Math.max(160, Math.min(340, spaceAbove)),
      });
    } else {
      setMenuPos({
        top: rect.bottom + gap,
        left,
        maxHeight: Math.max(160, Math.min(340, spaceBelow)),
      });
    }
  }, []);

  useLayoutEffect(() => {
    if (!open) return;
    updateMenuPosition();
  }, [open, updateMenuPosition]);

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (e: PointerEvent) => {
      const target = e.target as Node;
      if (
        buttonRef.current?.contains(target) ||
        menuRef.current?.contains(target)
      ) {
        return;
      }
      setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        setOpen(false);
      }
    };
    const onScroll = (e: Event) => {
      if (menuRef.current && e.target instanceof Node && menuRef.current.contains(e.target)) {
        return;
      }
      updateMenuPosition();
    };
    const onResize = () => updateMenuPosition();

    window.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("scroll", onScroll, true);
    window.addEventListener("resize", onResize);
    return () => {
      window.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("scroll", onScroll, true);
      window.removeEventListener("resize", onResize);
    };
  }, [open, updateMenuPosition]);

  const playlistNames = useMemo(() => {
    const names = new Set<string>(DEFAULT_PLAYLISTS);
    for (const entry of activeProfilePlaylists) {
      const trimmed = entry.playlist_name.trim();
      if (trimmed) names.add(trimmed);
    }
    return Array.from(names);
  }, [activeProfilePlaylists]);

  const membership = useMemo(() => {
    const map = new Map<string, string>();
    for (const entry of activeProfilePlaylists) {
      if (entry.provider_id === providerId && entry.media_id === mediaId) {
        map.set(entry.playlist_name, entry.id);
      }
    }
    return map;
  }, [activeProfilePlaylists, mediaId, providerId]);

  const savedCount = membership.size;

  const toggleList = (listName: string) => {
    if (!activeSyncProfile) {
      setSyncModalOpen(true);
      setOpen(false);
      return;
    }
    const existingId = membership.get(listName);
    if (existingId) {
      softDeleteSyncedPlaylistItem(existingId);
      pushToast("info", `Removed from ${listName}`);
    } else {
      upsertSyncedPlaylistItem({
        playlist_name: listName,
        provider_id: providerId,
        media_id: mediaId,
        title,
        poster_url: posterUrl,
        media_type: mediaType,
      });
      pushToast("success", `Saved to ${listName}`);
    }
  };

  const handleCreateList = (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = newListName.trim().slice(0, 40);
    if (!trimmed) return;
    if (!activeSyncProfile) {
      setSyncModalOpen(true);
      setOpen(false);
      return;
    }
    if (!membership.has(trimmed)) {
      upsertSyncedPlaylistItem({
        playlist_name: trimmed,
        provider_id: providerId,
        media_id: mediaId,
        title,
        poster_url: posterUrl,
        media_type: mediaType,
      });
      pushToast("success", `Created "${trimmed}" & saved title`);
    }
    setNewListName("");
  };

  return (
    <div className="relative">
      <button
        ref={buttonRef}
        type="button"
        aria-expanded={open}
        aria-haspopup="menu"
        onClick={() => {
          if (!activeSyncProfile) {
            pushToast("info", "Sign in to save titles to synced playlists");
            setSyncModalOpen(true);
            return;
          }
          if (!open) {
            updateMenuPosition();
            setOpen(true);
          } else {
            setOpen(false);
          }
        }}
        className={`inline-flex items-center gap-1.5 rounded-lg border font-medium transition-colors ${
          compact ? "h-9 px-3 text-[12px]" : "h-10 px-4 text-[12px]"
        } ${
          savedCount > 0
            ? "border-indigo-500/45 bg-indigo-500/15 text-indigo-200 hover:bg-indigo-500/20"
            : "border-[#27272a] bg-[#18181b] text-[#fafafa] hover:border-[#3f3f46] hover:bg-[#1f1f23]"
        }`}
      >
        {savedCount > 0 ? (
          <Check className="h-3.5 w-3.5" />
        ) : (
          <ListPlus className="h-3.5 w-3.5" />
        )}
        <span>{savedCount > 0 ? `Saved (${savedCount})` : "Save to List"}</span>
      </button>

      {open &&
        activeSyncProfile &&
        menuPos &&
        createPortal(
          <div
            ref={menuRef}
            role="menu"
            style={{
              position: "fixed",
              top: menuPos.top,
              bottom: menuPos.bottom,
              left: menuPos.left,
              width: MENU_WIDTH,
              maxHeight: menuPos.maxHeight,
              zIndex: 9999,
            }}
            className="flex flex-col rounded-xl border border-[#27272a] bg-[#18181b] p-2.5 shadow-2xl"
          >
            <div className="mb-1.5 flex shrink-0 items-center justify-between px-1.5">
              <span className="text-[11px] font-semibold uppercase tracking-wider text-[#71717a]">
                Save to Playlist
              </span>
              <span className="truncate pl-2 text-[11px] text-[#71717a]">
                {activeSyncProfile.name}
              </span>
            </div>

            <div className="min-h-0 flex-1 space-y-1 overflow-y-auto">
              {playlistNames.map((listName) => {
                const checked = membership.has(listName);
                return (
                  <button
                    key={listName}
                    type="button"
                    onClick={() => toggleList(listName)}
                    className={`flex w-full items-center justify-between gap-2 rounded-lg px-2.5 py-2 text-left text-[12px] transition-colors ${
                      checked
                        ? "bg-indigo-500/15 text-indigo-200"
                        : "text-[#d4d4d8] hover:bg-[#27272a] hover:text-[#fafafa]"
                    }`}
                  >
                    <span className="flex min-w-0 items-center gap-2">
                      <Bookmark
                        className={`h-3.5 w-3.5 shrink-0 ${
                          checked ? "fill-indigo-400 text-indigo-400" : "text-[#71717a]"
                        }`}
                      />
                      <span className="truncate">{listName}</span>
                    </span>
                    {checked && <Check className="h-3.5 w-3.5 shrink-0 text-indigo-400" />}
                  </button>
                );
              })}
            </div>

            <form
              onSubmit={handleCreateList}
              className="mt-2 flex shrink-0 items-center gap-1.5 border-t border-[#27272a] pt-2"
            >
              <input
                type="text"
                value={newListName}
                onChange={(e) => setNewListName(e.target.value)}
                placeholder="New list name..."
                maxLength={40}
                className="h-8 min-w-0 flex-1 rounded-lg border border-[#27272a] bg-[#09090b] px-2.5 text-[12px] text-[#fafafa] placeholder:text-[#71717a] focus:border-indigo-500 focus:outline-none"
              />
              <button
                type="submit"
                disabled={!newListName.trim()}
                aria-label="Create playlist"
                className="inline-flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-[#6366f1] text-white hover:bg-[#4f46e5] disabled:opacity-40"
              >
                <Plus className="h-4 w-4" />
              </button>
            </form>
          </div>,
          document.body
        )}
    </div>
  );
}
