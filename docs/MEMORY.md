# MEMORY.md — Memoria Viva de FastFinder

> **Regla de tokens:** Mantener este archivo por debajo de **150 líneas**. Para historial detallado, consultar el final de [BITACORA.md](./BITACORA.md).

## Estado Actual
- **Versión:** **`v0.2.0`** — **Fases 0 a 6 completadas** en `main` y `develop`, con fix multiplataforma de Clippy (`ubuntu-22.04` / `macos-latest`) aplicado tras la verificación de CI.
- **Calidad:** `cargo fmt --all -- --check` OK, `cargo clippy --workspace --all-targets -- -D warnings` (0 warnings), `cargo test --workspace` (**30/30 tests en verde**).

## Entorno Local Verificado
- **SO:** Windows (x86_64), shell sin elevación (`IsAdmin=False`). Disco `C:\` NTFS (`1854.4 GB`, `1085.1 GB` libres).
- **Rust / Node / Git:** `rustc 1.100.1`, `cargo 1.100.1` en `C:\Users\Lenovo\.cargo\bin`, VS 2022 Build Tools, WebView2, `Node v24.22.3`, `Git 2.56.1`.

## Arquitectura Completa (`v0.2.0`)
1. **Motor SoA + `mmap` (`ff-core`, `ff-index`):** `HotEntry` (16 B), pools UTF-8, `.ffidx` zero-copy + `BLAKE3` paralelo, `LiveIndex` (`ArcSwap`), y **`analyze_storage`** O(N) en RAM.
2. **Búsqueda & Query (`ff-query`, `ff-search`):** DSL (`ext:`, `size:`, `dm:`, `type:`, `folder:`, `path:`, `content:"..."`, `~fuzzy`, `!`, `|`), SIMD `memchr`, `nucleo-matcher`, `AtomicU64` cancelable, **Frecency** persistente (`frecency.json`).
3. **Motores OS 3-OS (`ff-platform`, `ff-service`):**
   - Windows: `$MFT` + `USN Journal` + `ReadDirectoryChangesW` + servicio Named Pipe (`\\.\pipe\FastFinderIndexV1`).
   - macOS: `getattrlistbulk` (64 KB) + `FSEvents` + dedup `/System/Volumes/Data`.
   - Linux: `SYS_getdents64` + `fstatat` + `inotify` (cap `max_user_watches`, sonda `fanotify`) + `/proc/mounts` + `InodeGuard`.
4. **Previews & Duplicados (`ff-preview`):** Texto/código, imágenes (`PNG`/`JPEG`/`GIF`), `.zip` sin extraer, carpetas, PDF, hex dump y **Cazador de Duplicados `BLAKE3`** en 3 etapas.
5. **App Visual (`apps/ff-desktop`):** Tauri v2 + React 19 + Tailwind v4 + TanStack Virtual (`Launcher Alt+Space`, `Power Explorer`, `Quick Preview`, `Espacio en Disco`, `Duplicados BLAKE3`).
6. **CI/CD:** GitHub Actions 3-OS (`ci.yml` + `release.yml` para `.msi`, `-setup.exe`, `.dmg` Intel/ARM, `.AppImage`, `.deb`).

## Métricas Reales Verificadas
- **1,000,001 entradas (Release LTO):** `59.72 MB` RAM (`62.6 B/entrada`), arranque `mmap + BLAKE3` en **`36.60 ms`** (`0.42 ms` sin verificar), consultas **`3.96–11.85 ms`**.
- **Tests:** **30/30 en verde** (`ff-core`: 2, `ff-desktop`: 1, `ff-index`: 6, `ff-platform`: 8, `ff-preview`: 2, `ff-query`: 4, `ff-search`: 6, `ff-service`: 1).

## Trampas / Gotchas Conocidos
- **PATH de Cargo:** Prefijar `$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH";` antes de comandos Cargo / `npm run tauri`.
- **Tauri `tauri_build`:** Requiere que exista `apps/ff-desktop/dist` (`npm run build`).
