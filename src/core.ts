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
}

/** A folder the user added to the library. Its subfolders are included. */
export interface LibraryFolder {
  id: number;
  path: string;
  name: string;
  itemCount: number;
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
  by: "name";
  descending: boolean;
}

/** What a tile shows about one item. */
export interface ItemDetails {
  id: number;
  name: string;
  kind: "photo" | "video";
}

/**
 * What a tile shows in place of, or as, its thumbnail.
 *
 * - `ready`: the thumbnail can be loaded from `thumbnailUrl`.
 * - `pending`: it is being made; "thumbnails-changed" will say when.
 * - `failed`: the file could not be read as a picture.
 * - `cloud`: the file's contents are online only (OneDrive, iCloud).
 *   Lightfolder never downloads it; the thumbnail is made once the file is
 *   on this computer.
 * - `unsupported`: a kind of file that has no thumbnails yet.
 */
export type ThumbState = "ready" | "pending" | "failed" | "cloud" | "unsupported";

export interface ThumbInfo {
  id: number;
  state: ThumbState;
  /** Different for each thumbnail an item has had. 0 unless `ready`. */
  version: number;
}

/** How far the background thumbnail work has got. */
export interface ThumbnailProgress {
  done: number;
  total: number;
}

export function getAppInfo(): Promise<AppInfo> {
  return invoke<AppInfo>("app_info");
}

export function getLibrary(): Promise<Library> {
  return invoke<Library>("get_library");
}

/** Shows the system's folder picker and adds the chosen folder. */
export function addFolder(): Promise<AddFolderResult> {
  return invoke<AddFolderResult>("add_folder");
}

/** Makes the app forget a library folder. Nothing on disk is touched. */
export function removeLibraryFolder(libraryFolderId: number): Promise<void> {
  return invoke<void>("remove_library_folder", { libraryFolderId });
}

/**
 * The item numbers of everything in a view, in the order asked for.
 * They arrive as raw bytes, four per item, so a view of 50,000 items is
 * 200 KB and needs no parsing.
 */
export async function getViewItems(
  view: View,
  sort: Sort,
): Promise<Uint32Array> {
  const answer = await invoke<ArrayBuffer | number[]>("get_view_items", {
    view,
    sort,
  });
  // Raw bytes normally arrive as an ArrayBuffer. If the web engine refuses
  // the fast route, Tauri falls back to sending them as a list of numbers,
  // one per byte.
  const bytes =
    answer instanceof ArrayBuffer ? new Uint8Array(answer) : Uint8Array.from(answer);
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
  return invoke<ThumbInfo[]>("request_thumbnails", { visible, nearby, folderId });
}

/**
 * The address an `<img>` loads an item's thumbnail from. The core answers
 * it from the thumbnail cache. The version is part of the address so that a
 * remade thumbnail is never mistaken for the old one.
 */
export function thumbnailUrl(id: number, version: number): string {
  return `${convertFileSrc(String(id), "thumb")}?v=${version}`;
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
