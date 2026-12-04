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
  getSettings,
  rememberSetting,
  showFolder,
  type Folder,
  type LibraryFolder,
  type View,
} from "./core";
import { HIDE_PIN_SETTING, readStoredPin, type StoredPin } from "./hidePin";
import PinDialog from "./PinDialog";
import TileMenu from "./TileMenu";
import {
  folderTree,
  foldersByDate,
  rowsInView,
  treeRows,
  type ListedFolder,
  type RowRange,
  type TreeRow,
} from "./folderViews";
import { droppedFolder, droppedIds, FOLDER_DRAG, isOurDrag } from "./dragging";
import { countOf, fileManagerName, formatCount } from "./format";
import { remember } from "./settings";

/** The two ways the folders can be listed. */
type Listing = "date" | "tree";

const LISTINGS: { listing: Listing; label: string; title: string }[] = [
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

/** How tall every row of the list is, in pixels. `App.css` sets the same. */
const ROW_HEIGHT = 27;

interface FolderListProps {
  libraryFolders: LibraryFolder[];
  totalItems: number;
  /** The view the grid is showing, which is marked in the list. */
  view: View;
  /** Folders with photos added or changed since they were last opened. */
  changedFolders: ReadonlySet<number>;
  /** How the list was laid out last time, or `null` for the usual way. */
  startListing: Listing | null;
  /** The folders of the tree that were closed last time, by their keys. */
  startClosed: string[];
  onOpen: (view: View) => void;
  onRemove: (libraryFolder: LibraryFolder) => void;
  onSetWatch: (libraryFolder: LibraryFolder, watch: boolean) => void;
  onRescan: (libraryFolder: LibraryFolder) => void;
  /** Hidden folders stay in the list, dimmed, when this is on. */
  showHidden: boolean;
  onHideFolder: (folderId: number, hidden: boolean) => void;
  /** A sentence to show when showing the folder in Explorer or Finder fails. */
  onNotice: (message: string) => void;
  /** Photos were dropped on a folder. */
  onDropItems?: (folderId: number, ids: number[]) => void;
  /** One folder was dropped on another, to merge them. */
  onMergeFolder?: (sourceFolderId: number, destFolderId: number) => void;
}

/**
 * The left-hand list: "All photos", then the folders that hold photos or
 * videos, either by date or as a tree. Clicking a folder shows it in the
 * grid.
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
  changedFolders,
  startListing,
  startClosed,
  onOpen,
  onRemove,
  onSetWatch,
  onRescan,
  showHidden,
  onHideFolder,
  onNotice,
  onDropItems,
  onMergeFolder,
}: FolderListProps) {
  const [listing, setListing] = useState<Listing>(startListing ?? "date");
  const [menu, setMenu] = useState<{ x: number; y: number; folder: Folder; name: string } | null>(
    null,
  );
  /** The hidden folder waiting for a PIN, and the PIN already stored, once known. */
  const [pinFor, setPinFor] = useState<{ id: number; name: string } | null>(null);
  const [storedPin, setStoredPin] = useState<StoredPin | null | undefined>(undefined);
  // Rows of the tree that have been closed. Everything starts open, the
  // first time.
  const [closed, setClosed] = useState<ReadonlySet<string>>(
    () => new Set(startClosed),
  );

  useEffect(() => {
    if (pinFor === null) return;
    let stale = false;
    getSettings()
      .then((saved) => {
        if (!stale) setStoredPin(readStoredPin(saved[HIDE_PIN_SETTING]));
      })
      .catch(() => {
        if (!stale) setStoredPin(null);
      });
    return () => {
      stale = true;
    };
  }, [pinFor]);

  const listed = showHidden ? libraryFolders : visibleFolders(libraryFolders);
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
    const stillThere = new Set(libraryFolders.map(({ id }) => String(id)));
    remember(
      "closedFolders",
      [...next].filter((key) => stillThere.has(key.split("/", 1)[0])),
    );
  };
  const choose = (chosen: Listing) => {
    setListing(chosen);
    remember("folderList", chosen);
  };
  const openMenu = (folder: Folder, name: string, x: number, y: number) =>
    setMenu({ folder, name, x, y });

  return (
    <nav className="folder-list" aria-label="Folders">
      <button
        type="button"
        className="folder all-photos"
        aria-current={view.kind === "all" ? "true" : undefined}
        onClick={() => onOpen({ kind: "all" })}
      >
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
            {option.label}
          </button>
        ))}
      </div>
      {listing === "date" ? (
        <FoldersByDate
          libraryFolders={listed}
          openFolderId={openFolderId}
          changedFolders={changedFolders}
          onOpen={openFolder}
          onRemove={onRemove}
          onSetWatch={onSetWatch}
          onRescan={onRescan}
          onMenu={openMenu}
          onDropItems={onDropItems}
          onMergeFolder={onMergeFolder}
        />
      ) : (
        listed.map((libraryFolder) => (
          <section key={libraryFolder.id} aria-label={libraryFolder.name}>
            <LibraryFolderHeader
              libraryFolder={libraryFolder}
              onRemove={onRemove}
              onSetWatch={onSetWatch}
              onRescan={onRescan}
            />
            <FolderTree
              libraryFolder={libraryFolder}
              openFolderId={openFolderId}
              changedFolders={changedFolders}
              closed={closed}
              onOpen={openFolder}
              onToggle={toggle}
              onMenu={openMenu}
              onDropItems={onDropItems}
              onMergeFolder={onMergeFolder}
            />
          </section>
        ))
      )}
      {menu &&
        createPortal(
          <TileMenu
            x={menu.x}
            y={menu.y}
            label="For this folder"
            items={
              menu.folder.hidden === true
                ? [
                    {
                      label: `Show in ${fileManagerName()}`,
                      onChoose: () => {
                        showFolder(menu.folder.id).catch((error: unknown) =>
                          onNotice(String(error)),
                        );
                      },
                    },
                    {
                      label: "Unhide",
                      onChoose: () => {
                        setStoredPin(undefined);
                        setPinFor({ id: menu.folder.id, name: menu.name });
                      },
                    },
                  ]
                : [
                    {
                      label: `Show in ${fileManagerName()}`,
                      onChoose: () => {
                        showFolder(menu.folder.id).catch((error: unknown) =>
                          onNotice(String(error)),
                        );
                      },
                    },
                    {
                      label: "Hide",
                      onChoose: () => onHideFolder(menu.folder.id, true),
                    },
                  ]
            }
            unavailable={null}
            onClose={() => setMenu(null)}
          />,
          document.body,
        )}
      {pinFor &&
        storedPin !== undefined &&
        createPortal(
          <PinDialog
            stored={storedPin}
            folderName={pinFor.name}
            onCancel={() => setPinFor(null)}
            onAccept={(created) => {
              const folderId = pinFor.id;
              const finish = () => {
                onHideFolder(folderId, false);
                setPinFor(null);
              };
              if (created === null) {
                finish();
                return;
              }
              rememberSetting(HIDE_PIN_SETTING, JSON.stringify(created))
                .then(finish)
                .catch((error: unknown) => onNotice(String(error)));
            }}
          />,
          document.body,
        )}
    </nav>
  );
});

interface FoldersByDateProps {
  libraryFolders: LibraryFolder[];
  openFolderId: number | null;
  changedFolders: ReadonlySet<number>;
  onOpen: (folder: Folder) => void;
  onRemove: (libraryFolder: LibraryFolder) => void;
  onSetWatch: (libraryFolder: LibraryFolder, watch: boolean) => void;
  onRescan: (libraryFolder: LibraryFolder) => void;
  onMenu: (folder: Folder, name: string, x: number, y: number) => void;
  onDropItems?: (folderId: number, ids: number[]) => void;
  onMergeFolder?: (sourceFolderId: number, destFolderId: number) => void;
}

function FoldersByDate({
  libraryFolders,
  openFolderId,
  changedFolders,
  onOpen,
  onRemove,
  onSetWatch,
  onRescan,
  onMenu,
  onDropItems,
  onMergeFolder,
}: FoldersByDateProps) {
  const groups = useMemo(() => foldersByDate(libraryFolders), [libraryFolders]);
  return (
    <div className="by-date">
      {/* This list mixes the folders of every library folder, so the
          library folders themselves, with how their scan is going and the
          way to remove them, are listed first. */}
      <section aria-label="Library folders">
        {libraryFolders.map((libraryFolder) => (
          <LibraryFolderHeader
            key={libraryFolder.id}
            libraryFolder={libraryFolder}
            onRemove={onRemove}
            onSetWatch={onSetWatch}
            onRescan={onRescan}
          />
        ))}
      </section>
      {groups.map(({ year, folders }) => {
        const heading = year === null ? "No date" : String(year);
        return (
          <section key={heading} aria-label={heading}>
            <h2 className="year-heading">{heading}</h2>
            <Rows rows={folders} keyOf={(listed) => listed.folder.id}>
              {(listed) => (
                <FolderButton
                  listed={listed}
                  open={listed.folder.id === openFolderId}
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
  changedFolders: ReadonlySet<number>;
  closed: ReadonlySet<string>;
  onOpen: (folder: Folder) => void;
  onToggle: (key: string) => void;
  onMenu: (folder: Folder, name: string, x: number, y: number) => void;
  onDropItems?: (folderId: number, ids: number[]) => void;
  onMergeFolder?: (sourceFolderId: number, destFolderId: number) => void;
}

function FolderTree({
  libraryFolder,
  openFolderId,
  changedFolders,
  closed,
  onOpen,
  onToggle,
  onMenu,
  onDropItems,
  onMergeFolder,
}: FolderTreeProps) {
  const nodes = useMemo(() => folderTree(libraryFolder), [libraryFolder]);
  const rows = useMemo(() => treeRows(nodes, closed), [nodes, closed]);
  if (rows.length === 0) return null;
  return (
    <Rows
      rows={rows}
      keyOf={({ node }) => node.key}
      levelOf={({ depth }) => depth + 1}
    >
      {(row) => (
        <TreeRowContent
          row={row}
          expanded={row.node.children.length > 0 && !closed.has(row.node.key)}
          open={row.node.folder?.id === openFolderId}
          changed={
            row.node.folder !== null && changedFolders.has(row.node.folder.id)
          }
          onOpen={onOpen}
          onToggle={onToggle}
          onMenu={onMenu}
          onDropItems={onDropItems}
          onMergeFolder={onMergeFolder}
        />
      )}
    </Rows>
  );
}

interface TreeRowContentProps {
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
  onDropItems?: (folderId: number, ids: number[]) => void;
  onMergeFolder?: (sourceFolderId: number, destFolderId: number) => void;
}

function TreeRowContent({
  row: { node, depth },
  expanded,
  open,
  changed,
  onOpen,
  onToggle,
  onMenu,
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
        aria-expanded={expanded}
        onClick={() => onToggle(node.key)}
      >
        <span className="tree-arrow" aria-hidden="true">
          {arrow}
        </span>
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
  /** Draws one row. */
  children: (row: Row) => ReactNode;
}

/**
 * A list of rows that takes the room of all of them but only draws the ones
 * in view, and a few either side. A list of thousands of folders drawn in
 * full slowed the whole window down, the grid's scrolling included.
 */
function Rows<Row>({ rows, keyOf, levelOf, children }: RowsProps<Row>) {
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
  function onDragStart(event: DragEvent<HTMLButtonElement>) {
    event.dataTransfer.setData(FOLDER_DRAG, String(listed.folder.id));
    event.dataTransfer.setData("text/plain", `folder:${listed.folder.id}`);
    event.dataTransfer.effectAllowed = "move";
  }
  function onDragOver(event: DragEvent<HTMLDivElement>) {
    if (!isOurDrag(event.dataTransfer)) return;
    event.preventDefault();
    event.dataTransfer.dropEffect = "move";
    setOver(true);
  }
  function onDrop(event: DragEvent<HTMLDivElement>) {
    event.preventDefault();
    setOver(false);
    const ids = droppedIds(event.dataTransfer);
    if (ids) {
      onDropItems?.(listed.folder.id, ids);
      return;
    }
    const source = droppedFolder(event.dataTransfer);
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
      onDragLeave={() => setOver(false)}
      onDrop={onDrop}
    >
      <button
        type="button"
        className="folder"
        draggable
        aria-current={open ? "true" : undefined}
        data-changed={changed ? "true" : undefined}
        aria-description={
          changed
            ? "New or changed photos since this folder was last opened"
            : undefined
        }
        onClick={() => onOpen(listed.folder)}
        onDragStart={onDragStart}
        onContextMenu={(event: MouseEvent<HTMLButtonElement>) => {
          event.preventDefault();
          event.stopPropagation();
          onMenu(listed.folder, listed.name, event.clientX, event.clientY);
        }}
      >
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

interface LibraryFolderHeaderProps {
  libraryFolder: LibraryFolder;
  onRemove: (libraryFolder: LibraryFolder) => void;
  onSetWatch: (libraryFolder: LibraryFolder, watch: boolean) => void;
  onRescan: (libraryFolder: LibraryFolder) => void;
}

function LibraryFolderHeader({
  libraryFolder,
  onRemove,
  onSetWatch,
  onRescan,
}: LibraryFolderHeaderProps) {
  const watch = libraryFolder.watch !== false;
  return (
    <>
      <header className="library-folder">
        <span className="folder-name" title={libraryFolder.path}>
          {libraryFolder.name}
        </span>
        <span className="folder-count">
          {formatCount(libraryFolder.itemCount)}
        </span>
        <button
          type="button"
          className="folder-setting"
          title={
            watch
              ? "Checked again every time Lightfolder starts. Choose this to scan only when asked."
              : "Checked only when added or when you ask. Choose this to check it every time Lightfolder starts."
          }
          aria-pressed={watch}
          onClick={() => onSetWatch(libraryFolder, !watch)}
        >
          {watch ? "Watch always" : "Scan once"}
        </button>
        <button
          type="button"
          className="folder-setting"
          onClick={() => onRescan(libraryFolder)}
        >
          Rescan now
        </button>
        <button
          type="button"
          className="icon-button"
          title="Remove from library"
          aria-label={`Remove ${libraryFolder.name} from library`}
          onClick={() => onRemove(libraryFolder)}
        >
          ×
        </button>
      </header>
      <ScanLine libraryFolder={libraryFolder} />
    </>
  );
}

function ScanLine({ libraryFolder }: { libraryFolder: LibraryFolder }) {
  const { scan } = libraryFolder;
  if (scan.state === "scanning") {
    return (
      <p className="scan-line">
        Scanning… {countOf(scan.filesFound, "file", "files")} found
      </p>
    );
  }
  if (libraryFolder.offline) {
    return (
      <p className="scan-line scan-failed" role="alert">
        Offline. This folder could not be listed, so nothing was removed.
      </p>
    );
  }
  if (scan.state === "failed") {
    return (
      <p className="scan-line scan-failed" role="alert">
        This folder could not be read. {scan.message}
      </p>
    );
  }
  if (libraryFolder.itemCount === 0) {
    return (
      <>
        <p className="scan-line">No photos or videos found.</p>
        {paceNote(libraryFolder)}
      </>
    );
  }
  return paceNote(libraryFolder);
}

function paceNote(libraryFolder: LibraryFolder) {
  if (libraryFolder.watch === false || libraryFolder.offline) {
    return null;
  }
  if (libraryFolder.pace === "timed") {
    return <p className="scan-line">Checking every 15 minutes.</p>;
  }
  if (libraryFolder.pace === "live") {
    return <p className="scan-line">Watching live.</p>;
  }
  if (libraryFolder.marksInIndexOnly) {
    return (
      <p className="scan-line">
        Stars and hidden marks are kept in the index only. This folder could
        not be written.
      </p>
    );
  }
  return null;
}

/** A hidden folder, and everything inside it, leaves the list until shown. */
function visibleFolders(libraryFolders: LibraryFolder[]): LibraryFolder[] {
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
      (other.relPath === "" ||
        folder.relPath.startsWith(`${other.relPath}/`)),
  );
}
