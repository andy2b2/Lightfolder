//! The Lightfolder app: the window, and the bridge between it and the core.
//! The index and the scanner live in the `lightfolder-core` crate (`core/`).

mod commands;

use std::sync::Arc;

use lightfolder_core::library::Library;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_window_state::StateFlags;

/// Sent to the window whenever the library has changed, so it can ask for
/// the new state.
const LIBRARY_CHANGED: &str = "library-changed";

pub struct AppState {
    /// The library, or why it could not be opened.
    library: Result<Arc<Library>, String>,
}

pub fn run() {
    let app = tauri::Builder::default()
        // Must be registered first. Opening the app a second time lands
        // here, in the copy that is already running.
        .plugin(tauri_plugin_single_instance::init(
            |app, _arguments, _folder| {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.unminimize();
                    let _ = window.show();
                    let _ = window.set_focus();
                }
            },
        ))
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(StateFlags::SIZE | StateFlags::POSITION | StateFlags::MAXIMIZED)
                .build(),
        )
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::get_library,
            commands::add_folder,
            commands::remove_library_folder,
            commands::get_view_items,
            commands::get_item_details,
        ])
        .build(tauri::generate_context!())
        .expect("error while starting Lightfolder");

    // Tauri creates the window when `run` starts, before any setup hook.
    // Opening the library here, earlier still, means the window can never
    // ask for a library that is not there yet, however slowly it starts.
    let library = open_library(app.handle());
    app.manage(AppState { library });

    app.run(|_app, _event| {});
}

fn open_library(app: &AppHandle) -> Result<Arc<Library>, String> {
    let folder = app
        .path()
        .app_local_data_dir()
        .map_err(|error| error.to_string())?;
    std::fs::create_dir_all(&folder)
        .map_err(|error| format!("Could not create {}: {error}", folder.display()))?;

    let app = app.clone();
    Library::open(
        &folder.join("index.db"),
        Arc::new(move || {
            let _ = app.emit(LIBRARY_CHANGED, ());
        }),
    )
    .map_err(|error| error.to_string())
}
