# FastFinder

[![CI](https://github.com/Ricardo0501/FastFinder/actions/workflows/ci.yml/badge.svg)](https://github.com/Ricardo0501/FastFinder/actions/workflows/ci.yml)
[![Release](https://github.com/Ricardo0501/FastFinder/actions/workflows/release.yml/badge.svg)](https://github.com/Ricardo0501/FastFinder/actions/workflows/release.yml)
[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](./LICENSE-MIT)

**FastFinder** es un buscador instantáneo de archivos **open-source y multiplataforma (Windows · macOS · Linux)** estilo *Everything*, construido con un motor de sistemas en **Rust** y una interfaz moderna en **Tauri v2 + React + Tailwind CSS**.

---

## Descarga e Instalación

Descarga los instaladores nativos compilados automáticamente desde [**GitHub Releases**](https://github.com/Ricardo0501/FastFinder/releases/latest):

| Plataforma | Paquetes disponibles |
| :--- | :--- |
| **Windows** (x64) | `.msi` y `-setup.exe` (NSIS) |
| **macOS** (Apple Silicon & Intel) | `.dmg` (`aarch64` y `x86_64`) |
| **Linux** (x64) | `.AppImage` y `.deb` |

---

## Características Principales

- **Hipervelocidad en Rust (Índice SoA):** Solo **~59.7 MB de RAM para 1,000,000 de archivos** (`62.6 bytes/entrada`). Las rutas completas se reconstruyen *lazy* únicamente para las filas visibles.
- **Arranque en Frío Instantáneo (`mmap + BLAKE3`):** Mapeo directo a memoria sin deserializar objetos (`36.6 ms` con verificación criptográfica paralela `BLAKE3`; `0.42 ms` sin verificación).
- **Búsqueda en Vivo No Bloqueante:** Motor paralelo multi-núcleo (`rayon` + SIMD `memchr` + fuzzy `nucleo-matcher`) con **cancelación atómica** (`AtomicU64`) al teclear.
- **Tiempo Real y Sin UAC:** Escáner NTFS `$MFT` (`FSCTL_ENUM_USN_DATA`), watcher incremental `USN Journal`, fallback `ReadDirectoryChangesW` / `ParallelWalker` y servicio ligero `ff-service` por Named Pipe / Unix Socket.
- **Modo Dual Visual:**
  - **Quick Launcher (`Alt+Space`):** Ventana flotante minimalista con transparencia nativa (Mica/Acrylic/Vibrancy).
  - **Power Explorer (`Tab`):** Vistas inteligentes, volúmenes, Filter Pills bidireccionales, lista virtualizada a 120 FPS e Inspector lateral (`Alt+P`).

### Benchmarks Reales Verificados (1,000,001 entradas, `--release` LTO)

| Métrica | Resultado Medido |
| :--- | :--- |
| Memoria SoA / Tamaño `.ffidx` | **`59.72 MB`** (`62.6 B/entrada`) |
| Arranque en frío `mmap + BLAKE3` | **`36.60 ms`** |
| Consulta `folder: projects` (P95) | **`4.29 ms`** |
| Consulta `ext:pdf invoice` (P95) | **`5.91 ms`** |
| Consulta `size:>50mb` (P95) | **`7.24 ms`** |
| Consulta difusa `~ffdr` (P95) | **`11.85 ms`** |

---

## Sintaxis de Búsqueda y Atajos

| Ejemplo | Qué hace |
| :--- | :--- |
| `factura 2026` | Archivos cuyo nombre contiene ambas palabras |
| `ext:rs;toml` o `*.pdf` | Filtrar por una o varias extensiones |
| `size:>50mb` / `size:1mb..10mb` | Filtrar por tamaño |
| `dm:today` / `dm:last7d` | Modificados hoy o en los últimos 7 días |
| `type:code` / `type:image` / `folder:` | Categorías semánticas o solo carpetas |
| `~fnd` | Búsqueda difusa (*fuzzy*) |
| `!path:node_modules` | Excluir rutas |
| `logo \| icon` | Operador lógico OR |

**Atajos:** `Alt+Space` (invocar/ocultar) · `Tab` (Launcher ↔ Explorer) · `Enter` (abrir) · `Ctrl+Enter` (mostrar en carpeta) · `Ctrl+C` (copiar ruta) · `Alt+P` (inspector) · `Esc` (limpiar/ocultar).

---

## Arquitectura del Workspace

```text
crates/
├── ff-core       # Tipos base, EntryFlags, FsEvent, FileCategory, FfError
├── ff-index      # Arena SoA (HotEntry 16B), snapshot .ffidx mmap+BLAKE3, LiveIndex ArcSwap
├── ff-query      # Lexer/Parser del DSL
├── ff-search     # Motor paralelo SIMD + fuzzy + cancelación atómica + ranking
├── ff-platform   # Traits VolumeScanner/Watcher, NTFS $MFT + USN Journal, walkers, mocks
├── ff-service    # Daemon IPC por Named Pipe / Unix Socket
└── ff-cli        # CLI de diagnóstico y benchmarks reales
apps/
└── ff-desktop    # App de escritorio Tauri v2 + React 19 + Tailwind CSS v4 + TanStack Virtual
```

---

## Compilar desde Código Fuente

Requisitos: **Rust** (`stable`), **Node.js** (`>= 20`), y dependencias nativas de Tauri v2 (en Linux: `libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf`).

```bash
# Instalar dependencias frontend
cd apps/ff-desktop
npm install

# Ejecutar en modo desarrollo
npm run tauri dev

# Generar instalador nativo para tu sistema
npm run tauri build
```

Para ejecutar tests y benchmarks CLI desde la raíz:
```bash
cargo test --workspace
cargo run --release -p ff-cli -- snapshot-bench --count 1000000
```

---

## Contribuir y Licencia

Consulta [CONTRIBUTING.md](./CONTRIBUTING.md) para el flujo de ramas (`main` / `develop` / PRs).  
FastFinder es software libre bajo licencia dual **MIT OR Apache-2.0** ([LICENSE-MIT](./LICENSE-MIT) / [LICENSE-APACHE](./LICENSE-APACHE)).
