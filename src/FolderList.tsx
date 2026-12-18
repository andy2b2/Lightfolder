import {
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type DragEvent,
  type MouseEvent,
  type ReactNode,
} from "react";
import { createPortal } from "react-dom";
import {
  showFolder,
  showFolderAt,
  type Folder,
  type FolderDeleteTarget,
  type FolderRenameDone,
  type FolderRenameTarget,
  type LibraryFolder,
  type View,
} from "./core";
import FolderDeleteDialog from "./FolderDeleteDialog";
import FolderRenameDialog from "./FolderRenameDialog";
import TileMenu, { type TileMenuItem } from "./TileMenu";
import {
  folderTree,
  foldersByDate,
  rowsInView,
  scrollTopToReveal,
  retargetClosedKeys,
  treeAncestorKeys,
  treeRows,
  withoutHiddenFolders,
  type FolderListing,
  type ListedFolder,
  type RowRange,
  type TreeRow,
} from "./folderViews";
import { CalendarGlyph, FolderMark, TreeGlyph } from "./ChromeIcons";
import { beginFolderDrag, dragMayDropOn, droppedFolder, droppedIds, endDrag, FOLDER_DRAG } from "./dragging";
import { fileManagerName, formatCount } from "./format";
import { remember } from "./settings";

const LISTINGS: { listing: FolderListing; label: string; title: string }[] = [
  {
    listing: "date",
    label: "By date",
    title: "One list of every folder, grouped by year, newest first",
  },
  {
    listing: "tree",
    label: "Tree",
    title: "Folders inside one another, as they are on disk",
  },
];

/** How far each level of the tree is set in from the one above, in pixels. */
const TREE_INDENT = 14;

/**
 * F2. A Mac sometimes reports the physical key (`code`, or the old number
 * 113) rather than the name "F2".
 */
function isPlainF2(event: KeyboardEvent): boolean {
  if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return false;
  return event.key === "F2" || event.code === "F2" || event.keyCode === 113;
}

/** The rename the folder's own menu would start from this row. */
function renameAskedBy(row: HTMLElement): { target: FolderRenameTarget; name: string } | null {
  const name = row.dataset.folderName ?? "";
  if (row.dataset.folderId) {
    const folderId = Number(row.dataset.folderId);
    if (!Number.isFinite(folderId)) return null;
    return { target: { folderId }, name };
  }
  if (row.dataset.libraryFolder) {
    const libraryFolderId = Number(row.dataset.libraryFolder);
    if (!Number.isFinite(libraryFolderId)) return null;
    return {
      target: { libraryFolderId, relPath: row.dataset.relPath ?? "" },
      name,
    };
  }
  return null;
}

/** The name the list shows for the folder the grid is resting on. */
function openFolderAsk(
  libraryFolders: LibraryFolder[],
  folderId: number,
): { target: FolderRenameTarget; name: string } | null {
  for (const libraryFolder of libraryFolders) {
    const folder = libraryFolder.folders.find((item) => item.id === folderId);
    if (!folder) continue;
    const name =
      folder.relPath === ""
        ? libraryFolder.name
        : folder.relPath.slice(folder.relPath.lastIndexOf("/") + 1);
    return { target: { folderId }, name };
  }
  return null;
}

/** How tall every row of the list is, in pixels. `App.css` sets the same. */
const ROW_HEIGHT = 27;

/** Remembers which tree rows are closed, dropping folders no longer in the library. */
function storeClosed(closed: ReadonlySet<string>, libraryFolders: LibraryFolder[]) {
  const stillThere = new Set(libraryFolders.map(({ id }) => String(id)));
  remember(
    "closedFolders",
    [...closed].filter((key) => stillThere.has(key.split("/", 1)[0])),
  );
}

interface FolderMenuState {
  x: number;
  y: number;
  name: string;
  /** Null for a folder that only holds other folders. */
  folder: Folder | null;
  libraryFolderId: number;
  relPath: string;
}

/** The path below an added folder, from the tree row's key. */
function relFromKey(libraryFolderId: number, key: string): string {
  const prefix = `${libraryFolderId}/`;
  return key.startsWith(prefix) ? key.slice(prefix.length) : "";
}

/** A folder a search asked the list to bring into view. */
export interface FolderFocus {
  token: number;
  libraryFolderId: number;
  /** The folder's path below the added folder, empty for the added folder. */
  relPath: string;
  /** A folder the date list can scroll to, when that list has a row for it. */
  folderId: number | null;
}

interface FolderListProps {
  libraryFolders: LibraryFolder[];
  totalItems: number;
  /** The view the grid is showing, which is marked in the list. */
  view: View;
  /**
   * The folder of the photo that is chosen, also marked. Null when nothing
   * is chosen. This does not change which folder the grid is resting on.
   */
  selectedFolderId: number | null;
  /**
   * The chosen photo. A different photo in the same folder still brings
   * that folder back into view if the list has been scrolled away from it.
   */
  selectedId: number | null;
  /** Folders with photos added or changed since they were last opened. */
  changedFolders: ReadonlySet<number>;
  /** How the list is laid out. The grid uses the same order. */
  listing: FolderListing;
  /** The folders of the tree that were closed last time, by their keys. */
  startClosed: string[];
  onListing: (listing: FolderListing) => void;
  onOpen: (view: View) => void;
  /** Scroll this folder into view, and open the branches that hide it. */
  focus?: FolderFocus | null;
  /** Hidden folders stay in the list, dimmed, when this is on. */
  showHidden: boolean;
  onHideFolder: (folderId: number, hidden: boolean) => void;
  /** A sentence to show when showing the folder in Explorer or Finder fails. */
  onNotice: (message: string) => void;
  /** Photos were dropped on a folder. */
  onDropItems?: (folderId: number, ids: number[]) => void;
  /**
   * Hands back the function that moves closed tree rows after a rename,
   * so a rename from Folder manager uses the same list.
   */
  onRetargetReady?: (retarget: (done: FolderRenameDone) => void) => void;
  /** One folder was dropped on another, to merge them. */
  onMergeFolder?: (sourceFolderId: number, destFolderId: number) => void;
}

/**
 * The left-hand list: "All photos", then the folders that hold photos or
 * videos, either by date or as a tree. Clicking a folder scrolls the grid
 * to that folder. It does not hide the other folders. Choosing a photo
 * scrolls this list so that photo's folder is in view, and marks it. The
 * grid stays as it is. Adding, removing, watching, and rescanning a folder
 * you added is the Folder manager's job, not this list's.
 *
 * A library can have thousands of folders, so only the rows in view (and a
 * few either side) are drawn; see `Rows`. And the list is only drawn again
 * when something it shows has changed, not each time the rest of the window
 * is.
 */
export default memo(function FolderList({
  libraryFolders,
  totalItems,
  view,
  selectedFolderId,
  selectedId,
  changedFolders,
  listing,
  startClosed,
  onListing,
  onOpen,
  focus = null,
  showHidden,
  onHideFolder,
  onNotice,
  onDropItems,
  onMergeFolder,
  onRetargetReady,
}: FolderListProps) {
  const [menu, setMenu] = useState<FolderMenuState | null>(null);
  /** The folder waiting for a yes before it is deleted from disk. */
  const [deleting, setDeleting] = useState<FolderDeleteTarget | null>(null);
  /** The folder waiting for a new name. Nothing is renamed until Rename. */
  const [renaming, setRenaming] = useState<{
    target: FolderRenameTarget;
    name: string;
  } | null>(null);
  // Rows of the tree that have been closed. Everything starts open, the
  // first time.
  const [closed, setClosed] = useState<ReadonlySet<string>>(
    () => new Set(startClosed),
  );
  const retargetClosed = useCallback(
    (done: FolderRenameDone) => {
      if (
        !done.renamed ||
        done.libraryFolderId == null ||
        done.oldRel === "" ||
        done.oldRel === done.newRel
      ) {
        return;
      }
      const next = new Set(
        retargetClosedKeys([...closed], done.libraryFolderId, done.oldRel, done.newRel),
      );
      setClosed(next);
      storeClosed(next, libraryFolders);
    },
    [closed, libraryFolders],
  );
  useEffect(() => {
    onRetargetReady?.(retargetClosed);
  }, [onRetargetReady, retargetClosed]);

  // Opening runs when the chosen photo changes, not when a branch is closed.
  // Closing the branch of the photo you are on has to stay closed.
  const openedFor = useRef<number | null>(null);
  // The search whose branch was last opened. A later close stays closed.
  const openedFocus = useRef(0);
  useEffect(() => {
    if (selectedId === null || selectedFolderId === null) {
      openedFor.current = selectedId;
      return;
    }
    if (openedFor.current === selectedId) return;
    let ancestors: string[] | null = null;
    for (const libraryFolder of libraryFolders) {
      const folder = libraryFolder.folders.find((item) => item.id === selectedFolderId);
      if (!folder) continue;
      ancestors = treeAncestorKeys(libraryFolder.id, folder.relPath);
      break;
    }
    // The folder is not in the library yet. Try again when the list arrives.
    if (ancestors === null) return;
    openedFor.current = selectedId;
    if (ancestors.length === 0 || ancestors.every((key) => !closed.has(key))) return;
    const next = new Set(closed);
    for (const key of ancestors) next.delete(key);
    setClosed(next);
    storeClosed(next, libraryFolders);
  }, [selectedId, selectedFolderId, libraryFolders, closed]);

  // A search names a folder that may sit inside a closed branch. Open those
  // branches so the row can be scrolled into view. Closing is unchanged.
  // The write is deferred so it is not a setState in the effect itself.
  useEffect(() => {
    if (!focus || openedFocus.current === focus.token) return;
    openedFocus.current = focus.token;
    const ancestors = treeAncestorKeys(focus.libraryFolderId, focus.relPath);
    if (ancestors.length === 0 || ancestors.every((key) => !closed.has(key))) return;
    const next = new Set(closed);
    for (const key of ancestors) next.delete(key);
    const handle = window.setTimeout(() => {
      setClosed(next);
      storeClosed(next, libraryFolders);
    }, 0);
    return () => window.clearTimeout(handle);
  }, [focus, libraryFolders, closed]);

  const listed = showHidden ? libraryFolders : withoutHiddenFolders(libraryFolders);
  // The highlighted folder is the one the grid is resting on. That mark is
  // not keyboard focus: after a click, the key often lands on the grid, or
  // on the window, and the row's own handler never sees it. F2 still opens
  // the same Rename box as the menu. A key that does land on a row renames
  // that row, so it can be a different folder from the one on screen. A
  // chosen photo keeps F2 when the grid took the key: the grid cancels it
  // first, and this listener then leaves it alone.
  const onF2 = useRef<(event: KeyboardEvent) => void>(() => {});
  useEffect(() => {
    onF2.current = (event) => {
      if (listed.length === 0 || !isPlainF2(event) || event.defaultPrevented) return;
      if (document.querySelector("[role='dialog'], [role='menu']")) return;
      const target = event.target;
      if (target instanceof Element) {
        if (target.closest("input, textarea, select, [contenteditable='true']")) return;
        const row = target.closest<HTMLElement>(".folder-list [data-folder-name]");
        if (row) {
          const asked = renameAskedBy(row);
          if (!asked) return;
          event.preventDefault();
          setRenaming(asked);
          return;
        }
      }
      if (view.kind !== "folder") return;
      const asked = openFolderAsk(libraryFolders, view.folderId);
      if (!asked) return;
      event.preventDefault();
      setRenaming(asked);
    };
  });
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => onF2.current(event);
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);
  if (listed.length === 0) return null;

  const openFolderId = view.kind === "folder" ? view.folderId : null;
  const openFolder = (folder: Folder) =>
    onOpen({ kind: "folder", folderId: folder.id });
  const toggle = (key: string) => {
    const next = new Set(closed);
    if (!next.delete(key)) next.add(key);
    setClosed(next);
    // Folders of a library folder that has since been removed are let go,
    // so the list does not grow for ever. A key starts with the number of
    // its library folder.
    storeClosed(next, libraryFolders);
  };
  const choose = (chosen: FolderListing) => {
    onListing(chosen);
  };
  const openMenu = (folder: Folder, name: string, x: number, y: number) => {
    const libraryFolderId =
      libraryFolders.find((entry) => entry.folders.some((item) => item.id === folder.id))?.id ??
      0;
    setMenu({
      folder,
      name,
      x,
      y,
      libraryFolderId,
      relPath: folder.relPath,
    });
  };
  const openBranchMenu = (
    libraryFolderId: number,
    relPath: string,
    name: string,
    x: number,
    y: number,
  ) => setMenu({ folder: null, name, x, y, libraryFolderId, relPath });

  const askRename = (target: FolderRenameTarget, name: string) => {
    setRenaming({ target, name });
  };

  return (
    <nav className="folder-list" aria-label="Folders">
      <button
        type="button"
        className="folder all-photos"
        aria-current={view.kind === "all" ? "true" : undefined}
        onClick={() => onOpen({ kind: "all" })}
      >
        <FolderMark album />
        <span className="folder-name">All photos</span>
        <span className="folder-count">{formatCount(totalItems)}</span>
      </button>
      <div
        className="folder-listings"
        role="group"
        aria-label="How folders are listed"
      >
        {LISTINGS.map((option) => (
          <button
            key={option.listing}
            type="button"
            title={option.title}
            aria-pressed={listing === option.listing}
            onClick={() => choose(option.listing)}
          >
            {option.listing === "date" ? <CalendarGlyph /> : <TreeGlyph />}
            {option.label}
          </button>
        ))}
      </div>
      {listing === "date" ? (
        <FoldersByDate
          libraryFolders={listed}
          openFolderId={openFolderId}
          selectedFolderId={selectedFolderId}
          selectedId={selectedId}
          changedFolders={changedFolders}
          focus={focus}
          onOpen={openFolder}
          onMenu={openMenu}
          onDropItems={onDropItems}
          onMergeFolder={onMergeFolder}
        />
      ) : (
        listed.map((libraryFolder) => (
          <FolderTree
            key={libraryFolder.id}
            libraryFolder={libraryFolder}
            openFolderId={openFolderId}
            selectedFolderId={selectedFolderId}
            selectedId={selectedId}
            changedFolders={changedFolders}
            closed={closed}
            focus={focus}
            onOpen={openFolder}
            onToggle={toggle}
            onMenu={openMenu}
            onBranchMenu={openBranchMenu}
            onDropItems={onDropItems}
            onMergeFolder={onMergeFolder}
          />
        ))
      )}
      {menu &&
        createPortal(
          <TileMenu
            x={menu.x}
            y={menu.y}
            label="For this folder"
            items={folderMenuItems(menu, {
              onNotice,
              onHideFolder,
              onUnhide: (id) => onHideFolder(id, false),
              onDelete: setDeleting,
              onRename: askRename,
            })}
            unavailable={null}
            onClose={() => setMenu(null)}
          />,
          document.body,
        )}
      {renaming &&
        createPortal(
          <FolderRenameDialog
            target={renaming.target}
            currentName={renaming.name}
            onCancel={() => setRenaming(null)}
            onDone={(done) => {
              setRenaming(null);
              retargetClosed(done);
              onNotice(done.sentence);
            }}
          />,
          document.body,
        )}
      {deleting &&
        createPortal(
          <FolderDeleteDialog
            target={deleting}
            onCancel={() => setDeleting(null)}
            onDone={(sentence) => {
              setDeleting(null);
              onNotice(sentence);
            }}
          />,
          document.body,
        )}
    </nav>
  );
});

/**
 * Show, then Rename, then Hide or Unhide, then Delete folder from disk.
 * Delete is last so it is not the first thing a click lands on. A folder
 * that only holds other folders has no hide of its own.
 */
function folderMenuItems(
  menu: FolderMenuState,
  actions: {
    onNotice: (message: string) => void;
    onHideFolder: (folderId: number, hidden: boolean) => void;
    onUnhide: (folderId: number) => void;
    onDelete: (target: FolderDeleteTarget) => void;
    onRename: (target: FolderRenameTarget, name: string) => void;
  },
): TileMenuItem[] {
  const folder = menu.folder;
  const show: TileMenuItem = {
    label: `Show in ${fileManagerName()}`,
    onChoose: () => {
      const shown = folder
        ? showFolder(folder.id)
        : showFolderAt(menu.libraryFolderId, menu.relPath);
      shown.catch((error: unknown) => actions.onNotice(String(error)));
    },
  };
  const rename: TileMenuItem = {
    label: "Rename",
    onChoose: () => {
      actions.onRename(
        folder
          ? { folderId: folder.id }
          : { libraryFolderId: menu.libraryFolderId, relPath: menu.relPath },
        menu.name,
      );
    },
  };
  const remove: TileMenuItem = {
    label: "Delete folder from disk",
    onChoose: () => {
      actions.onDelete(
        folder
          ? { folderId: folder.id }
          : { libraryFolderId: menu.libraryFolderId, relPath: menu.relPath },
      );
    },
  };
  if (folder === null) return [show, rename, remove];
  if (folder.hidden === true) {
    return [
      show,
      rename,
      {
        label: "Unhide",
        onChoose: () => actions.onUnhide(folder.id),
      },
      remove,
    ];
  }
  return [
    show,
    rename,
    {
      label: "Hide",
      onChoose: () => actions.onHideFolder(folder.id, true),
    },
    remove,
  ];
}

interface FoldersByDateProps {
  libraryFolders: LibraryFolder[];
  openFolderId: number | null;
  selectedFolderId: number | null;
  selectedId: number | null;
  changedFolders: ReadonlySet<number>;
  focus: FolderFocus | null;
  onOpen: (folder: Folder) => void;
  onMenu: (folder: Folder, name: string, x: number, y: number) => void;
  onDropItems?: (folderId: number, ids: number[]) => void;
  onMergeFolder?: (sourceFolderId: number, destFolderId: number) => void;
}

function FoldersByDate({
  libraryFolders,
  openFolderId,
  selectedFolderId,
  selectedId,
  changedFolders,
  focus,
  onOpen,
  onMenu,
  onDropItems,
  onMergeFolder,
}: FoldersByDateProps) {
  const groups = useMemo(() => foldersByDate(libraryFolders), [libraryFolders]);
  return (
    <div className="by-date">
      {groups.map(({ year, folders }) => {
        const heading = year === null ? "No date" : String(year);
        return (
          <section key={heading} aria-label={heading}>
            <h2 className="year-heading">{heading}</h2>
            <Rows
              rows={folders}
              keyOf={(listed) => listed.folder.id}
              revealIndex={indexOfId(folders, selectedFolderId, (listed) => listed.folder.id)}
              revealKey={selectedId}
              spotlightIndex={
                focus?.folderId == null
                  ? null
                  : indexOfId(folders, focus.folderId, (listed) => listed.folder.id)
              }
              spotlightToken={focus?.token ?? 0}
            >
              {(listed) => (
                <FolderButton
                  listed={listed}
                  open={
                    listed.folder.id === openFolderId ||
                    listed.folder.id === selectedFolderId
                  }
                  changed={changedFolders.has(listed.folder.id)}
                  onOpen={onOpen}
                  onMenu={onMenu}
                  onDropItems={onDropItems}
                  onMergeFolder={onMergeFolder}
                />
              )}
            </Rows>
          </section>
        );
      })}
    </div>
  );
}

interface FolderTreeProps {
  libraryFolder: LibraryFolder;
  openFolderId: number | null;
  selectedFolderId: number | null;
  selectedId: number | null;
  changedFolders: ReadonlySet<number>;
  closed: ReadonlySet<string>;
  focus: FolderFocus | null;
  onOpen: (folder: Folder) => void;
  onToggle: (key: string) => void;
  onMenu: (folder: Folder, name: string, x: number, y: number) => void;
  onBranchMenu: (
    libraryFolderId: number,
    relPath: string,
    name: string,
    x: number,
    y: number,
  ) => void;
  onDropItems?: (folderId: number, ids: number[]) => void;
  onMergeFolder?: (sourceFolderId: number, destFolderId: number) => void;
}

function FolderTree({
  libraryFolder,
  openFolderId,
  selectedFolderId,
  selectedId,
  changedFolders,
  closed,
  focus,
  onOpen,
  onToggle,
  onMenu,
  onBranchMenu,
  onDropItems,
  onMergeFolder,
}: FolderTreeProps) {
  const nodes = useMemo(() => folderTree(libraryFolder), [libraryFolder]);
  const rows = useMemo(() => treeRows(nodes, closed), [nodes, closed]);
  if (rows.length === 0) return null;
  const spotlight =
    focus?.libraryFolderId === libraryFolder.id
      ? rows.findIndex((row) => row.node.key === `${libraryFolder.id}/${focus.relPath}`)
      : -1;
  return (
    <section aria-label={libraryFolder.name}>
      <Rows
        rows={rows}
        keyOf={({ node }) => node.key}
        levelOf={({ depth }) => depth + 1}
        revealIndex={indexOfId(rows, selectedFolderId, (row) => row.node.folder?.id)}
        revealKey={selectedId}
        spotlightIndex={spotlight < 0 ? null : spotlight}
        spotlightToken={focus?.token ?? 0}
      >
        {(row) => (
          <TreeRowContent
            row={row}
            expanded={row.node.children.length > 0 && !closed.has(row.node.key)}
            open={
              row.node.folder?.id === openFolderId ||
              row.node.folder?.id === selectedFolderId
            }
            changed={
              row.node.folder !== null && changedFolders.has(row.node.folder.id)
            }
            libraryFolderId={libraryFolder.id}
            onOpen={onOpen}
            onToggle={onToggle}
            onMenu={onMenu}
            onBranchMenu={(relPath, name, x, y) =>
              onBranchMenu(libraryFolder.id, relPath, name, x, y)
            }
            onDropItems={onDropItems}
            onMergeFolder={onMergeFolder}
          />
        )}
      </Rows>
    </section>
  );
}

interface TreeRowContentProps {
  libraryFolderId: number;
  row: TreeRow;
  /** Whether the folders inside this one are showing. */
  expanded: boolean;
  /** Whether the grid is showing this folder. */
  open: boolean;
  /** Photos were added or changed since this folder was last opened. */
  changed: boolean;
  onOpen: (folder: Folder) => void;
  onToggle: (key: string) => void;
  onMenu: (folder: Folder, name: string, x: number, y: number) => void;
  onBranchMenu: (relPath: string, name: string, x: number, y: number) => void;
  onDropItems?: (folderId: number, ids: number[]) => void;
  onMergeFolder?: (sourceFolderId: number, destFolderId: number) => void;
}

function TreeRowContent({
  libraryFolderId,
  row: { node, depth },
  expanded,
  open,
  changed,
  onOpen,
  onToggle,
  onMenu,
  onBranchMenu,
  onDropItems,
  onMergeFolder,
}: TreeRowContentProps) {
  const indent = { paddingLeft: 8 + depth * TREE_INDENT };
  const arrow = expanded ? "▾" : "▸";
  if (node.folder === null) {
    // A folder that only holds other folders: there is nothing of its own
    // to show, so clicking it opens or closes it.
    return (
      <button
        type="button"
        className="tree-row tree-branch"
        style={indent}
        title={node.path}
        data-library-folder={libraryFolderId}
        data-rel-path={relFromKey(libraryFolderId, node.key)}
        data-folder-name={node.name}
        aria-expanded={expanded}
        onClick={() => onToggle(node.key)}
        onContextMenu={(event) => {
          event.preventDefault();
          event.stopPropagation();
          onBranchMenu(
            relFromKey(libraryFolderId, node.key),
            node.name,
            event.clientX,
            event.clientY,
          );
        }}
      >
        <span className="tree-arrow" aria-hidden="true">
          {arrow}
        </span>
        <FolderMark />
        <span className="folder-name">{node.name}</span>
      </button>
    );
  }
  return (
    <div className="tree-row" style={indent}>
      {node.children.length > 0 ? (
        <button
          type="button"
          className="tree-arrow"
          aria-expanded={expanded}
          aria-label={`Folders inside ${node.name}`}
          onClick={() => onToggle(node.key)}
        >
          {arrow}
        </button>
      ) : (
        <span className="tree-arrow" aria-hidden="true" />
      )}
      <FolderButton
        listed={{ folder: node.folder, name: node.name, path: node.path }}
        open={open}
        changed={changed}
        onOpen={onOpen}
        onMenu={onMenu}
        onDropItems={onDropItems}
        onMergeFolder={onMergeFolder}
      />
    </div>
  );
}

interface RowsProps<Row> {
  rows: Row[];
  keyOf: (row: Row) => string | number;
  /** How deep a row is nested, counting from 1, where rows are nested. */
  levelOf?: (row: Row) => number;
  /**
   * The row to scroll into view, or null when this list does not hold the
   * chosen photo's folder. Scrolling the list does not scroll the grid.
   */
  revealIndex?: number | null;
  /** The chosen photo, so a new choice scrolls even when the row is the same. */
  revealKey?: number | null;
  /** A search asked for this row. Null when this list does not hold it. */
  spotlightIndex?: number | null;
  /** Grows when a new search should scroll, even if the row did not change. */
  spotlightToken?: number;
  /** Draws one row. */
  children: (row: Row) => ReactNode;
}

/** Where `index` sits inside the scrolling list, in pixels from the top of its content. */
function rowTopInScroller(list: HTMLElement, scroller: HTMLElement, index: number): number {
  const view = scroller.getBoundingClientRect();
  return scroller.scrollTop + (list.getBoundingClientRect().top - view.top) + index * ROW_HEIGHT;
}

/** The row of `folderId`, or null when this list does not hold that folder. */
function indexOfId<Row>(
  rows: readonly Row[],
  folderId: number | null,
  idOf: (row: Row) => number | null | undefined,
): number | null {
  if (folderId === null) return null;
  const index = rows.findIndex((row) => idOf(row) === folderId);
  return index < 0 ? null : index;
}

/**
 * A list of rows that takes the room of all of them but only draws the ones
 * in view, and a few either side. A list of thousands of folders drawn in
 * full slowed the whole window down, the grid's scrolling included.
 */
function Rows<Row>({
  rows,
  keyOf,
  levelOf,
  revealIndex = null,
  revealKey = null,
  spotlightIndex = null,
  spotlightToken = 0,
  children,
}: RowsProps<Row>) {
  const count = rows.length;
  const list = useRef<HTMLUListElement>(null);
  // Nothing is drawn until the list has looked where it is, which it does
  // before the window is next painted.
  const [range, setRange] = useState<RowRange>({ first: 0, end: 0 });

  const look = useCallback(() => {
    const element = list.current;
    if (!element) return;
    const view = scrollerOf(element)?.getBoundingClientRect();
    const top = (view?.top ?? 0) - element.getBoundingClientRect().top;
    const next = rowsInView(top, view?.height ?? 0, count, ROW_HEIGHT);
    setRange((previous) =>
      previous.first === next.first && previous.end === next.end
        ? previous
        : next,
    );
  }, [count]);

  // Where this list sits can change whenever anything above it does, so it
  // looks again every time it is drawn.
  useLayoutEffect(look);

  useLayoutEffect(() => {
    const scroller = list.current && scrollerOf(list.current);
    if (!scroller) return;
    scroller.addEventListener("scroll", look, { passive: true });
    const observer = new ResizeObserver(look);
    observer.observe(scroller);
    return () => {
      scroller.removeEventListener("scroll", look);
      observer.disconnect();
    };
  }, [look]);

  // After the rows exist, move the list — not the grid — so the chosen
  // photo's folder is inside the window. A folder already in view stays.
  useLayoutEffect(() => {
    if (revealIndex === null) return;
    const element = list.current;
    if (!element) return;
    const scroller = scrollerOf(element);
    if (!scroller) return;
    const next = scrollTopToReveal(
      scroller.scrollTop,
      scroller.getBoundingClientRect().height,
      rowTopInScroller(element, scroller, revealIndex),
      ROW_HEIGHT,
    );
    if (next === scroller.scrollTop) return;
    scroller.scrollTop = next;
    look();
  }, [revealIndex, revealKey, look]);

  // A search brings its folder into view. This does not follow the photo
  // the keyboard is on; that scroll is the effect above.
  useLayoutEffect(() => {
    if (spotlightIndex == null) return;
    const element = list.current;
    if (!element) return;
    const scroller = scrollerOf(element);
    if (!scroller) return;
    const next = scrollTopToReveal(
      scroller.scrollTop,
      scroller.getBoundingClientRect().height,
      rowTopInScroller(element, scroller, spotlightIndex),
      ROW_HEIGHT,
    );
    if (next === scroller.scrollTop) return;
    scroller.scrollTop = next;
    look();
  }, [spotlightToken, spotlightIndex, look]);

  const end = Math.min(range.end, count);
  const first = Math.min(range.first, end);
  return (
    <ul
      ref={list}
      className="folder-rows"
      // How many rows there are, drawn or not, for the measuring script.
      data-rows={count}
      style={{ height: count * ROW_HEIGHT, paddingTop: first * ROW_HEIGHT }}
    >
      {rows.slice(first, end).map((row) => (
        <li key={keyOf(row)} aria-level={levelOf?.(row)}>
          {children(row)}
        </li>
      ))}
    </ul>
  );
}

/** The element whose scrolling moves `element`, if there is one. */
function scrollerOf(element: HTMLElement): HTMLElement | null {
  for (
    let above = element.parentElement;
    above !== null;
    above = above.parentElement
  ) {
    const { overflowY } = getComputedStyle(above);
    if (overflowY === "auto" || overflowY === "scroll") return above;
  }
  return null;
}

interface FolderButtonProps {
  listed: ListedFolder;
  /** Whether the grid is showing this folder. */
  open: boolean;
  /** Photos were added or changed since this folder was last opened. */
  changed: boolean;
  onOpen: (folder: Folder) => void;
  onMenu: (folder: Folder, name: string, x: number, y: number) => void;
  onDropItems?: (folderId: number, ids: number[]) => void;
  onMergeFolder?: (sourceFolderId: number, destFolderId: number) => void;
}

function FolderButton({
  listed,
  open,
  changed,
  onOpen,
  onMenu,
  onDropItems,
  onMergeFolder,
}: FolderButtonProps) {
  const hidden = listed.folder.hidden === true;
  const [over, setOver] = useState(false);
  // A drag that ends without a drop, including Escape, never leaves the
  // highlight on.
  useEffect(() => {
    if (!over) return;
    const clear = () => setOver(false);
    window.addEventListener("dragend", clear);
    return () => window.removeEventListener("dragend", clear);
  }, [over]);
  function onDragStart(event: DragEvent<HTMLButtonElement>) {
    event.dataTransfer.setData(FOLDER_DRAG, String(listed.folder.id));
    event.dataTransfer.setData("text/plain", `folder:${listed.folder.id}`);
    event.dataTransfer.effectAllowed = "move";
    beginFolderDrag(listed.folder.id);
    // The installed app cancels every other drag. This one is ours.
    event.stopPropagation();
  }
  function onDragOver(event: DragEvent<HTMLDivElement>) {
    if (!dragMayDropOn(listed.folder.id, event.dataTransfer)) {
      if (over) setOver(false);
      return;
    }
    event.preventDefault();
    event.dataTransfer.dropEffect = "move";
    if (!over) setOver(true);
  }
  function onDragLeave(event: DragEvent<HTMLDivElement>) {
    const next = event.relatedTarget;
    if (next instanceof Node && event.currentTarget.contains(next)) return;
    setOver(false);
  }
  function onDrop(event: DragEvent<HTMLDivElement>) {
    event.preventDefault();
    setOver(false);
    const allowed = dragMayDropOn(listed.folder.id, event.dataTransfer);
    const ids = droppedIds(event.dataTransfer);
    const source = droppedFolder(event.dataTransfer);
    endDrag();
    if (!allowed) return;
    if (ids) {
      onDropItems?.(listed.folder.id, ids);
      return;
    }
    if (source !== null && source !== listed.folder.id) {
      onMergeFolder?.(source, listed.folder.id);
    }
  }
  let className = "folder-row";
  if (hidden) className += " hidden";
  if (over) className += " drop-target";
  return (
    <div
      className={className}
      onDragOver={onDragOver}
      onDragEnter={onDragOver}
      onDragLeave={onDragLeave}
      onDrop={onDrop}
    >
      <button
        type="button"
        className="folder"
        draggable
        data-drag="folder"
        aria-current={open ? "true" : undefined}
        data-folder-id={listed.folder.id}
        data-folder-name={listed.name}
        data-changed={changed ? "true" : undefined}
        aria-description={
          changed
            ? "New or changed photos since this folder was last opened"
            : undefined
        }
        onClick={() => onOpen(listed.folder)}
        onDragStart={onDragStart}
        onDragEnd={endDrag}
        onContextMenu={(event: MouseEvent<HTMLButtonElement>) => {
          event.preventDefault();
          event.stopPropagation();
          onMenu(listed.folder, listed.name, event.clientX, event.clientY);
        }}
      >
        <FolderMark changed={changed} />
        <span className="folder-name" title={listed.path}>
          {listed.name}
        </span>
        <span className="folder-count">
          {formatCount(listed.folder.itemCount)}
        </span>
      </button>
    </div>
  );
}
