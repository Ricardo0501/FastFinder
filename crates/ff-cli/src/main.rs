//! Diagnostic and benchmark CLI for FastFinder Phase 1 & Phase 2 engine.

use clap::{Parser, Subcommand};
#[cfg(target_os = "windows")]
use ff_core::{FfError, FsEvent};
use ff_index::{FileIndex, IndexBuilder, LiveIndex};
use ff_platform::mock::MockVolumeScanner;
use ff_platform::walker::ParallelWalkerScanner;
#[cfg(target_os = "windows")]
use ff_platform::VolumeWatcher;
use ff_platform::{list_volumes, VolumeScanner};
use ff_query::parse_query;
use ff_search::{SearchEngine, SearchOptions, SortMode};
use ff_service::{ServiceClient, DEFAULT_ENDPOINT};
use std::path::PathBuf;
use std::sync::atomic::AtomicU64;
#[cfg(target_os = "windows")]
use std::sync::mpsc;
#[cfg(target_os = "windows")]
use std::time::Duration;
use std::time::Instant;

#[derive(Parser)]
#[command(
    name = "ff-cli",
    about = "FastFinder Engine CLI (MFT scanner, SoA index, mmap snapshots, and benchmarks)"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Lists mounted volumes and NTFS MFT turbo eligibility.
    Drives,

    /// Scans a drive (NTFS MFT) or directory path and optionally executes a search.
    Scan {
        /// Drive letter on Windows (e.g. C) for direct NTFS $MFT enumeration.
        #[arg(long)]
        drive: Option<char>,

        /// Directory path to scan with the unprivileged parallel walker.
        #[arg(long)]
        path: Option<PathBuf>,

        /// Optional query string to run right after indexing.
        #[arg(long)]
        query: Option<String>,

        /// Maximum number of hits to display.
        #[arg(long, default_value_t = 15)]
        limit: usize,

        /// Disable automatic fallback if MFT access is denied.
        #[arg(long)]
        no_fallback: bool,
    },

    /// Benchmarks memory usage and query latency on a synthetic N-entry index.
    BenchSynthetic {
        /// Number of synthetic files/folders to generate and index.
        #[arg(long, default_value_t = 1_000_000)]
        count: usize,
    },

    /// Saves a synthetic N-entry `.ffidx` snapshot and benchmarks mmap cold-start + BLAKE3.
    SnapshotBench {
        /// Number of synthetic entries to include in the snapshot.
        #[arg(long, default_value_t = 1_000_000)]
        count: usize,

        /// Skip BLAKE3 checksum verification on mmap load (shows raw OS map latency).
        #[arg(long)]
        skip_verify: bool,
    },

    /// Watches a directory in real time and applies live updates to `LiveIndex`.
    Watch {
        /// Directory path to watch.
        #[arg(long)]
        path: PathBuf,

        /// Duration in seconds to listen for changes.
        #[arg(long, default_value_t = 5)]
        seconds: u64,
    },

    /// Queries the status of a running `ff-service` background daemon.
    ServiceStatus {
        /// IPC endpoint (Named Pipe or Unix socket).
        #[arg(long, default_value = DEFAULT_ENDPOINT)]
        endpoint: String,
    },
}

fn main() {
    if let Err(err) = run() {
        eprintln!("Error: {err}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Drives => cmd_drives(),
        Commands::Scan {
            drive,
            path,
            query,
            limit,
            no_fallback,
        } => cmd_scan(drive, path, query, limit, no_fallback),
        Commands::BenchSynthetic { count } => cmd_bench_synthetic(count),
        Commands::SnapshotBench { count, skip_verify } => cmd_snapshot_bench(count, skip_verify),
        Commands::Watch { path, seconds } => cmd_watch(path, seconds),
        Commands::ServiceStatus { endpoint } => cmd_service_status(&endpoint),
    }
}

fn cmd_drives() -> Result<(), Box<dyn std::error::Error>> {
    let volumes = list_volumes()?;
    println!("Volumenes detectados ({}):", volumes.len());
    for v in volumes {
        let mode = if v.is_ntfs {
            "NTFS (MFT turbo disponible con servicio/admin)"
        } else {
            "ParallelWalker fallback"
        };
        let label = if v.label.is_empty() {
            "Sin etiqueta"
        } else {
            &v.label
        };
        println!("  {} [{}] ({}) -> {}", v.root_path, v.fs_type, label, mode);
    }
    Ok(())
}

fn cmd_scan(
    drive: Option<char>,
    path: Option<PathBuf>,
    query: Option<String>,
    limit: usize,
    no_fallback: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut builder = IndexBuilder::new();
    let total_start = Instant::now();

    let scan_stats = match (drive, path.clone()) {
        (Some(letter), opt_path) => {
            #[cfg(target_os = "windows")]
            {
                let mft = ff_platform::windows::ntfs_mft::NtfsMftScanner::new(letter);
                match mft.scan(&mut builder) {
                    Ok(stats) => stats,
                    Err(FfError::AccessDenied { target }) => {
                        eprintln!(
                            "Acceso denegado a '{target}' (requiere privilegios para leer $MFT directo; \
                             usa `ff-service` como servicio Windows o una terminal Administrador)."
                        );
                        if no_fallback {
                            return Err(Box::new(FfError::AccessDenied { target }));
                        }
                        if let Some(p) = opt_path {
                            println!("Usando fallback ParallelWalker en '{}'...", p.display());
                            ParallelWalkerScanner::new(p).scan(&mut builder)?
                        } else {
                            return Err(Box::new(FfError::AccessDenied { target }));
                        }
                    }
                    Err(e) => return Err(Box::new(e)),
                }
            }
            #[cfg(not(target_os = "windows"))]
            {
                let _ = (letter, no_fallback);
                let target = opt_path.unwrap_or_else(|| PathBuf::from("/"));
                ParallelWalkerScanner::new(target).scan(&mut builder)?
            }
        }
        (None, Some(p)) => ParallelWalkerScanner::new(p).scan(&mut builder)?,
        (None, None) => {
            let cwd = std::env::current_dir()?;
            ParallelWalkerScanner::new(cwd).scan(&mut builder)?
        }
    };

    let finish_start = Instant::now();
    let index = builder.finish();
    let finish_ms = finish_start.elapsed().as_millis();
    let total_ms = total_start.elapsed().as_millis();

    print_index_summary(
        scan_stats.backend,
        &index,
        scan_stats.elapsed_ms,
        finish_ms,
        total_ms,
        scan_stats.usn_journal_id,
        scan_stats.next_usn,
    );

    if let Some(q_str) = query {
        let q = parse_query(&q_str);
        if !q.warnings.is_empty() {
            println!("Advertencias de consulta: {:?}", q.warnings);
        }
        let gen = AtomicU64::new(1);
        let resp = SearchEngine::search(
            &index,
            &q,
            &SearchOptions {
                offset: 0,
                limit,
                sort: SortMode::Relevance,
            },
            &gen,
            1,
        );
        println!(
            "\nConsulta: \"{}\" -> {} coincidencias en {:.3} ms ({} us)",
            q_str,
            resp.total_hits,
            resp.elapsed_us as f64 / 1000.0,
            resp.elapsed_us
        );
        for (i, hit) in resp.hits.iter().enumerate() {
            let kind = if hit.is_dir { "DIR " } else { "FILE" };
            println!(
                "  {:>2}. [{}] {:>10} B | score={:<4} | {}",
                i + 1,
                kind,
                hit.size,
                hit.score,
                hit.path
            );
        }
    }

    Ok(())
}

fn cmd_bench_synthetic(count: usize) -> Result<(), Box<dyn std::error::Error>> {
    println!("Generando e indexando {count} entradas sintéticas en SoA...");
    let total_start = Instant::now();
    let mut builder = IndexBuilder::with_capacity(count + 256);
    let scanner = MockVolumeScanner::new(count);
    let scan_stats = scanner.scan(&mut builder)?;
    let finish_start = Instant::now();
    let index = builder.finish();
    let finish_ms = finish_start.elapsed().as_millis();
    let total_ms = total_start.elapsed().as_millis();

    print_index_summary(
        scan_stats.backend,
        &index,
        scan_stats.elapsed_ms,
        finish_ms,
        total_ms,
        None,
        None,
    );

    run_query_suite(&index);
    Ok(())
}

fn cmd_snapshot_bench(count: usize, skip_verify: bool) -> Result<(), Box<dyn std::error::Error>> {
    println!("=== Benchmark Snapshot Zero-Copy mmap + BLAKE3 ({count} entradas) ===");
    let mut builder = IndexBuilder::with_capacity(count + 256);
    MockVolumeScanner::new(count).scan(&mut builder)?;
    let index = builder.finish();

    let snap_path = std::env::temp_dir().join("fastfinder_bench.ffidx");
    let save_start = Instant::now();
    index.save_snapshot(&snap_path)?;
    let save_ms = save_start.elapsed().as_secs_f64() * 1000.0;
    let file_mb = std::fs::metadata(&snap_path)?.len() as f64 / (1024.0 * 1024.0);
    drop(index);

    let load_verified_start = Instant::now();
    let mapped_verified = FileIndex::load_mmap(&snap_path, !skip_verify)?;
    let load_verified_ms = load_verified_start.elapsed().as_secs_f64() * 1000.0;

    println!(
        "  Archivo .ffidx   : {:.2} MB ({})",
        file_mb,
        snap_path.display()
    );
    println!("  Guardado         : {:.2} ms", save_ms);
    println!(
        "  Arranque mmap ({}): {:.2} ms ({} entradas listas)",
        if skip_verify {
            "sin BLAKE3"
        } else {
            "con BLAKE3 paralelo"
        },
        load_verified_ms,
        mapped_verified.len()
    );

    if !skip_verify {
        let raw_start = Instant::now();
        let mapped_raw = FileIndex::load_mmap(&snap_path, false)?;
        let raw_ms = raw_start.elapsed().as_secs_f64() * 1000.0;
        println!("  Arranque mmap (sin verificar): {:.2} ms", raw_ms);
        drop(mapped_raw);
    }

    run_query_suite(&mapped_verified);
    drop(mapped_verified);
    let _ = std::fs::remove_file(&snap_path);
    Ok(())
}

fn cmd_watch(path: PathBuf, seconds: u64) -> Result<(), Box<dyn std::error::Error>> {
    let mut builder = IndexBuilder::new();
    let stats = ParallelWalkerScanner::new(&path).scan(&mut builder)?;
    let live = LiveIndex::new(builder.finish());
    println!(
        "Índice inicial: {} entradas en {} ms. Escuchando '{}' por {}s...",
        stats.entries_scanned,
        stats.elapsed_ms,
        path.display(),
        seconds
    );

    #[cfg(target_os = "windows")]
    {
        let watcher = ff_platform::windows::dir_watcher::WindowsDirWatcher::new(&path, 0);
        let (tx, rx) = mpsc::channel::<Vec<FsEvent>>();
        let mut handle = watcher.start(tx)?;
        let deadline = Instant::now() + Duration::from_secs(seconds);

        while Instant::now() < deadline {
            match rx.recv_timeout(Duration::from_millis(150)) {
                Ok(batch) => {
                    let applied = live.apply_events(&batch);
                    println!(
                        "  +{applied} eventos aplicados (total deltas={})",
                        live.snapshot().delta_count
                    );
                    for ev in batch {
                        println!("    {ev:?}");
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => break,
            }
        }
        handle.stop();
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (live, seconds);
        Err("watch CLI currently requires WindowsDirWatcher; native macOS/Linux watchers arrive in Phase 5".into())
    }
}

fn cmd_service_status(endpoint: &str) -> Result<(), Box<dyn std::error::Error>> {
    let mut client = ServiceClient::connect(endpoint)?;
    let status = client.status()?;
    println!("=== Estado de ff-service ({endpoint}) ===");
    println!("  Backend       : {}", status.backend);
    println!(
        "  Entradas base : {} (mmap={})",
        status.total_entries, status.is_mmap
    );
    println!(
        "  Overlay/Bajas : +{} overlay / {} tombstones (deltas={})",
        status.overlay_entries, status.tombstones, status.delta_count
    );
    println!(
        "  Memoria       : {:.2} MB",
        status.memory_bytes as f64 / (1024.0 * 1024.0)
    );
    Ok(())
}

fn run_query_suite(index: &FileIndex) {
    let queries = [
        "main.rs",
        "ext:pdf invoice",
        "size:>50mb",
        "type:image !path:node_modules",
        "folder: projects",
        "~ffdr",
    ];
    let gen = AtomicU64::new(1);
    let opts = SearchOptions {
        offset: 0,
        limit: 50,
        sort: SortMode::Relevance,
    };

    println!("\nBenchmark de consultas (5 iteraciones por consulta, top 50):");
    for q_str in queries {
        let q = parse_query(q_str);
        let mut times_us = Vec::with_capacity(5);
        let mut total_hits = 0usize;
        for _ in 0..5 {
            let resp = SearchEngine::search(index, &q, &opts, &gen, 1);
            times_us.push(resp.elapsed_us);
            total_hits = resp.total_hits;
        }
        times_us.sort_unstable();
        let min_ms = times_us[0] as f64 / 1000.0;
        let med_ms = times_us[2] as f64 / 1000.0;
        let max_ms = times_us[4] as f64 / 1000.0;
        println!(
            "  {:<30} | hits={:<7} | min={:>6.2} ms | med={:>6.2} ms | p95/max={:>6.2} ms",
            format!("\"{q_str}\""),
            total_hits,
            min_ms,
            med_ms,
            max_ms
        );
    }
}

fn print_index_summary(
    backend: &str,
    index: &FileIndex,
    scan_ms: u64,
    resolve_ms: u128,
    total_ms: u128,
    usn_id: Option<u64>,
    next_usn: Option<i64>,
) {
    let stats = index.stats();
    let mem_mb = stats.memory_bytes as f64 / (1024.0 * 1024.0);
    println!("=== Resumen de Indexado ({backend}) ===");
    println!(
        "  Entradas totales : {} ({} carpetas, {} archivos)",
        stats.total_entries, stats.directories, stats.files
    );
    println!("  Extensiones únicas: {}", stats.unique_extensions);
    println!(
        "  Memoria SoA RAM  : {:.2} MB ({:.1} bytes/entrada)",
        mem_mb, stats.bytes_per_entry
    );
    println!(
        "  Tiempos          : scan={} ms | tree_resolve={} ms | total={} ms",
        scan_ms, resolve_ms, total_ms
    );
    if let (Some(jid), Some(nusn)) = (usn_id, next_usn) {
        println!("  USN Journal      : ID={jid:#x}, NextUSN={nusn}");
    }
}
