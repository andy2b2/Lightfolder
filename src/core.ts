// The complete list of things the UI can ask the core (the Rust half) to do.
// The UI never touches the disk itself; everything goes through this file.
// `src-tauri/src/commands.rs` is the matching list on the core's side.

import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export interface AppInfo {
  name: string;
  version: string;
}

export type ScanStatus =
  | { state: "scanning"; filesFound: number }
  | { state: "done" }
  | { state: "failed"; message: string };

/** A folder that has photos or videos directly inside it. */
export interface Folder {
  id: number;
  /** Path below the library folder, with "/" between names. Empty for the library folder itself. */
  relPath: string;
  itemCount: number;
  /**
   * The date the folder is listed under in the "By date" list: the date of
   * its newest photo or video, as wall-clock milliseconds (see
   * `ItemProperties.dateMs`). Dates in the future, from a camera whose
   * clock was set wrong, are passed over.
   */
  dateMs: number | null;
  /**
   * The newest modified time of a file in this folder, in nanoseconds, as
   * the index has it. Absent in a snapshot from before this was sent, which
   * counts as 0. Nothing is opened to learn it.
   */
  modifiedNs?: number;
  /** This folder is hidden, and so is everything inside it. */
  hidden?: boolean;
}

/** A folder the user added to the library. Its subfolders are included. */
export interface LibraryFolder {
  id: number;
  path: string;
  name: string;
  itemCount: number;
  /** Absent means watch always, which is how a folder starts. */
  watch?: boolean;
  /** The folder could not be listed. Nothing was removed. */
  offline?: boolean;
  /**
   * How a watched folder is kept current. "timed" is a network share,
   * checked every 15 minutes. Absent in older snapshots.
   */
  pace?: "live" | "timed";
  /** A star or a hide could not be written into the folder. */
  marksInIndexOnly?: boolean;
  scan: ScanStatus;
  folders: Folder[];
}

export interface Library {
  libraryFolders: LibraryFolder[];
  totalItems: number;
}

export type AddFolderResult =
  | { outcome: "cancelled" }
  | { outcome: "added"; libraryFolderId: number }
  | { outcome: "alreadyInLibrary"; libraryFolderId: number };

/** A set of items the grid can show. */
export type View = { kind: "all" } | { kind: "folder"; folderId: number };

export interface Sort {
  /**
   * `date` is the date taken; for a video, its recording date; for a file
   * that holds neither, its modified time.
   */
  by: "date" | "name" | "size";
  descending: boolean;
}

/** What a tile shows about one item. */
export interface ItemDetails {
  id: number;
  name: string;
  kind: "photo" | "video";
  /**
   * A video's length in milliseconds, or `null` until it is known: it is
   * found when the file's details are read or its thumbnail is made.
   */
  durationMs: number | null;
  /** Absent until the core says. A missing value is not starred and not hidden. */
  starred?: boolean;
  hidden?: boolean;
}

/**
 * What a tile shows in place of, or as, its thumbnail.
 *
 * - `ready`: the thumbnail can be loaded from `thumbnailUrl`.
 * - `pending`: it is being made; "thumbnails-changed" will say when.
 * - `failed`: the file could not be read as a picture, or no frame could
 *   be had from the video.
 * - `tooLarge`: the picture is too large for the memory limit.
 * - `readyCloud`: as `ready`, and the file's contents have since become
 *   online only. The tile keeps its thumbnail and gains a small cloud.
 * - `cloud`: the file's contents are online only (OneDrive, iCloud).
 *   Lightfolder never downloads it; the thumbnail is made once the file is
 *   on this computer.
 * - `unsupported`: a kind of file that cannot have a thumbnail as things
 *   stand: a video, an iPhone HEIC photo or another kind that the helper
 *   program opens, when the helper is missing.
 */
export type ThumbState =
  | "ready"
  | "readyCloud"
  | "pending"
  | "failed"
  | "tooLarge"
  | "cloud"
  | "unsupported";

export interface ThumbInfo {
  id: number;
  state: ThumbState;
  /**
   * Different for each thumbnail an item has had. 0 unless `ready` or
   * `readyCloud`.
   */
  version: number;
  /**
   * The file is a moving picture (an animated GIF, WebP or PNG) small
   * enough to play in its tile; see `getAnimation`. Only ever true when
   * `ready`.
   */
  animated: boolean;
  /**
   * Goes up with everything the core says about thumbnails. An answer to
   * `requestThumbnails` and the news from `onThumbnailsChanged` can arrive
   * in either order; of two things said about one item, the one with the
   * higher number is the newer.
   */
  seq: number;
}

/** How far the background thumbnail work has got. */
export interface ThumbnailProgress {
  done: number;
  total: number;
}

/** How far the background reading of what is inside each file has got. */
export interface DetailsProgress {
  done: number;
  total: number;
}

/**
 * Everything the properties panel shows about one item. What the file does
 * not say is `null`.
 */
export interface ItemProperties {
  id: number;
  name: string;
  kind: "photo" | "video";
  /** The full path of the folder the file is in. */
  folder: string;
  /** In bytes. */
  size: number;
  /**
   * - `read`: the file has been read.
   * - `cloud`: its contents are online only (OneDrive, iCloud). Lightfolder
   *   never downloads it, so nothing from inside the file is known.
   * - `unreadable`: it could not be opened just now.
   */
  details: "read" | "cloud" | "unreadable";
  /**
   * The date the item is sorted by, as the clock on the wall showed it:
   * milliseconds from the start of 1970 to that date and time of day, with
   * no time zone. Show it with `formatDateTime`.
   */
  dateMs: number;
  /**
   * Where that date came from: the date `taken` written by the camera, the
   * date a video was `recorded`, or the file's `modified` time because the
   * file holds no date of its own (or has not been read).
   */
  dateSource: "taken" | "recorded" | "modified";
  /** In pixels, the right way up. */
  width: number | null;
  height: number | null;
  /** A video's length in milliseconds. */
  durationMs: number | null;
  camera: string | null;
  lens: string | null;
  exposureSeconds: number | null;
  fNumber: number | null;
  iso: number | null;
  focalLengthMm: number | null;
  /** In degrees; north and east are positive. */
  latitude: number | null;
  longitude: number | null;
}

export function getAppInfo(): Promise<AppInfo> {
  return invoke<AppInfo>("app_info");
}

export function getLibrary(): Promise<Library> {
  return invoke<Library>("get_library");
}

/**
 * What was remembered about how the window was left, by name. Each value
 * is text that `settings.ts` reads.
 */
export function getSettings(): Promise<Record<string, string>> {
  return invoke<Record<string, string>>("get_settings");
}

/** Remembers one thing about how the window was left, for next time. */
export function rememberSetting(name: string, value: string): Promise<void> {
  return invoke<void>("remember_setting", { name, value });
}

/** How hard background work may run, and how far those sliders go. */
export interface BackgroundLimits {
  processors: number;
  memoryMb: number;
  maxProcessors: number;
  minMemoryMb: number;
  maxMemoryMb: number;
  /** The processor and memory caps are off. The sliders stay as they were. */
  unlimited: boolean;
}

/** The allowance thumbnail making, scans, and reading details share. */
export function getBackgroundLimits(): Promise<BackgroundLimits> {
  return invoke<BackgroundLimits>("get_background_limits");
}

/** Shows the system's folder picker and adds the chosen folder. */
export function addFolder(): Promise<AddFolderResult> {
  return invoke<AddFolderResult>("add_folder");
}

/** Scan once (`false`) or watch always (`true`). */
export function setLibraryFolderWatch(
  libraryFolderId: number,
  watch: boolean,
): Promise<void> {
  return invoke<void>("set_library_folder_watch", { libraryFolderId, watch });
}

/** Lists a library folder again now. */
export function rescanLibraryFolder(libraryFolderId: number): Promise<void> {
  return invoke<void>("rescan_library_folder", { libraryFolderId });
}

/** A folder directly inside an added folder, or inside one of those. */
export interface ChildFolder {
  name: string;
  /** Path below the added folder, with "/" between names. */
  relPath: string;
  /** This folder and everything inside it are in the library. */
  included: boolean;
  /** Included, and a folder inside it has been left out. */
  partial: boolean;
}

/**
 * The folders directly inside an added folder, or inside one folder of it.
 * `relPath` is empty for the added folder itself. Only names are read, so a
 * file that is online only is not downloaded.
 */
export function listChildFolders(
  libraryFolderId: number,
  relPath: string,
): Promise<ChildFolder[]> {
  return invoke<ChildFolder[]>("list_child_folders", { libraryFolderId, relPath });
}

/**
 * Includes a folder inside one that was added, or leaves it out. Leaving it
 * out forgets it here and does not delete or change anything on disk.
 */
export function setFolderIncluded(
  libraryFolderId: number,
  relPath: string,
  included: boolean,
): Promise<void> {
  return invoke<void>("set_folder_included", { libraryFolderId, relPath, included });
}

/** Stars or unstars items. Nothing on disk is changed. */
export function setStarred(ids: number[], starred: boolean): Promise<void> {
  return invoke<void>("set_starred", { ids, starred });
}

/** Hides or shows items. Nothing on disk is changed. */
export function setHidden(ids: number[], hidden: boolean): Promise<void> {
  return invoke<void>("set_hidden", { ids, hidden });
}

/** Hides or shows a folder and everything inside it. */
export function setFolderHidden(folderId: number, hidden: boolean): Promise<void> {
  return invoke<void>("set_folder_hidden", { folderId, hidden });
}

/** A move, split, or merge the window is about to ask for. */
export type MoveAsk =
  | { kind: "intoFolder"; ids: number[]; folderId: number }
  | { kind: "newFolder"; ids: number[]; name: string }
  | { kind: "merge"; sourceFolderId: number; destFolderId: number };

/** What the dialog shows before anything is moved. */
export interface MovePreview {
  sentence: string;
  count: number;
  renamed: number;
  /** Set when the move must not start. `sentence` says why. */
  blocked: string | null;
}

/** What a move, or an undo, did. */
export interface MoveDone {
  moved: number;
  skipped: number;
  sentence: string;
}

/** The sentence for a move. Nothing is changed. */
export function previewMove(ask: MoveAsk): Promise<MovePreview> {
  return invoke<MovePreview>("preview_move", { ask });
}

/** Moves the files the preview described. */
export function commitMove(ask: MoveAsk): Promise<MoveDone> {
  return invoke<MoveDone>("commit_move", { ask });
}

/** Puts the latest move back, or `null` when there is nothing to undo. */
export function undoMove(): Promise<MoveDone | null> {
  return invoke<MoveDone | null>("undo_move");
}

/** The sentence for renaming one file. Nothing is changed. */
export function previewRename(id: number, name: string): Promise<MovePreview> {
  return invoke<MovePreview>("preview_rename", { id, name });
}

/** Renames the file the preview described. */
export function commitRename(id: number, name: string): Promise<MoveDone> {
  return invoke<MoveDone>("commit_rename", { id, name });
}

/** What the dialog shows before anything is deleted. */
export interface DeletePreview {
  sentence: string;
  count: number;
  blocked: string | null;
}

/** What a confirmed delete did. */
export interface DeleteDone {
  deleted: number;
  skipped: number;
  sentence: string;
  /** The items that went to the bin, so the grid can drop them at once. */
  removed: number[];
}

/** One piece of a batch name, in the order the person arranged them. */
export type NamePiece =
  | { kind: "text"; text: string }
  | { kind: "date" }
  | { kind: "counter" }
  | { kind: "original" };

/** One row of the table shown before a batch rename. */
export interface BatchName {
  id: number;
  oldName: string;
  newName: string;
  problem: string | null;
}

/** The table, and why the rename must wait when it must. */
export interface BatchPreview {
  rows: BatchName[];
  sentence: string;
  blocked: string | null;
}

/** The table for renaming several files. Nothing is changed. */
export function previewBatchRename(
  ids: number[],
  pieces: NamePiece[],
): Promise<BatchPreview> {
  return invoke<BatchPreview>("preview_batch_rename", { ids, pieces });
}

/** Renames the files the table described. */
export function commitBatchRename(
  ids: number[],
  pieces: NamePiece[],
): Promise<MoveDone> {
  return invoke<MoveDone>("commit_batch_rename", { ids, pieces });
}

/** Which way a photo turns. Right is clockwise. */
export type Turn = "right" | "left";

/** What the dialog shows before a turn. */
export interface RotatePreview {
  sentence: string;
  blocked: string | null;
  count: number;
}

/** The sentence for turning photos. Nothing is changed. */
export function previewRotate(ids: number[], turn: Turn): Promise<RotatePreview> {
  return invoke<RotatePreview>("preview_rotate", { ids, turn });
}

/** What an export did. */
export type ExportResult =
  | { outcome: "cancelled" }
  | {
      outcome: "done";
      folder: string;
      saved: number;
      skipped: number;
      stopped: boolean;
      sentence: string;
    };

/** A Live Photo movie in the selection, recognised from the index alone. */
export interface LivePhotoExport {
  id: number;
  name: string;
  durationMs: number | null;
  /** The furthest moment the slider may choose, in milliseconds. */
  maxMs: number;
  offline: boolean;
  /** A still with the same name is already listed in that folder. */
  paired: boolean;
}

/** One frame of a Live Photo, for the slider in Export. */
export interface LiveFrame {
  state: "ok" | "cloud" | "failed";
  durationMs: number | null;
  /** JPEG bytes as base64, when `state` is `ok`. */
  jpeg: string | null;
}

/** Which frame of a Live Photo to write. `atMs` is how far into the movie. */
export interface FrameChoice {
  id: number;
  atMs: number;
}

/**
 * The Live Photo movies among the selection. A file that is online only
 * is marked and not opened.
 */
export function livePhotosForExport(ids: number[]): Promise<LivePhotoExport[]> {
  return invoke<LivePhotoExport[]>("live_photos_for_export", { ids });
}

/**
 * One frame of a Live Photo. An ordinary video is refused. An online-only
 * file is not opened.
 */
export function livePhotoFrame(id: number, atMs: number): Promise<LiveFrame> {
  return invoke<LiveFrame>("live_photo_frame", { id, atMs });
}

/** Asks for a folder and writes a smaller JPEG of each selected photo. */
export function exportPhotos(
  ids: number[],
  side: number,
  quality: number,
  frames: FrameChoice[] = [],
): Promise<ExportResult> {
  return invoke<ExportResult>("export_photos", { ids, side, quality, frames });
}

/** Turns the photos the preview described. */
export function commitRotate(ids: number[], turn: Turn): Promise<MoveDone> {
  return invoke<MoveDone>("commit_rotate", { ids, turn });
}

/** The sentence for deleting files. Nothing is deleted. */
export function previewDelete(ids: number[]): Promise<DeletePreview> {
  return invoke<DeletePreview>("preview_delete", { ids });
}

/** Sends the files the preview described to the Recycle Bin or Trash. */
export function commitDelete(ids: number[]): Promise<DeleteDone> {
  return invoke<DeleteDone>("commit_delete", { ids });
}

/** What the dialog shows before a folder is deleted. Nothing is deleted. */
export interface FolderDeletePreview {
  sentence: string;
  name: string;
  path: string;
  count: number;
  blocked: string | null;
}

/**
 * A folder to delete from disk. A folder number is one the library lists.
 * A library folder plus the path below it is a folder that only holds
 * other folders.
 */
export type FolderDeleteTarget =
  | { folderId: number }
  | { libraryFolderId: number; relPath: string };

/** The sentence for deleting one folder. Nothing is deleted. */
export function previewDeleteFolder(target: FolderDeleteTarget): Promise<FolderDeletePreview> {
  return invoke<FolderDeletePreview>("preview_delete_folder", target);
}

/** Sends one folder to the Recycle Bin or Trash. Nothing is removed for good. */
export function commitDeleteFolder(target: FolderDeleteTarget): Promise<DeleteDone> {
  return invoke<DeleteDone>("commit_delete_folder", target);
}

/** What the dialog shows before a folder is renamed. Nothing is renamed. */
export interface FolderRenamePreview {
  sentence: string;
  name: string;
  path: string;
  blocked: string | null;
}

/** What a folder rename did. `renamed` is false when nothing changed. */
export interface FolderRenameDone {
  sentence: string;
  renamed: boolean;
  libraryFolderId: number | null;
  oldRel: string;
  newRel: string;
}

/**
 * A folder to rename. A folder number is one the library lists.
 * A library folder plus the path below it is a folder that only holds
 * other folders.
 */
export type FolderRenameTarget = FolderDeleteTarget;

/** The sentence for renaming one folder. Nothing is renamed. */
export function previewRenameFolder(
  target: FolderRenameTarget,
  name: string,
): Promise<FolderRenamePreview> {
  return invoke<FolderRenamePreview>("preview_rename_folder", { ...target, name });
}

/** Renames one folder in its parent. Photos in it keep their marks. */
export function commitRenameFolder(
  target: FolderRenameTarget,
  name: string,
): Promise<FolderRenameDone> {
  return invoke<FolderRenameDone>("commit_rename_folder", { ...target, name });
}

/** Makes the app forget a library folder. Nothing on disk is touched. */
export function removeLibraryFolder(libraryFolderId: number): Promise<void> {
  return invoke<void>("remove_library_folder", { libraryFolderId });
}

export type MediaChoice = "all" | "photos" | "videos";

/** Landscape, portrait, or square, after the camera's turn. */
export type ShapeChoice = "any" | "landscape" | "portrait" | "square";

/** What the top bar is narrowing the open view to. */
export interface ViewFilter {
  media: MediaChoice;
  starredOnly: boolean;
  geotaggedOnly: boolean;
  /** Inclusive wall-clock milliseconds. Null leaves that end open. */
  dateFromMs: number | null;
  dateToMs: number | null;
  /** Inclusive file size, in bytes. Null leaves that end open. */
  sizeFrom: number | null;
  sizeTo: number | null;
  /** Type-menu ids. Empty means every kind. */
  kinds: string[];
  orientation: ShapeChoice;
  /** A piece of the file name. Empty means every name. */
  filename: string;
}

export const OPEN_FILTER: ViewFilter = {
  media: "all",
  starredOnly: false,
  geotaggedOnly: false,
  dateFromMs: null,
  dateToMs: null,
  sizeFrom: null,
  sizeTo: null,
  kinds: [],
  orientation: "any",
  filename: "",
};

/** One kind the Type menu can offer. */
export interface PresentKind {
  id: string;
  label: string;
  count: number;
}

/** What Type and Size need in order to draw. */
export interface FilterFacts {
  kinds: PresentKind[];
  smallest: number;
  largest: number;
}

/** One folder's items inside a continuous list, before the window reorders folders. */
export interface FolderRun {
  folderId: number;
  /** Where this folder's first item sits in `ids`. */
  start: number;
  count: number;
}

/**
 * Reads the bytes from `get_continuous_items`: how many folders, then each
 * folder's number and count, then the item numbers folder by folder.
 */
export function decodeContinuous(bytes: Uint8Array): {
  ids: Uint32Array;
  runs: FolderRun[];
} {
  if (bytes.byteLength < 4) return { ids: new Uint32Array(), runs: [] };
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const sectionCount = view.getUint32(0, true);
  const headerBytes = 4 + sectionCount * 8;
  if (headerBytes > bytes.byteLength || sectionCount > bytes.byteLength) {
    throw new Error("The list of folders was incomplete.");
  }
  const runs: FolderRun[] = [];
  let start = 0;
  for (let index = 0; index < sectionCount; index++) {
    const at = 4 + index * 8;
    const folderId = view.getUint32(at, true);
    const count = view.getUint32(at + 4, true);
    runs.push({ folderId, start, count });
    start += count;
  }
  const idBytes = bytes.byteLength - headerBytes;
  if (idBytes !== start * 4) {
    throw new Error("The list of photos was the wrong length.");
  }
  const ids = new Uint32Array(start);
  for (let index = 0; index < start; index++) {
    ids[index] = view.getUint32(headerBytes + index * 4, true);
  }
  return { ids, runs };
}

/**
 * Every folder's items. Each folder is sorted on its own. The bytes are
 * read by `decodeContinuous`. The window then puts the folders into the
 * order of the folder list.
 */
export async function getContinuousItems(
  sort: Sort,
  showHidden = false,
  filter: ViewFilter = OPEN_FILTER,
): Promise<{ ids: Uint32Array; runs: FolderRun[] }> {
  const answer = await invoke<ArrayBuffer | number[]>("get_continuous_items", {
    sort,
    showHidden,
    filter,
  });
  const bytes =
    answer instanceof ArrayBuffer
      ? new Uint8Array(answer)
      : Uint8Array.from(answer);
  return decodeContinuous(bytes);
}

/** One folder or file found by name. */
export interface NameHit {
  kind: "folder" | "file";
  /** The folder's number, or the file's. */
  id: number;
  name: string;
  /** Where it sits, for the line under the name. */
  place: string;
  /** The folder a file is in, or the folder the grid opens. */
  folderId: number;
  libraryFolderId: number;
  /** Path below the added folder. For a file, its folder's path. */
  relPath: string;
  /**
   * The folder the grid scrolls to. For a folder that only holds other
   * folders, the first folder inside it that has photos.
   */
  jumpFolderId: number | null;
}

/**
 * Folders and files whose names match `query`, best first, folders first.
 * Reads the index only. Nothing on disk is opened.
 */
export function searchNames(query: string, showHidden: boolean): Promise<NameHit[]> {
  return invoke<NameHit[]>("search_names", { query, showHidden });
}

/** The kinds present, and the smallest and largest file. The index only. */
export function getFilterFacts(
  showHidden: boolean,
  filter: ViewFilter,
): Promise<FilterFacts> {
  return invoke<FilterFacts>("get_filter_facts", { showHidden, filter });
}

/**
 * The item numbers of everything in a view, in the order asked for.
 * They arrive as raw bytes, four per item, so a view of 50,000 items is
 * 200 KB and needs no parsing.
 */
export async function getViewItems(
  view: View,
  sort: Sort,
  showHidden = false,
  filter: ViewFilter = OPEN_FILTER,
): Promise<Uint32Array> {
  const answer = await invoke<ArrayBuffer | number[]>("get_view_items", {
    view,
    sort,
    showHidden,
    filter,
  });
  // Raw bytes normally arrive as an ArrayBuffer. If the web engine refuses
  // the fast route, Tauri falls back to sending them as a list of numbers,
  // one per byte.
  const bytes =
    answer instanceof ArrayBuffer
      ? new Uint8Array(answer)
      : Uint8Array.from(answer);
  return new Uint32Array(bytes.buffer, bytes.byteOffset, bytes.byteLength / 4);
}

/** Details of the given items. Items that no longer exist are left out. */
export function getItemDetails(ids: number[]): Promise<ItemDetails[]> {
  return invoke<ItemDetails[]>("get_item_details", { ids });
}

/**
 * Tells the core which tiles the window is showing: `visible` are on screen,
 * `nearby` are just off it, and `folderId` is the open folder, if one is.
 * The answer says what each tile should show now. Thumbnails still to be
 * made are started, the visible ones first, and announced through
 * `onThumbnailsChanged`. Tiles asked for last time and not this time are
 * dropped from the core's queue. Items that no longer exist are left out.
 */
export function requestThumbnails(
  visible: number[],
  nearby: number[],
  folderId: number | null,
): Promise<ThumbInfo[]> {
  return invoke<ThumbInfo[]>("request_thumbnails", {
    visible,
    nearby,
    folderId,
  });
}

/**
 * Everything the properties panel shows about one item, or `null` if it is
 * no longer in the library. If the item's file has not been read yet the
 * core reads it now, unless its contents are online only.
 */
export function getItemProperties(id: number): Promise<ItemProperties | null> {
  return invoke<ItemProperties | null>("get_item_properties", { id });
}

/**
 * Opens a photo or video, the original file, in the program the computer
 * uses for that kind of file: what double-clicking it in Explorer or
 * Finder does. Fails, with a sentence to show, if the file has gone or no
 * program could be started.
 */
export function openOriginal(id: number): Promise<void> {
  return invoke<void>("open_original", { id });
}

/**
 * The file's path, as the file manager would show it. The file is not opened.
 */
export function itemPath(id: number): Promise<string> {
  return invoke<string>("item_path", { id });
}

/**
 * Copies the original files onto the clipboard, so a paste into Explorer
 * or Finder gets those files. One file or several. Resolves with a sentence
 * to show. Fails with a sentence when it cannot, including when every file
 * is online only. An online-only file is not downloaded.
 */
export function copyItem(ids: number[]): Promise<string> {
  return invoke<string>("copy_item", { ids });
}

/** Copies that path. Fails with a sentence when it cannot. */
export async function copyFullPath(id: number): Promise<void> {
  const path = await itemPath(id);
  const write = navigator.clipboard?.writeText;
  if (!write) throw new Error("The path could not be copied.");
  try {
    await write.call(navigator.clipboard, path);
  } catch {
    throw new Error("The path could not be copied.");
  }
}

/** Opens the system's own Open With dialog for this photo or video. */
export function openWith(id: number): Promise<void> {
  return invoke<void>("open_with", { id });
}

/** What came of "Save image as…". */
export type SaveCopyResult =
  | { outcome: "cancelled" }
  /** The copy is saved, under this name in this folder. */
  | { outcome: "saved"; name: string; folder: string };

/**
 * Asks where to save a copy of a photo or video, with the system's save
 * dialog, and saves an exact copy of the original there. The original is
 * only read. If the dialog asks whether to replace a file and is told yes,
 * that file is replaced. A file that is online only is not downloaded.
 * Fails with a sentence to show.
 */
export function saveCopy(id: number): Promise<SaveCopyResult> {
  return invoke<SaveCopyResult>("save_copy", { id });
}

/** What came of saving every selected file into one folder. */
export type SaveSelectedResult =
  | { outcome: "cancelled" }
  | {
      outcome: "done";
      folder: string;
      saved: number;
      skipped: number;
      stopped: boolean;
    };

/**
 * Asks for a folder and saves a copy of each selected file into it, under
 * its own name. A name already there is skipped, not replaced.
 */
export function saveSelected(ids: number[]): Promise<SaveSelectedResult> {
  return invoke<SaveSelectedResult>("save_selected", { ids });
}

/** How far the copy being written has got. */
export interface SaveProgress {
  name: string;
  index: number;
  count: number;
  done: number;
  total: number;
}

/** Calls `onProgress` as a copy is written, so a bar can show it. */
export function onSaveProgress(onProgress: (progress: SaveProgress) => void): () => void {
  const listening = listen<SaveProgress>("save-progress", (event) =>
    onProgress(event.payload),
  );
  return () => {
    listening.then((stop) => stop()).catch(() => {});
  };
}

/** Stops the copy that is being written. Copies already finished stay. */
export function cancelSave(): Promise<void> {
  return invoke<void>("cancel_save");
}

/** One file in a set of identical copies. */
export interface DuplicateFile {
  id: number;
  name: string;
  folder: string;
  dateMs: number | null;
  starred: boolean;
}

/** Identical copies. `keepId` is the one marked keep. */
export interface DuplicateSet {
  keepId: number;
  files: DuplicateFile[];
}

/** What a duplicate search found. Nothing has been removed. */
export interface DuplicateReport {
  sets: DuplicateSet[];
  lookedAt: number;
  skipped: number;
  cancelled: boolean;
  sentence: string;
}

/** How far a duplicate search has got. */
export interface DuplicateProgress {
  done: number;
  total: number;
  name: string;
}

/**
 * Finds files with exactly the same contents, in one folder or, when
 * `folderId` is null, in the whole library. Nothing is removed.
 */
export function findDuplicates(folderId: number | null): Promise<DuplicateReport> {
  return invoke<DuplicateReport>("find_duplicates", { folderId });
}

/** Calls `onProgress` while a duplicate search is running. */
export function onDuplicateProgress(
  onProgress: (progress: DuplicateProgress) => void,
): () => void {
  const listening = listen<DuplicateProgress>("duplicate-progress", (event) =>
    onProgress(event.payload),
  );
  return () => {
    listening.then((stop) => stop()).catch(() => {});
  };
}

/** Stops the duplicate search. Files already fingerprinted stay fingerprinted. */
export function cancelFindDuplicates(): Promise<void> {
  return invoke<void>("cancel_find_duplicates");
}

/**
 * Sends the ticked copies to the Recycle Bin or Trash. Refuses when every
 * copy in a set is ticked.
 */
export function removeDuplicateCopies(sets: number[][], ticked: number[]): Promise<DeleteDone> {
  return invoke<DeleteDone>("remove_duplicate_copies", { sets, ticked });
}

/**
 * Opens the folder an item is in, in Explorer or Finder, with the file
 * selected. Fails with a sentence to show.
 */
export function showInFolder(id: number): Promise<void> {
  return invoke<void>("show_in_folder", { id });
}

/**
 * Opens a folder in Explorer or Finder. The folder is not read. Fails with
 * a sentence to show.
 */
export function showFolder(folderId: number): Promise<void> {
  return invoke<void>("show_folder", { folderId });
}

/**
 * Opens a folder that only holds other folders, so it has no folder number.
 * The folder is not read.
 */
export function showFolderAt(libraryFolderId: number, relPath: string): Promise<void> {
  return invoke<void>("show_folder", { libraryFolderId, relPath });
}

/** The web pages the About box links to. */
export type WebPage = "ffmpegSource" | "lightfolderCode";

/** Opens one of the About box's links in the computer's web browser. */
export function openWebPage(page: WebPage): Promise<void> {
  return invoke<void>("open_web_page", { page });
}

/**
 * Calls `onProgress` each time more files have had their details read.
 * Items may sort differently by date afterwards.
 */
export function onDetailsProgress(
  onProgress: (progress: DetailsProgress) => void,
): () => void {
  const listening = listen<DetailsProgress>("details-progress", (event) =>
    onProgress(event.payload),
  );
  return () => {
    listening.then((stop) => stop()).catch(() => {});
  };
}

/**
 * The address an `<img>` loads an item's thumbnail from. The core answers
 * it from the thumbnail cache. The version is part of the address so that a
 * remade thumbnail is never mistaken for the old one.
 */
export function thumbnailUrl(id: number, version: number): string {
  return `${convertFileSrc(String(id), "thumb")}?v=${version}`;
}

/** Long sides a full-window picture is made at, so a resize does not make a new one for every pixel. */
const VIEW_SIDES = [1024, 1600, 2048, 2560, 3200, 3840];

/** How many pixels on its long side the picture for this window should be. */
export function viewSide(): number {
  const long = Math.max(window.innerWidth, window.innerHeight) * (window.devicePixelRatio || 1);
  return VIEW_SIDES.find((side) => side >= long) ?? 3840;
}

/**
 * The address the full-window view loads one photo from. The core answers
 * it, and never opens a file whose contents are online only.
 */
export function viewUrl(id: number, side: number): string {
  // One path piece: a slash would be encoded and the core would not see two parts.
  return convertFileSrc(`${id}-${side}`, "view");
}

/**
 * How a moving picture (an animated GIF, WebP or PNG) is played in its
 * tile. The core makes a "film" of it: its pictures, made small, side by
 * side in rows in one JPEG, loaded from `animationUrl`.
 */
export interface AnimationInfo {
  /** How many pictures lie side by side in a row of the film. */
  columns: number;
  rows: number;
  /** The size of one picture in the film, in pixels. */
  width: number;
  height: number;
  /**
   * Around each picture in the film its own edge is repeated, this many
   * pixels wide, so that a picture shown larger or smaller than it is
   * takes no colour from its neighbour.
   */
  margin: number;
  /**
   * How long each picture is shown, in thousandths of a second, row by
   * row. After the last comes the first again.
   */
  delaysMs: number[];
}

/**
 * What is needed to play an item's moving picture, or `null` if it has
 * none that can be played (it has changed, or gone online only). Only for
 * an item whose thumbnail says `animated`.
 *
 * `playing` names the items whose tiles are playing or about to, this one
 * among them. The core makes films one at a time, and makes none for an
 * item that is no longer named when its turn comes: its tile has scrolled
 * away.
 */
export function getAnimation(
  id: number,
  playing: number[],
): Promise<AnimationInfo | null> {
  return invoke<AnimationInfo | null>("get_animation", { id, playing });
}

/**
 * The address the film of a moving picture is loaded from; see
 * `getAnimation`.
 */
export function animationUrl(id: number, version: number): string {
  return `${convertFileSrc(String(id), "anim")}?v=${version}`;
}

/**
 * The picture for the new-photo toast. An online-only file is not opened:
 * the answer is `cloud`, or `readyCloud` when a thumbnail was already kept.
 */
export function toastThumbnail(id: number): Promise<ThumbInfo> {
  return invoke<ThumbInfo>("toast_thumbnail", { id });
}

/** Calls `onChange` with the tiles on screen that have something new to show. */
export function onThumbnailsChanged(
  onChange: (tiles: ThumbInfo[]) => void,
): () => void {
  const listening = listen<ThumbInfo[]>("thumbnails-changed", (event) =>
    onChange(event.payload),
  );
  return () => {
    listening.then((stop) => stop()).catch(() => {});
  };
}

/** Calls `onProgress` now and then while thumbnails are being made. */
export function onThumbnailProgress(
  onProgress: (progress: ThumbnailProgress) => void,
): () => void {
  const listening = listen<ThumbnailProgress>("thumbnail-progress", (event) =>
    onProgress(event.payload),
  );
  return () => {
    listening.then((stop) => stop()).catch(() => {});
  };
}

/**
 * Calls `onChange` whenever the core says the library has changed.
 * Returns a function that stops listening.
 */
export function onLibraryChanged(onChange: () => void): () => void {
  const listening = listen("library-changed", onChange);
  return () => {
    listening.then((stop) => stop()).catch(() => {});
  };
}

/**
 * Photos or videos a watch or a later scan found that were not in the
 * index. The first scan of a folder you just added does not send this.
 */
export interface NewPhotos {
  /** The newest file in this batch. */
  id: number;
  name: string;
  /** The folder's name, or "Recents" when the batch spans more than one. */
  label: string;
  /** Empty when `label` is Recents. */
  folderKey: string;
  folderId: number;
  /** How many new files, including the newest. */
  count: number;
}

/** Calls `onArrive` when a check finds new photos or videos. */
export function onNewPhotos(onArrive: (found: NewPhotos) => void): () => void {
  const listening = listen<NewPhotos>("new-photos", (event) => onArrive(event.payload));
  return () => {
    listening.then((stop) => stop()).catch(() => {});
  };
}
