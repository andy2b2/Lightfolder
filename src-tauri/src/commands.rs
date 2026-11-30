//! The complete list of things the UI can ask the core to do.
//! `src/core.ts` is the matching list on the UI side.

use std::sync::Arc;

use lightfolder_core::library::{AddOutcome, Library, LibrarySnapshot};
use lightfolder_core::thumbs::ThumbInfo;
use lightfolder_core::views::{ItemDetails, Sort, View};
use serde::Serialize;
use tauri::ipc::Response;
use tauri::{State, Window};
use tauri_plugin_dialog::DialogExt;

use crate::AppState;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppInfo {
    pub name: &'static str,
    pub version: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "outcome")]
pub enum AddFolderResult {
    /// The user closed the folder picker without choosing.
    Cancelled,
    #[serde(rename_all = "camelCase")]
    Added { library_folder_id: i64 },
    #[serde(rename_all = "camelCase")]
    AlreadyInLibrary { library_folder_id: i64 },
}

impl From<AddOutcome> for AddFolderResult {
    fn from(outcome: AddOutcome) -> Self {
        match outcome {
            AddOutcome::Added { library_folder_id } => AddFolderResult::Added { library_folder_id },
            AddOutcome::AlreadyInLibrary { library_folder_id } => {
                AddFolderResult::AlreadyInLibrary { library_folder_id }
            }
        }
    }
}

fn library<'a>(state: &'a State<'_, AppState>) -> Result<&'a Arc<Library>, String> {
    state.library.as_ref().map_err(Clone::clone)
}

#[tauri::command]
pub fn app_info() -> AppInfo {
    AppInfo {
        name: "Lightfolder",
        version: env!("CARGO_PKG_VERSION"),
    }
}

/// The library folders, the folders inside them, and their item counts.
#[tauri::command]
pub fn get_library(state: State<'_, AppState>) -> Result<LibrarySnapshot, String> {
    library(&state)?
        .snapshot()
        .map_err(|error| error.to_string())
}

/// Shows the system's folder picker, adds the chosen folder to the library,
/// and starts scanning it in the background.
#[tauri::command(async)]
pub fn add_folder(window: Window, state: State<'_, AppState>) -> Result<AddFolderResult, String> {
    let library = library(&state)?;
    let picked = window
        .dialog()
        .file()
        .set_parent(&window)
        .set_title("Add a folder to Lightfolder")
        .blocking_pick_folder();
    let Some(picked) = picked else {
        return Ok(AddFolderResult::Cancelled);
    };
    let folder = picked.into_path().map_err(|error| error.to_string())?;
    library
        .add_folder(&folder)
        .map(AddFolderResult::from)
        .map_err(|error| error.to_string())
}

/// Forgets a library folder. Nothing on disk is touched.
#[tauri::command]
pub fn remove_library_folder(
    state: State<'_, AppState>,
    library_folder_id: i64,
) -> Result<(), String> {
    library(&state)?
        .remove_folder(library_folder_id)
        .map_err(|error| error.to_string())
}

/// The item numbers of everything in a view, in order. Sent as raw bytes,
/// four per item, because a list of 50,000 numbers is sent every time a view
/// opens or the sort changes.
#[tauri::command(async)]
pub fn get_view_items(
    state: State<'_, AppState>,
    view: View,
    sort: Sort,
) -> Result<Response, String> {
    let ids = library(&state)?
        .view_items(view, sort)
        .map_err(|error| error.to_string())?;
    Ok(Response::new(item_numbers_as_bytes(&ids)))
}

/// What the tiles on screen show about their items.
#[tauri::command(async)]
pub fn get_item_details(
    state: State<'_, AppState>,
    ids: Vec<u32>,
) -> Result<Vec<ItemDetails>, String> {
    library(&state)?
        .item_details(&ids)
        .map_err(|error| error.to_string())
}

/// Says which tiles the window is showing: `visible` are on screen and
/// `nearby` are just off it, and `folder_id` is the open folder, if one is.
/// Returns what each tile should show now. Thumbnails still to be made are
/// started, the visible ones first, and announced as they finish. Tiles
/// asked for last time and not this time are dropped from the queue.
#[tauri::command(async)]
pub fn request_thumbnails(
    state: State<'_, AppState>,
    visible: Vec<u32>,
    nearby: Vec<u32>,
    folder_id: Option<i64>,
) -> Result<Vec<ThumbInfo>, String> {
    state
        .thumbnailer
        .as_ref()
        .map_err(Clone::clone)?
        .request(&visible, &nearby, folder_id)
        .map_err(|error| error.to_string())
}

/// Lowest byte first, which is how the UI's `Uint32Array` reads them on
/// every computer Lightfolder runs on.
fn item_numbers_as_bytes(ids: &[u32]) -> Vec<u8> {
    ids.iter().flat_map(|id| id.to_le_bytes()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_numbers_are_sent_four_bytes_each_lowest_byte_first() {
        assert_eq!(
            item_numbers_as_bytes(&[1, 0x0102_0304]),
            [1, 0, 0, 0, 4, 3, 2, 1]
        );
    }

    fn tauri_config() -> serde_json::Value {
        serde_json::from_str(include_str!("../tauri.conf.json")).expect("tauri.conf.json is valid")
    }

    #[test]
    fn app_info_name_matches_the_installed_app_name() {
        assert_eq!(app_info().name, tauri_config()["productName"]);
    }

    #[test]
    fn app_info_reaches_the_ui_as_name_and_version() {
        let json = serde_json::to_value(app_info()).unwrap();
        assert_eq!(
            json,
            serde_json::json!({ "name": "Lightfolder", "version": env!("CARGO_PKG_VERSION") })
        );
    }

    #[test]
    fn add_folder_results_reach_the_ui_in_the_agreed_shape() {
        let results = [
            AddFolderResult::Cancelled,
            AddOutcome::Added {
                library_folder_id: 4,
            }
            .into(),
            AddOutcome::AlreadyInLibrary {
                library_folder_id: 2,
            }
            .into(),
        ];
        assert_eq!(
            serde_json::to_value(results).unwrap(),
            serde_json::json!([
                { "outcome": "cancelled" },
                { "outcome": "added", "libraryFolderId": 4 },
                { "outcome": "alreadyInLibrary", "libraryFolderId": 2 },
            ])
        );
    }

    #[test]
    fn thumbnail_states_reach_the_ui_in_the_agreed_shape() {
        use lightfolder_core::thumbs::{Progress, ThumbState};

        let tiles = [
            ThumbInfo {
                id: 7,
                state: ThumbState::Ready,
                version: 1_700_000_000_123,
            },
            ThumbInfo {
                id: 8,
                state: ThumbState::Cloud,
                version: 0,
            },
        ];
        assert_eq!(
            serde_json::to_value(tiles).unwrap(),
            serde_json::json!([
                { "id": 7, "state": "ready", "version": 1_700_000_000_123u64 },
                { "id": 8, "state": "cloud", "version": 0 },
            ])
        );
        for (state, name) in [
            (ThumbState::Pending, "pending"),
            (ThumbState::Failed, "failed"),
            (ThumbState::Unsupported, "unsupported"),
        ] {
            assert_eq!(serde_json::to_value(state).unwrap(), name);
        }
        assert_eq!(
            serde_json::to_value(Progress { done: 3, total: 9 }).unwrap(),
            serde_json::json!({ "done": 3, "total": 9 })
        );
    }

    // The window may load pictures from the thumbnail address and nowhere
    // else outside the app itself.
    #[test]
    fn the_window_may_load_thumbnails() {
        let csp = tauri_config()["app"]["security"]["csp"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(
            csp.contains("img-src 'self' thumb: http://thumb.localhost;"),
            "{csp}"
        );
    }

    // The data folder is named after this ID, so changing it would orphan
    // every user's index (v1 plan, section 5).
    #[test]
    fn app_id_is_the_one_the_data_folder_depends_on() {
        assert_eq!(tauri_config()["identifier"], "com.lightfolder.desktop");
    }
}
