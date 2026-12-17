# BITACORA.md — Registro Cronológico de FastFinder

> **Protocolo de lectura:** Archivo *append-only*. Al iniciar una sesión, leer **solo las últimas 3 entradas** para ahorrar tokens.

---

### [001] 2026-12-16 — Bootstrap de Workspace, Skills, Memoria y Plan Supremo
- **Fase:** Fase 0 (Arquitectura y Fundación)
- **Cambios:**
  - Auditado el entorno local: detectado `rustc 1.100.1`/`cargo 1.100.1` en `C:\Users\Lenovo\.cargo\bin` (fuera del `PATH` por defecto), VS 2022 Build Tools, WebView2, Node `v24.22.3`, Git `2.56.1` y disco `C:` NTFS de `1854.4 GB`.
  - Inicializado Git y `.gitignore` en `c:\Proyectos\FastFinder`.
  - Creada regla raíz `AGENTS.md` con protocolo de ahorro de tokens e invariantes de rendimiento/arquitectura.
  - Creadas 5 skills en `.agents/skills/`: `rust-perf-architect`, `os-indexing-internals`, `tauri-visual-ui`, `memory-and-bitacora`, `cross-platform-ci-release`.
  - Creadas `docs/MEMORY.md` y `docs/BITACORA.md`.
  - Redactado `docs/PLAN_SUPREMO.md` y su artefacto interactivo para revisión del usuario.
- **Verificación:** Verificada existencia, límites de tamaño/líneas y frontmatter YAML válido de todas las skills y documentos.
- **Siguiente:** Esperar aprobación/decisiones del usuario sobre el Plan Supremo y comenzar Fase 1 (Cargo workspace + motor SoA + escáner NTFS MFT).

### [002] 2026-12-16 — Fase 1: Núcleo Rust SoA, Motor de Búsqueda y Escáner NTFS MFT
- **Fase:** Fase 1
- **Cambios:**
  - Creado workspace Cargo (`Cargo.toml`) con 6 crates: `ff-core`, `ff-index`, `ff-query`, `ff-search`, `ff-platform`, `ff-cli`.
  - Implementado índice SoA (`HotEntry` de 16 B, pools UTF-8 + `name_fold_pool`, `ExtInterner`, `IndexBuilder` con resolución fuera de orden y `resolve_path` *lazy*).
  - Implementado parser DSL (`ff-query`) y motor paralelo SIMD/fuzzy cancelable (`ff-search`) con selección Top-K acotada por hilo.
  - Implementados `MockVolumeScanner`, `ParallelWalkerScanner` (`mpsc`), parser puro de `USN_RECORD_V2/V3` (`ntfs_parser.rs`) y escáner Windows `NtfsMftScanner` (`FSCTL_ENUM_USN_DATA`).
- **Verificación:**
  - `cargo clippy --workspace --all-targets -- -D warnings`: 0 advertencias.
  - `cargo test --workspace`: 13/13 tests en verde (`ff-core`: 2, `ff-index`: 3, `ff-platform`: 3, `ff-query`: 3, `ff-search`: 2).
  - `ff-cli.exe bench-synthetic --count 1000000`: `59.72 MB` RAM (`62.6 B/entrada`), build `621 ms`, búsquedas `3.12–9.91 ms` (fuzzy `13.91 ms`).
  - `ff-cli.exe scan --path C:\Windows\System32 --query "ext:dll kernel"`: `31,727` entradas en `234 ms`, 13 coincidencias en `0.713 ms`.
- **Siguiente:** Fase 2 — Watcher `USN Journal`, servicio Windows `ff-service` por Named Pipe y snapshot `mmap` + `BLAKE3`.

### [003] 2026-12-16 — Fase 2: Snapshot mmap + BLAKE3, LiveIndex en Tiempo Real y ff-service IPC
- **Fase:** Fase 2
- **Cambios:**
  - `ff-core`: Agregados `VolumeCursor`, `FsEvent` (`Upsert`/`Remove`/`Renamed`/`RescanRequired`) y `EntryFlags::IS_DELETED`.
  - `ff-index`: Implementado `IndexBacking::Mapped` zero-copy + formato `.ffidx` (`snapshot.rs`) con verificación `BLAKE3` paralela (`rayon`) y `LiveIndex` (`ArcSwap<LiveSnapshot>` + `overlay` + `tombstones` + `compact()`).
  - `ff-search`: Agregada serialización `serde` y `SearchEngine::search_live` fusionando `base` + `overlay` sin mutaciones.
  - `ff-platform`: Agregado `VolumeWatcher`/`WatcherHandle`, parser `parse_usn_journal_buffer` (V2/V3), `NtfsUsnWatcher` (`FSCTL_READ_USN_JOURNAL`), `WindowsDirWatcher` (`ReadDirectoryChangesW` + `CancelIoEx`) y `MockWatcher`.
  - `ff-service`: Creado daemon/cliente IPC por Windows Named Pipe (`\\.\pipe\FastFinderIndexV1`) / Unix Socket con `ServiceHost`, `ServiceClient` y binario `ff-service`.
  - `ff-cli`: Agregados subcomandos `snapshot-bench`, `watch` y `service-status`.
- **Verificación:**
  - `cargo clippy --workspace --all-targets -- -D warnings`: 0 advertencias.
  - `cargo test --workspace`: 18/18 tests en verde (incluyendo test real de `ReadDirectoryChangesW`, `BLAKE3` tamper check y Named Pipe IPC end-to-end).
  - `ff-cli.exe snapshot-bench --count 1000000`: `.ffidx` = `59.72 MB`, arranque en frío `mmap + BLAKE3` = `36.60 ms` (`0.42 ms` sin verificar), consultas `3.96–11.85 ms`.
- **Siguiente:** Fase 3 — Interfaz Visual Suprema en `apps/ff-desktop` (Tauri v2 + React + Tailwind + TanStack Virtual).

### [004] 2026-12-16 — Fase 3: Interfaz Visual Tauri v2 (Launcher + Power Explorer)
- **Fase:** Fase 3
- **Cambios:**
  - Creado frontend `apps/ff-desktop` con React 19, TypeScript, Tailwind CSS v4, `lucide-react` y `@tanstack/react-virtual` (lista virtualizada con paginación por ventana de viewport).
  - Implementado Modo Dual (`Launcher` `Alt+Space` ↔ `Power Explorer` con `Tab`), **Filter Pills** bidireccionales (`folder:`, `type:code/image/doc/video/audio`, `size:>50mb`, `dm:today`), Sidebar de Vistas/Volúmenes/Telemetría, Inspector lateral (`Alt+P`), menú contextual y atajos de teclado (`Enter`, `Ctrl+Enter`, `Ctrl+C`, `Ctrl+Shift+C`, `Esc`).
  - Creado backend Rust `apps/ff-desktop/src-tauri` (`state.rs`, `commands.rs`, `lib.rs`, `capabilities/default.json`, iconos PNG/ICO) con `window-vibrancy` (Mica/Acrylic), System Tray, `tauri-plugin-global-shortcut` (`Alt+Space`) y arranque híbrido (`ff-service` Named Pipe o modo Portable con `mmap + BLAKE3` + `WindowsDirWatcher`).
- **Verificación:**
  - `npm run build` (`tsc --noEmit && vite build`): OK en `3.11s` (`dist/` `95.38 kB` JS gzip).
  - `cargo clippy --workspace --all-targets -- -D warnings`: 0 advertencias.
  - `cargo test --workspace`: 19/19 tests en verde (`ff-desktop`: 1 nuevo test + 18 existentes).
  - `cargo build -p ff-desktop`: OK en `3.82s`.
- **Siguiente:** Fase 4 — `ff-preview` (Quick Preview enriquecido), Ranking Frecency y búsqueda `content:"..."`.

### [005] 2026-12-16 — Preparación Open-Source, CI/CD 3-OS, Instaladores y Ramas Git
- **Fase:** Release Open-Source `v0.1.0`
- **Cambios:**
  - Limpiados guards `#[cfg(target_os)]` en `state.rs`, `lib.rs`, `commands.rs`, `ff-cli/main.rs` y `ff-service/main.rs` para compilación sin warnings en Windows, macOS y Linux.
  - Generado set completo de iconos multiplataforma con `npx tauri icon` (`32x32.png`, `128x128.png`, `128x128@2x.png`, `icon.icns`, `icon.ico`).
  - Añadidos `README.md`, `LICENSE-MIT`, `LICENSE-APACHE`, `CONTRIBUTING.md`, `.github/workflows/ci.yml` y `.github/workflows/release.yml` (`.msi`, `-setup.exe`, `.dmg` ARM/x64, `.AppImage`, `.deb`).
  - Formateado workspace con `cargo fmt --all`, creadas ramas `main`, `develop` y tag `v0.1.0` con remoto `origin`.
- **Verificación:**
  - `npm run build` (`4.04s`), `cargo fmt --all -- --check` (OK), `cargo clippy --workspace --all-targets -- -D warnings` (0 warnings), `cargo test --workspace` (19/19 OK).
- **Siguiente:** Push a GitHub (`main`, `develop`, `v0.1.0`) y continuar con Fase 4 (`ff-preview`, Frecency, `content:"..."`).

### [006] 2026-12-16 — Fase 4: Quick Preview Enriquecido, Ranking Frecency y Búsqueda content:"..."
- **Fase:** Fase 4 (en rama `develop`)
- **Cambios:**
  - Creado crate `crates/ff-preview` (pure Rust) con previews acotados para texto/código (`64 KB`), imágenes (`PNG`/`JPEG`/`GIF` con dimensiones + base64), archivos `.zip` sin descomprimir, carpetas, PDF y hex dump binario.
  - Añadido `Term::Content` (`content:"..."` / `contenido:"..."`) en `ff-query`.
  - Implementados `FrecencyStore` (`crates/ff-search/src/frecency.rs`, half-life 7 días + gating O(1) por basename) y búsqueda de contenido en 2 etapas (`rayon` + `memchr`) con extracción de `snippet` en `SearchHit`.
  - Conectados `preview_file`, persistencia `frecency.json`, `InspectorPane` vivo y snippets en `ResultsList` en `apps/ff-desktop`.
- **Verificación:**
  - `npm run build` (`tsc --noEmit && vite build`): OK en `4.21s`.
  - `cargo fmt --all -- --check`: OK.
  - `cargo clippy --workspace --all-targets -- -D warnings`: 0 advertencias en 9 crates.
  - `cargo test --workspace`: 24/24 tests en verde (`ff-preview`: 1, `ff-query`: +1, `ff-search`: +3).
- **Siguiente:** Push de `develop` (si el usuario lo desea) y Fase 5 (motores nativos macOS `getattrlistbulk`/`FSEvents` y Linux `getdents64`/`fanotify`).

### [007] 2026-12-16 — Fase 5: Motores Nativos Linux (getdents64/inotify) y macOS (getattrlistbulk/FSEvents)
- **Fase:** Fase 5 (en rama `develop`)
- **Cambios:**
  - `ff-platform/src/unix_common.rs`: parsers puros y multiplataforma para `linux_dirent64`, `inotify_event`, `getattrlistbulk`, `/proc/mounts`, exclusiones Linux/APFS y `InodeGuard (st_dev, st_ino)`.
  - `ff-platform/src/linux/`: `LinuxFastScanner` (`SYS_getdents64` + `fstatat` + `rayon::scope`), `LinuxInotifyWatcher` (`inotify_init1` + `poll` + cap `max_user_watches` + `is_fanotify_available`) y `list_volumes` (`/proc/mounts`).
  - `ff-platform/src/macos/`: `MacosBulkScanner` (`getattrlistbulk` 64 KB + tolerancia TCC `EPERM` + dedup APFS), `MacosFsEventsWatcher` (`FSEvents` vía `notify`) y `list_volumes` (`/Volumes`).
  - Añadidos `scan_directory_native` y `create_directory_watcher` en `ff-platform` y conectados a `ff-desktop`, `ff-service` y `ff-cli`.
- **Verificación:**
  - `npm run build`: OK (`3.26s`), `cargo fmt --all -- --check`: OK, `cargo clippy --workspace --all-targets -- -D warnings`: 0 advertencias.
  - `cargo test --workspace`: 28/28 tests en verde (`ff-platform`: +4 tests nuevos en `unix_common` + tests nativos Linux/macOS listos para CI).
- **Siguiente:** Push de `develop` para validar CI 3-OS y continuar con Fase 6 (Analizador visual de espacio, Cazador de duplicados `BLAKE3` y release `v0.2.0`).

### [008] 2026-12-16 — Fase 6: Analizador de Espacio, Duplicados BLAKE3 y Release v0.2.0
- **Fase:** Fase 6 + Release `v0.2.0`
- **Cambios:**
  - `ff-index/src/analytics.rs`: `analyze_storage` O(N) directo en RAM sobre el árbol SoA (categorías, carpetas más pesadas y archivos más grandes).
  - `ff-preview/src/duplicates.rs`: `find_duplicates` en 3 etapas (tamaño exacto en RAM → `BLAKE3` parcial 4 KB head+tail → `BLAKE3` completo en paralelo con cancelación `AtomicU64`).
  - `apps/ff-desktop`: añadidos comandos `analyze_storage` y `find_duplicates`, vistas visuales `StorageView.tsx` y `DuplicatesView.tsx`, y selector en `Sidebar.tsx`.
  - `ff-cli`: añadidos subcomandos `analyze` y `duplicates`.
  - Actualizada versión a `0.2.0` en `Cargo.toml`, `package.json`, `tauri.conf.json` y actualizado `README.md`; merge `develop -> main`, tag `v0.2.0` y push a GitHub.
- **Verificación:**
  - `npm run build`: OK (`3.17s`), `cargo fmt --all -- --check`: OK, `cargo clippy --workspace --all-targets -- -D warnings`: 0 advertencias.
  - `cargo test --workspace`: 30/30 tests en verde (`ff-index`: +1, `ff-preview`: +1).
  - `ff-cli analyze --path crates`: `0.06 ms`; `ff-cli duplicates --path crates`: `0 ms`.
- **Siguiente:** Monitorear workflow `Release Installers` para `v0.2.0` en GitHub Actions y validar instaladores descargables.


### [009] 2026-12-16 — Corrección de Clippy Estricto en CI Linux y macOS
- **Fase:** Mantenimiento CI/CD 3-OS (en rama `develop`)
- **Cambios:**
  - `apps/ff-desktop/src-tauri/src/state.rs`: devuelta la pareja `(effective_root, scan_ok)` desde el `match` de `run_scan_and_watch` para eliminar `unused_mut` en Linux y macOS.
  - `apps/ff-desktop/src-tauri/Cargo.toml`: movida dependencia `window-vibrancy` bajo `target.'cfg(any(target_os = "windows", target_os = "macos"))'`.
  - `crates/ff-service/src/main.rs`: refactorizado `build_fresh_index` para devolver `FreshIndexBuild` y evitar `needless_pass_by_ref_mut` en `usn_info` fuera de Windows.
  - `crates/ff-platform/src/{linux,macos}/scanner.rs`: añadido `#[allow(clippy::unnecessary_cast)]` en los casts de `libc::stat` (`st_dev`, `st_ino`, `st_mtime`) cuya anchura varía por arquitectura.
- **Verificación:**
  - `cargo fmt --all -- --check`: OK.
  - `cargo clippy --workspace --all-targets -- -D warnings`: 0 advertencias.
  - `cargo test --workspace`: **30/30 tests en verde**.
- **Siguiente:** Push a `develop`, validar CI 3-OS en GitHub Actions y comprobar estado de `Release Installers` (`v0.2.0`).