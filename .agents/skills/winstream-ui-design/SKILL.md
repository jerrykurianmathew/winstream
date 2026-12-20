---
name: winstream-ui-design
description: >-
  Guides component implementation, layout styling, debounced filtering,
  aspect-locked lazy media cards, skeletons, empty states, and toasts for
  WinStream. Use whenever building or refining WinStream React/Tailwind views.
---

# WinStream UI Design & Implementation Workflow

Read the three authoritative design docs before creating or modifying any UI file:
- [DESIGN_STANDARDS.md](../../../docs/design/DESIGN_STANDARDS.md)
- [TOKENS.md](../../../docs/design/TOKENS.md)
- [COMPONENTS.md](../../../docs/design/COMPONENTS.md)

## 1. Non-Negotiable Visual Checklist

1. **Color Discipline:**
   - Canvas `#09090b`, sidebar/chrome `#111114`, card/modal `#18181b`, hover `#1f1f23`, 1px border `#27272a`.
   - Primary text `#fafafa`, secondary `#a1a1aa`, muted `#71717a`.
   - **Single accent:** Indigo (`#6366f1` / `#4f46e5`) only. Never add multi-color gradients, neon shadows, or secondary accent palettes.
2. **Navigation Shell:**
   - Fixed compact left sidebar (`220px` expanded, `64px` compact/collapsed) with 6 routes: `Home / Browse`, `Search`, `Library`, `History`, `Plugins / Repos`, `Settings`, plus `mpv` and Simkl readiness pills in the sidebar footer.
   - Sticky `56px` top bar with instant debounced search (`150ms–200ms`, clear button, `/` or `Ctrl+K` focus shortcut) and category filter pills (`All`, `Movies`, `Series`, `Live`).
3. **Aspect-Locked Media Cards & Detail Drawer:**
   - Wrap every thumbnail inside an explicit `aspect-video` (`16:9`) or `aspect-[2/3]` (`2:3`) container with `overflow-hidden` so images never cause Cumulative Layout Shift (CLS).
   - Set `loading="lazy"` and `decoding="async"` on `<img>`. Always handle `onError` and missing `posterUrl` with a clean native dark fallback poster (gradient-free zinc surface + subtle film/signal icon + title monogram).
   - Show quality badge (`4K`, `1080p`, `HLS`) and source plugin tag cleanly without cluttering the artwork.
   - Hover/focus applies subtle `scale-[1.02]` (`150ms ease-out`) on the card container/thumbnail and reveals a crisp Indigo **Play** CTA; clicking the card body opens the slide-over `MediaDetailDrawer` (seasons/episodes, multi-source selector, Favorite toggle, Simkl list status).
   - Render crisp Indigo progress bars on **Continue Watching**, **History** rows, and watched/partial Series episodes synced via `mpv` Named Pipe IPC.
4. **Required States (Every View):**
   - **Loading Skeletons:** Render geometry-matched shimmerless or subtle-pulse skeleton cards/rows during initial local state hydration or remote repo refresh.
   - **Empty States:** Provide tailored empty states for:
     - Empty catalog / all plugins disabled -> link to `Plugins / Repos` or restore demo plugin
     - Search / category filter with zero matches -> `Clear filters` button
     - Library Favorites empty -> CTA to `Browse Catalog`; Simkl disconnected -> `Connect Simkl` CTA
     - History -> `"No watch history yet"` + CTA to `Browse Catalog`
     - External repositories list -> prompt to add a repository JSON URL or paste JSON
   - **Toast Notifications:** Non-intrusive bottom-right stack for `mpv` launched, repo added/removed/refreshed, Simkl sync/scrobble status, invalid JSON error, and copy confirmation. Auto-dismiss after 4s (errors 6s) with manual dismiss button.

## 2. Anti-Slop Wiring Verification

Before marking any UI task complete, verify interactively (and via TypeScript/build checks):
- Every sidebar tab (`Browse`, `Search`, `Library`, `History`, `Plugins`, `Settings`) switches active view and updates `<h1 />`.
- Typing in the top search bar filters results smoothly after debounce (and pressing `/` or `Ctrl+K` focuses search).
- Clicking any category pill (`All`, `Movies`, `Series`, `Live`) filters the grid accurately and updates active pill styling.
- Clicking **Play** on any card either launches `mpv` + shows launch toast + updates **History** live via Named Pipe IPC, or opens the Missing `mpv` Setup Dialog with copyable `winget install mpv`.
- Clicking a card opens `MediaDetailDrawer` where Series episodes, source selection, Favorite toggle, and Simkl status updates work end-to-end.
- `SimklConnectModal` renders the PIN code + `simkl.com/pin` link cleanly and drawers/modals close on `Esc` and backdrop click (unless busy).
