//! The Lightfolder app: the window, and the bridge between it and the core.
//! The index and the scanner live in the `lightfolder-core` crate (`core/`).

mod clipboard;
mod commands;
mod reveal;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use lightfolder_core::library::Library;
use lightfolder_core::metadata::{MetadataOptions, MetadataReader};
use lightfolder_core::pace::Pace;
use lightfolder_core::thumbs::{ThumbEvent, Thumbnailer, ThumbnailerOptions};
use tauri::http::{Response, StatusCode, header};
use tauri::{AppHandle, Emitter, Manager, UriSchemeContext, UriSchemeResponder};
use tauri_plugin_window_state::StateFlags;

/// Sent to the window whenever the library has changed, so it can ask for
/// the new state.
const LIBRARY_CHANGED: &str = "library-changed";
/// Sent with the tiles on screen that have something new to show.
const THUMBNAILS_CHANGED: &str = "thumbnails-changed";
/// Sent with how many thumbnails have been made, while they are being made.
const THUMBNAIL_PROGRESS: &str = "thumbnail-progress";
/// Sent with how many files have had their details read, each time more
/// have been. Items may sort differently by date afterwards.
const DETAILS_PROGRESS: &str = "details-progress";
/// The window loads each thumbnail from an address that starts with this
/// name, and `serve_thumbnail` answers (v1 plan, section 8).
const THUMBNAIL_SCHEME: &str = "thumb";
/// The film of a moving picture (an animated GIF, WebP or PNG), which
/// plays in its tile, is loaded from an address that starts with this
/// name, and `serve_animation` answers.
const ANIMATION_SCHEME: &str = "anim";
/// A picture fitted to the window, loaded as `view://localhost/<id>/<side>`.
const VIEW_SCHEME: &str = "view";

pub struct AppState {
    /// The library, or why it could not be opened.
    library: Result<Arc<Library>, String>,
    /// The thumbnail maker, or why there is none. Without it the app still
    /// works; tiles stay as placeholders.
    thumbnailer: Result<Arc<Thumbnailer>, String>,
    /// The reader of what is inside each file, or why there is none.
    /// Without it the app still works; items go by their modified times.
    metadata: Result<Arc<MetadataReader>, String>,
    /// Set when Cancel is pressed during Save as. Cleared at the start of
    /// each save.
    save_cancel: Arc<AtomicBool>,
    /// Set when Cancel is pressed during a duplicate search.
    find_cancel: Arc<AtomicBool>,
}

impl AppState {
    /// Ready for one save. Returns the flag Cancel sets.
    pub fn begin_save(&self) -> Arc<AtomicBool> {
        self.save_cancel.store(false, Ordering::Relaxed);
        Arc::clone(&self.save_cancel)
    }

    pub fn cancel_save(&self) {
        self.save_cancel.store(true, Ordering::Relaxed);
    }

    /// Ready for one duplicate search. Returns the flag Cancel sets.
    pub fn begin_find(&self) -> Arc<AtomicBool> {
        self.find_cancel.store(false, Ordering::Relaxed);
        Arc::clone(&self.find_cancel)
    }

    pub fn cancel_find(&self) {
        self.find_cancel.store(true, Ordering::Relaxed);
    }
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
        .register_asynchronous_uri_scheme_protocol(THUMBNAIL_SCHEME, serve_thumbnail)
        .register_asynchronous_uri_scheme_protocol(ANIMATION_SCHEME, serve_animation)
        .register_asynchronous_uri_scheme_protocol(VIEW_SCHEME, serve_view)
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::get_library,
            commands::add_folder,
            commands::set_library_folder_watch,
            commands::list_child_folders,
            commands::set_folder_included,
            commands::rescan_library_folder,
            commands::set_starred,
            commands::set_hidden,
            commands::set_folder_hidden,
            commands::preview_move,
            commands::commit_move,
            commands::undo_move,
            commands::preview_rename,
            commands::commit_rename,
            commands::preview_rename_folder,
            commands::commit_rename_folder,
            commands::preview_delete,
            commands::commit_delete,
            commands::preview_delete_folder,
            commands::commit_delete_folder,
            commands::find_duplicates,
            commands::cancel_find_duplicates,
            commands::remove_duplicate_copies,
            commands::preview_batch_rename,
            commands::commit_batch_rename,
            commands::preview_rotate,
            commands::commit_rotate,
            commands::export_photos,
            commands::live_photos_for_export,
            commands::live_photo_frame,
            commands::remove_library_folder,
            commands::get_view_items,
            commands::get_continuous_items,
            commands::get_filter_facts,
            commands::search_names,
            commands::get_item_details,
            commands::request_thumbnails,
            commands::toast_thumbnail,
            commands::get_animation,
            commands::get_item_properties,
            commands::open_original,
            commands::open_with,
            commands::item_path,
            commands::copy_item,
            commands::open_web_page,
            commands::save_copy,
            commands::save_selected,
            commands::cancel_save,
            commands::show_in_folder,
            commands::show_folder,
            commands::get_settings,
            commands::remember_setting,
            commands::get_background_limits,
        ])
        .build(tauri::generate_context!())
        .expect("error while starting Lightfolder");

    // Tauri creates the window when `run` starts, before any setup hook.
    // Opening the library here, earlier still, means the window can never
    // ask for a library that is not there yet, however slowly it starts.
    let (library, thumbnailer, metadata) = open_library(app.handle());
    app.manage(AppState {
        library,
        thumbnailer,
        metadata,
        save_cancel: Arc::new(AtomicBool::new(false)),
        find_cancel: Arc::new(AtomicBool::new(false)),
    });

    app.run(|_app, _event| {});
}

type Opened<T> = Result<Arc<T>, String>;

fn open_library(app: &AppHandle) -> (Opened<Library>, Opened<Thumbnailer>, Opened<MetadataReader>) {
    // The thumbnail maker and the metadata reader need the library, and the
    // library must tell both when it changes, so they are filled in later.
    let thumbnailer_slot: Arc<OnceLock<Arc<Thumbnailer>>> = Arc::new(OnceLock::new());
    let metadata_slot: Arc<OnceLock<Arc<MetadataReader>>> = Arc::new(OnceLock::new());

    let library = (|| {
        let folder = app
            .path()
            .app_local_data_dir()
            .map_err(|error| error.to_string())?;
        std::fs::create_dir_all(&folder)
            .map_err(|error| format!("Could not create {}: {error}", folder.display()))?;

        let app = app.clone();
        let toast_app = app.clone();
        let thumbnailer = thumbnailer_slot.clone();
        let metadata = metadata_slot.clone();
        let library = Library::open(
            &folder.join("index.db"),
            Arc::new(move || {
                if let Some(thumbnailer) = thumbnailer.get() {
                    thumbnailer.library_changed();
                }
                if let Some(metadata) = metadata.get() {
                    metadata.library_changed();
                }
                let _ = app.emit(LIBRARY_CHANGED, ());
            }),
        )
        .map_err(|error| error.to_string())?;
        library.set_new_photos_listener(Arc::new(move |found| {
            let _ = toast_app.emit("new-photos", found);
        }));
        Ok(library)
    })();

    let thumbnailer = library.clone().and_then(|library| {
        // The cache folder: thumbnails can always be made again.
        let folder = app
            .path()
            .app_cache_dir()
            .map_err(|error| error.to_string())?;
        std::fs::create_dir_all(&folder)
            .map_err(|error| format!("Could not create {}: {error}", folder.display()))?;

        let app = app.clone();
        let pace = library.pace();
        Thumbnailer::open(
            library,
            &folder.join("thumbs.db"),
            Arc::new(move |event| {
                let _ = match event {
                    ThumbEvent::Changed(tiles) => app.emit(THUMBNAILS_CHANGED, tiles),
                    ThumbEvent::Progress(progress) => app.emit(THUMBNAIL_PROGRESS, progress),
                };
            }),
            thumbnailer_options(pace),
        )
        .map_err(|error| error.to_string())
    });
    if let Ok(thumbnailer) = &thumbnailer {
        let _ = thumbnailer_slot.set(thumbnailer.clone());
        // In case a scan found something while the thumbnail maker was
        // being set up.
        thumbnailer.library_changed();
    }

    let metadata = library.clone().and_then(|library| {
        let app = app.clone();
        let pace = library.pace();
        MetadataReader::start(
            library,
            Arc::new(move |progress| {
                let _ = app.emit(DETAILS_PROGRESS, progress);
            }),
            MetadataOptions::default().with_pace(pace),
        )
        .map_err(|error| error.to_string())
    });
    if let Ok(metadata) = &metadata {
        let _ = metadata_slot.set(metadata.clone());
        metadata.library_changed();
    }
    (library, thumbnailer, metadata)
}

/// The name of the program that opens videos: a small build of FFmpeg that
/// is installed beside Lightfolder's own program (v1 plan, section 8).
const VIDEO_HELPER: &str = if cfg!(windows) {
    "lightfolder-ffmpeg.exe"
} else {
    "lightfolder-ffmpeg"
};

/// Videos get thumbnails if the helper program is where the installer puts
/// it. Without it the app still works; video tiles stay as placeholders.
fn thumbnailer_options(pace: Arc<Pace>) -> ThumbnailerOptions {
    let helper = std::env::current_exe()
        .ok()
        .and_then(|program| Some(program.parent()?.join(VIDEO_HELPER)))
        .filter(|helper| helper.is_file());
    let options = match helper {
        Some(helper) => ThumbnailerOptions::default().with_video_helper(helper),
        None => ThumbnailerOptions::default(),
    };
    options.with_pace(pace)
}

/// Answers the window's request for one thumbnail. The address ends in the
/// item's number, as in `thumb://localhost/1234`.
fn serve_thumbnail(
    context: UriSchemeContext<'_, tauri::Wry>,
    request: tauri::http::Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    let id = thumbnail_id(request.uri().path());
    let thumbnailer = context
        .app_handle()
        .try_state::<AppState>()
        .and_then(|state| state.thumbnailer.clone().ok());
    // Read on another thread, so the window never waits for the disk.
    tauri::async_runtime::spawn_blocking(move || {
        let picture = match (id, thumbnailer) {
            (Some(id), Some(thumbnailer)) => thumbnailer.picture(id).ok().flatten(),
            _ => None,
        };
        let response = match picture {
            Some(jpeg) => Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "image/jpeg")
                // The cache file is the only copy kept on disk: the web
                // engine is told not to keep a second one.
                .header(header::CACHE_CONTROL, "no-store")
                .body(jpeg),
            None => Response::builder()
                .status(StatusCode::NOT_FOUND)
                .header(header::CACHE_CONTROL, "no-store")
                .body(Vec::new()),
        };
        if let Ok(response) = response {
            responder.respond(response);
        }
    });
}

/// Answers the window's request for the film of a moving picture: its
/// pictures, made small, side by side in one JPEG (see `get_animation`).
/// The address ends in the item's number, as in `anim://localhost/1234`.
fn serve_animation(
    context: UriSchemeContext<'_, tauri::Wry>,
    request: tauri::http::Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    let id = thumbnail_id(request.uri().path());
    let thumbnailer = context
        .app_handle()
        .try_state::<AppState>()
        .and_then(|state| state.thumbnailer.clone().ok());
    tauri::async_runtime::spawn_blocking(move || {
        let film = match (id, thumbnailer) {
            (Some(id), Some(thumbnailer)) => thumbnailer.film(id).ok().flatten(),
            _ => None,
        };
        let response = match film {
            Some(film) => Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "image/jpeg")
                // The web engine is told not to keep a copy.
                .header(header::CACHE_CONTROL, "no-store")
                .body(film.jpeg.clone()),
            None => Response::builder()
                .status(StatusCode::NOT_FOUND)
                .header(header::CACHE_CONTROL, "no-store")
                .body(Vec::new()),
        };
        if let Ok(response) = response {
            responder.respond(response);
        }
    });
}

/// Answers a request for the picture shown in the full-window view.
/// `view://localhost/1234-1600` is item 1234 at 1600 pixels on its long side.
fn serve_view(
    context: UriSchemeContext<'_, tauri::Wry>,
    request: tauri::http::Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    let asked = window_request(request.uri().path());
    let thumbnailer = context
        .app_handle()
        .try_state::<AppState>()
        .and_then(|state| state.thumbnailer.clone().ok());
    tauri::async_runtime::spawn_blocking(move || {
        use lightfolder_core::thumbs::WindowView;
        let view = match (asked, thumbnailer) {
            (Some((id, side)), Some(thumbnailer)) => thumbnailer.for_the_window(id, side).ok(),
            _ => None,
        };
        let response = match view {
            Some(WindowView::Picture(picture)) => Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, picture.mime)
                .header(header::CACHE_CONTROL, "no-store")
                .body((*picture.bytes).clone()),
            Some(WindowView::Cloud) => Response::builder()
                .status(StatusCode::FORBIDDEN)
                .header(header::CACHE_CONTROL, "no-store")
                .body(Vec::new()),
            _ => Response::builder()
                .status(StatusCode::NOT_FOUND)
                .header(header::CACHE_CONTROL, "no-store")
                .body(Vec::new()),
        };
        if let Ok(response) = response {
            responder.respond(response);
        }
    });
}

/// Item number and picture size from `view://localhost/<id>-<side>`.
fn window_request(path: &str) -> Option<(u32, u32)> {
    let (id, side) = path.trim_start_matches('/').split_once('-')?;
    Some((id.parse().ok()?, side.parse().ok()?))
}

/// The item number at the end of a thumbnail's address.
fn thumbnail_id(path: &str) -> Option<u32> {
    path.trim_start_matches('/').parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_item_number_is_read_from_a_thumbnail_address() {
        assert_eq!(thumbnail_id("/1234"), Some(1234));
        assert_eq!(thumbnail_id("/0"), Some(0));
        assert_eq!(window_request("/12-1600"), Some((12, 1600)));
        assert_eq!(window_request("/12"), None);
        assert_eq!(window_request("/12-1600-no"), None);
        for bad in [
            "/",
            "",
            "/12/34",
            "/abc",
            "/-1",
            "/../index.db",
            "/99999999999",
        ] {
            assert_eq!(thumbnail_id(bad), None, "{bad}");
        }
    }
}
