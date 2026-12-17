//! FastFinder background service binary (`ff-service`).

use clap::{Parser, Subcommand};
#[cfg(target_os = "windows")]
use ff_core::FfError;
use ff_index::{FileIndex, IndexBuilder, LiveIndex};
#[cfg(target_os = "windows")]
use ff_platform::VolumeScanner;
use ff_platform::{create_directory_watcher, scan_directory_native, VolumeWatcher};
use ff_service::{ServiceHost, DEFAULT_ENDPOINT};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Parser)]
#[command(name = "ff-service", about = "FastFinder Background Indexing Service")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Runs the indexing service in the foreground (or hosted by Windows SCM / systemd).
    Run {
        /// IPC endpoint (Named Pipe on Windows, Unix socket on Linux/macOS).
        #[arg(long, default_value = DEFAULT_ENDPOINT)]
        endpoint: String,

        /// Drive letter on Windows (e.g. C) for NTFS MFT + USN Journal mode.
        #[arg(long)]
        drive: Option<char>,

        /// Directory path for unprivileged live watching.
        #[arg(long)]
        path: Option<PathBuf>,

        /// Optional `.ffidx` snapshot file path for <50ms cold start & save-on-shutdown.
        #[arg(long)]
        snapshot: Option<PathBuf>,
    },

    /// Prints platform instructions for registering `ff-service` as a system service.
    InstallHint,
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
        Commands::Run {
            endpoint,
            drive,
            path,
            snapshot,
        } => cmd_run(&endpoint, drive, path, snapshot),
        Commands::InstallHint => {
            println!("=== Registro de ff-service ===");
            println!("Windows (PowerShell Administrador):");
            println!("  sc.exe create FastFinderService binPath= \"C:\\ruta\\ff-service.exe run --drive C\" start= auto");
            println!("  sc.exe start FastFinderService");
            println!("\nModo portable (sin privilegios):");
            println!("  ff-service.exe run --path C:\\Users\\TuUsuario");
            Ok(())
        }
    }
}

fn cmd_run(
    endpoint: &str,
    drive: Option<char>,
    path: Option<PathBuf>,
    snapshot: Option<PathBuf>,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut loaded_from_snap = false;
    let mut usn_info: Option<(u64, i64)> = None;
    let mut backend_label = "ParallelWalker + DirWatcher".to_string();

    let base_index = if let Some(ref snap_path) = snapshot {
        if snap_path.exists() {
            match FileIndex::load_mmap(snap_path, true) {
                Ok(idx) => {
                    loaded_from_snap = true;
                    if let Some(cur) = idx.cursors().first() {
                        if cur.usn_journal_id != 0 {
                            usn_info = Some((cur.usn_journal_id, cur.next_usn));
                        }
                    }
                    idx
                }
                Err(e) => {
                    eprintln!("Snapshot inválido ({e}), reconstruyendo índice...");
                    let built = build_fresh_index(drive, path.clone())?;
                    backend_label = built.backend_label;
                    usn_info = built.usn_info;
                    built.index
                }
            }
        } else {
            let built = build_fresh_index(drive, path.clone())?;
            backend_label = built.backend_label;
            usn_info = built.usn_info;
            built.index
        }
    } else {
        let built = build_fresh_index(drive, path.clone())?;
        backend_label = built.backend_label;
        usn_info = built.usn_info;
        built.index
    };

    if loaded_from_snap {
        backend_label = format!("mmap + {backend_label}");
    }

    let live = Arc::new(LiveIndex::new(base_index));
    let watcher_box: Option<Box<dyn VolumeWatcher>> = build_watcher(drive, path, usn_info);
    let watcher_ref = watcher_box.as_deref();

    println!(
        "ff-service escuchando en '{endpoint}' ({} entradas, backend: {backend_label})",
        live.snapshot().base.len()
    );
    let host = ServiceHost::start(endpoint, live, backend_label, watcher_ref, snapshot)?;
    host.wait();
    Ok(())
}

struct FreshIndexBuild {
    index: FileIndex,
    backend_label: String,
    usn_info: Option<(u64, i64)>,
}

fn build_fresh_index(
    drive: Option<char>,
    path: Option<PathBuf>,
) -> Result<FreshIndexBuild, Box<dyn std::error::Error>> {
    let mut builder = IndexBuilder::new();
    let backend_label: String;
    #[allow(unused_mut)]
    let mut usn_info: Option<(u64, i64)> = None;
    match (drive, path) {
        #[cfg(target_os = "windows")]
        (Some(letter), opt_path) => {
            let mft = ff_platform::windows::ntfs_mft::NtfsMftScanner::new(letter);
            match mft.scan(&mut builder) {
                Ok(stats) => {
                    backend_label = "NTFS MFT + USN Journal".into();
                    if let (Some(jid), Some(nusn)) = (stats.usn_journal_id, stats.next_usn) {
                        usn_info = Some((jid, nusn));
                    }
                }
                Err(FfError::AccessDenied { target }) => {
                    if let Some(p) = opt_path {
                        eprintln!("Sin privilegios MFT para '{target}', usando scanner nativo...");
                        let stats = scan_directory_native(&p, &mut builder)?;
                        backend_label = stats.backend.into();
                    } else {
                        return Err(Box::new(FfError::AccessDenied { target }));
                    }
                }
                Err(e) => return Err(Box::new(e)),
            }
        }
        #[cfg(not(target_os = "windows"))]
        (Some(_), opt_path) => {
            let target = opt_path.unwrap_or_else(|| PathBuf::from("/"));
            let stats = scan_directory_native(&target, &mut builder)?;
            backend_label = stats.backend.into();
        }
        (None, Some(p)) => {
            let stats = scan_directory_native(&p, &mut builder)?;
            backend_label = stats.backend.into();
        }
        (None, None) => {
            let cwd = std::env::current_dir()?;
            let stats = scan_directory_native(&cwd, &mut builder)?;
            backend_label = stats.backend.into();
        }
    }
    Ok(FreshIndexBuild {
        index: builder.finish(),
        backend_label,
        usn_info,
    })
}

fn build_watcher(
    drive: Option<char>,
    path: Option<PathBuf>,
    usn_info: Option<(u64, i64)>,
) -> Option<Box<dyn VolumeWatcher>> {
    #[cfg(target_os = "windows")]
    if let (Some(letter), Some((jid, next_usn))) = (drive, usn_info) {
        return Some(Box::new(
            ff_platform::windows::usn_watcher::NtfsUsnWatcher::new(letter, 0, jid, next_usn),
        ));
    }
    #[cfg(not(target_os = "windows"))]
    let _ = (drive, usn_info);

    if let Some(p) = path {
        return create_directory_watcher(&p, 0);
    }
    if let Ok(cwd) = std::env::current_dir() {
        return create_directory_watcher(&cwd, 0);
    }
    None
}
