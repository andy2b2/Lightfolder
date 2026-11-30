// The complete list of things the UI can ask the core (the Rust half) to do.
// The UI never touches the disk itself; everything goes through this file.
// `src-tauri/src/commands.rs` is the matching list on the core's side.

import { invoke } from "@tauri-apps/api/core";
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
 * Calls `onChange` whenever the core says the library has changed.
 * Returns a function that stops listening.
 */
export function onLibraryChanged(onChange: () => void): () => void {
  const listening = listen("library-changed", onChange);
  return () => {
    listening.then((stop) => stop()).catch(() => {});
  };
}
