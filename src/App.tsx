import { useCallback, useEffect, useState } from "react";
import {
  addFolder,
  getAppInfo,
  removeLibraryFolder,
  type AppInfo,
  type LibraryFolder,
  type Sort,
  type View,
} from "./core";
import FolderList from "./FolderList";
import { countOf } from "./format";
import Grid from "./Grid";
import RemoveFolderDialog from "./RemoveFolderDialog";
import { keepOnlyInView, NO_SELECTION, type Selection } from "./selection";
import { useLibrary } from "./useLibrary";
import { useThumbnailProgress } from "./useThumbnails";
import { useView } from "./useView";

const ALL_PHOTOS: View = { kind: "all" };

/** The choices in the Sort box, in the order shown. */
const SORTS: { label: string; sort: Sort }[] = [
  { label: "Name, A to Z", sort: { by: "name", descending: false } },
  { label: "Name, Z to A", sort: { by: "name", descending: true } },
];

/** Thumbnail sizes the slider offers, in pixels. */
const TILE_SIZE = { smallest: 96, largest: 320, step: 8, initial: 160 };

export default function App() {
  const appInfo = useAppInfo();
  const { library, error } = useLibrary();
  const thumbnailProgress = useThumbnailProgress();
  const [notice, setNotice] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);
  const [removing, setRemoving] = useState<LibraryFolder | null>(null);
  const [openedView, setOpenedView] = useState<View>(ALL_PHOTOS);
  const [sortChoice, setSortChoice] = useState(0);
  const [tileSize, setTileSize] = useState(TILE_SIZE.initial);
  const [selection, setSelection] = useState<Selection>(NO_SELECTION);

  const libraryFolders = library?.libraryFolders ?? [];
  // A folder that has just been removed from the library cannot stay open.
  const view =
    openedView.kind === "folder" &&
    !libraryFolders.some(({ folders }) =>
      folders.some((folder) => folder.id === openedView.folderId),
    )
      ? ALL_PHOTOS
      : openedView;
  const { loaded, error: viewError } = useView(
    view,
    SORTS[sortChoice].sort,
    library,
  );
  const ids = loaded?.ids;

  // Items that have left the view, because their folder was removed, cannot
  // stay selected. Checked once each time the list of items changes.
  const [checkedIds, setCheckedIds] = useState(ids);
  if (ids !== checkedIds) {
    setCheckedIds(ids);
    if (ids) setSelection(keepOnlyInView(selection, ids));
  }

  const onOpenView = useCallback((view: View) => {
    setOpenedView(view);
    setSelection(NO_SELECTION);
  }, []);

  async function onAddFolder() {
    setNotice(null);
    setAdding(true);
    try {
      const result = await addFolder();
      if (result.outcome === "alreadyInLibrary") {
        setNotice("That folder is already in your library.");
      }
    } catch (error) {
      setNotice(`The folder could not be added. ${String(error)}`);
    } finally {
      setAdding(false);
    }
  }

  async function onConfirmRemove() {
    if (!removing) return;
    const libraryFolderId = removing.id;
    setRemoving(null);
    setNotice(null);
    try {
      await removeLibraryFolder(libraryFolderId);
    } catch (error) {
      setNotice(`The folder could not be removed. ${String(error)}`);
    }
  }

  const onCancelRemove = useCallback(() => setRemoving(null), []);

  const filesFoundSoFar = libraryFolders.reduce(
    (count, { scan }) =>
      scan.state === "scanning" ? count + scan.filesFound : count,
    0,
  );
  const scanning = libraryFolders.some(({ scan }) => scan.state === "scanning");

  return (
    <div className="app">
      <header className="toolbar">
        <button
          type="button"
          className="primary"
          onClick={onAddFolder}
          disabled={adding || library === null}
        >
          Add folder
        </button>
        <label className="toolbar-control">
          Sort
          <select
            value={sortChoice}
            onChange={(event) => setSortChoice(Number(event.target.value))}
          >
            {SORTS.map(({ label }, choice) => (
              <option key={label} value={choice}>
                {label}
              </option>
            ))}
          </select>
        </label>
        <label className="toolbar-control toolbar-end">
          Size
          <input
            type="range"
            aria-label="Thumbnail size"
            min={TILE_SIZE.smallest}
            max={TILE_SIZE.largest}
            step={TILE_SIZE.step}
            value={tileSize}
            onChange={(event) => setTileSize(Number(event.target.value))}
          />
        </label>
      </header>

      <div className="workspace">
        <aside className="sidebar">
          <FolderList
            libraryFolders={libraryFolders}
            totalItems={library?.totalItems ?? 0}
            view={view}
            onOpen={onOpenView}
            onRemove={setRemoving}
          />
        </aside>

        <main className="content">
          {notice && (
            <p className="notice" role="status">
              {notice}
            </p>
          )}
          {error !== null ? (
            <div className="empty-state" role="alert">
              <h1>Lightfolder could not open its index</h1>
              <p>{error}</p>
            </div>
          ) : library === null ? null : libraryFolders.length === 0 ? (
            <div className="empty-state">
              <h1>No folders yet</h1>
              <p>
                Choose “Add folder” to pick a folder of photos and videos. Its
                subfolders are included.
              </p>
            </div>
          ) : viewError !== null ? (
            <div className="empty-state" role="alert">
              <h1>This view could not be shown</h1>
              <p>{viewError}</p>
            </div>
          ) : !loaded ? null : loaded.ids.length === 0 ? (
            <div className="empty-state">
              <h1>{scanning ? "Scanning…" : "No photos or videos here"}</h1>
            </div>
          ) : (
            <Grid
              viewKey={loaded.key}
              ids={loaded.ids}
              folderId={loaded.folderId}
              tileSize={tileSize}
              selection={selection}
              onSelectionChange={setSelection}
            />
          )}
        </main>
      </div>

      <footer className="status-bar">
        <span>
          {ids
            ? countOf(ids.length, "item", "items")
            : library
              ? countOf(library.totalItems, "item", "items")
              : ""}
        </span>
        {selection.ids.size > 0 && (
          <span>{countOf(selection.ids.size, "selected", "selected")}</span>
        )}
        <span role="status">
          {scanning
            ? `Scanning… ${countOf(filesFoundSoFar, "file", "files")} found`
            : ""}
        </span>
        {thumbnailProgress && (
          <span>
            Making thumbnails {thumbnailProgress.done.toLocaleString("en-US")}{" "}
            of {thumbnailProgress.total.toLocaleString("en-US")}
          </span>
        )}
        <span className="status-version">
          {appInfo ? `Version ${appInfo.version}` : ""}
        </span>
      </footer>

      {removing && (
        <RemoveFolderDialog
          libraryFolder={removing}
          onCancel={onCancelRemove}
          onConfirm={onConfirmRemove}
        />
      )}
    </div>
  );
}

function useAppInfo(): AppInfo | null {
  const [appInfo, setAppInfo] = useState<AppInfo | null>(null);

  useEffect(() => {
    let cancelled = false;
    getAppInfo()
      .then((info) => {
        if (!cancelled) setAppInfo(info);
      })
      .catch(() => {
        // The core is unreachable when the UI runs in a plain web browser
        // ("npm run dev"). The window still works; it just shows no version.
      });
    return () => {
      cancelled = true;
    };
  }, []);

  return appInfo;
}
