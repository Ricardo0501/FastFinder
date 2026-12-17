# MEMORY.md — Memoria Viva de FastFinder

> **Regla de tokens:** Mantener este archivo por debajo de **150 líneas**. Para historial detallado, consultar el final de [BITACORA.md](./BITACORA.md).

## Estado Actual
- **Fase:** **Fase 3 + Release Open-Source v0.1.0 preparados** (listo para push a GitHub `Ricardo0501/FastFinder` y disparo automático de instaladores 3-OS).
- **Calidad:** `tsc && vite build` OK, `cargo fmt --all -- --check` OK, `cargo clippy --workspace --all-targets -- -D warnings` (0 warnings), `cargo test --workspace` (**19/19 tests en verde**).

## Entorno Local Verificado
- **SO:** Windows (x86_64), shell sin elevación (`IsAdmin=False`). Disco `C:\` NTFS (`1854.4 GB`, `1085.1 GB` libres).
- **Rust / Node / Git:** `rustc 1.100.1`, `cargo 1.100.1` en `C:\Users\Lenovo\.cargo\bin`, VS 2022 Build Tools, WebView2, `Node v24.22.3`, `Git 2.56.1` (GCM `Ricardo0501`, sin `gh` CLI).

## Decisiones Arquitectónicas Vigentes
1. **Licencia y Repo:** Open-Source dual **MIT OR Apache-2.0** (`LICENSE-MIT`, `LICENSE-APACHE`), ramas `main` (releases `v*`) y `develop` (integración).
2. **CI/CD 3-OS:** `.github/workflows/ci.yml` (`windows-latest`, `macos-latest`, `ubuntu-22.04`) y `.github/workflows/release.yml` (`tauri-action@v0` generando `.msi`, `-setup.exe`, `.dmg` Intel/ARM, `.AppImage`, `.deb`).
3. **UI Desktop (`apps/ff-desktop`):** Tauri v2 (`decorations: false`, `transparent: true`, Mica/Acrylic/Vibrancy, System Tray, `Alt+Space`) + React 19 + Tailwind v4 + `@tanstack/react-virtual`.
4. **Motor Core:** Crates `ff-core`, `ff-index` (SoA + `mmap + BLAKE3` + `LiveIndex`), `ff-query`, `ff-search`, `ff-platform`, `ff-service`, `ff-cli`.

## Métricas Reales Verificadas
- **1,000,001 entradas (Release LTO):** `59.72 MB` RAM (`62.6 B/entrada`), arranque `mmap + BLAKE3` en **`36.60 ms`** (`0.42 ms` sin verificar), consultas **`3.96–11.85 ms`**.
- **Bundle Frontend (`apps/ff-desktop/dist`):** JS `95.38 kB` gzip + CSS `5.92 kB` gzip.

## Próximos Pasos Inmediatos
1. Push a `https://github.com/Ricardo0501/FastFinder.git` (`main`, `develop`, `v0.1.0`) tras confirmar creación del repo público en GitHub.
2. **Fase 4:** Crear `crates/ff-preview` (Quick Preview enriquecido), Ranking Frecency y búsqueda `content:"..."`.

## Trampas / Gotchas Conocidos
- **PATH de Cargo:** Prefijar `$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH";` antes de comandos Cargo / `npm run tauri`.
- **Tauri `tauri_build`:** Requiere que exista `apps/ff-desktop/dist` (`npm run build`).
- **GitHub CLI:** `gh` no está instalado; los repos nuevos deben crearse en `https://github.com/new` antes del primer `git push`.
