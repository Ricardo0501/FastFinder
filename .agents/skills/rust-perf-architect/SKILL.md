---
name: rust-perf-architect
description: >-
  Guides Rust systems architecture, memory-compact Structure of Arrays (SoA)
  indexing, zero-allocation search pipelines, Criterion benchmarking, and
  beginner-friendly Rust explanations. Use when designing, implementing, or
  optimizing Rust crates in FastFinder.
---

# Rust Performance Architect Skill

## When to Activate
- Designing or editing crates under `crates/` (`ff-core`, `ff-index`, `ff-query`, `ff-search`, `ff-preview`).
- Profiling RAM usage, search latency, or snapshot serialization.
- Explaining Rust ownership, lifetimes, traits, or compiler errors to the user.

## 1. Memory & Data Layout Checklist (SoA + Arena)
Keep per-file memory overhead minimal (~50–70 MB total for 1M files):
1. **No per-file heap strings:** Store all file/folder basenames in a single contiguous UTF-8 byte buffer (`Vec<u8>` or `mmap` slice), referenced by `(name_offset: u32, name_len: u16)`.
2. **Hot/Cold Splitting:**
   - **Hot search array (`FileMeta` <= 16 bytes or parallel arrays):** `parent_id: u32`, `name_offset: u32`, `name_len: u16`, `ext_id: u16`, `flags: u16` (is_dir, hidden, system, volume_id, etc.), padding/hash bits.
   - **Cold metadata arrays:** `sizes: Vec<u64>`, `mtime_ns: Vec<i64>`, `ctime_ns: Vec<i64>` — touch only when query filters or sorts by size/date, or when rendering visible viewport rows.
3. **Extension Interning:** Map extensions (`"rs"`, `"pdf"`, `"mp4"`) to `u16` IDs via a compact interner so `ext:pdf` compares integers instead of strings.
4. **Lazy Path Reconstruction:** Walk `parent_id` chain (`u32` -> `ROOT_SENTINEL`) only for the ~50 visible rows requested by the UI, caching resolved directory prefixes in a small scratch buffer.

## 2. Zero-Allocation Search Loop Rules
1. **Pre-filter cheaply first:** Bitflags (`is_dir`/`is_file`), `ext_id` equality, size/date bounds, and optional `roaring` trigram bitmaps for substrings >= 3 chars.
2. **SIMD & Fuzzy Matching:**
   - Exact/case-insensitive substring: `memchr::memmem` + ASCII fast-path before Unicode case-folding.
   - Fuzzy matching: `nucleo-matcher` reusing a per-thread `Matcher` scratch buffer inside `rayon::ThreadPool`.
3. **Atomic Cancellation:** Pass `&AtomicU64` (`current_gen`) and `my_gen: u64`. Check `current_gen.load(Ordering::Relaxed) != my_gen` every ~2048 entries inside parallel chunks to abort stale keystrokes in microseconds.
4. **Lock-Free Reads:** Expose index snapshots via `arc_swap::ArcSwap` so background delta updates swap atomically without blocking UI queries.

## 3. Windows Cargo Execution & Verification
Always prepend Cargo bin to `PATH` in PowerShell:
```powershell
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
cargo check --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo bench -p ff-search
```

## 4. Explaining Rust to the User
- Use concrete analogies (e.g., ownership = "un único dueño responsable de liberar memoria sin garbage collector"; SoA = "guardar columnas en paralelo como en una hoja de cálculo para que el CPU lea más rápido en caché L1/L2").
- Whenever reporting a compiler error or benchmark result, explain in 1–2 sentences *why* it happened and *what* changed.
