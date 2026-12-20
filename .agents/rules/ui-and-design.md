---
description: Visual design, layout, color, performance, and interaction rules for WinStream UI components.
---

# UI & Design Rules

All UI work must strictly follow [DESIGN_STANDARDS.md](../../docs/design/DESIGN_STANDARDS.md), [TOKENS.md](../../docs/design/TOKENS.md), [COMPONENTS.md](../../docs/design/COMPONENTS.md), and the [winstream-ui-design](../skills/winstream-ui-design/SKILL.md) skill.

## 1. Visual Direction & Color Discipline

- **Obsidian Native Aesthetic:** Keep the interface dark, quiet, crisp, and media-first.
  - App canvas: `#09090b`
  - Sidebar & elevated chrome: `#111114`
  - Card & modal surfaces: `#18181b`
  - Interactive hover surface: `#1f1f23`
  - Subtle 1px hairline borders: `#27272a`
- **Typography:** High-contrast white (`#fafafa`) primary text, zinc (`#a1a1aa`) secondary metadata, muted zinc (`#71717a`) hints. Use `tabular-nums` for durations, item counts, and timestamps, and monospace for CLI commands (`winget install mpv`), URLs, and paths.
- **Single Restrained Accent:** Use **Indigo** (`#6366f1` / `#4f46e5`) as the sole primary accent for active navigation states, active filter pills, focus rings, and primary CTAs. Never introduce rainbow gradients, neon glows, or competing accent colors.

## 2. Layout & Density

- **App Shell:** Fixed compact left sidebar (`220px` expanded, collapsible to `64px` icon rail) with the exact 6 navigation views:
  1. `Home / Browse`
  2. `Search`
  3. `Library` (Favorites & Simkl Lists)
  4. `History` (Continue Watching & Watch History)
  5. `Plugins / Repos`
  6. `Settings`
  plus footer readiness pills for `mpv` and Simkl account status.
- **Top Bar:** Sticky `56px` bar containing an instant debounced search input (`150ms–200ms`) and category filter pills (`All`, `Movies`, `Series`, `Live`).
- **Poster Grid & Detail Drawer:** Responsive CSS grid (`gap-4`) with aspect-locked cards (`16:9` default or `2:3` poster mode) showing subtle hover scale (`scale-[1.02]`), quality badge (`4K`, `1080p`, `HLS`), source plugin tag, and quick **Play** button. Clicking a card body opens the slide-over `MediaDetailDrawer` (Series seasons/episodes, multi-source links, Favorite & Simkl list controls).
- **Progress Tracking:** Continue Watching, History rows, and Series episodes display clean Indigo progress bars synced from `mpv` Named Pipe IPC.

## 3. States, Accessibility & Performance

- **Required Feedback States:** Every view and async action must include:
  - Intentional geometry-matched loading skeletons (no generic spinning circles alone)
  - Clean, helpful empty states (e.g., `"No watch history yet"` with CTA to browse)
  - Non-intrusive toast notifications (`mpv` launched, repo added/removed, invalid JSON error)
  - Graceful missing-`mpv` setup dialog with copyable `winget install mpv` command
- **Zero Layout Shift & Lean Memory:** Reserve exact aspect-ratio boxes on every card image, apply `loading="lazy"` and `decoding="async"`, and render clean SVG/surface fallback artwork if a thumbnail URL fails or is omitted.
- **Keyboard & Focus:** Provide visible `2px` Indigo focus rings, semantic `<aside>`, `<header>`, `<main>` landmarks, one `<h1>` per active view, `/` or `Ctrl+K` to focus search, and `Esc` to close dialogs.
- **No Unnecessary Heavy Animations:** Avoid `backdrop-blur` across scrolling grids, continuous animations, or anything that degrades WebView2 responsiveness or raises idle RAM.
