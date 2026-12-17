# MEMORY.md — Memoria Viva de FastFinder

> **Regla de tokens:** Mantener este archivo por debajo de **150 líneas**. Para historial detallado, consultar el final de [BITACORA.md](./BITACORA.md).

## Estado Actual
- **Rama activa:** `develop` (Fases 1–5 completadas; `main` en `v0.1.0`).
- **Calidad:** `npm run build` OK (`3.26s`), `cargo fmt --all -- --check` OK, `cargo clippy --workspace --all-targets -- -D warnings` (0 warnings), `cargo test --workspace` (**28/28 tests en verde**).

## Entorno Local Verificado
- **SO:** Windows (x86_64), shell sin elevación (`IsAdmin=False`). Disco `C:\` NTFS (`1854.4 GB`, `1085.1 GB` libres).
- **Rust / Node / Git:** `rustc 1.100.1`, `cargo 1.100.1` en `C:\Users\Lenovo\.cargo\bin`, VS 2022 Build Tools, WebView2, `Node v24.22.3`, `Git 2.56.1` (`origin` `Ricardo0501/FastFinder`).

## Decisiones Arquitectónicas Vigentes
1. **Motores Nativos 3-OS (`ff-platform`):**
   - **Windows:** `$MFT` (`FSCTL_ENUM_USN_DATA`) + `USN Journal` (`FSCTL_READ_USN_JOURNAL`) + `WindowsDirWatcher` (`ReadDirectoryChangesW`).
   - **macOS:** `MacosBulkScanner` (`getattrlistbulk` 64 KB) + `MacosFsEventsWatcher` (`notify` `macos_fsevent`) + dedup `/System/Volumes/Data` + tolerancia TCC `EPERM`.
   - **Linux:** `LinuxFastScanner` (`SYS_getdents64` + `fstatat`) + `LinuxInotifyWatcher` (`inotify_init1` + `poll` + cap `max_user_watches` + probe `fanotify`) + `/proc/mounts` + dedup `InodeGuard (st_dev, st_ino)`.
   - **Dispatch unificado:** `scan_directory_native` y `create_directory_watcher` conectados en `ff-desktop`, `ff-service` y `ff-cli`.
2. **Core & UI:** SoA (`HotEntry` 16 B) + `mmap + BLAKE3` + `LiveIndex` (`ArcSwap`) + `ff-preview` + Frecency + `content:"..."` + Tauri v2 (`Alt+Space`, `Tab`, Mica/Vibrancy).
3. **CI/CD:** `.github/workflows/ci.yml` (3 OS) y `.github/workflows/release.yml` (`.msi`, `.exe`, `.dmg`, `.AppImage`, `.deb`).

## Métricas Reales Verificadas
- **1,000,001 entradas (Release LTO):** `59.72 MB` RAM (`62.6 B/entrada`), arranque `mmap + BLAKE3` en **`36.60 ms`** (`0.42 ms` sin verificar), consultas **`3.96–11.85 ms`**.
- **Tests:** 28/28 en verde localmente (incluye parsers `getdents64`, `inotify`, `getattrlistbulk`, `/proc/mounts`, `InodeGuard`, `USN_RECORD_V2/V3`).

## Próximos Pasos Inmediatos (Fase 6 — Superpoderes y Release v0.2.0)
1. Verificar resultados del workflow CI en `develop` sobre `ubuntu-22.04` y `macos-latest` en GitHub Actions.
2. **Fase 6:** Analizador visual de espacio en disco (sobre árbol SoA en RAM) + Buscador de duplicados (size -> BLAKE3 parcial 4KB -> BLAKE3 completo) + merge `develop -> main` y tag `v0.2.0`.

## Trampas / Gotchas Conocidos
- **PATH de Cargo:** Prefijar `$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH";` antes de comandos Cargo / `npm run tauri`.
- **Tauri `tauri_build`:** Requiere que exista `apps/ff-desktop/dist` (`npm run build`).
