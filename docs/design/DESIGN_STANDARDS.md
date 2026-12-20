# WinStream Design Standards

**Related Docs:** [SRS](../SRS.md) · [Design Tokens](./TOKENS.md) · [Component Blueprints](./COMPONENTS.md)

---

## 1. Visual Philosophy: Obsidian Native Desktop Media Hub

WinStream is a lightweight native Windows media hub, not a marketing site or mobile web clone. Every pixel should feel fast, quiet, tactile, and purposeful:

- **Content Leads, Chrome Recedes:** Use deep charcoal and obsidian surfaces with crisp `1px` structural borders so poster artwork, stream titles, quality badges, and source tags carry the visual weight.
- **Native Utility Density:** Optimize for desktop mouse, keyboard, and quick browsing—compact sidebar navigation, instant search, single-click play/resume, and clean diagnostic dialogs.
- **Restrained Single-Accent Discipline:** Indigo (`#6366f1`) is reserved strictly for active navigation indicators, selected filter pills, primary CTAs, and keyboard focus rings. Avoid competing accent hues or decorative gradients.

---

## 2. Color & Contrast System

WinStream uses a neutral zinc/obsidian luminance ladder with WCAG AA contrast compliance (`>= 4.5:1` for body text, `>= 3:1` for UI controls and large headings):

| Role | Hex | Usage |
| :--- | :--- | :--- |
| **App Canvas** | `#09090b` | Main scroll viewport (`<main>`) background |
| **Elevated Chrome** | `#111114` | Compact left sidebar, sticky top bar, table headers |
| **Surface / Card** | `#18181b` | Media cards, repo cards, history rows, dialogs, inputs |
| **Surface Hover** | `#1f1f23` | Card/row hover background, secondary button hover |
| **Border Subtle** | `#27272a` | `1px` hairline borders dividing sidebar, header, cards, modals |
| **Border Strong** | `#3f3f46` | Focused inputs (pre-ring), hovered control borders |
| **Text Primary** | `#fafafa` | `<h1>` view titles, card titles, primary action labels |
| **Text Secondary** | `#a1a1aa` | Metadata, plugin tags, timestamps, inactive nav labels |
| **Text Muted** | `#71717a` | Keyboard shortcut hints, disabled labels, subtle captions |
| **Accent Primary** | `#6366f1` | Active nav rail/pill, selected category pill, focus rings, Play CTA |
| **Accent Hover** | `#4f46e5` | Primary button hover fill |

Semantic status colors (emerald for `mpv` ready / success toasts, amber for warnings, rose for errors / missing `mpv`) are strictly scoped to status indicators, badges, and toast accents—never full-card fills.

---

## 3. Typography

- **UI Font Stack:** `"Segoe UI Variable Text", "Segoe UI", Inter, system-ui, -apple-system, sans-serif` — renders natively on Windows 11/10 without bundling heavy webfont files, saving disk footprint and startup RAM.
- **Monospace Stack:** `"Cascadia Mono", "Cascadia Code", Consolas, ui-monospace, monospace` — used strictly for CLI commands (`winget install mpv`), executable paths, stream URLs, and JSON validation diagnostics.
- **Numeric Precision:** Apply `font-variant-numeric: tabular-nums` (`tabular-nums`) on stream durations, years, repository item counts, and watch history timestamps so aligned lists never jitter.

### Type Scale

| Token | Size / Line-Height | Weight | Usage |
| :--- | :--- | :--- | :--- |
| `title-view` | `20px / 28px` | `600` | Single `<h1>` header per view |
| `title-section` | `15px / 22px` | `600` | Modal titles, subsection headers |
| `title-card` | `14px / 20px` | `600` | Media card titles (1–2 line clamp), repo names |
| `body` | `13px / 20px` | `400` | Descriptions, settings copy, empty-state guidance |
| `label` | `12px / 16px` | `500` | Sidebar items, filter pills, form labels, buttons |
| `badge` | `11px / 14px` | `600` | Quality tags (`1080p`, `4K`, `HLS`), plugin tags |

---

## 4. Layout & Responsive Grid

- **Window Bounds:** Designed for Windows desktop starting at `960×640` minimum, scaling cleanly across `1280×720`, `1920×1080`, and ultrawide monitors with zero horizontal page overflow.
- **Shell Geometry:**
  - **Left Sidebar (`<aside>`):** Fixed `220px` width on viewports `>= 1024px`; collapses cleanly to `64px` icon rail below `1024px` (or via user collapse toggle) with accessible `title` / tooltip labels.
  - **Top Bar (`<header>`):** Sticky `56px` height, `1px` bottom border (`#27272a`), housing the debounced search input (`max-w-md`) and category filter pills (`All`, `Movies`, `Series`, `Live`).
  - **Main Content (`<main>`):** Independent vertical scroll container with `24px` (`p-6`) padding (`16px` on compact widths) and `16px` (`gap-4`) grid spacing.
- **Responsive Poster Grid:**
  - **16:9 Mode (default for HLS / VOD cards):** `grid-template-columns: repeat(auto-fill, minmax(230px, 1fr))`
  - **2:3 Mode (poster mode for Movies/Series repos):** `grid-template-columns: repeat(auto-fill, minmax(170px, 1fr))`
  - Cards must never stretch absurdly wide when only 1–3 items exist; `auto-fill` preserves natural column sizing cleanly.

---

## 5. Motion, Image Loading & `< 150 MB` Performance

- **Micro-Transitions Only:** Use `transition: transform 150ms ease-out, background-color 150ms ease-out, border-color 150ms ease-out, opacity 150ms ease-out`.
  - Card hover: subtle `scale-[1.02]` on thumbnail or card frame + crisp Play overlay fade-in.
  - Respect `@media (prefers-reduced-motion: reduce)` by disabling transforms and pulse keyframes.
- **Zero Layout Shift (CLS = 0):**
  - Every thumbnail wrapper declares an explicit `aspect-video` (`16 / 9`) or `aspect-[2/3]` (`2 / 3`) box before images load.
  - Apply `loading="lazy"` and `decoding="async"` on `<img>`.
  - Always supply a lightweight inline SVG/dark fallback card artwork when `posterUrl` is absent or returns a load error.
- **Memory Discipline:** Never attach `backdrop-filter: blur(...)` across scrolling card grids, avoid continuous GPU animations, and never preload `<video>` streams in WebView2.

---

## 6. Accessibility & Desktop Ergonomics

- **Semantic Landmarks:** Exactly one `<aside>` (primary sidebar nav), `<header>` (search + filter bar), `<main>` (active view), and one `<h1>` per active view.
- **Keyboard Navigation:**
  - `/` or `Ctrl+K` focuses the search input from anywhere outside text inputs/modals.
  - `Esc` clears search focus or closes the top-most drawer or modal (`MediaDetailDrawer`, `AddRepoModal`, `MpvSetupDialog`, `SimklConnectModal`, confirmation dialog).
  - Every interactive element uses native `<button>`, `<a>`, or `<input>` with visible `2px` Indigo focus ring (`focus-visible:ring-2 focus-visible:ring-indigo-500 focus-visible:ring-offset-2 focus-visible:ring-offset-[#09090b]`).
- **Target Sizing:** Minimum `36px` click height for standard desktop buttons/nav items and `>= 40px` (`44px` preferred on compact/touch controls) for primary Play/Resume buttons and modal actions.

---

## 7. Explicit Anti-Patterns (Strictly Forbidden)

1. **No AI SaaS Clichés:** No rainbow gradients, glowing neon borders, glassmorphic noise overlays, or floating marketing hero banners pushing the catalog below the fold.
2. **No Dead Controls:** Never render disabled "Coming Soon" tabs, placeholder settings toggles, or unclickable card menus.
3. **No Blocking Native Popups:** Never use `window.alert()`, `window.confirm()`, or `window.prompt()`; use in-app dialogs and non-intrusive toasts.
4. **No Unhandled Image/Missing-`mpv` Failures:** Never show broken image icons (`alt` text fragments) or silent Play failures.
