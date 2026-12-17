//! The complete list of things the UI can ask the core to do.
//! `src/core.ts` is the matching list on the UI side.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use lightfolder_core::batch::{BatchPreview, NamePiece};
use lightfolder_core::copy::{self, CopyJob, SaveError};
use lightfolder_core::delete::{DeleteDone, DeletePreview, FolderDeletePreview};
use lightfolder_core::disk::{Disk, RealDisk};
use lightfolder_core::export::{self};
use lightfolder_core::folder_rename::{FolderRenameDone, FolderRenamePreview};
use lightfolder_core::library::{AddOutcome, ChildFolder, Library, LibrarySnapshot};
use lightfolder_core::media::MediaKind;
use lightfolder_core::metadata::ItemProperties;
use lightfolder_core::moves::{self, MoveDone, MovePreview};
use lightfolder_core::pace::BackgroundLimits;
use lightfolder_core::rotate::{RotatePreview, Turn};
use lightfolder_core::search::NameHit;
use lightfolder_core::thumbs::{Film, ThumbInfo};
use lightfolder_core::views::{
    Filter, FilterFacts, ItemDetails, Sort, View, continuous_item_bytes,
};
use serde::{Deserialize, Serialize};
use tauri::ipc::Response;
use tauri::{Emitter, State, Window};
use tauri_plugin_dialog::DialogExt;

use crate::clipboard;
use crate::{AppState, reveal};

/// Sent to the window as a copy is written, so a bar can show how far it
/// has got.
const SAVE_PROGRESS: &str = "save-progress";
const DUPLICATE_PROGRESS: &str = "duplicate-progress";

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SaveProgress {
    name: String,
    index: u32,
    count: u32,
    done: u64,
    total: u64,
}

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

/// What was remembered about how the window was left, by name. Each value
/// is text that only the window reads.
#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Result<HashMap<String, String>, String> {
    library(&state)?
        .settings()
        .map_err(|error| error.to_string())
}

/// Remembers one thing about how the window was left, for next time.
#[tauri::command(async)]
pub fn remember_setting(
    state: State<'_, AppState>,
    name: String,
    value: String,
) -> Result<(), String> {
    match library(&state)?.remember_setting(&name, &value) {
        Ok(true) => Ok(()),
        Ok(false) => Err(format!("The setting {name:?} could not be remembered.")),
        Err(error) => Err(error.to_string()),
    }
}

/// How hard thumbnail making, scans, and reading details may work, and how
/// far the window's sliders go on this computer.
#[tauri::command]
pub fn get_background_limits(state: State<'_, AppState>) -> Result<BackgroundLimits, String> {
    Ok(library(&state)?.pace().limits())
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

/// Scan once or watch always. Watched folders are checked at every start.
#[tauri::command]
pub fn set_library_folder_watch(
    state: State<'_, AppState>,
    library_folder_id: i64,
    watch: bool,
) -> Result<(), String> {
    library(&state)?
        .set_watch(library_folder_id, watch)
        .map_err(|error| error.to_string())
}

/// The folders directly inside an added folder. Names only: no file is opened.
#[tauri::command]
pub fn list_child_folders(
    state: State<'_, AppState>,
    library_folder_id: i64,
    rel_path: String,
) -> Result<Vec<ChildFolder>, String> {
    library(&state)?
        .list_child_folders(library_folder_id, &rel_path)
        .map_err(|error| error.to_string())
}

/// Includes a folder inside one that was added, or leaves it out.
/// Leaving it out does not delete or change anything on disk.
#[tauri::command]
pub fn set_folder_included(
    state: State<'_, AppState>,
    library_folder_id: i64,
    rel_path: String,
    included: bool,
) -> Result<(), String> {
    library(&state)?
        .set_included(library_folder_id, &rel_path, included)
        .map_err(|error| error.to_string())
}

/// Lists a library folder again now.
#[tauri::command]
pub fn rescan_library_folder(
    state: State<'_, AppState>,
    library_folder_id: i64,
) -> Result<(), String> {
    library(&state)?
        .rescan(library_folder_id)
        .map_err(|error| error.to_string())
}

/// Stars or unstars items. Nothing on disk is changed.
#[tauri::command]
pub fn set_starred(state: State<'_, AppState>, ids: Vec<u32>, starred: bool) -> Result<(), String> {
    library(&state)?
        .set_starred(&ids, starred)
        .map_err(|error| error.to_string())
}

/// Hides or shows items. Nothing on disk is changed.
#[tauri::command]
pub fn set_hidden(state: State<'_, AppState>, ids: Vec<u32>, hidden: bool) -> Result<(), String> {
    library(&state)?
        .set_hidden(&ids, hidden)
        .map_err(|error| error.to_string())
}

/// What the window wants moved. The preview and the move take the same shape.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum MoveAsk {
    IntoFolder {
        ids: Vec<u32>,
        folder_id: i64,
    },
    NewFolder {
        ids: Vec<u32>,
        name: String,
    },
    Merge {
        source_folder_id: i64,
        dest_folder_id: i64,
    },
}

fn core_ask(ask: MoveAsk) -> moves::Ask {
    match ask {
        MoveAsk::IntoFolder { ids, folder_id } => moves::Ask::Items {
            ids: ids.into_iter().map(i64::from).collect(),
            dest_folder: folder_id,
        },
        MoveAsk::NewFolder { ids, name } => moves::Ask::NewFolder {
            ids: ids.into_iter().map(i64::from).collect(),
            name,
        },
        MoveAsk::Merge {
            source_folder_id,
            dest_folder_id,
        } => moves::Ask::Merge {
            source: source_folder_id,
            dest: dest_folder_id,
        },
    }
}

/// The sentence shown before a move. Nothing is changed.
#[tauri::command]
pub fn preview_move(state: State<'_, AppState>, ask: MoveAsk) -> Result<MovePreview, String> {
    library(&state)?
        .preview_move(&core_ask(ask))
        .map_err(|error| error.to_string())
}

/// Moves the files the preview described.
#[tauri::command]
pub fn commit_move(state: State<'_, AppState>, ask: MoveAsk) -> Result<MoveDone, String> {
    library(&state)?
        .commit_move(&core_ask(ask))
        .map_err(|error| error.to_string())
}

/// Puts the latest move back. Nothing happens when there is none.
#[tauri::command]
pub fn undo_move(state: State<'_, AppState>) -> Result<Option<MoveDone>, String> {
    let done = library(&state)?
        .undo_move()
        .map_err(|error| error.to_string())?;
    if done.is_some()
        && let Ok(thumbnailer) = &state.thumbnailer
        && let Ok(ids) = library(&state)?.remembered_turns()
    {
        thumbnailer.drop_thumbnails(&ids);
    }
    Ok(done)
}

/// The sentence shown before one file is renamed. Nothing is changed.
#[tauri::command]
pub fn preview_rename(
    state: State<'_, AppState>,
    id: u32,
    name: String,
) -> Result<MovePreview, String> {
    library(&state)?
        .preview_rename(i64::from(id), &name)
        .map_err(|error| error.to_string())
}

/// The sentence shown before one folder is renamed. Nothing is changed.
/// The folder is not opened, so an online-only folder is not downloaded.
#[tauri::command]
pub fn preview_rename_folder(
    state: State<'_, AppState>,
    folder_id: Option<i64>,
    library_folder_id: Option<i64>,
    rel_path: Option<String>,
    name: String,
) -> Result<FolderRenamePreview, String> {
    library(&state)?
        .preview_rename_folder(folder_id, library_folder_id, rel_path.as_deref(), &name)
        .map_err(|error| error.to_string())
}

/// Renames the folder in its parent, then points the index at the new name.
#[tauri::command(async)]
pub fn commit_rename_folder(
    state: State<'_, AppState>,
    folder_id: Option<i64>,
    library_folder_id: Option<i64>,
    rel_path: Option<String>,
    name: String,
) -> Result<FolderRenameDone, String> {
    library(&state)?
        .commit_rename_folder(folder_id, library_folder_id, rel_path.as_deref(), &name)
        .map_err(|error| error.to_string())
}

/// Renames the file the preview described.
#[tauri::command]
pub fn commit_rename(
    state: State<'_, AppState>,
    id: u32,
    name: String,
) -> Result<MoveDone, String> {
    library(&state)?
        .commit_rename(i64::from(id), &name)
        .map_err(|error| error.to_string())
}

/// The sentence shown before files go to the Recycle Bin or Trash.
/// Nothing is deleted.
#[tauri::command]
pub fn preview_delete(state: State<'_, AppState>, ids: Vec<u32>) -> Result<DeletePreview, String> {
    let ids: Vec<i64> = ids.into_iter().map(i64::from).collect();
    library(&state)?
        .preview_delete(&ids)
        .map_err(|error| error.to_string())
}

/// How far a duplicate search has got.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DuplicateProgress {
    done: u32,
    total: u32,
    name: String,
}

/// Finds files with exactly the same contents. Nothing is removed.
/// `folder_id` absent means the whole library.
#[tauri::command(async)]
pub fn find_duplicates(
    window: Window,
    state: State<'_, AppState>,
    folder_id: Option<u32>,
) -> Result<lightfolder_core::duplicates::DuplicateReport, String> {
    let cancel = state.begin_find();
    let folder = folder_id.map(i64::from);
    library(&state)?
        .find_duplicates(folder, &RealDisk, &cancel, |done, total, name| {
            let _ = window.emit(
                DUPLICATE_PROGRESS,
                DuplicateProgress {
                    done,
                    total,
                    name: name.to_owned(),
                },
            );
        })
        .map_err(|error| error.to_string())
}

/// Stops the duplicate search. Files already fingerprinted stay fingerprinted.
#[tauri::command]
pub fn cancel_find_duplicates(state: State<'_, AppState>) {
    state.cancel_find();
}

/// Sends the ticked copies to the Recycle Bin or Trash.
/// Refuses when every copy in a set is ticked.
#[tauri::command]
pub fn remove_duplicate_copies(
    state: State<'_, AppState>,
    sets: Vec<Vec<u32>>,
    ticked: Vec<u32>,
) -> Result<DeleteDone, String> {
    let ids = lightfolder_core::duplicates::copies_to_remove(&sets, &ticked)?;
    let ids: Vec<i64> = ids.into_iter().map(i64::from).collect();
    library(&state)?
        .commit_delete(&ids)
        .map_err(|error| error.to_string())
}

/// Sends the files the preview described to the Recycle Bin or Trash.
#[tauri::command]
pub fn commit_delete(state: State<'_, AppState>, ids: Vec<u32>) -> Result<DeleteDone, String> {
    let ids: Vec<i64> = ids.into_iter().map(i64::from).collect();
    library(&state)?
        .commit_delete(&ids)
        .map_err(|error| error.to_string())
}

/// The sentence shown before a folder goes to the Recycle Bin or Trash.
/// Nothing is deleted, and an online-only file is not opened.
#[tauri::command(async)]
pub fn preview_delete_folder(
    state: State<'_, AppState>,
    folder_id: Option<i64>,
    library_folder_id: Option<i64>,
    rel_path: Option<String>,
) -> Result<FolderDeletePreview, String> {
    library(&state)?
        .preview_delete_folder(folder_id, library_folder_id, rel_path.as_deref())
        .map_err(|error| error.to_string())
}

/// Sends one folder to the Recycle Bin or Trash. Nothing is removed for good.
#[tauri::command(async)]
pub fn commit_delete_folder(
    state: State<'_, AppState>,
    folder_id: Option<i64>,
    library_folder_id: Option<i64>,
    rel_path: Option<String>,
) -> Result<DeleteDone, String> {
    library(&state)?
        .commit_delete_folder(folder_id, library_folder_id, rel_path.as_deref())
        .map_err(|error| error.to_string())
}

/// The table shown before several files are renamed. Nothing is changed.
#[tauri::command]
pub fn preview_batch_rename(
    state: State<'_, AppState>,
    ids: Vec<u32>,
    pieces: Vec<NamePiece>,
) -> Result<BatchPreview, String> {
    let ids: Vec<i64> = ids.into_iter().map(i64::from).collect();
    library(&state)?
        .preview_batch(&ids, &pieces)
        .map_err(|error| error.to_string())
}

/// The sentence for turning photos. Nothing is changed.
#[tauri::command]
pub fn preview_rotate(
    state: State<'_, AppState>,
    ids: Vec<u32>,
    turn: Turn,
) -> Result<RotatePreview, String> {
    let ids: Vec<i64> = ids.into_iter().map(i64::from).collect();
    library(&state)?
        .preview_rotate(&ids, turn)
        .map_err(|error| error.to_string())
}

/// Turns the photos the preview described, and asks for new thumbnails.
#[tauri::command]
pub fn commit_rotate(
    state: State<'_, AppState>,
    ids: Vec<u32>,
    turn: Turn,
) -> Result<MoveDone, String> {
    let ids: Vec<i64> = ids.into_iter().map(i64::from).collect();
    let done = library(&state)?
        .commit_rotate(&ids, turn)
        .map_err(|error| error.to_string())?;
    if done.moved > 0
        && let Ok(thumbnailer) = &state.thumbnailer
    {
        let thumbs: Vec<u32> = ids
            .iter()
            .filter_map(|id| u32::try_from(*id).ok())
            .collect();
        thumbnailer.drop_thumbnails(&thumbs);
    }
    Ok(done)
}

/// What an export did. Cancelled means the folder picker was closed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "outcome")]
pub enum ExportResult {
    Cancelled,
    Done {
        folder: String,
        saved: u32,
        skipped: u32,
        stopped: bool,
        sentence: String,
    },
}

/// One chosen frame: which Live Photo, and how far into it, in milliseconds.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FrameChoice {
    pub id: u32,
    pub at_ms: u64,
}

/// What the export window shows for one frame of a Live Photo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveFrame {
    pub state: LiveFrameState,
    pub duration_ms: Option<i64>,
    /// JPEG bytes as base64, when `state` is `ok`.
    pub jpeg: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LiveFrameState {
    Ok,
    Cloud,
    Failed,
}

/// The Live Photo movies among the selection. Names and lengths come from
/// the index. A file that is online only is marked and not opened.
#[tauri::command]
pub fn live_photos_for_export(
    state: State<'_, AppState>,
    ids: Vec<u32>,
) -> Result<Vec<export::LivePhoto>, String> {
    let ids_i64: Vec<i64> = ids.iter().map(|id| i64::from(*id)).collect();
    let sources = library(&state)?
        .export_sources(&ids_i64)
        .map_err(|error| error.to_string())?;
    let thumbnailer = state.thumbnailer.as_ref().map_err(Clone::clone)?;
    let mut photos = Vec::new();
    for source in sources {
        let Some(mut photo) = export::live_photo_of(&source) else {
            continue;
        };
        if !photo.offline && thumbnailer.cloud_only(&source.path) {
            photo.offline = true;
        }
        photos.push(photo);
    }
    Ok(photos)
}

/// One frame of a Live Photo, for the slider. An ordinary video is refused
/// and not opened. An online-only file is not opened.
#[tauri::command(async)]
pub fn live_photo_frame(
    state: State<'_, AppState>,
    id: u32,
    at_ms: u64,
) -> Result<LiveFrame, String> {
    let sources = library(&state)?
        .export_sources(&[i64::from(id)])
        .map_err(|error| error.to_string())?;
    let Some(source) = sources.into_iter().find(|source| source.live_photo) else {
        return Ok(LiveFrame {
            state: LiveFrameState::Failed,
            duration_ms: None,
            jpeg: None,
        });
    };
    if source.offline {
        return Ok(cloud_frame(source.duration_ms));
    }
    let thumbnailer = state.thumbnailer.as_ref().map_err(Clone::clone)?;
    if thumbnailer.cloud_only(&source.path) {
        return Ok(cloud_frame(source.duration_ms));
    }
    let at = export::frame_instant(at_ms, source.duration_ms);
    match thumbnailer.export_video_frame(&source.path, at, PREVIEW_SIDE, PREVIEW_QUALITY) {
        Ok((jpeg, length_ms)) => Ok(LiveFrame {
            state: LiveFrameState::Ok,
            duration_ms: length_ms
                .and_then(|ms| i64::try_from(ms).ok())
                .or(source.duration_ms),
            jpeg: Some(export::base64(&jpeg)),
        }),
        Err(error) if error == "online only" => Ok(cloud_frame(source.duration_ms)),
        Err(_) => Ok(LiveFrame {
            state: LiveFrameState::Failed,
            duration_ms: source.duration_ms,
            jpeg: None,
        }),
    }
}

fn cloud_frame(duration_ms: Option<i64>) -> LiveFrame {
    LiveFrame {
        state: LiveFrameState::Cloud,
        duration_ms,
        jpeg: None,
    }
}

/// The preview in the export window, on its long side.
const PREVIEW_SIDE: u32 = 480;
/// Sharp enough to choose a frame, and small enough to send quickly.
const PREVIEW_QUALITY: u8 = 80;

/// Asks for a folder and writes a smaller JPEG of each selected photo into
/// it. An ordinary video is skipped. A Live Photo's `.mov`, or another
/// short `.mov`, is saved as a JPEG of the frame chosen in `frames`
/// (the opening frame when that movie was not chosen). A name already
/// there is left alone. The originals are only read. An online-only file
/// is not opened.
#[tauri::command(async)]
pub fn export_photos(
    window: Window,
    state: State<'_, AppState>,
    ids: Vec<u32>,
    side: u32,
    quality: u8,
    frames: Option<Vec<FrameChoice>>,
) -> Result<ExportResult, String> {
    let Some(chosen) = window
        .dialog()
        .file()
        .set_parent(&window)
        .set_title("Export copies into a folder")
        .blocking_pick_folder()
    else {
        return Ok(ExportResult::Cancelled);
    };
    let folder = chosen.into_path().map_err(|error| error.to_string())?;
    if !folder.is_dir() {
        return Err("That folder is no longer there.".into());
    }
    let ids_i64: Vec<i64> = ids.iter().map(|id| i64::from(*id)).collect();
    let sources = library(&state)?
        .export_sources(&ids_i64)
        .map_err(|error| error.to_string())?;
    let moments: HashMap<i64, u64> = frames
        .unwrap_or_default()
        .into_iter()
        .map(|frame| (i64::from(frame.id), frame.at_ms))
        .collect();
    let thumbnailer = state.thumbnailer.as_ref().map_err(|error| error.clone())?;
    let cancel = state.begin_save();
    let mut saved = 0u32;
    let mut skipped = 0u32;
    let count = sources.len() as u32;
    let mut saved_pairs: HashSet<String> = HashSet::new();
    let mut saved_movies: HashSet<i64> = HashSet::new();
    // Movies first, so a still can stand in when its movie cannot be read,
    // and is left out when the chosen frame was written under the same name.
    for (place, source) in sources
        .iter()
        .enumerate()
        .filter(|(_, source)| source.live_photo && !source.offline)
    {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return Ok(finished(&folder, saved, skipped, true));
        }
        emit_save(&window, &export::jpeg_name(&source.name), place, count);
        let at = export::frame_instant(
            moments.get(&source.id).copied().unwrap_or(0),
            source.duration_ms,
        );
        let copy_name = export::jpeg_name(&source.name);
        let wrote = match thumbnailer.export_video_frame(&source.path, at, side, quality) {
            Ok((jpeg, _)) => match export::write_copy(&folder, &copy_name, &jpeg, source.date_ms) {
                Ok(file) => file.saved,
                Err(error) => return Err(format!("{error}\n{saved} had already been saved.")),
            },
            Err(_) => false,
        };
        if wrote {
            saved += 1;
            saved_movies.insert(source.id);
            saved_pairs.insert(export::pair_key(&source.path));
        }
    }
    for (place, source) in sources.iter().enumerate() {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return Ok(finished(&folder, saved, skipped, true));
        }
        if source.live_photo && !source.offline {
            if !saved_movies.contains(&source.id) {
                skipped += 1;
            }
            continue;
        }
        let copy_name = export::jpeg_name(&source.name);
        emit_save(&window, &copy_name, place, count);
        let at = moments.get(&source.id).copied();
        let pair_saved = saved_pairs.contains(&export::pair_key(&source.path));
        match export::action(source, at, pair_saved) {
            export::ExportAction::Skip | export::ExportAction::Frame { .. } => skipped += 1,
            export::ExportAction::Photo => {
                let jpeg = match thumbnailer.export_jpeg(
                    &source.path,
                    &source.name,
                    side,
                    quality,
                    source.shown,
                ) {
                    Ok(jpeg) => jpeg,
                    Err(_) => {
                        skipped += 1;
                        continue;
                    }
                };
                match export::write_copy(&folder, &copy_name, &jpeg, source.date_ms) {
                    Ok(file) if file.saved => saved += 1,
                    Ok(_) => skipped += 1,
                    Err(error) => return Err(format!("{error}\n{saved} had already been saved.")),
                }
            }
        }
    }
    Ok(finished(&folder, saved, skipped, false))
}

fn emit_save(window: &Window, name: &str, place: usize, count: u32) {
    let _ = window.emit(
        SAVE_PROGRESS,
        SaveProgress {
            name: name.to_owned(),
            index: place as u32 + 1,
            count,
            done: 0,
            total: 1,
        },
    );
}

fn finished(folder: &Path, saved: u32, skipped: u32, stopped: bool) -> ExportResult {
    let mut sentence = if saved == 1 {
        "Exported 1 photo.".to_owned()
    } else {
        format!("Exported {saved} photos.")
    };
    if skipped > 0 {
        sentence.push_str(&format!(" {skipped} were left as they were."));
    }
    if stopped {
        sentence = format!("Stopped. {sentence}");
    }
    ExportResult::Done {
        folder: folder.display().to_string(),
        saved,
        skipped,
        stopped,
        sentence,
    }
}

/// Renames the files the table described.
#[tauri::command]
pub fn commit_batch_rename(
    state: State<'_, AppState>,
    ids: Vec<u32>,
    pieces: Vec<NamePiece>,
) -> Result<MoveDone, String> {
    let ids: Vec<i64> = ids.into_iter().map(i64::from).collect();
    library(&state)?
        .commit_batch(&ids, &pieces)
        .map_err(|error| error.to_string())
}

/// Hides or shows a folder and everything inside it. Nothing on disk is changed.
#[tauri::command]
pub fn set_folder_hidden(
    state: State<'_, AppState>,
    folder_id: i64,
    hidden: bool,
) -> Result<(), String> {
    library(&state)?
        .set_folder_hidden(folder_id, hidden)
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
    show_hidden: bool,
    filter: Option<Filter>,
) -> Result<Response, String> {
    let ids = library(&state)?
        .items_in_view(view, sort, show_hidden, filter.unwrap_or_default())
        .map_err(|error| error.to_string())?;
    Ok(Response::new(item_numbers_as_bytes(&ids)))
}

/// Every folder's items, each folder in its own order, for the one
/// continuous grid. The bytes are described by `continuous_item_bytes`.
/// The window puts the folders into the order of the folder list.
#[tauri::command(async)]
pub fn get_continuous_items(
    state: State<'_, AppState>,
    sort: Sort,
    show_hidden: bool,
    filter: Option<Filter>,
) -> Result<Response, String> {
    let sections = library(&state)?
        .continuous_items(sort, show_hidden, filter.unwrap_or_default())
        .map_err(|error| error.to_string())?;
    Ok(Response::new(
        continuous_item_bytes(&sections).map_err(|error| error.to_string())?,
    ))
}

/// Folders and files whose names match `query`. Reads the index only.
/// Nothing on disk is opened, so an online-only file is not downloaded.
#[tauri::command(async)]
pub fn search_names(
    state: State<'_, AppState>,
    query: String,
    show_hidden: bool,
) -> Result<Vec<NameHit>, String> {
    library(&state)?
        .search_names(&query, show_hidden)
        .map_err(|error| error.to_string())
}

/// The kinds present, and the smallest and largest file, for the top bar.
/// Reads the index only. Runs off the window thread, the same as a view.
#[tauri::command(async)]
pub fn get_filter_facts(
    state: State<'_, AppState>,
    show_hidden: bool,
    filter: Option<Filter>,
) -> Result<FilterFacts, String> {
    library(&state)?
        .filter_facts(show_hidden, &filter.unwrap_or_default())
        .map_err(|error| error.to_string())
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
///
/// The files of the visible tiles, then the ones just off screen, also
/// have their details read ahead of the rest of the library.
#[tauri::command(async)]
pub fn request_thumbnails(
    state: State<'_, AppState>,
    visible: Vec<u32>,
    nearby: Vec<u32>,
    folder_id: Option<i64>,
) -> Result<Vec<ThumbInfo>, String> {
    if let Ok(metadata) = &state.metadata {
        // If this fails the tiles still get their thumbnails; the details
        // are read with the rest of the library.
        let _ = metadata.look_at(&visible, &nearby, folder_id);
    }
    state
        .thumbnailer
        .as_ref()
        .map_err(Clone::clone)?
        .request(&visible, &nearby, folder_id)
        .map_err(|error| error.to_string())
}

/// The picture for the new-photo toast. An online-only file is never
/// opened, and this does not read what is inside a file to learn its date
/// or camera. A photo on this computer is made in the ordinary thumbnail
/// line, after the tiles on screen.
#[tauri::command]
pub fn toast_thumbnail(state: State<'_, AppState>, id: u32) -> Result<ThumbInfo, String> {
    state
        .thumbnailer
        .as_ref()
        .map_err(Clone::clone)?
        .preview(id)
        .map_err(|error| error.to_string())
}

/// How a moving picture is played in its tile: where its pictures lie in
/// the film the window then loads from the animation address, and how
/// long each is shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimationInfo {
    /// How many pictures lie side by side in a row of the film, and how
    /// many rows there are.
    pub columns: u32,
    pub rows: u32,
    /// The size of one picture, in pixels.
    pub width: u32,
    pub height: u32,
    /// Around each picture in the film its edge is repeated, this many
    /// pixels wide.
    pub margin: u32,
    /// How long each picture is shown, in thousandths of a second, row by
    /// row. After the last comes the first again.
    pub delays_ms: Vec<u32>,
}

impl AnimationInfo {
    fn of(film: &Film) -> AnimationInfo {
        AnimationInfo {
            columns: film.columns,
            rows: film.rows,
            width: film.width,
            height: film.height,
            margin: film.margin,
            delays_ms: film.delays_ms.clone(),
        }
    }
}

/// What the grid needs to play an item's moving picture (an animated GIF,
/// WebP or PNG), or nothing if the item has none that can be played: it is
/// not one, is too large to play cheaply, has changed, or is online only.
/// Making the film reads the file; an online-only file is never opened.
///
/// `playing` names the tiles that are playing or about to, this one among
/// them. Films are made one at a time; an item that is no longer named by
/// the time its turn comes has scrolled away and gets nothing.
///
/// Waiting for a turn, and making the film, can take a moment. It is done
/// on a thread set aside for waiting, not on one of the few threads that
/// answer the window's other questions: a screenful of moving pictures
/// asking at once would otherwise hold all of those, and the tiles' names
/// and thumbnails would wait until every film was made.
#[tauri::command]
pub async fn get_animation(
    state: State<'_, AppState>,
    id: u32,
    playing: Vec<u32>,
) -> Result<Option<AnimationInfo>, String> {
    let thumbnailer = Arc::clone(state.thumbnailer.as_ref().map_err(Clone::clone)?);
    tauri::async_runtime::spawn_blocking(move || {
        thumbnailer
            .film_for_tile(id, &playing)
            .map(|film| film.as_deref().map(AnimationInfo::of))
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Everything the properties panel shows about one item, or nothing if the
/// item is no longer in the library. If the item's file has not been read
/// yet it is read now, unless its contents are online only: such a file is
/// never opened.
#[tauri::command(async)]
pub fn get_item_properties(
    state: State<'_, AppState>,
    id: u32,
) -> Result<Option<ItemProperties>, String> {
    state
        .metadata
        .as_ref()
        .map_err(Clone::clone)?
        .properties(id)
        .map_err(|error| error.to_string())
}

/// Opens a photo or video, the original file, in the program this
/// computer uses for that kind of file: what double-clicking it in the
/// file manager does. Only photos and videos of the library can be opened
/// this way, and only by their item number: the window never names a file.
///
/// Lightfolder reads nothing of the file for this; it hands the file's
/// name to the system. If the file is online only, the program that opens
/// it has the system fetch it, as it would when opened from the file
/// manager: opening it is the user's own doing.
#[tauri::command(async)]
pub fn open_original(state: State<'_, AppState>, id: u32) -> Result<(), String> {
    let file = library(&state)?
        .item_file(id)
        .map_err(|error| error.to_string())?;
    let Some((kind, path)) = file else {
        return Err("It is no longer in the library.".into());
    };
    // Asks the disk about the file, which opens and downloads nothing.
    if !path.is_file() {
        return Err(format!("{} is no longer there.", path.display()));
    }
    reveal::open_with_its_program(&path).map_err(|error| {
        eprintln!("could not open {}: {error}", path.display());
        could_not_open(kind)
    })
}

/// Opens the system's own Open With dialog for this photo or video.
/// Closing the dialog does nothing. Lightfolder does not list programs
/// and does not open the file. The item is a number, and the system is
/// the one that may fetch an online-only file, because this is the user's
/// own doing.
#[tauri::command(async)]
pub fn open_with(window: Window, state: State<'_, AppState>, id: u32) -> Result<(), String> {
    let file = library(&state)?
        .item_file(id)
        .map_err(|error| error.to_string())?;
    let Some((kind, path)) = file else {
        return Err("It is no longer in the library.".into());
    };
    if !path.is_file() {
        return Err(format!("{} is no longer there.", path.display()));
    }
    open_with_dialog(&window, &path).map_err(|error| {
        eprintln!(
            "could not open {} with a chosen program: {error}",
            path.display()
        );
        could_not_open(kind)
    })
}

/// Shows the system's Open with dialog. On Windows the Lightfolder window
/// is named as the owner, so the dialog opens in front of it. Closing the
/// dialog is not an error.
fn open_with_dialog(window: &Window, path: &Path) -> Result<(), String> {
    reveal::open_with_a_chosen_program(path, open_with_owner(window))
        .map(|_| ())
        .map_err(|error| error.to_string())
}

/// The window the Windows dialog belongs to, or zero when there is none.
/// Other systems have no such handle.
fn open_with_owner(window: &Window) -> isize {
    #[cfg(windows)]
    {
        window
            .hwnd()
            .map(|hwnd| hwnd.0 as isize)
            .unwrap_or_else(|error| {
                eprintln!("Open with will have no owner window ({error}).");
                0
            })
    }
    #[cfg(not(windows))]
    {
        let _ = window;
        0
    }
}

/// The file's path, as the file manager would show it, so it can be copied.
/// The file is not opened.
#[tauri::command]
pub fn item_path(state: State<'_, AppState>, id: u32) -> Result<String, String> {
    let file = library(&state)?
        .item_file(id)
        .map_err(|error| error.to_string())?;
    let Some((_, path)) = file else {
        return Err("It is no longer in the library.".into());
    };
    Ok(reveal::path_to_show(&path))
}

/// Copies the original files onto the clipboard, so a paste into Explorer
/// or Finder gets those files. One file or several. A file that is online
/// only is not opened, and so is not downloaded: it is left out. When every
/// chosen file is online only, nothing is copied and the sentence says so.
/// When some are on this computer, those are copied and the sentence says
/// what was left out.
///
/// Each item is named by its number. The window names no file.
#[tauri::command(async)]
pub fn copy_item(state: State<'_, AppState>, ids: Vec<u32>) -> Result<String, String> {
    if ids.is_empty() {
        return Err("Nothing was copied.".into());
    }
    let library = library(&state)?;
    let one = ids.len() == 1;
    let mut paths = Vec::new();
    let mut online_names = Vec::new();
    let mut missing = 0u32;
    let mut seen = HashSet::new();
    for id in ids {
        let file = library.item_file(id).map_err(|error| error.to_string())?;
        let Some((_, path)) = file else {
            if one {
                return Err("That item is no longer in the library.".into());
            }
            missing += 1;
            continue;
        };
        // Only the file's attributes are read, which downloads nothing.
        // The file itself is not opened.
        match on_disk(&RealDisk, &path) {
            OnDisk::OnlineOnly => {
                if seen.insert(path.clone()) {
                    online_names.push(file_name(&path));
                }
            }
            OnDisk::Here => {
                if seen.insert(path.clone()) {
                    paths.push(path);
                }
            }
            OnDisk::Gone => {
                if one {
                    return Err(format!("{} is no longer there.", path.display()));
                }
                missing += 1;
            }
        }
    }
    if paths.is_empty() {
        return copy_words(0, &online_names, missing);
    }
    clipboard::place(&paths)?;
    copy_words(paths.len(), &online_names, missing)
}

/// What the attributes say about a file, without opening it.
enum OnDisk {
    Here,
    OnlineOnly,
    Gone,
}

fn on_disk(disk: &impl Disk, path: &Path) -> OnDisk {
    match disk.is_cloud_only(path) {
        Ok(true) => OnDisk::OnlineOnly,
        Ok(false) => OnDisk::Here,
        Err(_) => OnDisk::Gone,
    }
}

/// The sentence after Copy. An error is the sentence when nothing was put
/// on the clipboard.
fn copy_words(copied: usize, online_names: &[String], missing: u32) -> Result<String, String> {
    if copied == 0 {
        return Err(refused(online_names, missing));
    }
    let mut sentence = if copied == 1 {
        "Copied the file.".to_owned()
    } else {
        format!("Copied {copied} files.")
    };
    push_left_out(&mut sentence, online_names, missing);
    Ok(sentence)
}

fn refused(online_names: &[String], missing: u32) -> String {
    if online_names.len() == 1 && missing == 0 {
        return online_only(&online_names[0]);
    }
    if !online_names.is_empty() && missing == 0 {
        return "These files are online only: OneDrive or iCloud keeps them, and they are not on this computer. Lightfolder never downloads a file by itself, so they were not copied.".to_owned();
    }
    if online_names.is_empty() {
        return if missing <= 1 {
            "That file is no longer there.".to_owned()
        } else {
            "Those files are no longer there.".to_owned()
        };
    }
    let mut sentence = String::from("Nothing was copied.");
    push_left_out(&mut sentence, online_names, missing);
    sentence
}

fn push_left_out(sentence: &mut String, online_names: &[String], missing: u32) {
    match online_names {
        [] => {}
        [name] => sentence.push_str(&format!(
            " {name} is online only, so it was not copied. Lightfolder does not download it."
        )),
        names => sentence.push_str(&format!(
            " {} are online only, so they were not copied. Lightfolder does not download them.",
            names.len()
        )),
    }
    if missing == 1 {
        sentence.push_str(" 1 is no longer there.");
    } else if missing > 1 {
        sentence.push_str(&format!(" {missing} are no longer there."));
    }
}

fn online_only(name: &str) -> String {
    format!(
        "{name} is online only: OneDrive or iCloud keeps it, and it is not on this computer. Lightfolder never downloads a file by itself, so it was not copied."
    )
}

fn could_not_open(kind: MediaKind) -> String {
    match kind {
        MediaKind::Video => "No program on this computer could be started to play it. Check that one is set to open this kind of video.",
        MediaKind::Photo => "No program on this computer could be started to show it. Check that one is set to open this kind of picture.",
    }
    .to_owned()
}

/// What came of "Save image as…".
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "outcome")]
pub enum SaveCopyResult {
    /// The user closed the save dialog without choosing.
    Cancelled,
    /// The copy is saved, under this name in this folder.
    Saved { name: String, folder: String },
}

/// Asks where to save a copy of a photo or video, with the system's save
/// dialog, and saves an exact copy of the original there. The original is
/// only read. A file that is online only is not downloaded. If the dialog
/// asks whether to replace a file and is told yes, that ordinary file is
/// replaced; a folder, a link, and the original itself are not. See
/// `lightfolder_core::copy`.
///
/// The item is named by its number, and the place by the user in the
/// system's dialog: the window names no file.
#[tauri::command(async)]
pub fn save_copy(
    window: Window,
    state: State<'_, AppState>,
    id: u32,
) -> Result<SaveCopyResult, String> {
    let file = library(&state)?
        .item_file(id)
        .map_err(|error| error.to_string())?;
    let Some((kind, original)) = file else {
        return Err("That item is no longer in the library.".into());
    };
    let name = file_name(&original);
    // Said before the dialog, not after the user has chosen a place. Only
    // the file's attributes are read, which downloads nothing.
    match RealDisk.is_cloud_only(&original) {
        Ok(true) => return Err(SaveError::CloudOnly.in_words(&name, &name)),
        Ok(false) => {}
        Err(_) => return Err(format!("{} is no longer there.", original.display())),
    }

    let mut dialog = window
        .dialog()
        .file()
        .set_parent(&window)
        .set_title(match kind {
            MediaKind::Video => "Save a copy of the video",
            MediaKind::Photo => "Save a copy of the photo",
        })
        .set_file_name(&name);
    let extension = original
        .extension()
        .map(|extension| extension.to_string_lossy().into_owned());
    if let Some(extension) = &extension {
        dialog = dialog.add_filter(kind_of_file(kind, extension), &[extension.as_str()]);
    }
    let Some(chosen) = dialog.blocking_save_file() else {
        return Ok(SaveCopyResult::Cancelled);
    };
    let chosen = chosen.into_path().map_err(|error| error.to_string())?;
    let destination = with_the_originals_ending(chosen, extension.as_deref());

    let cancel = state.begin_save();
    let progress_name = file_name(&destination);
    let report = |done, total| {
        let _ = window.emit(
            SAVE_PROGRESS,
            SaveProgress {
                name: progress_name.clone(),
                index: 1,
                count: 1,
                done,
                total,
            },
        );
    };
    let job = CopyJob {
        replace: true,
        cancelled: Some(&cancel),
        on_bytes: Some(&report),
    };
    copy::save_with(&RealDisk, &original, &destination, &job).map_err(|error| {
        if matches!(error, SaveError::Cancelled) {
            return error.in_words(&name, &progress_name);
        }
        eprintln!(
            "could not save a copy of {} as {}: {error:?}",
            original.display(),
            destination.display()
        );
        error.in_words(&name, &progress_name)
    })?;
    Ok(SaveCopyResult::Saved {
        name: progress_name,
        folder: destination
            .parent()
            .map(|folder| folder.display().to_string())
            .unwrap_or_default(),
    })
}

/// What came of saving every selected file into one folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "outcome")]
pub enum SaveSelectedResult {
    /// The user closed the folder picker without choosing.
    Cancelled,
    /// The copies that could be saved. `skipped` were already there or
    /// online only, and were left alone. `stopped` means Cancel was pressed.
    Done {
        folder: String,
        saved: u32,
        skipped: u32,
        stopped: bool,
    },
}

/// Asks for a folder and saves a copy of each selected photo or video into
/// it, under its own name. A name already in that folder is skipped, not
/// replaced. An online-only file is not downloaded.
#[tauri::command(async)]
pub fn save_selected(
    window: Window,
    state: State<'_, AppState>,
    ids: Vec<u32>,
) -> Result<SaveSelectedResult, String> {
    let Some(chosen) = window
        .dialog()
        .file()
        .set_parent(&window)
        .set_title("Save the selected files into a folder")
        .blocking_pick_folder()
    else {
        return Ok(SaveSelectedResult::Cancelled);
    };
    let folder = chosen.into_path().map_err(|error| error.to_string())?;
    if !folder.is_dir() {
        return Err("That folder is no longer there.".into());
    }

    let cancel = state.begin_save();
    let mut saved = 0u32;
    let mut skipped = 0u32;
    let count = ids.len() as u32;
    for (place, id) in ids.into_iter().enumerate() {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return Ok(SaveSelectedResult::Done {
                folder: folder.display().to_string(),
                saved,
                skipped,
                stopped: true,
            });
        }
        let file = library(&state)?
            .item_file(id)
            .map_err(|error| error.to_string())?;
        let Some((_, original)) = file else {
            skipped += 1;
            continue;
        };
        let name = file_name(&original);
        let destination = folder.join(&name);
        let index = place as u32 + 1;
        let report = |done, total| {
            let _ = window.emit(
                SAVE_PROGRESS,
                SaveProgress {
                    name: name.clone(),
                    index,
                    count,
                    done,
                    total,
                },
            );
        };
        let job = CopyJob {
            replace: false,
            cancelled: Some(&cancel),
            on_bytes: Some(&report),
        };
        match copy::save_with(&RealDisk, &original, &destination, &job) {
            Ok(()) => saved += 1,
            Err(SaveError::Cancelled) => {
                return Ok(SaveSelectedResult::Done {
                    folder: folder.display().to_string(),
                    saved,
                    skipped,
                    stopped: true,
                });
            }
            Err(SaveError::AlreadyThere | SaveError::CloudOnly) => skipped += 1,
            Err(error) => {
                eprintln!(
                    "could not save a copy of {} as {}: {error:?}",
                    original.display(),
                    destination.display()
                );
                return Err(format!(
                    "{}\n{saved} had already been saved.",
                    error.in_words(&name, &name)
                ));
            }
        }
    }
    Ok(SaveSelectedResult::Done {
        folder: folder.display().to_string(),
        saved,
        skipped,
        stopped: false,
    })
}

/// Stops the copy that is being written. Copies that already finished stay.
#[tauri::command]
pub fn cancel_save(state: State<'_, AppState>) {
    state.cancel_save();
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// What the save dialog calls the kind of file, as in "JPG image".
fn kind_of_file(kind: MediaKind, extension: &str) -> String {
    let what = match kind {
        MediaKind::Photo => "image",
        MediaKind::Video => "video",
    };
    format!("{} {what}", extension.to_uppercase())
}

/// The copy is the original's bytes, so it keeps the original's kind: a
/// name typed without the ending, or with another, has the ending added.
/// Otherwise the copy of a JPEG could be named as if it were something
/// else and then not open.
fn with_the_originals_ending(chosen: PathBuf, extension: Option<&str>) -> PathBuf {
    let Some(extension) = extension else {
        return chosen;
    };
    let same = chosen
        .extension()
        .is_some_and(|ending| ending.to_string_lossy().eq_ignore_ascii_case(extension));
    if same {
        return chosen;
    }
    let mut name = chosen.file_name().unwrap_or_default().to_os_string();
    name.push(".");
    name.push(extension);
    chosen.with_file_name(name)
}

/// Opens a folder in Explorer or Finder, so the folder's own contents are
/// what you see. The folder is not read. Named by its folder number, or by
/// the added folder and the path below it when the folder only holds other
/// folders. The window never names a path.
#[tauri::command(async)]
pub fn show_folder(
    state: State<'_, AppState>,
    folder_id: Option<i64>,
    library_folder_id: Option<i64>,
    rel_path: Option<String>,
) -> Result<(), String> {
    let Some(path) = library(&state)?
        .folder_directory_of(folder_id, library_folder_id, rel_path.as_deref())
        .map_err(|error| error.to_string())?
    else {
        return Err("That folder is no longer in the library.".into());
    };
    // The name is only checked to exist. Nothing inside the folder is opened,
    // so an online-only photo is not downloaded. Showing the folder is your
    // own action, as with Show in Explorer on a file.
    if std::fs::symlink_metadata(&path).is_err() {
        return Err(format!("{} is no longer there.", path.display()));
    }
    reveal::open_folder(&path).map_err(|error| {
        eprintln!("could not show {}: {error}", path.display());
        format!("{} could not be started.", reveal::FILE_MANAGER)
    })
}

/// Opens the folder a photo or video is in, in Explorer or Finder, with
/// the file selected. The file itself is not opened or read. Named by its
/// item number: the window never names a file.
#[tauri::command(async)]
pub fn show_in_folder(state: State<'_, AppState>, id: u32) -> Result<(), String> {
    let file = library(&state)?
        .item_file(id)
        .map_err(|error| error.to_string())?;
    let Some((_, path)) = file else {
        return Err("That item is no longer in the library.".into());
    };
    // Asked of the name itself, which downloads nothing.
    if std::fs::symlink_metadata(&path).is_err() {
        return Err(format!("{} is no longer there.", path.display()));
    }
    reveal::reveal(&path).map_err(|error| {
        eprintln!("could not show {}: {error}", path.display());
        format!("{} could not be started.", reveal::FILE_MANAGER)
    })
}

/// The web pages the About box links to. The window can ask for one of
/// these by name and for nothing else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WebPage {
    /// Where FFmpeg's source code can be downloaded.
    FfmpegSource,
    /// Lightfolder's own code, which holds the script that builds FFmpeg.
    LightfolderCode,
}

impl WebPage {
    fn address(self) -> &'static str {
        match self {
            WebPage::FfmpegSource => "https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz",
            WebPage::LightfolderCode => "https://github.com/andy2b2/Lightfolder",
        }
    }
}

/// Opens one of the About box's links in the computer's web browser.
#[tauri::command(async)]
pub fn open_web_page(page: WebPage) -> Result<(), String> {
    open::that_detached(page.address()).map_err(|error| {
        eprintln!("could not open {}: {error}", page.address());
        "No web browser could be started.".to_owned()
    })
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
    fn a_moving_picture_reaches_the_ui_in_the_agreed_shape() {
        let film = Film {
            jpeg: vec![0xFF, 0xD8],
            columns: 3,
            rows: 2,
            width: 320,
            height: 180,
            margin: 4,
            delays_ms: vec![100, 100, 40, 100, 250],
        };
        assert_eq!(
            serde_json::to_value(AnimationInfo::of(&film)).unwrap(),
            serde_json::json!({
                "columns": 3, "rows": 2, "width": 320, "height": 180, "margin": 4,
                "delaysMs": [100, 100, 40, 100, 250]
            })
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
                animated: true,
                seq: 41,
            },
            ThumbInfo {
                id: 8,
                state: ThumbState::Cloud,
                version: 0,
                animated: false,
                seq: 42,
            },
        ];
        assert_eq!(
            serde_json::to_value(tiles).unwrap(),
            serde_json::json!([
                {
                    "id": 7, "state": "ready", "version": 1_700_000_000_123u64,
                    "animated": true, "seq": 41
                },
                { "id": 8, "state": "cloud", "version": 0, "animated": false, "seq": 42 },
            ])
        );
        for (state, name) in [
            (ThumbState::ReadyCloud, "readyCloud"),
            (ThumbState::Pending, "pending"),
            (ThumbState::Failed, "failed"),
            (ThumbState::TooLarge, "tooLarge"),
            (ThumbState::Unsupported, "unsupported"),
        ] {
            assert_eq!(serde_json::to_value(state).unwrap(), name);
        }
        assert_eq!(
            serde_json::to_value(Progress { done: 3, total: 9 }).unwrap(),
            serde_json::json!({ "done": 3, "total": 9 })
        );
    }

    #[test]
    fn item_properties_reach_the_ui_in_the_agreed_shape() {
        use lightfolder_core::media::MediaKind;
        use lightfolder_core::metadata::{DateSource, DetailsState, Progress};

        let properties = ItemProperties {
            id: 7,
            name: "IMG_2041.jpg".into(),
            kind: MediaKind::Photo,
            folder: "/photos/2019/Lisbon".into(),
            size: 4_200_000,
            details: DetailsState::Read,
            date_ms: 1_552_399_509_000,
            date_source: DateSource::Taken,
            width: Some(4032),
            height: Some(3024),
            duration_ms: None,
            camera: Some("Canon EOS 5D Mark II".into()),
            lens: Some("EF24-105mm f/4L IS USM".into()),
            exposure_seconds: Some(0.004),
            f_number: Some(2.8),
            iso: Some(100),
            focal_length_mm: Some(50.0),
            latitude: Some(38.7223),
            longitude: Some(-9.1393),
        };
        assert_eq!(
            serde_json::to_value(properties).unwrap(),
            serde_json::json!({
                "id": 7,
                "name": "IMG_2041.jpg",
                "kind": "photo",
                "folder": "/photos/2019/Lisbon",
                "size": 4_200_000,
                "details": "read",
                "dateMs": 1_552_399_509_000i64,
                "dateSource": "taken",
                "width": 4032,
                "height": 3024,
                "durationMs": null,
                "camera": "Canon EOS 5D Mark II",
                "lens": "EF24-105mm f/4L IS USM",
                "exposureSeconds": 0.004,
                "fNumber": 2.8,
                "iso": 100,
                "focalLengthMm": 50.0,
                "latitude": 38.7223,
                "longitude": -9.1393,
            })
        );
        for (state, name) in [
            (DetailsState::Cloud, "cloud"),
            (DetailsState::Unreadable, "unreadable"),
        ] {
            assert_eq!(serde_json::to_value(state).unwrap(), name);
        }
        for (source, name) in [
            (DateSource::Recorded, "recorded"),
            (DateSource::Modified, "modified"),
        ] {
            assert_eq!(serde_json::to_value(source).unwrap(), name);
        }
        assert_eq!(
            serde_json::to_value(Progress { done: 3, total: 9 }).unwrap(),
            serde_json::json!({ "done": 3, "total": 9 })
        );
    }

    #[test]
    fn save_results_reach_the_ui_in_the_agreed_shape() {
        let results = [
            SaveCopyResult::Cancelled,
            SaveCopyResult::Saved {
                name: "IMG_2041.jpg".into(),
                folder: "/home/andrew/Desktop".into(),
            },
        ];
        assert_eq!(
            serde_json::to_value(results).unwrap(),
            serde_json::json!([
                { "outcome": "cancelled" },
                { "outcome": "saved", "name": "IMG_2041.jpg", "folder": "/home/andrew/Desktop" },
            ])
        );
    }

    #[test]
    fn a_copy_keeps_the_originals_ending() {
        // Compared as paths, not as words: Windows writes the folder's
        // separator the other way round.
        let ending =
            |chosen: &str, extension| with_the_originals_ending(PathBuf::from(chosen), extension);
        let path = PathBuf::from;
        assert_eq!(
            ending("out/holiday.jpg", Some("jpg")),
            path("out/holiday.jpg")
        );
        // Capitals are not a different kind of file.
        assert_eq!(
            ending("out/holiday.JPG", Some("jpg")),
            path("out/holiday.JPG")
        );
        assert_eq!(ending("out/holiday", Some("jpg")), path("out/holiday.jpg"));
        assert_eq!(
            ending("out/holiday.png", Some("jpg")),
            path("out/holiday.png.jpg")
        );
        assert_eq!(
            ending("out/2019.03 Lisbon", Some("MOV")),
            path("out/2019.03 Lisbon.MOV")
        );
        assert_eq!(ending("out/holiday", None), path("out/holiday"));
    }

    #[test]
    fn the_save_dialog_names_the_kind_of_file() {
        assert_eq!(kind_of_file(MediaKind::Photo, "jpg"), "JPG image");
        assert_eq!(kind_of_file(MediaKind::Video, "mov"), "MOV video");
    }

    #[test]
    fn the_about_boxs_links_are_asked_for_by_name() {
        let page: WebPage = serde_json::from_str(r#""ffmpegSource""#).unwrap();
        assert_eq!(page, WebPage::FfmpegSource);
        let page: WebPage = serde_json::from_str(r#""lightfolderCode""#).unwrap();
        assert_eq!(page, WebPage::LightfolderCode);
        assert!(serde_json::from_str::<WebPage>(r#""https://example.com""#).is_err());
    }

    // The About box says where FFmpeg's source is. That must be the very
    // source the helper program is built from.
    #[test]
    fn the_ffmpeg_source_linked_to_is_the_one_the_helper_is_built_from() {
        let script = include_str!("../../scripts/ffmpeg/build.sh");
        let version = script
            .lines()
            .find_map(|line| line.strip_prefix("VERSION="))
            .expect("build.sh names FFmpeg's version");
        assert_eq!(
            WebPage::FfmpegSource.address(),
            format!("https://ffmpeg.org/releases/ffmpeg-{version}.tar.xz")
        );
        assert!(
            script.contains("SOURCE_URL=\"https://ffmpeg.org/releases/ffmpeg-$VERSION.tar.xz\"")
        );
    }

    // The helper is installed beside the app's own program.
    #[test]
    fn the_video_helper_is_part_of_the_installed_app() {
        assert_eq!(
            tauri_config()["bundle"]["externalBin"],
            serde_json::json!(["binaries/lightfolder-ffmpeg"])
        );
    }

    // The window may load pictures from the thumbnail address and the
    // address moving pictures play from, and nowhere else outside the app
    // itself.
    #[test]
    fn the_window_may_load_thumbnails_and_moving_pictures() {
        let csp = tauri_config()["app"]["security"]["csp"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(
            csp.contains(
                "img-src 'self' thumb: http://thumb.localhost anim: http://anim.localhost view: http://view.localhost;"
            ),
            "{csp}"
        );
    }

    // The data folder is named after this ID, so changing it would orphan
    // every user's index (v1 plan, section 5).
    #[test]
    fn app_id_is_the_one_the_data_folder_depends_on() {
        assert_eq!(tauri_config()["identifier"], "com.lightfolder.desktop");
    }

    #[test]
    fn copy_names_what_landed_and_what_was_left_out() {
        let holiday = "holiday.jpg".to_owned();
        assert_eq!(copy_words(1, &[], 0).unwrap(), "Copied the file.");
        assert_eq!(copy_words(2, &[], 0).unwrap(), "Copied 2 files.");
        assert_eq!(
            copy_words(2, std::slice::from_ref(&holiday), 0).unwrap(),
            "Copied 2 files. holiday.jpg is online only, so it was not copied. Lightfolder does not download it."
        );
        assert_eq!(
            copy_words(1, &["a.jpg".to_owned(), "b.jpg".to_owned()], 1).unwrap(),
            "Copied the file. 2 are online only, so they were not copied. Lightfolder does not download them. 1 is no longer there."
        );
        let refused = copy_words(0, &[holiday], 0).unwrap_err();
        assert!(refused.contains("holiday.jpg is online only"), "{refused}");
        assert!(refused.contains("not copied"), "{refused}");
        assert_eq!(
            copy_words(0, &["a.jpg".to_owned(), "b.jpg".to_owned()], 0).unwrap_err(),
            "These files are online only: OneDrive or iCloud keeps them, and they are not on this computer. Lightfolder never downloads a file by itself, so they were not copied."
        );
        assert_eq!(
            copy_words(0, &[], 2).unwrap_err(),
            "Those files are no longer there."
        );
        let mixed = copy_words(0, &["cloud.jpg".to_owned()], 1).unwrap_err();
        assert!(mixed.starts_with("Nothing was copied."), "{mixed}");
        assert!(mixed.contains("cloud.jpg is online only"), "{mixed}");
        assert!(mixed.contains("1 is no longer there"), "{mixed}");
    }

    /// Asking whether a file is online only reads attributes. It does not
    /// open the file, so an online-only file is not downloaded.
    #[test]
    fn telling_an_online_only_file_does_not_open_it() {
        use std::sync::atomic::{AtomicBool, Ordering};

        struct NeverOpen {
            opened: AtomicBool,
        }

        impl Disk for NeverOpen {
            fn open(&self, _path: &Path) -> std::io::Result<lightfolder_core::disk::Opened> {
                self.opened.store(true, Ordering::Relaxed);
                Err(std::io::Error::other("copy opened a file"))
            }

            fn is_cloud_only(&self, path: &Path) -> std::io::Result<bool> {
                if path.ends_with("gone.jpg") {
                    return Err(std::io::Error::new(std::io::ErrorKind::NotFound, "gone"));
                }
                Ok(path.ends_with("cloud.jpg"))
            }
        }

        let disk = NeverOpen {
            opened: AtomicBool::new(false),
        };
        assert!(matches!(
            on_disk(&disk, Path::new("/Pictures/cloud.jpg")),
            OnDisk::OnlineOnly
        ));
        assert!(matches!(
            on_disk(&disk, Path::new("/Pictures/here.jpg")),
            OnDisk::Here
        ));
        assert!(matches!(
            on_disk(&disk, Path::new("/Pictures/gone.jpg")),
            OnDisk::Gone
        ));
        assert!(!disk.opened.load(Ordering::Relaxed));
    }
}
