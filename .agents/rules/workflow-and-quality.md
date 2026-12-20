---
description: Mandatory engineering workflow, anti-hallucination constraints, verification commands, and deliverables checklist.
---

# Workflow & Quality Rules

Read [Architecture & Stack Rules](./architecture-and-stack.md) and [UI & Design Rules](./ui-and-design.md) alongside this file.

## 1. Check Before Coding

- Before creating files or importing any symbol, read `package.json`, `tsconfig.json`, `src-tauri/Cargo.toml`, and `src-tauri/tauri.conf.json`.
- Verify exact versions and APIs for Tauri v2 (`@tauri-apps/api`, `@tauri-apps/plugin-*`, Rust `tauri` v2 crate), React, Tailwind CSS, and Zod using **Context7** (`resolve-library-id` / `query-docs`) rather than relying on memory or v1 syntax.
- Never reference a crate, npm package, Tauri capability, or CSS utility that has not been verified in project config or documentation.

## 2. Zero AI Slop & Zero Hallucinations

- **No placeholders:** Never write `// TODO`, `// implement later`, `throw new Error("Not implemented")`, or empty click handlers.
- **No dead UI:** Every sidebar item, top bar search input, category pill (`All`, `Movies`, `Series`, `Live`), card **Play** button, repository add/toggle/refresh/remove control, history resume/clear control, settings input, and modal button must be wired to working state and real backend/store logic.
- **No fake media URLs:** Never invent unverified CDN links, dead domains, or mock stream URLs. The built-in demo plugin must ship strictly with verified working public HLS test streams (such as Big Buck Bunny on Mux, Tears of Steel on Unified Streaming, and BipBop fMP4 on Apple CDN; verify HTTP 200 before shipping if adding others).

## 3. Plan → Implement → Verify

1. **Plan:** Outline the exact file tree and dependencies before writing code.
2. **Implement:** Write small, single-purpose, well-typed modules incrementally without duplicating validation, IPC, or UI logic.
3. **Verify:** After every implementation milestone and before finishing, run all applicable checks and resolve every error and warning:
   - TypeScript typecheck: `npx.cmd tsc --noEmit`
   - Frontend production bundle: `npm.cmd run build`
   - Rust backend check (inside `src-tauri/`): `cargo check`
   - Any configured linter or test runner (e.g., `npm.cmd run lint`, `cargo test` inside `src-tauri/`).
   *(Note: Use `npm.cmd` / `npx.cmd` in Windows PowerShell when ExecutionPolicy blocks `.ps1` wrappers.)*
4. **Root-Cause Debugging:** When any build, typecheck, or runtime error occurs, read the complete stack trace or compiler diagnostic, identify and fix the root cause (never suppress warnings with `as any`, `@ts-ignore`, or `#[allow(warnings)]`), and re-run all checks until green.

## 4. WinStream Deliverables & Verification Checklist

Code is not complete until every item below is verified:

- [ ] Clean build passes (`npx.cmd tsc --noEmit` + `npm.cmd run build` + `cargo check` with 0 errors).
- [ ] App launches cleanly on Windows (`npm.cmd run tauri dev` / built binary) without console spam or unhandled promise rejections.
- [ ] Adding/removing/toggling a plugin JSON repository updates the catalog immediately and persists across restarts.
- [ ] Clicking **Play** triggers `mpv` with the selected stream URL and hardware decoding flags (or shows the clear setup dialog / error banner with `winget install mpv` if `mpv` is not installed).
- [ ] Watch history automatically records played items with timestamp and supports one-click resume and clear.
