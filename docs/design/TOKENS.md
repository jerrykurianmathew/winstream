# WinStream Design Tokens

Single source of truth for colors, typography, spacing, radii, elevation, z-index, and motion. Implement inside `src/styles/tokens.css` so Tailwind CSS utilities and custom CSS consume identical values.

---

## 1. Color Tokens

### Surfaces & Borders
| Token | Value | Purpose |
| :--- | :--- | :--- |
| `--ws-bg-canvas` | `#09090b` | Root app background & main content canvas |
| `--ws-bg-chrome` | `#111114` | Left sidebar, top sticky bar, modal footer bars |
| `--ws-bg-surface` | `#18181b` | Cards, inputs, modals, toast backgrounds |
| `--ws-bg-surface-hover` | `#1f1f23` | Interactive card/row hover & secondary button hover |
| `--ws-bg-surface-active` | `#27272a` | Pressed state, subtle badge track, skeleton base |
| `--ws-border-subtle` | `#27272a` | Default `1px` dividers & card borders |
| `--ws-border-strong` | `#3f3f46` | Hovered borders & input borders |
| `--ws-overlay-scrim` | `rgba(9, 9, 11, 0.78)` | Modal backdrop & media card Play scrim |

### Typography Colors
| Token | Value | Purpose |
| :--- | :--- | :--- |
| `--ws-text-primary` | `#fafafa` | Headings, media titles, primary buttons |
| `--ws-text-secondary` | `#a1a1aa` | Plugin tags, metadata, secondary descriptions |
| `--ws-text-muted` | `#71717a` | Shortcut hints, placeholder text, timestamps |
| `--ws-text-on-accent` | `#ffffff` | Text & icons over `--ws-accent` |

### Single Restrained Accent (Indigo)
| Token | Value | Purpose |
| :--- | :--- | :--- |
| `--ws-accent` | `#6366f1` | Active nav accent, selected pill, primary CTA, focus ring |
| `--ws-accent-hover` | `#4f46e5` | Primary CTA hover fill |
| `--ws-accent-soft` | `rgba(99, 102, 241, 0.14)` | Active sidebar item tint & selected badge fill |
| `--ws-accent-border` | `rgba(99, 102, 241, 0.35)` | Active pill / active row hairline accent |

### Semantic Status
| Token | Value | Purpose |
| :--- | :--- | :--- |
| `--ws-success` | `#10b981` | `mpv` ready indicator & success toasts |
| `--ws-success-soft` | `rgba(16, 185, 129, 0.12)` | Success badge/banner fill |
| `--ws-warning` | `#f59e0b` | `mpv` missing badge & repo refresh warning |
| `--ws-warning-soft` | `rgba(245, 158, 11, 0.12)` | Warning alert tint |
| `--ws-danger` | `#ef4444` | Invalid JSON errors, destructive clear/remove actions |
| `--ws-danger-soft` | `rgba(239, 68, 68, 0.12)` | Error inline banner & destructive button tint |

---

## 2. Layout, Spacing, Radii & Elevation

| Category | Token | Value | Notes |
| :--- | :--- | :--- | :--- |
| **Shell** | `--ws-sidebar-width` | `220px` | Expanded desktop sidebar |
| **Shell** | `--ws-sidebar-compact` | `64px` | Collapsed / narrow-window icon rail |
| **Shell** | `--ws-topbar-height` | `56px` | Sticky search + category filter bar |
| **Grid** | `--ws-grid-gap` | `16px` | Standard spacing between media/repo cards |
| **Radius** | `--ws-radius-sm` | `6px` | Quality badges, keyboard kbd tags, inner buttons |
| **Radius** | `--ws-radius-md` | `8px` | Inputs, sidebar nav items, filter pills, secondary buttons |
| **Radius** | `--ws-radius-lg` | `12px` | Media cards, repo cards, modals, toasts |
| **Shadow** | `--ws-shadow-card` | `0 1px 2px rgba(0, 0, 0, 0.45)` | Subtle resting separation |
| **Shadow** | `--ws-shadow-modal` | `0 20px 50px rgba(0, 0, 0, 0.65)` | Dialogs & toast stack |
| **Z-Index** | `--ws-z-sticky` | `20` | Sticky TopBar |
| **Z-Index** | `--ws-z-modal` | `50` | `AddRepoModal`, `MpvSetupDialog`, confirmations |
| **Z-Index** | `--ws-z-toast` | `60` | Non-intrusive toast viewport |
| **Motion** | `--ws-ease-out` | `150ms cubic-bezier(0.16, 1, 0.3, 1)` | Hover scale, state transitions |

---

## 3. Copy-Ready `src/styles/tokens.css` (CSS Variables + Tailwind v4 `@theme`)

```css
@import "tailwindcss";

:root {
  color-scheme: dark;

  --ws-bg-canvas: #09090b;
  --ws-bg-chrome: #111114;
  --ws-bg-surface: #18181b;
  --ws-bg-surface-hover: #1f1f23;
  --ws-bg-surface-active: #27272a;

  --ws-border-subtle: #27272a;
  --ws-border-strong: #3f3f46;
  --ws-overlay-scrim: rgba(9, 9, 11, 0.78);

  --ws-text-primary: #fafafa;
  --ws-text-secondary: #a1a1aa;
  --ws-text-muted: #71717a;

  --ws-accent: #6366f1;
  --ws-accent-hover: #4f46e5;
  --ws-accent-soft: rgba(99, 102, 241, 0.14);
  --ws-accent-border: rgba(99, 102, 241, 0.35);

  --ws-success: #10b981;
  --ws-success-soft: rgba(16, 185, 129, 0.12);
  --ws-warning: #f59e0b;
  --ws-warning-soft: rgba(245, 158, 11, 0.12);
  --ws-danger: #ef4444;
  --ws-danger-soft: rgba(239, 68, 68, 0.12);

  --ws-sidebar-width: 220px;
  --ws-sidebar-compact: 64px;
  --ws-topbar-height: 56px;
}

@theme {
  --color-canvas: var(--ws-bg-canvas);
  --color-chrome: var(--ws-bg-chrome);
  --color-surface: var(--ws-bg-surface);
  --color-surface-hover: var(--ws-bg-surface-hover);
  --color-border-subtle: var(--ws-border-subtle);
  --color-border-strong: var(--ws-border-strong);
  --color-accent: var(--ws-accent);
  --color-accent-hover: var(--ws-accent-hover);

  --font-sans: "Segoe UI Variable Text", "Segoe UI", Inter, system-ui, -apple-system, sans-serif;
  --font-mono: "Cascadia Mono", "Cascadia Code", Consolas, ui-monospace, monospace;
}

@layer base {
  html,
  body,
  #root {
    height: 100%;
    background-color: var(--ws-bg-canvas);
    color: var(--ws-text-primary);
    font-family: var(--font-sans);
    -webkit-font-smoothing: antialiased;
  }

  @media (prefers-reduced-motion: reduce) {
    *,
    *::before,
    *::after {
      animation-duration: 0.01ms !important;
      animation-iteration-count: 1 !important;
      transition-duration: 0.01ms !important;
    }
  }
}
```
