//! Tauri v2 IPC commands exposed to the React frontend.

use crate::state::{trigger_rescan, AppState, IndexStatusDto};
use ff_core::VolumeInfo;
use ff_index::{analyze_storage as compute_storage_report, StorageReport};
use ff_preview::{find_duplicates as compute_duplicates_report, DuplicateReport, PreviewPayload};
use ff_query::parse_query;
use ff_search::{SearchEngine, SearchOptions, SearchResponse, SortMode};
use ff_service::ServiceClient;
use std::path::{Path, PathBuf};
#[cfg(any(target_os = "windows", target_os = "macos"))]
use std::process::Command;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tauri::{AppHandle, LogicalSize, Manager, Size, State};

#[tauri::command]
pub async fn search_files(
    state: State<'_, Arc<AppState>>,
    query: String,
    offset: usize,
    limit: usize,
    sort: SortMode,
    generation: u64,
) -> Result<SearchResponse, String> {
    let state_arc = Arc::clone(&state);
    state_arc.cancel_gen.fetch_max(generation, Ordering::SeqCst);

    tauri::async_runtime::spawn_blocking(move || {
        let opts = SearchOptions {
            offset,
            limit,
            sort,
        };

        if let Some(ref ep) = *state_arc.remote_endpoint.lock() {
            if let Ok(mut client) = ServiceClient::connect(ep) {
                if let Ok(resp) = client.search(&query, opts.clone(), generation) {
                    return Ok(resp);
                }
            }
        }

        let live = state_arc.live.load_full();
        let snap = live.snapshot();
        let parsed = parse_query(&query);
        let current_gen = state_arc.cancel_gen.load(Ordering::Relaxed);
        let frecency_guard = state_arc.frecency.read();
        Ok(SearchEngine::search_live_with_frecency(
            &snap,
            &parsed,
            &opts,
            &state_arc.cancel_gen,
            current_gen.max(generation),
            Some(&frecency_guard),
        ))
    })
    .await
    .map_err(|e| format!("search task failed: {e}"))?
}

#[tauri::command]
pub async fn get_index_status(state: State<'_, Arc<AppState>>) -> Result<IndexStatusDto, String> {
    let state_arc = Arc::clone(&state);
    tauri::async_runtime::spawn_blocking(move || state_arc.status_dto())
        .await
        .map_err(|e| format!("status task failed: {e}"))
}

#[tauri::command]
pub fn rescan_path(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    path: Option<String>,
    drive: Option<String>,
) -> Result<(), String> {
    let path_buf = path.filter(|s| !s.trim().is_empty()).map(PathBuf::from);
    let drive_char = drive.and_then(|d| d.chars().next());
    trigger_rescan(app, Arc::clone(&state), path_buf, drive_char);
    Ok(())
}

#[tauri::command]
pub fn list_system_volumes() -> Result<Vec<VolumeInfo>, String> {
    ff_platform::list_volumes().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn open_item(state: State<'_, Arc<AppState>>, path: String) -> Result<(), String> {
    state.record_file_open(&path);
    open::that(&path).map_err(|e| format!("No se pudo abrir '{path}': {e}"))
}

#[tauri::command]
pub fn reveal_item(state: State<'_, Arc<AppState>>, path: String) -> Result<(), String> {
    state.record_file_open(&path);
    #[cfg(target_os = "windows")]
    {
        Command::new("explorer.exe")
            .arg(format!("/select,{path}"))
            .spawn()
            .map_err(|e| format!("No se pudo abrir Explorador: {e}"))?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .args(["-R", &path])
            .spawn()
            .map_err(|e| format!("No se pudo abrir Finder: {e}"))?;
        Ok(())
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let dir = resolve_target_dir(Path::new(&path));
        open::that(&dir).map_err(|e| format!("No se pudo abrir carpeta: {e}"))
    }
}

#[tauri::command]
pub async fn preview_file(path: String) -> Result<PreviewPayload, String> {
    tauri::async_runtime::spawn_blocking(move || {
        ff_preview::generate_preview(Path::new(&path)).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("preview task failed: {e}"))?
}

#[tauri::command]
pub async fn analyze_storage(state: State<'_, Arc<AppState>>) -> Result<StorageReport, String> {
    let state_arc = Arc::clone(&state);
    tauri::async_runtime::spawn_blocking(move || {
        let live = state_arc.live.load_full();
        let snap = live.snapshot();
        compute_storage_report(&snap.base, 25, 25)
    })
    .await
    .map_err(|e| format!("storage analysis failed: {e}"))
}

#[tauri::command]
pub async fn find_duplicates(
    state: State<'_, Arc<AppState>>,
    min_size_bytes: u64,
    max_groups: usize,
) -> Result<DuplicateReport, String> {
    let state_arc = Arc::clone(&state);
    let my_gen = state_arc.cancel_gen.fetch_add(1, Ordering::SeqCst) + 1;
    tauri::async_runtime::spawn_blocking(move || {
        let live = state_arc.live.load_full();
        let snap = live.snapshot();
        compute_duplicates_report(
            &snap.base,
            min_size_bytes,
            max_groups,
            &state_arc.cancel_gen,
            my_gen,
        )
    })
    .await
    .map_err(|e| format!("duplicate scan failed: {e}"))
}

#[tauri::command]
pub fn open_terminal_at(path: String) -> Result<(), String> {
    let dir = resolve_target_dir(Path::new(&path));
    #[cfg(target_os = "windows")]
    {
        if Command::new("wt.exe").arg("-d").arg(&dir).spawn().is_ok() {
            return Ok(());
        }
        Command::new("powershell.exe")
            .args(["-NoExit", "-WorkingDirectory", &dir.to_string_lossy()])
            .spawn()
            .map_err(|e| format!("No se pudo abrir PowerShell: {e}"))?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .args(["-a", "Terminal", &dir.to_string_lossy()])
            .spawn()
            .map_err(|e| format!("No se pudo abrir Terminal: {e}"))?;
        Ok(())
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        open::that(&dir).map_err(|e| format!("No se pudo abrir directorio: {e}"))
    }
}

#[tauri::command]
pub fn set_ui_mode(app: AppHandle, mode: String) -> Result<(), String> {
    let Some(win) = app.get_webview_window("main") else {
        return Ok(());
    };
    let (w, h) = if mode == "explorer" {
        (1180.0, 740.0)
    } else {
        (780.0, 540.0)
    };
    if win.is_maximized().unwrap_or(false) && mode == "launcher" {
        let _ = win.unmaximize();
    }
    let _ = win.set_size(Size::Logical(LogicalSize::new(w, h)));
    let _ = win.center();
    let _ = win.set_focus();
    Ok(())
}

#[tauri::command]
pub fn hide_main_window(app: AppHandle) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.hide();
    }
    Ok(())
}

#[tauri::command]
pub fn minimize_main_window(app: AppHandle) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.minimize();
    }
    Ok(())
}

#[tauri::command]
pub fn toggle_maximize_main_window(app: AppHandle) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("main") {
        if win.is_maximized().unwrap_or(false) {
            let _ = win.unmaximize();
        } else {
            let _ = win.maximize();
        }
    }
    Ok(())
}

pub fn resolve_target_dir(p: &Path) -> PathBuf {
    if p.is_dir() {
        p.to_path_buf()
    } else {
        p.parent()
            .filter(|par| !par.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| p.to_path_buf())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_parent_dir_for_file_paths() {
        let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let resolved = resolve_target_dir(&file);
        assert!(resolved.is_dir());
        assert_eq!(
            resolved.file_name().and_then(|n| n.to_str()),
            Some("src-tauri")
        );
    }
}
