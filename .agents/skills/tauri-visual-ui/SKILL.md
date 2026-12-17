---
name: tauri-visual-ui
description: >-
  Guides the FastFinder desktop UI built with Tauri v2, React, TypeScript,
  Tailwind CSS, and TanStack Virtual. Use when building the Launcher overlay,
  Power Explorer, virtualized tables, Quick Preview pane, Filter Pills, or Tauri
  IPC commands.
---

# Tauri Visual UI Skill

## When to Activate
- Creating or editing `apps/ff-desktop` (React/TypeScript frontend or `src-tauri` Rust bridge).
- Designing IPC payloads, virtualized result tables, global hotkeys, system tray, or Quick Preview panels.

## 1. Thin-UI & Zero-Jank IPC Rules
1. **Rust owns 100% of state:** Never send full search results (e.g., 500,000 items) over Tauri IPC.
2. **Viewport-only paging:** Frontend sends `{ query, sort, offset, limit: 60, generation }`. Rust returns `{ total_hits, elapsed_us, generation, rows: [/* only ~60 visible items */] }`.
3. **Discard stale responses:** Frontend ignores any response whose `generation` is older than the latest input keystroke.
4. **Virtualization:** Always render the result list/grid through `@tanstack/react-virtual` with fixed row height (`32px` compact / `44px` rich) so 2M+ hits scroll at a locked 60–120 FPS.

## 2. Dual-Mode UX Architecture
- **Quick Launcher Mode (`Alt+Space` / `Cmd+Space` configurable):**
  - Floating translucent spotlight modal (Windows 11 Mica/Acrylic, macOS Vibrancy, Linux compositor blur).
  - Auto-selects top hit; `Enter` opens file, `Ctrl+Enter` opens containing folder, `Tab` expands into Power Explorer keeping current query.
- **Power Explorer Mode:**
  - Left sidebar: Smart Filters (Todo, Carpetas, Código, Imágenes, Video, Documentos, Archivos Gigantes >100MB), Volúmenes, Búsquedas Guardadas.
  - Top bar: Unified query input + **Visual Filter Pills** synchronized bidirectionally with DSL tokens (`ext:rs`, `size:>50mb`, `dm:today`).
  - Center: Virtualized sortable list with highlighted match spans and subtle path breadcrumbs.
  - Right (collapsible, `Space` or `Alt+P`): **Quick Preview** pane (images, syntax-highlighted code, Markdown, PDF, video/audio, archive tree `.zip`/`.tar`, folder summary).

## 3. Keyboard-First Shortcuts & Polish
- `Up/Down`: navigate rows; `Enter`: open; `Shift+Enter` / `Ctrl+Enter`: reveal in Explorer/Finder/Files; `Ctrl+C`: copy path(s); `Ctrl+Shift+C`: copy filename(s); `F2`: inline rename; `Delete`: move to Trash (`trash` crate, never silent permanent delete).
- Provide responsive Spanish/English i18n strings cleanly separated from logic, with dark mode default and high-contrast accessible focus rings.
