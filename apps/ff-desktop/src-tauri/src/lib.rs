//! Tauri v2 desktop entry library wiring global hotkey (`Alt+Space`),
//! system tray, native vibrancy, and FastFinder Rust IPC commands.

pub mod commands;
pub mod state;

use state::{bootstrap_index, AppState};
use std::sync::Arc;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, LogicalSize, Manager, Size, WindowEvent};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

fn toggle_launcher(app: &AppHandle) {
    let Some(win) = app.get_webview_window("main") else {
        return;
    };
    let visible = win.is_visible().unwrap_or(false);
    let minimized = win.is_minimized().unwrap_or(false);
    if visible && !minimized {
        let _ = win.hide();
    } else {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
}

fn show_explorer(app: &AppHandle) {
    let Some(win) = app.get_webview_window("main") else {
        return;
    };
    let _ = win.unminimize();
    let _ = win.set_size(Size::Logical(LogicalSize::new(1180.0, 740.0)));
    let _ = win.center();
    let _ = win.show();
    let _ = win.set_focus();
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app_state = Arc::new(AppState::new());
    let alt_space = Shortcut::new(Some(Modifiers::ALT), Code::Space);

    let result = tauri::Builder::default()
        .manage(Arc::clone(&app_state))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(move |app, shortcut, event| {
                    if shortcut == &alt_space && event.state() == ShortcutState::Pressed {
                        toggle_launcher(app);
                    }
                })
                .build(),
        )
        .setup(move |app| {
            // Register Alt+Space globally; ignore cleanly if another launcher holds it.
            let _ = app.global_shortcut().register(alt_space);

            // Apply native Windows 11 Mica / Acrylic or macOS Vibrancy.
            #[cfg(any(target_os = "windows", target_os = "macos"))]
            if let Some(win) = app.get_webview_window("main") {
                #[cfg(target_os = "windows")]
                {
                    if window_vibrancy::apply_mica(&win, Some(true)).is_err() {
                        let _ = window_vibrancy::apply_acrylic(&win, Some((14, 17, 26, 200)));
                    }
                }
                #[cfg(target_os = "macos")]
                {
                    let _ = window_vibrancy::apply_vibrancy(
                        &win,
                        window_vibrancy::NSVisualEffectMaterial::HudWindow,
                        None,
                        None,
                    );
                }
            }

            // Build system tray icon + menu.
            let show_item = MenuItem::with_id(
                app,
                "show",
                "Mostrar Launcher (Alt+Space)",
                true,
                None::<&str>,
            )?;
            let explorer_item =
                MenuItem::with_id(app, "explorer", "Abrir Power Explorer", true, None::<&str>)?;
            let quit_item =
                MenuItem::with_id(app, "quit", "Salir de FastFinder", true, None::<&str>)?;
            let tray_menu = Menu::with_items(app, &[&show_item, &explorer_item, &quit_item])?;

            let mut tray_builder = TrayIconBuilder::new()
                .menu(&tray_menu)
                .tooltip("FastFinder — Alt+Space")
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => toggle_launcher(app),
                    "explorer" => show_explorer(app),
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        toggle_launcher(tray.app_handle());
                    }
                });

            if let Some(icon) = app.default_window_icon().cloned() {
                tray_builder = tray_builder.icon(icon);
            }
            let _ = tray_builder.build(app);

            // Start non-blocking index bootstrap.
            bootstrap_index(app.handle().clone(), Arc::clone(&app_state));
            Ok(())
        })
        .on_window_event(|window, event| {
            // Keep index alive in tray when clicking close (`X`).
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::search_files,
            commands::get_index_status,
            commands::rescan_path,
            commands::list_system_volumes,
            commands::open_item,
            commands::reveal_item,
            commands::preview_file,
            commands::analyze_storage,
            commands::find_duplicates,
            commands::open_terminal_at,
            commands::set_ui_mode,
            commands::hide_main_window,
            commands::minimize_main_window,
            commands::toggle_maximize_main_window,
        ])
        .run(tauri::generate_context!());

    if let Err(err) = result {
        eprintln!("Error al iniciar FastFinder Desktop: {err}");
        std::process::exit(1);
    }
}
