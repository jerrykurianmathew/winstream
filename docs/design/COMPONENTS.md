# WinStream Component Blueprints

Every interactive component in WinStream must implement the exact anatomy and all documented states below. Refer to [TOKENS.md](./TOKENS.md) for color and spacing variables.

---

## 1. App Shell & Compact Left Sidebar (`Sidebar.tsx`)

- **Anatomy:**
  - Fixed `<aside>` (`220px` desktop, `64px` compact `< 1024px`, `#111114` background, `1px` right border `#27272a`).
  - **Brand Header (`56px`):** Compact WinStream mark + app title (`WinStream`) and optional collapse toggle.
  - **Primary Nav (`<nav aria-label="Primary">`):** Exact 6 items in order:
    1. `Home / Browse`
    2. `Search`
    3. `Library`
    4. `History`
    5. `Plugins / Repos`
    6. `Settings`
  - **Sidebar Footer:** Compact status pills for both:
    - `mpv` engine (`mpv Ready` emerald dot, or `mpv Missing` clickable amber button opening `MpvSetupDialog`)
    - Simkl tracker (`Simkl: @username` / `Syncing...`, or clickable `Connect Simkl` action opening `SimklConnectModal`).
- **State Matrix:**
  - **Default:** `13px` medium `#a1a1aa` text, `36px` row height, `rounded-lg`, transparent background.
  - **Hover:** `#1f1f23` fill, `#fafafa` text.
  - **Active:** `rgba(99, 102, 241, 0.14)` fill, `1px` `rgba(99, 102, 241, 0.35)` border or `3px` left `#6366f1` indicator, crisp `#fafafa` text.
  - **Focus:** `2px` `#6366f1` focus ring.

---

## 2. Top Bar (`TopBar.tsx`)

- **Anatomy:**
  - Sticky `<header>` (`56px` height, `#111114` background, `1px` bottom border `#27272a`), visible across browse/search contexts (or adapted cleanly per view while keeping search accessible).
  - **Left/Center:** Instant debounced search input (`150ms–200ms` debounce) with leading search icon, clear (`X`) button when non-empty, and subtle `/` shortcut hint badge when empty & unfocused.
  - **Right:** Category filter pills (`All`, `Movies`, `Series`, `Live`) rendered as an accessible `role="group"` / `aria-pressed` pill bar.
- **State Matrix:**
  - **Search Default:** `#18181b` fill, `1px` `#27272a` border, `h-9`, `rounded-lg`.
  - **Search Focused:** Border `#6366f1` + subtle focus ring, `/` hint hides cleanly.
  - **Filter Pill Active:** `#6366f1` fill, `#ffffff` text, `font-medium`.
  - **Filter Pill Inactive:** `#18181b` fill, `#a1a1aa` text, `1px` `#27272a` border; hover shifts to `#1f1f23` + `#fafafa`.

---

## 3. Media Poster Card (`MediaCard.tsx` + `MediaGrid.tsx`)

- **Anatomy:**
  - Outer card (`<article>`): `#18181b` surface, `1px` `#27272a` border, `rounded-xl`, `overflow-hidden`, `transition-transform duration-150 ease-out`.
  - **Media Frame:** Explicit `aspect-video` (`16:9` default) or `aspect-[2/3]` (`2:3` poster mode) container (`bg-[#111114]`):
    - `<img>` with `loading="lazy"`, `decoding="async"`, `object-cover w-full h-full`.
    - If `posterUrl` is omitted or fails `onError`: clean built-in dark SVG/surface placeholder showing stream category icon and subtle title initials—never a broken image icon.
    - **Top-Left Quality Badge:** Compact pill (`4K`, `1080p`, `720p`, `HLS`) with `#09090b/85` dark pill background, `1px` `#3f3f46` border, `11px` semibold `#fafafa`.
    - **Hover / Focus Play Overlay:** Subtle dark scrim (`rgba(9,9,11,0.55)`) with centered or bottom-right Indigo **Play** button (`bg-[#6366f1] hover:bg-[#4f46e5] text-white`).
  - **Card Body (`p-3`):**
    - Title (`14px` semibold `#fafafa`, `line-clamp-1` or `2`).
    - Metadata row (`12px` `#a1a1aa`): Source plugin tag (`<span class="truncate">`) + optional year / duration (`tabular-nums`).
    - Optional bottom `2px` Indigo progress track on **Continue Watching** cards showing partial completion percentage.
    - Clicking the Quick-Play CTA button launches `mpv` immediately; clicking the card body opens `MediaDetailDrawer`.
- **State Matrix:**
  - **Hover / Focus-Within:** Subtle `scale-[1.02]` on card or artwork, border lightens to `#3f3f46`, Play CTA transitions to `opacity-100`.
  - **Launching (`isPlayingId === item.id`):** Brief non-blocking disabled/busy state on Play button (`"Launching..."`) until Rust IPC resolves.
  - **Loading:** Replaced by `MediaCardSkeleton` matching the exact `aspect-video` / `aspect-[2/3]` + 2 text lines so grid height never shifts.

---

## 4. Watch History List (`HistoryView.tsx`)

- **Anatomy:**
  - View header with `<h1>Watch History</h1>`, entry count (`tabular-nums`), and **Clear History** button (triggers an inline confirmation popover/banner—never `window.confirm`).
  - Ordered list (newest first) of compact horizontal rows (`#18181b`, `1px` `#27272a`, `rounded-xl`, `p-3`):
    - Small `16:9` thumbnail (`w-28 aspect-video rounded-md`) with same lazy/fallback behavior and bottom `2px` Indigo progress bar.
    - Title (plus episode label `S01E02` if Series), source plugin tag, quality badge (`1080p` / `HLS`), watched progress (`tabular-nums`, e.g., `14:20 / 42:10`), and formatted played timestamp (`tabular-nums`, relative + full date tooltip).
    - Right-aligned actions: primary **Resume** button (`#6366f1`, one-click `mpv` launch with `--start=<positionSecs>`) and subtle icon **Remove** button.
- **States:**
  - **Empty:** Centered `EmptyState` reading `"No watch history yet"` with helper copy and **Browse Catalog** CTA button.

---

## 5. Plugins / Repositories View & Add Repo Modal (`PluginsView.tsx`, `AddRepoModal.tsx`)

- **Plugins View Anatomy:**
  - Header with `<h1>Plugins & Repositories</h1>`, active item count, **Restore Demo Plugin** button (when demo repo was removed), and primary **+ Add Repository** button.
  - Repository list cards (`#18181b`, `1px` `#27272a`, `rounded-xl`, `p-4`):
    - Repo name, ID badge (`font-mono`), description, item count (`tabular-nums`), last synced timestamp, and source type (`Built-in` vs `Remote URL` vs `Local JSON`).
    - Controls: **Enabled** switch (`role="switch"`, `aria-checked`), **Refresh** button (remote URL repos), and **Remove** button.
- **Add Repo Modal (`AddRepoModal.tsx`):**
  - Clean two-tab modal: **Remote JSON URL** (`https://...` input) or **Paste / Import JSON** (`<textarea>` + local `.json` file picker).
  - Real-time / submit Zod schema validation displaying exact path + error message in an inline rose error alert (`#ef4444`) without closing or wiping the user's input.
  - Cancel & **Add Repository** buttons (`Esc` closes when not submitting).

---

## 6. Missing `mpv` Setup Dialog (`MpvSetupDialog.tsx`)

Triggered automatically when clicking **Play** / **Resume** fails with `MpvNotFound`, or manually from the sidebar footer / Settings:

- **Anatomy:**
  - Dialog surface (`#18181b`, `1px` `#27272a`, `max-w-lg`, `rounded-xl`).
  - Clear amber warning icon + `<h2>mpv Player Not Found</h2>`.
  - Concise explanation: WinStream plays streams natively via `mpv` for hardware-accelerated decoding (`--hwdec=auto-safe`).
  - **Recommended Install Block:** Monospace code block (`#09090b`, `1px` `#27272a`, `font-mono`):
    ```text
    winget install mpv
    ```
    paired with a one-click **Copy Command** button (`Copied!` feedback + toast).
  - **Custom Executable Path (Optional):** Input + Save option for users with portable `mpv.exe` outside `PATH`.
  - **Footer Actions:** **Close** and primary **Re-check `mpv`** button (re-runs `check_mpv_status` and auto-closes + shows success toast once detected).

---

## 7. Slide-Over Media Detail & Episode Drawer (`MediaDetailDrawer.tsx`)

- **Anatomy:**
  - Right-anchored drawer (`max-w-lg`, `#111114` background, `1px` left border `#27272a`, `z-[40]`) over subtle `rgba(9,9,11,0.6)` scrim.
  - **Header:** Compact `16:9` backdrop/poster banner, title (`<h2>`), year, category, quality badges, source plugin tag, and Close (`X`) button (`Esc` closes).
  - **Quick Actions Row:**
    - Primary **Play / Resume** CTA (`#6366f1`, showing saved resume timestamp if `positionSecs >= 10`).
    - Local **Favorite** toggle button (heart/bookmark outline vs filled Indigo).
    - **Simkl Status** dropdown/selector (`Watching`, `Plan to Watch`, `Completed`, `On Hold`, `Dropped`, or `Connect Simkl` button if unauthenticated).
  - **Multi-Source Selector:** Selectable pills/rows when `sources[]` offers multiple qualities/hosts (`1080p`, `720p`, subtitle count badge).
  - **Series Seasons & Episodes:** Horizontal season pill tabs (`Season 1`, `Season 2`, ...) and scrollable episode rows showing episode number (`tabular-nums`), title, duration, watched progress bar/checkmark, and per-episode **Play / Resume** button.
- **States:**
  - **Loading:** Compact skeleton rows inside the drawer while `get_media_detail` resolves.
  - **Error:** Inline error banner if a stream or detail lookup fails without dismissing user context.

---

## 8. Library View & Simkl Connect Modal (`LibraryView.tsx`, `SimklConnectModal.tsx`)

- **Library View Anatomy:**
  - Header with `<h1>Library</h1>`, active filter counts, and **Sync Simkl** button (shows spinning icon + `Syncing...` while running; disabled with offline indicator when disconnected or shows **Connect Simkl** CTA).
  - Segmented tab bar: `Favorites` | `Watching` | `Plan to Watch` | `Completed` | `On Hold` | `Dropped`.
  - Responsive poster grid matching Browse cards:
    - Matched items (Simkl entry found in an enabled repository) render full **Play / Resume** CTA and open `MediaDetailDrawer`.
    - Unmatched Simkl entries render poster/title/year + muted `"No stream source in enabled repos"` pill + Simkl status selector.
- **Simkl Connect Modal (`SimklConnectModal.tsx`):**
  - Clean Device/PIN modal (`#18181b`, `1px` `#27272a`, `max-w-md`, `rounded-xl`):
    - Large monospace `user_code` display (`#09090b` box, `font-mono`, tracking-widest) + one-click **Copy Code** button.
    - Clickable link button opening `https://simkl.com/pin` in the default system browser.
    - Live polling status line (`Waiting for authorization...`, auto-expiring countdown, or error retry button).

---

## 9. Feedback States: Skeletons, Empty States & Toasts

### Loading Skeletons (`Skeletons.tsx`)
- Render exact geometry of `MediaCard` (`aspect-video` / `aspect-[2/3]` block + title bar + metadata bar), `History` rows, or `MediaDetailDrawer` episodes using `#18181b` / `#27272a` subtle shimmer (`animate-pulse` disabled under `prefers-reduced-motion`).

### Empty States (`EmptyState.tsx`)
- Centered card-free layout (`max-w-sm`), subdued `40px` icon inside `#18181b` circle/rounded box, concise title, 1-line explanation, and 1 actionable button:
  - **Search / Filter empty:** `"No matching streams"` -> **Reset Filters**
  - **Library Favorites empty:** `"No favorites yet"` -> **Browse Streams**
  - **Library Simkl tab (not connected):** `"Connect Simkl to sync your lists"` -> **Connect Simkl**
  - **History empty:** `"No watch history yet"` -> **Browse Streams**
  - **Catalog empty (all repos disabled/removed):** `"No active catalog items"` -> **Manage Plugins** or **Restore Demo Streams**

### Toast Viewport (`ToastViewport.tsx`)
- Fixed bottom-right (`bottom-4 right-4`, `z-[60]`), max 3 stacked toasts (`w-80`, `#18181b`, `1px` `#27272a`, left semantic accent bar).
- **Variants:**
  - `success` (emerald): `"Launched in mpv — Big Buck Bunny"`, `"Repository added (3 items)"`, `"Synced Simkl library"`
  - `info` (indigo): `"Copied winget command to clipboard"`, `"Queued offline for Simkl sync"`
  - `error` (rose): `"Invalid repository JSON: items[0].streamUrl must be http(s)"`
- Auto-dismisses (`4000ms` success/info, `6000ms` error) with accessible close button and `role="status"` / `aria-live="polite"`.
