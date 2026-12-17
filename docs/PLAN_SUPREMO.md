# PLAN SUPREMO: FastFinder
**Buscador de archivos hiperveloz, visual, intuitivo y multiplataforma (Windows · macOS · Linux) en Rust**

> [!NOTE]
> Este plan está diseñado con estándares de ingeniería de sistemas en **Rust** y arquitectura interna de **Windows (NTFS)**, **macOS (APFS)** y **Linux (VFS/ext4/btrfs)**, explicado de forma clara para que puedas seguir cada decisión aunque estés empezando desde cero con Rust.

---

## 1. Visión y Propuesta de Valor (Por qué superará a *Everything*)

*Everything* (de Voidtools) es legendario por una razón: consultas instantáneas mientras tecleas y consumo mínimo de RAM. Sin embargo, tiene tres límites claros hoy en día:
1. **Solo existe para Windows** (y depende casi exclusivamente de NTFS).
2. **Su interfaz parece de Windows 2000** (poco visual, sin vistas previas modernas, sin launcher flotante tipo Spotlight/Raycast, sin filtros interactivos intuitivos).
3. **No aprovecha el índice en RAM para utilidades cotidianas modernas** (detectar duplicados en segundos, mapa visual de carpetas pesadas, ranking inteligente por uso real, búsqueda rápida de contenido).

**FastFinder** combina:
- **Hipervelocidad de sistemas en Rust:** `< 10 ms` por búsqueda sobre **2,000,000+ de archivos**, `< 50 ms` de arranque en frío con snapshot en memoria mapeada (`mmap`), y `< 2 s` en indexado inicial NTFS.
- **Experiencia Visual e Intuitiva de Nueva Generación:** Modo **Launcher flotante** (`Alt+Space`) estilo Raycast/Spotlight + **Power Explorer** visual con transparencias nativas (Mica/Vibrancy), filtros clicables, resultados resaltados y **Quick Preview** instantáneo sin abrir apps pesadas.
- **Multiplataforma Nativa Real:** Un único motor en Rust que habla directamente con las APIs más rápidas de bajo nivel de cada sistema operativo.

---

## 2. Arquitectura Global del Sistema

La regla de oro es **desacoplar al 100% el motor en Rust de la interfaz gráfica**. Si mañana quieres una CLI, un plugin o cambiar de framework visual, el corazón del buscador no se toca.

```mermaid
flowchart TD
    UI["Interfaz Visual (apps/ff-desktop: Tauri v2 + React + TanStack Virtual)"]
    IPC["Puente IPC Viewport-Only (Solo ~60 filas visibles + token de cancelación)"]
    Engine["Núcleo de Búsqueda y Consulta (ff-query + ff-search + ff-preview)"]
    Index["Índice SoA Inmutable en RAM / mmap (ff-index + ff-core)"]
    Platform["Capa de Abstracción OS (ff-platform: Trait VolumeBackend)"]
    Win["Windows: Servicio NTFS MFT + USN Journal + Fallback ReadDirectoryChangesW"]
    Mac["macOS: getattrlistbulk + FSEvents + Dedup APFS Firmlinks"]
    Lin["Linux: getdents64 / io_uring + fanotify / inotify + Dedup st_dev/st_ino"]

    UI <--> IPC
    IPC <--> Engine
    Engine --> Index
    Index <-- "Deltas atómicos (ArcSwap)" --- Platform
    Platform --> Win
    Platform --> Mac
    Platform --> Lin
```

### Arquitectura Híbrida de Privilegios (Cero fricción al usuario)
Un error clásico en Windows/Linux es ejecutar toda la app gráfica como Administrador/Root. En Windows, eso dispara el cartel de UAC cada vez que abres la app y **rompe el arrastrar-y-soltar (UIPI)** hacia apps normales como Chrome, VS Code o Explorer.

**Nuestra solución:**
1. **Modo Servicio/Daemon Ligero (`ff-service`):** Un micro-binario en Rust (~2 MB, < 5 MB RAM en reposo) que corre como servicio del sistema en Windows (`LocalSystem`) o daemon `systemd` opcional en Linux. Él lee el `$MFT` / `USN Journal` o `fanotify` y entrega solo eventos al motor mediante **Named Pipes** (Windows) o **Unix Domain Sockets** (Linux/macOS) con permisos estrictos.
2. **Modo Portable Embebido (Sin instalación):** Si el usuario abre FastFinder en modo portable sin permisos de administrador, hace fallback automático al escáner paralelo sin privilegios (`jwalk` / `getdents64` / `getattrlistbulk` + watchers de usuario), manteniendo la app 100% funcional sin tocar privilegios.

---

## 3. Secretos de Hipervelocidad por Sistema Operativo

Cada sistema operativo esconde su velocidad en un lugar distinto. No basta con usar un "recorredor de carpetas recursivo" estándar (`std::fs::read_dir`), porque eso hace cientos de miles de *syscalls* lentas.

| Capacidad | Windows | macOS | Linux |
| :--- | :--- | :--- | :--- |
| **Escaneo inicial ultra-rápido** | Lectura directa de `$MFT` (`FSCTL_ENUM_USN_DATA`) | `getattrlistbulk` (lotes de 64 KB en 1 syscall) | `getdents64` + `statx` (con `io_uring` opcional) |
| **Actualización en tiempo real** | `FSCTL_READ_USN_JOURNAL` (delta NTFS) | `FSEvents` (`kFSEventStreamCreateFlagFileEvents`) | `fanotify` (`FAN_MARK_FILESYSTEM`) + fallback `inotify` |
| **Catch-up si estuvo cerrada** | Cursor `(JournalID, NextUSN)` | Último `FSEventStreamEventId` | Reconciliación incremental por `mtime` de directorios |
| **Fallback unidades externas/red** | Escaneo paralelo + `ReadDirectoryChangesW` | `getattrlistbulk` / polling inteligente en SMB | `getdents64` + `inotify` / polling configurable |
| **Trampa crítica a evitar** | UIPI (no correr UI como Admin) y rutas > 260 chars | Duplicados por APFS firmlinks (`/System/Volumes/Data`) y TCC | Loops de bind-mounts (`/proc`, `/sys`, `/dev`) y límite `max_user_watches` |

### Deep Dive por Plataforma

#### A. Windows (Tu plataforma principal de arranque)
1. **¿Por qué *Everything* escanea millones de archivos en ~1 segundo?**
   Porque NO recorre carpetas una por una. En volúmenes **NTFS**, todos los metadatos viven en una tabla maestra llamada **`$MFT` (Master File Table)**. Mediante la syscall `DeviceIoControl` con `FSCTL_ENUM_USN_DATA`, Windows entrega bloques contiguos con el `FileReferenceNumber` (ID del archivo), `ParentFileReferenceNumber` (ID de la carpeta padre), nombre en UTF-16 y atributos, todo en lectura secuencial.
2. **Sincronización en tiempo real sin consumir CPU (`USN Journal`):**
   Guardamos en el encabezado de nuestro índice el par `(VolumeGUID, UsnJournalId, NextUsn)`. Cuando ocurre cualquier creación, borrado o renombrado —incluso mientras FastFinder estaba cerrado—, pedimos con `FSCTL_READ_USN_JOURNAL` únicamente los cambios ocurridos desde `NextUsn`. Si el diario se desbordó (`ERROR_JOURNAL_ENTRY_DELETED`), reconstruimos solo ese volumen en segundo plano sin congelar la UI.
3. **Unidades no-NTFS (USB FAT32/exFAT, discos de red SMB, ReFS):**
   Un worker paralelo (`ReadDirectoryChangesW` + recorrido multi-hilo) los integra en el mismo índice unificado con transparencia total.

#### B. macOS
1. **`getattrlistbulk` (El secreto de macOS):**
   En lugar de llamar a `readdir()` + `stat()` por cada archivo (2 syscalls por archivo), `getattrlistbulk` pide al kernel un buffer completo (~64 KB) con nombre, tipo, `inode`, `parent_id`, tamaño y fecha de modificación de decenas de archivos **en una sola llamada al sistema**, multiplicando la velocidad por 5x–10x en APFS.
2. **`FSEvents` con memoria entre reinicios:**
   macOS mantiene un historial persistente de eventos por volumen. Guardando el `EventId`, FastFinder actualiza el índice en milisegundos al abrirse.
3. **Deduplicación APFS y permisos TCC:**
   macOS usa *firmlinks* entre el volumen de sistema sellado y `/System/Volumes/Data`. Filtramos los puntos de montaje virtuales para no mostrar archivos duplicados. Además, si falta permiso de **Full Disk Access (TCC)**, mostramos un banner elegante y amigable con botón directo a Ajustes del Sistema.

#### C. Linux
1. **`getdents64` + `statx` (+ `io_uring` opcional):**
   Leemos entradas de directorio crudas con `getdents64` (evitando asignaciones de memoria de `libc::readdir`) y solo pedimos `statx` cuando es necesario, o en lotes asíncronos mediante `io_uring` en kernels modernos (>= 5.6).
2. **Higiene de VFS y Bind Mounts:**
   Excluimos por defecto pseudo-filesystems (`/proc`, `/sys`, `/dev`, `/run`) y llevamos un pequeño conjunto de tuplas `(st_dev, st_ino)` de directorios visitados para jamás entrar en bucles infinitos o duplicar rutas por *bind mounts*.
3. **Dual Watcher (`fanotify` + `inotify`):**
   - Con nuestro daemon `systemd` opcional (`CAP_SYS_ADMIN` / `CAP_DAC_READ_SEARCH`), usamos **`fanotify` (`FAN_MARK_FILESYSTEM`)**: vigila todo un disco entero con **O(1)** memoria en el kernel (sin crear millones de *watches*).
   - Sin privilegios, hacemos fallback automático a **`inotify`**, leyendo `/proc/sys/fs/inotify/max_user_watches` para avisar proactivamente si el sistema tiene un límite bajo (común en distros Linux con proyectos grandes de Node/Rust).

---

## 4. Ingeniería de Memoria y Motor de Búsqueda (Por qué vuela en Rust)

*(Nota rápida para ti sobre Rust: En lenguajes como Python, JS o C#, cada objeto suele vivir disperso en memoria con punteros y un Garbage Collector que pausa el programa. En Rust controlamos exactamente cómo se acomodan los bytes en la RAM para que el procesador los devore desde su caché L1/L2 sin pausas.)*

### 4.1 Diseño SoA (*Structure of Arrays*) + String Pool
En lugar de un ingenuo `Vec<FileInfo>` donde cada elemento tiene su propio `String` de ruta completa (lo cual gastaría **~500 MB** para 1M de archivos), usamos:

1. **String Pool único contiguo (`Vec<u8>`):** Todos los nombres base (`"factura_2026.pdf"`, `"main.rs"`) pegados uno tras otro en un bloque plano de bytes UTF-8. Para 1M de archivos con longitud promedio de 22 bytes, esto son apenas **~22 MB**.
2. **Hot Arrays (Datos que se escanean en cada tecla, ~14–16 bytes/archivo):**
   - `name_offset: u32` + `name_len: u16` (dónde está el nombre en el pool)
   - `parent_id: u32` (índice de la carpeta padre dentro del mismo array)
   - `ext_id: u16` (internado de extensiones: `"pdf"` = 1, `"rs"` = 2, etc.)
   - `flags: u16` (es carpeta, oculto, sistema, ID de volumen)
3. **Cold Arrays (Datos que solo se tocan al ordenar/filtrar/mostrar):**
   - `sizes: Vec<u64>`, `mtime_ns: Vec<i64>`, `ctime_ns: Vec<i64>`.
4. **Reconstrucción *Lazy* de Rutas:**
   Las rutas completas (`C:\Proyectos\FastFinder\src\main.rs`) **NO se guardan en RAM**. Solo cuando la interfaz va a dibujar las ~50 filas visibles en pantalla, caminamos `parent_id -> parent_id -> raíz` para armar esas 50 rutas en microsegundos.

**Presupuesto de RAM para 1,000,000 de archivos:** ~**55–70 MB totales** (frente a >500 MB de enfoques tradicionales).

### 4.2 Persistencia Instantánea (Arranque en < 50 ms)
Al cerrar o cada cierto intervalo tranquilo, volcamos el índice a disco en un **formato binario alineado** (`ffidx`) con checksum `BLAKE3` y el cursor del journal (`USN` / `FSEventId`). Al abrir FastFinder, usamos **`memmap2`** (*memory-mapped file*): el sistema operativo mapea el archivo directo a memoria virtual sin siquiera parsear JSON ni copiar millones de objetos. **Resultado: listo para buscar en milisegundos.**

### 4.3 Pipeline de Búsqueda y Cancelación Atómica

```mermaid
sequenceDiagram
    participant U as Usuario (Teclado)
    participant UI as UI (Tauri/React)
    participant S as Motor ff-search
    participant I as Índice SoA (ArcSwap)

    U->>UI: Teclea "fast" (gen = 41)
    UI->>S: search("fast", gen=41, offset=0, limit=60)
    S->>I: Toma snapshot inmutable (sin locks)
    U->>UI: Teclea "fastf" (gen = 42)
    UI->>S: search("fastf", gen=42, offset=0, limit=60)
    Note over S: Worker gen=41 detecta atomic_gen != 41 y aborta en <50us
    S->>S: Pre-filtro (flags/ext/trigramas) + Rayon SIMD + Ranking Frecency
    S-->>UI: Devuelve solo 60 filas visibles + total_hits (gen = 42)
    UI->>U: Pinta lista fluida a 120 FPS
```

1. **Parser DSL Intuitivo (`ff-query`):**
   Soporta lenguaje natural y sintaxis pro tipo Everything:
   - `ext:pdf;docx` o `*.rs` (extensiones)
   - `size:>100mb` / `size:1mb..50mb`
   - `dm:today` / `dm:last7d` / `dm:2026` (fecha modificación)
   - `type:code` / `type:image` / `type:video` / `type:audio` / `type:archive`
   - `folder:` / `file:` / `path:proyectos`
   - Exclusiones `!node_modules`, OR `logo | icon`, regex `/^v[0-9]+\./`, y búsqueda de texto interno acotada `content:"fn main"`.
2. **Aceleración Multi-Capa:**
   - **Capa 1 (Costo casi cero):** Descartar por `flags`, `ext_id`, `size`, `mtime`.
   - **Capa 2 (Opcional / Substrings >= 3 chars):** Índice invertido ligero de trigramas con **Roaring Bitmaps** (`roaring` crate) para reducir 2 millones de candidatos a unos pocos miles al instante.
   - **Capa 3 (SIMD + Multi-núcleo):** `memchr::memmem` (instrucciones SIMD AVX2/NEON) para subcadenas exactas y `nucleo-matcher` (el motor fuzzy ultrarrápido de Helix editor) paralelizado con `rayon`.
3. **Ranking Inteligente (Lo que realmente buscas siempre arriba):**
   No solo ordenamos alfabéticamente. Calculamos un puntaje veloz combinando:
   - Coincidencia exacta de nombre > prefijo > límite de palabra > *fuzzy*.
   - **Frecency (Frecuencia + Recencia):** Un archivo que abres seguido sube automáticamente al Top 1.
   - **Degradación de ruido:** Carpetas como `node_modules`, `.git`, `target`, `__pycache__` o cachés del sistema bajan prioridad automáticamente salvo que las busques explícitamente.

---

## 5. Experiencia Visual, Intuitiva y Super Útil (UI/UX)

### 5.1 Decisión de Frontend: ¿Tauri v2 o UI 100% Nativa en Rust?
Ambos usan nuestro motor 100% en Rust debajo; la diferencia es solo la capa visual:

| Criterio | Opción A: **Tauri v2 + React 19 + Tailwind v4 + TanStack Virtual** *(Recomendada)* | Opción B: **100% Rust Nativo (`GPUI` o `Slint`)** |
| :--- | :--- | :--- |
| **Estética y Fluidez** | Nivel **Raycast / Linear** con animaciones finas, iconos SVG nítidos, temas y transparencias nativas (Mica/Vibrancy). | Muy rápido en GPU, pero ecosistema de componentes UI todavía joven o rígido. |
| **Quick Preview Rico** | Trivial mostrar PDF, video/audio, código con resaltado, Markdown, JSON/CSV, SVG e imágenes con zoom. | Requiere construir o portar visores PDF, texto rico y media players desde cero en Rust. |
| **Consumo y Tamaño** | Instalador ~10–15 MB (usa WebView2 ya instalado en Windows / WebKit en Mac/Linux); ~70–110 MB RAM extra en modo ventana (0 MB si está oculto en tray). | Binario ~8–12 MB; ~30–50 MB RAM total. |
| **Velocidad de Desarrollo** | Muy alta, sin sacrificar ni 1 ms de velocidad del buscador (Rust hace el 100% del trabajo pesado). | Lenta para pulir detalles UX complejos. |

**Recomendación de Arquitecto:** **Opción A (Tauri v2)** para lograr una app verdaderamente *bonita, intuitiva y rica en previews*, manteniendo el 100% de la indexación y búsqueda en Rust. Como el motor es independiente, siempre existe la puerta abierta a clientes alternativos.

### 5.2 Diseño Dual-Mode + Súper Utilidades
1. **Modo Quick Launcher (`Alt+Space` global):**
   - Ventana flotante minimalista con efecto cristal (Mica en Win11, Vibrancy en macOS).
   - Escribes `"presupuesto 2026"` → primer resultado preseleccionado → `Enter` abre el archivo, `Ctrl+Enter` abre su carpeta, `Tab` expande al **Power Explorer** conservando tu búsqueda.
2. **Modo Power Explorer (Ventana completa):**
   - **Barra superior unificada + Filter Pills visuales:** Botones clicables (`Carpetas`, `Imágenes`, `Código`, `Documentos`, `>100 MB`, `Hoy`) que insertan o quitan filtros de texto en tiempo real de forma didáctica (aprendes la sintaxis sin memorizar nada).
   - **Lista Virtualizada a 120 FPS:** Solo renderiza las ~30–50 filas en pantalla (`@tanstack/react-virtual`), con coincidencias resaltadas y ruta estilizada en breadcrumb sutil.
   - **Panel Quick Preview (`Espacio` o `Alt+P`):**
     - Imágenes (PNG/JPG/WebP/SVG), PDF, Audio/Video, Código fuente (resaltado de sintaxis), Markdown renderizado, vista en tabla para CSV/TSV, árbol de contenido de `.zip`/`.tar` **sin descomprimir**, y resumen instantáneo de carpetas (tamaño, conteo de archivos).
3. **Herramientas Bonus "Gratis" gracias al Índice en RAM:**
   - **Analizador Visual de Espacio (Tipo WizTree/TreeSize):** Calcula cuánto pesa cada carpeta en milisegundos usando nuestro árbol SoA ya residente en memoria.
   - **Cazador de Duplicados:** Agrupa primero por `size` (0 lecturas de disco) → hash parcial `BLAKE3` de los primeros 4 KB → hash completo solo de candidatos reales. Encuentra GBs desperdiciados en segundos.
   - **Búsqueda de Contenido Acotada (`content:"..."`):** Primero filtra archivos por extensión/ruta/tamaño en el índice en <2 ms, y solo sobre esos candidatos ejecuta lectura paralela tipo `ripgrep` (sin escanear todo el disco a ciegas).
   - **Búsquedas Inteligentes Guardadas & Acciones Rápidas:** `F2` renombrar, `Ctrl+C` copiar ruta, `Del` mover a papelera segura, abrir terminal aquí, calcular hash SHA-256/BLAKE3.

---

## 6. Estructura del Monorepo Cargo

```text
FastFinder/
├── Cargo.toml                  # Workspace Rust unificado (resolver = "2")
├── AGENTS.md                   # Reglas raíz y protocolo de ahorro de tokens
├── .agents/skills/             # 5 skills especializadas (Rust, OS, UI, Memoria, CI)
├── docs/
│   ├── PLAN_SUPREMO.md         # Este plano maestro
│   ├── MEMORY.md               # Memoria viva compacta (<150 líneas)
│   └── BITACORA.md             # Registro cronológico append-only
├── crates/
│   ├── ff-core/                # Tipos base, errores (thiserror), FileId, VolumeId, Config
│   ├── ff-index/               # Arena SoA, StringPool UTF-8, ExtInterner, Snapshot mmap + BLAKE3
│   ├── ff-query/               # Lexer/Parser del DSL (ext:, size:, dm:, !, |, regex, content:)
│   ├── ff-search/              # Trigramas Roaring, SIMD memchr, nucleo-matcher, Rayon, Frecency
│   ├── ff-platform/            # Traits VolumeScanner/Watcher + #[cfg] Windows/macOS/Linux + Mocks
│   ├── ff-service/             # Daemon/Servicio privilegiado (Named Pipe / Unix Socket)
│   ├── ff-preview/             # Extractores de preview (texto, ZIP, metadata media, hashes, dupes)
│   └── ff-cli/                 # CLI ligera para benchmarks reales, tests MFT y debugging
└── apps/
    └── ff-desktop/             # App Tauri v2 + React 19 + TypeScript + Tailwind v4
```

---

## 7. Hoja de Ruta por Fases y Metas Medibles

| Fase | Nombre | Entregables Clave | Criterio de Éxito (Verificable) |
| :--- | :--- | :--- | :--- |
| **Fase 0** | **Fundación & Plan** | `AGENTS.md`, 5 Skills, `MEMORY.md`, `BITACORA.md`, `PLAN_SUPREMO.md` | **Completada hoy.** Workspace listo para ahorrar tokens. |
| **Fase 1** | **Núcleo Rust + Scanner NTFS** | Workspace Cargo, `ff-core`, `ff-index` (SoA), `ff-query`, `ff-search`, escáner MFT Windows + `ff-cli` | Indexar tu disco `C:` (`~1.85 TB`) y buscar con `ff-cli` en `< 10 ms` con `< 80 MB` RAM por 1M archivos. |
| **Fase 2** | **Tiempo Real & Snapshot `mmap`** | `USN Journal` delta en vivo, `ff-service` Named Pipe + modo portable, snapshot `mmap` + `BLAKE3` | Crear/renombrar/borrar un archivo aparece en `< 50 ms`; arranque en frío desde snapshot `< 50 ms`. |
| **Fase 3** | **Interfaz Visual Suprema** | `apps/ff-desktop` (Tauri v2), Launcher `Alt+Space`, Power Explorer, TanStack Virtual, Filter Pills, Mica/Vibrancy | Scroll fluido 60–120 FPS con 1M+ resultados; apertura instantánea sin UAC; acciones de teclado completas. |
| **Fase 4** | **Quick Preview & Frecency** | `ff-preview` (código, imágenes, PDF, Markdown, ZIP, carpetas), Ranking Frecency, `content:"..."` | Preview instantáneo sin trabar la UI; los archivos que más usas suben al Top 3 automáticamente. |
| **Fase 5** | **Nativos macOS y Linux + CI** | `getattrlistbulk` + `FSEvents`, `getdents64`/`statx` + `fanotify`/`inotify`, `MockVolumeBackend`, GitHub Actions 3-OS | Compilación y tests verdes en matriz `windows-latest`, `macos-latest`, `ubuntu-latest`. |
| **Fase 6** | **Superpoderes & Lanzamiento** | Analizador visual de espacio, Buscador de duplicados `BLAKE3`, instaladores `.msi`/`.dmg`/`.AppImage`/`.deb` | Detección de duplicados en segundos; instaladores firmables y listos para distribución. |

---

## 8. Presupuestos de Rendimiento y Gestión de Riesgos

### Presupuestos No Negociables (KPIs)
- **Latencia de búsqueda (P95 en 1M archivos):** `< 10 ms` (subcadena) / `< 20 ms` (fuzzy).
- **Uso de RAM del índice (1M archivos):** `<= 75 MB`.
- **Arranque en frío desde snapshot `mmap`:** `< 50 ms`.
- **Latencia de eventos FS en vivo (USN / FSEvents / fanotify):** `< 100 ms`.
- **Cero bloqueos en el hilo de UI:** cualquier consulta vieja se cancela atómicamente al teclear.

### Riesgos Técnicos y Mitigación
1. **Rutas UTF-16 de Windows vs UTF-8 de Rust/macOS/Linux:** Convertimos nombres de NTFS a UTF-8 al ingresarlos al String Pool usando rutas SIMD rápidas cuando es ASCII puro (95%+ de los nombres), evitando asignaciones innecesarias.
2. **Permisos UAC / TCC / `fanotify`:** Diseño dual (servicio privilegiado ligero + fallback portable sin privilegios) para que la app **siempre** funcione, explicando con claridad al usuario si desea activar el servicio turbo.
3. **Symlinks, Hardlinks y Firmlinks:** Seguimiento controlado por `(dev, ino)` en Unix y detección de *reparse points* en Windows para no duplicar resultados ni entrar en bucles.
4. **No sabes Rust todavía:** En cada fase explicaré la estructura de los crates, el porqué de las decisiones de memoria y compilaremos paso a paso verificando todo con `cargo test` y benchmarks reales en tu máquina.

---

## 9. Tres Decisiones Rápidas para Arrancar la Fase 1

Antes de escribir la primera línea de código Rust, confírmame estas 3 preferencias:
1. **Interfaz Gráfica:** ¿Confirmamos **Tauri v2 + React + Tailwind** (máxima belleza visual, Mica/Vibrancy, Quick Previews multimedia ricos, motor 100% Rust debajo) o prefieres explorar **100% Rust nativo** (`GPUI` / `Slint`)?
2. **Nombre y Branding:** ¿Nos quedamos con **FastFinder** o tienes otro nombre en mente?
3. **Orden de Construcción:** ¿Arrancamos como marca el plan: **Windows primero (MFT + USN Journal en tu equipo real)** y luego macOS/Linux en la Fase 5 (validando la arquitectura multiplataforma desde el día 1 con traits y CI)?
