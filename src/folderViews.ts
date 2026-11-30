// Works out the two ways the folder list can be laid out: "By date", a flat
// list grouped by year, and "Tree", folders nested as they are on disk.

import type { Folder, LibraryFolder } from "./core";

/** A folder that holds photos or videos, with what the list shows of it. */
export interface ListedFolder {
  folder: Folder;
  /** The folder's own name: the last part of its path. */
  name: string;
  /** Where it is on disk, in full. */
  path: string;
}

export interface YearGroup {
  /** `null` gathers folders whose date is not known. */
  year: number | null;
  folders: ListedFolder[];
}

/** One row of the tree. */
export interface TreeNode {
  /** Different for every row of the whole list. */
  key: string;
  name: string;
  path: string;
  /**
   * `null` for a folder that only holds other folders: it has nothing of
   * its own to show in the grid.
   */
  folder: Folder | null;
  children: TreeNode[];
}

/** Orders names the way a file manager does: "Day 9" before "Day 10". */
const byName = new Intl.Collator(undefined, {
  numeric: true,
  sensitivity: "base",
});

/** Windows paths are written with backslashes. */
function separatorOf(path: string): string {
  return path.includes("\\") && !path.includes("/") ? "\\" : "/";
}

function fullPath(libraryFolder: LibraryFolder, relPath: string): string {
  if (relPath === "") return libraryFolder.path;
  const separator = separatorOf(libraryFolder.path);
  const start = libraryFolder.path.endsWith(separator)
    ? libraryFolder.path
    : libraryFolder.path + separator;
  return start + relPath.replaceAll("/", separator);
}

function listed(libraryFolder: LibraryFolder, folder: Folder): ListedFolder {
  const parts = folder.relPath.split("/");
  return {
    folder,
    name: folder.relPath === "" ? libraryFolder.name : parts[parts.length - 1],
    path: fullPath(libraryFolder, folder.relPath),
  };
}

/**
 * Every folder of every library folder in one flat list, grouped by year,
 * newest first, as Picasa listed them. A folder's date is the date of its
 * middle item (see `Folder.dateMs`).
 */
export function foldersByDate(libraryFolders: LibraryFolder[]): YearGroup[] {
  const groups = new Map<number | null, ListedFolder[]>();
  for (const libraryFolder of libraryFolders) {
    for (const folder of libraryFolder.folders) {
      // The date is a time of day on the wall, kept as if in universal
      // time, so its year is read the same way.
      const year =
        folder.dateMs === null
          ? null
          : new Date(folder.dateMs).getUTCFullYear();
      const group = groups.get(year) ?? [];
      group.push(listed(libraryFolder, folder));
      groups.set(year, group);
    }
  }
  for (const group of groups.values()) {
    group.sort(
      (a, b) =>
        (b.folder.dateMs ?? 0) - (a.folder.dateMs ?? 0) ||
        byName.compare(a.name, b.name) ||
        byName.compare(a.path, b.path),
    );
  }
  return [...groups.entries()]
    .sort(([a], [b]) => (b ?? -Infinity) - (a ?? -Infinity))
    .map(([year, folders]) => ({ year, folders }));
}

/**
 * The folders of one library folder, nested as they are on disk. Photos
 * that sit directly in the library folder come first, as a row with the
 * library folder's own name.
 */
export function folderTree(libraryFolder: LibraryFolder): TreeNode[] {
  const top: TreeNode[] = [];
  const nodes = new Map<string, TreeNode>();
  const keyOf = (relPath: string) => `${libraryFolder.id}/${relPath}`;

  function nodeFor(relPath: string): TreeNode {
    const known = nodes.get(relPath);
    if (known) return known;
    const cut = relPath.lastIndexOf("/");
    const node: TreeNode = {
      key: keyOf(relPath),
      name: relPath.slice(cut + 1),
      path: fullPath(libraryFolder, relPath),
      folder: null,
      children: [],
    };
    nodes.set(relPath, node);
    (cut === -1 ? top : nodeFor(relPath.slice(0, cut)).children).push(node);
    return node;
  }

  let own: TreeNode | null = null;
  for (const folder of libraryFolder.folders) {
    if (folder.relPath === "") {
      own = {
        key: keyOf(""),
        name: libraryFolder.name,
        path: libraryFolder.path,
        folder,
        children: [],
      };
    } else {
      nodeFor(folder.relPath).folder = folder;
    }
  }

  const inOrder = (rows: TreeNode[]) => {
    rows.sort((a, b) => byName.compare(a.name, b.name));
    for (const row of rows) inOrder(row.children);
  };
  inOrder(top);
  return own ? [own, ...top] : top;
}
