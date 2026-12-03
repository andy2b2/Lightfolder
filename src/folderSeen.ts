import type { Folder, Library } from "./core";

/**
 * What the window last accepted about a folder: how many photos and videos
 * it held, and the newest modified time of those files, as the index has
 * it (`modifiedNs`, nanoseconds). A folder is bold when either has changed
 * since then, or when the folder is new since the library was first noted.
 *
 * The first time this is kept, every folder is noted as it stands, so an
 * existing library does not turn bold all at once. A date read from inside
 * a file does not count: that does not change the modified time.
 */
export type SeenFolders = Record<string, string>;

/** `count:modifiedNs`. Missing `modifiedNs` counts as 0. */
export function folderStamp(folder: Pick<Folder, "itemCount" | "modifiedNs">): string {
  return `${folder.itemCount}:${folder.modifiedNs ?? 0}`;
}

/** The note taken the first time the library is seen. Nothing is bold yet. */
export function baselineFolders(library: Library): SeenFolders {
  const stamps: SeenFolders = {};
  for (const libraryFolder of library.libraryFolders) {
    for (const folder of libraryFolder.folders) {
      stamps[String(folder.id)] = folderStamp(folder);
    }
  }
  return stamps;
}

/**
 * The same note, with this folder brought up to date because it is open.
 * The same object when nothing about it has changed.
 */
export function acknowledgeFolder(
  seen: SeenFolders,
  folder: Pick<Folder, "id" | "itemCount" | "modifiedNs">,
): SeenFolders {
  const key = String(folder.id);
  const stamp = folderStamp(folder);
  if (seen[key] === stamp) return seen;
  return { ...seen, [key]: stamp };
}

/** Folders whose count or newest modified time is not what was last accepted. */
export function changedFolderIds(library: Library, seen: SeenFolders): Set<number> {
  const changed = new Set<number>();
  for (const libraryFolder of library.libraryFolders) {
    for (const folder of libraryFolder.folders) {
      if (seen[String(folder.id)] !== folderStamp(folder)) changed.add(folder.id);
    }
  }
  return changed;
}

export function folderById(library: Library, id: number): Folder | undefined {
  for (const libraryFolder of library.libraryFolders) {
    const folder = libraryFolder.folders.find((folder) => folder.id === id);
    if (folder) return folder;
  }
  return undefined;
}

/**
 * Makes sense of a remembered note. `null` means there is no note yet, so
 * the library should be noted as it stands. A note that is not a map of
 * folder numbers to stamps is treated the same way.
 */
export function readSeenFolders(value: unknown): SeenFolders | null {
  if (value === null || typeof value !== "object" || Array.isArray(value)) {
    return null;
  }
  const entries = Object.entries(value);
  const stamps: SeenFolders = {};
  let invalid = 0;
  for (const [key, stamp] of entries) {
    if (/^\d+$/.test(key) && typeof stamp === "string" && /^\d+:\d+$/.test(stamp)) {
      stamps[key] = stamp;
    } else {
      invalid += 1;
    }
  }
  if (invalid > 0 && Object.keys(stamps).length === 0) return null;
  return stamps;
}
