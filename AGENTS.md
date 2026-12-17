# AGENTS.md — FastFinder Engineering & Token-Saving Rules

## 1. Identidad del Proyecto
**FastFinder** es una aplicación de búsqueda instantánea de archivos multiplataforma (**Windows, macOS, Linux**) estilo *Everything*, construida con un motor de sistemas en **Rust** y diseñada para ofrecer hipervelocidad (<10 ms por consulta en 2M+ archivos, <50 ms de arranque en frío), diseño visual moderno y utilidades avanzadas (previews, análisis de disco, duplicados, búsqueda de contenido).

## 2. Contexto del Usuario y Estilo de Comunicación
- **El usuario no sabe Rust.** Explica siempre de forma breve, clara y en **español** qué hace cada componente nuevo, por qué se toma una decisión de memoria/rendimiento y qué significa cada comando o error del compilador (sin jerga innecesaria).
- Muestra siempre rutas clicables y resultados reales de compilación, tests o benchmarks antes de dar un paso por completado.

## 3. Protocolo Obligatorio de Ahorro de Tokens (Memoria y Bitácora)
1. **Inicio de sesión:** Lee `docs/MEMORY.md` completo (mantener `< 150` líneas) y **únicamente las últimas 3 entradas** (tail) de `docs/BITACORA.md`. NO recorras todo el repositorio si la memoria ya da el contexto.
2. **Lectura quirúrgica:** Usa búsqueda (`rg` / `Select-String`) para ubicar símbolos antes de leer archivos, y lee rangos de líneas concretos.
3. **Progressive Disclosure (Skills):** Carga `.agents/skills/<skill>/SKILL.md` solo cuando vayas a trabajar en ese dominio específico.
4. **Cierre de hito:** Al finalizar cada fase o cambio significativo:
   - Actualiza `docs/MEMORY.md` (estado actual, decisiones vigentes, bloqueos, siguiente paso). Mantén el archivo `< 150` líneas eliminando detalles ya obsoletos.
   - Agrega **una entrada compacta** al final de `docs/BITACORA.md` (formato fijo en la skill `memory-and-bitacora`).

## 4. Entorno Local Verificado (Windows)
- **Toolchain Rust:** `rustc 1.100.1` y `cargo 1.100.1` (`stable-x86_64-pc-windows-msvc`) instalados en `C:\Users\Lenovo\.cargo\bin`.
- **Regla de PATH en PowerShell:** `.cargo\bin` puede no estar en el `PATH` por defecto de las sesiones nuevas. Prefija siempre los comandos Rust/Cargo con:
  `$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH";`
- **Build Tools:** VS 2022 Build Tools (`VC.Tools.x86.x64`), WebView2 Runtime, Node `v24.22.3` y Git `2.56.1` verificados.

## 5. Invariantes de Arquitectura y Rendimiento
1. **Desacoplamiento por Crates:** Todo el núcleo vive en crates puros de Rust (`ff-core`, `ff-index`, `ff-query`, `ff-search`, `ff-platform`, `ff-service`, `ff-preview`) sin acoplamiento al framework de UI (`apps/ff-desktop`).
2. **Hot-Path Zero-Allocation (Índice SoA):**
   - Prohibido almacenar `Vec<PathBuf>` o `String` por archivo en el índice residente.
   - Usa **Structure of Arrays (SoA)**, un arena/pool contiguo de bytes UTF-8 para nombres, internado de extensiones (`u16`) y reconstrucción *lazy* de rutas mediante `parent_id: u32` **solo para las filas visibles en pantalla**.
3. **Búsqueda No Bloqueante y Cancelable:**
   - La UI nunca se bloquea por actualizaciones del filesystem: lecturas sobre snapshots inmutables (`ArcSwap` / doble buffer).
   - Toda búsqueda en vivo recibe un token atómico (`AtomicU64` de generación) para abortar de inmediato si el usuario teclea un nuevo carácter.
4. **Aislamiento Multiplataforma:**
   - Las llamadas nativas (`Win32`/`NTFS`, `macOS`/`FSEvents`/`getattrlistbulk`, `Linux`/`getdents64`/`fanotify`) viven aisladas dentro de `crates/ff-platform/src/{windows,macos,linux}` detrás de `#[cfg(target_os = "...")]` y traits con backends *mock* deterministas para tests en cualquier SO.
5. **Calidad y Seguridad en Rust:**
   - Prohibido `.unwrap()` o `.expect()` en rutas de producción (usa `thiserror` / `anyhow` y maneja errores con contexto).
   - Antes de cerrar cualquier hito Rust, ejecuta y valida en verde:
     `cargo clippy --workspace --all-targets -- -D warnings` y `cargo test --workspace`.
