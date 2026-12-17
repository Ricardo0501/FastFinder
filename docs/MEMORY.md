# MEMORY.md — Memoria Viva de FastFinder

> **Regla de tokens:** Mantener este archivo por debajo de **150 líneas**. Para historial detallado, consultar el final de [BITACORA.md](./BITACORA.md).

## Estado Actual
- **Rama activa:** `develop` (Phase 4 completada; `main` en `v0.1.0` en GitHub).
- **Calidad:** `npm run build` OK (`4.21s`), `cargo fmt --all -- --check` OK, `cargo clippy --workspace --all-targets -- -D warnings` (0 warnings), `cargo test --workspace` (**24/24 tests en verde**).

## Entorno Local Verificado
- **SO:** Windows (x86_64), shell sin elevación (`IsAdmin=False`). Disco `C:\` NTFS (`1854.4 GB`, `1085.1 GB` libres).
- **Rust / Node / Git:** `rustc 1.100.1`, `cargo 1.100.1` en `C:\Users\Lenovo\.cargo\bin`, VS 2022 Build Tools, WebView2, `Node v24.22.3`, `Git 2.56.1` (`origin` `Ricardo0501/FastFinder`).

## Decisiones Arquitectónicas Vigentes
1. **Licencia y Ramas:** Dual **MIT OR Apache-2.0**, `main` (tags `v*` -> GitHub Releases 3-OS) y `develop` (integración).
2. **`ff-preview` (Pure Rust):** Previews acotados sin deps C (`Text` <=64KB + fallback `Binary` hex dump, `Image` <=8MB base64 + dimensiones PNG/JPEG/GIF, `Archive` `.zip` sin extraer <=150 items, `Folder` <=500 hijos, `Pdf` cabecera).
3. **Frecency (`ff-search/frecency.rs`):** Boost con decaimiento half-life 7 días (`0..=800`), gating O(1) por `hot_basenames` antes de resolver rutas, persistido en `frecency.json`.
4. **`content:"..."`:** Filtro en 2 etapas (hasta 5,000 candidatos del índice en RAM -> escaneo paralelo `rayon` + `memchr`, omitiendo binarios, devolviendo snippet `L<n>: ...` en `SearchHit`).
5. **UI Desktop (`apps/ff-desktop`):** Tauri v2 (`Alt+Space`, `Tab`, Mica/Vibrancy, Tray) + React 19 + Tailwind v4 + TanStack Virtual + Inspector Quick Preview vivo.

## Métricas Reales Verificadas
- **1,000,001 entradas (Release LTO):** `59.72 MB` RAM (`62.6 B/entrada`), arranque `mmap + BLAKE3` en **`36.60 ms`** (`0.42 ms` sin verificar), consultas **`3.96–11.85 ms`**.
- **Bundle Frontend (`apps/ff-desktop/dist`):** JS `96.72 kB` gzip + CSS `6.06 kB` gzip.

## Próximos Pasos Inmediatos (Fase 5 — Motores Nativos macOS/Linux y CI)
1. Implementar escáner nativo macOS (`getattrlistbulk` + `FSEvents` + dedup APFS firmlinks) en `crates/ff-platform/src/macos/`.
2. Implementar escáner nativo Linux (`getdents64`/`statx` + `fanotify`/`inotify` + dedup `(st_dev, st_ino)`) en `crates/ff-platform/src/linux/`.
3. Push de `develop` a GitHub para validar el workflow CI en Windows, macOS y Ubuntu.

## Trampas / Gotchas Conocidos
- **PATH de Cargo:** Prefijar `$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH";` antes de comandos Cargo / `npm run tauri`.
- **Tauri `tauri_build`:** Requiere que exista `apps/ff-desktop/dist` (`npm run build`).
- **GitHub CLI:** `gh` no instalado; repo en `https://github.com/Ricardo0501/FastFinder.git`.
