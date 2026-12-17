// Works out the two ways the folder list can be laid out: "By date", a flat
// list grouped by year, and "Tree", folders nested as they are on disk. Also
// works out which rows of a long list are in view, so that only those are
// drawn.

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

/** How the left-hand list, and the continuous grid, order the folders. */
export type FolderListing = "date" | "tree";

/**
 * The folders in the order the list shows them. "By date" is newest first.
 * "Tree" is top to bottom as they sit on disk, including folders inside a
 * closed row: closing a row only hides it in the list, it does not take
 * that folder's photos out of the scroll. Hidden folders are left out
 * unless `showHidden` is set.
 */
export function foldersInOrder(
  libraryFolders: LibraryFolder[],
  listing: FolderListing,
  showHidden: boolean,
): ListedFolder[] {
  const source = showHidden ? libraryFolders : withoutHiddenFolders(libraryFolders);
  if (listing === "date") {
    return foldersByDate(source).flatMap((group) => group.folders);
  }
  const ordered: ListedFolder[] = [];
  const walk = (nodes: TreeNode[]) => {
    for (const node of nodes) {
      if (node.folder) {
        ordered.push({ folder: node.folder, name: node.name, path: node.path });
      }
      walk(node.children);
    }
  };
  for (const libraryFolder of source) walk(folderTree(libraryFolder));
  return ordered;
}

/** Drops hidden folders, and folders inside a hidden one. */
export function withoutHiddenFolders(libraryFolders: LibraryFolder[]): LibraryFolder[] {
  return libraryFolders.map((libraryFolder) => ({
    ...libraryFolder,
    folders: libraryFolder.folders.filter(
      (folder) => !folderIsHidden(folder, libraryFolder.folders),
    ),
  }));
}

function folderIsHidden(folder: Folder, folders: Folder[]): boolean {
  if (folder.hidden === true) return true;
  return folders.some(
    (other) =>
      other.hidden === true &&
      other.relPath !== folder.relPath &&
      (other.relPath === "" || folder.relPath.startsWith(`${other.relPath}/`)),
  );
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
 * newest item (see `Folder.dateMs`).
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

/**
 * Closed tree rows under a renamed folder follow its new path. A rename of
 * the added folder itself leaves these keys alone: they are paths below it.
 */
export function retargetClosedKeys(
  keys: readonly string[],
  libraryFolderId: number,
  oldRel: string,
  newRel: string,
): string[] {
  if (oldRel === "" || oldRel === newRel) return [...keys];
  const from = `${libraryFolderId}/${oldRel}`;
  const to = `${libraryFolderId}/${newRel}`;
  return keys.map((key) => {
    if (key === from) return to;
    const prefix = `${from}/`;
    return key.startsWith(prefix) ? `${to}${key.slice(from.length)}` : key;
  });
}

/**
 * The keys of the tree rows that contain `relPath`, not including the
 * folder itself. A folder at the top of a library folder has none. The
 * keys match `folderTree`: the library folder's number, a slash, then the
 * path of that row.
 */
export function treeAncestorKeys(libraryFolderId: number, relPath: string): string[] {
  if (relPath === "") return [];
  const parts = relPath.split("/");
  const keys: string[] = [];
  for (let depth = 1; depth < parts.length; depth++) {
    keys.push(`${libraryFolderId}/${parts.slice(0, depth).join("/")}`);
  }
  return keys;
}

/** One row of the tree as it is drawn: a folder and how deep it is nested. */
export interface TreeRow {
  node: TreeNode;
  /** 0 for the top level. */
  depth: number;
}

/**
 * The tree as the rows to draw, top to bottom: what is inside a closed row
 * is left out.
 */
export function treeRows(
  nodes: TreeNode[],
  closed: ReadonlySet<string>,
): TreeRow[] {
  const rows: TreeRow[] = [];
  const add = (level: TreeNode[], depth: number) => {
    for (const node of level) {
      rows.push({ node, depth });
      if (!closed.has(node.key)) add(node.children, depth + 1);
    }
  };
  add(nodes, 0);
  return rows;
}

/** Part of a list of rows: from `first` up to, not including, `end`. */
export interface RowRange {
  first: number;
  end: number;
}

/**
 * Rows are drawn in steps of this many, so that scrolling by a row or two
 * does not draw the list again.
 */
const ROW_STEP = 10;
/** Rows kept drawn above and below what is in view, ready to scroll to. */
const ROWS_TO_SPARE = 20;

/**
 * Which rows of a list to draw. `top` is how far the top of what is in view
 * is below the top of the list, in pixels (negative while the list starts
 * further down than that), and `height` how much is in view.
 */
export function rowsInView(
  top: number,
  height: number,
  count: number,
  rowHeight: number,
): RowRange {
  const firstInView = Math.floor(top / rowHeight);
  const endInView = Math.ceil((top + height) / rowHeight);
  const first =
    Math.floor((firstInView - ROWS_TO_SPARE) / ROW_STEP) * ROW_STEP;
  const end = Math.ceil((endInView + ROWS_TO_SPARE) / ROW_STEP) * ROW_STEP;
  const clamp = (row: number) => Math.min(count, Math.max(0, row));
  return { first: clamp(first), end: clamp(end) };
}

/**
 * Where to put the scroll bar so a row is inside the window. A row that is
 * already inside stays put, so choosing another photo in a folder you can
 * already see does not jump the list. `viewHeight` of 0 means the list has
 * not been measured yet, and the scroll is left as it is. One row of space
 * is kept at the edge when the window is tall enough, so a heading that
 * stays put does not cover the row.
 */
export function scrollTopToReveal(
  scrollTop: number,
  viewHeight: number,
  rowTop: number,
  rowHeight: number,
): number {
  if (viewHeight <= 0 || rowHeight <= 0) return scrollTop;
  const inset = viewHeight >= rowHeight * 3 ? rowHeight : 0;
  if (rowTop < scrollTop + inset) return Math.max(0, rowTop - inset);
  const rowBottom = rowTop + rowHeight;
  if (rowBottom > scrollTop + viewHeight - inset) {
    return Math.max(0, rowBottom - viewHeight + inset);
  }
  return scrollTop;
}
