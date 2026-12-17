import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import AboutDialog from "./AboutDialog";
import SettingsDialog from "./SettingsDialog";
import {
  AddFolderGlyph,
  AllGlyph,
  DuplicatesGlyph,
  GeotagGlyph,
  ManagerGlyph,
  PhotoGlyph,
  PropertiesGlyph,
  SortGlyph,
  StarGlyph,
  VideoGlyph,
} from "./ChromeIcons";
import {
  addFolder,
  getAppInfo,
  cancelSave,
  onSaveProgress,
  type SaveProgress,
  findDuplicates,
  cancelFindDuplicates,
  onDuplicateProgress,
  type DuplicateProgress,
  type DuplicateReport,
  listChildFolders,
  removeLibraryFolder,
  rescanLibraryFolder,
  setFolderIncluded,
  undoMove,
  setFolderHidden,
  setLibraryFolderWatch,
  type AppInfo,
  type LibraryFolder,
  type Sort,
  type View,
  type MediaChoice,
  type ViewFilter,
  type Turn,
  type FilterFacts,
  type NameHit,
  type FolderRenameDone,
  getFilterFacts,
  OPEN_FILTER,
} from "./core";
import DuplicatesView from "./DuplicatesView";
import FolderList, { type FolderFocus } from "./FolderList";
import FolderManager from "./FolderManager";
import MoveDialog, { type MoveFinished, type PendingMove } from "./MoveDialog";
import BatchDialog from "./BatchDialog";
import ExportDialog from "./ExportDialog";
import RotateDialog from "./RotateDialog";
import DeleteDialog from "./DeleteDialog";
import RenameDialog from "./RenameDialog";
import { arrangeFolders, runAt } from "./continuous";
import { leaveOut, putBack, withoutItems, type LeftOut } from "./gridNow";
import { OPEN_TOP_FILTER, type TopFilterValue } from "./filters";
import TopFilters from "./TopFilters";
import { countOf } from "./format";
import { foldersInOrder, type FolderListing } from "./folderViews";
import {
  acknowledgeFolder,
  baselineFolders,
  changedFolderIds,
  folderById,
  type SeenFolders,
} from "./folderSeen";
import Grid, { type GridJump } from "./Grid";
import PhotoToastCard from "./PhotoToastCard";
import { useNewPhotoToast } from "./useNewPhotoToast";
import Viewer from "./Viewer";
import PropertiesPanel from "./PropertiesPanel";
import RemoveFolderDialog from "./RemoveFolderDialog";
import { keepOnlyInView, NO_SELECTION, selectOnly, type Selection } from "./selection";
import { remember, useSavedSettings, type Settings } from "./settings";
import { useDetailsProgress } from "./useDetails";
import { useLibrary } from "./useLibrary";
import { useThumbnailProgress } from "./useThumbnails";
import { onViewSettled, useView, viewRequestsSoFar } from "./useView";

const ALL_PHOTOS: View = { kind: "all" };

/**
 * The choices in the Sort box, in the order shown. The first is the one
 * the app opens with.
 */
const SORTS: { key: string; label: string; sort: Sort }[] = [
  {
    key: "date-oldest",
    label: "Date taken, oldest first",
    sort: { by: "date", descending: false },
  },
  {
    key: "date-newest",
    label: "Date taken, newest first",
    sort: { by: "date", descending: true },
  },
  {
    key: "name-a-z",
    label: "Name, A to Z",
    sort: { by: "name", descending: false },
  },
  {
    key: "name-z-a",
    label: "Name, Z to A",
    sort: { by: "name", descending: true },
  },
  {
    key: "size-smallest",
    label: "Size, smallest first",
    sort: { by: "size", descending: false },
  },
  {
    key: "size-largest",
    label: "Size, largest first",
    sort: { by: "size", descending: true },
  },
];

/** The one empty list, so that what the folder list is given stays the same. */
const NO_FOLDERS: LibraryFolder[] = [];

/** No folder is bold until the library has been noted. */
const NO_CHANGED_FOLDERS = new Set<number>();

/** Thumbnail sizes the slider offers, in pixels. */
const TILE_SIZE = { smallest: 48, largest: 640, step: 8, initial: 160 };

/**
 * The window. It is drawn once what was remembered from last time has
 * been fetched, which takes a moment, so that it opens as it was left
 * instead of opening the usual way and then changing.
 */
export default function App() {
  const saved = useSavedSettings();
  return saved === null ? null : <Window saved={saved} />;
}

/** The slider's size nearest to `size` that it can be set to. */
function nearestTileSize(size: number): number {
  const { smallest, largest, step } = TILE_SIZE;
  const stepped = smallest + Math.round((size - smallest) / step) * step;
  return Math.min(largest, Math.max(smallest, stepped));
}

/**
 * The count of files read, kept out of the window's own state. The window
 * only hears when that count means the date order may have changed, which
 * is every couple of seconds, not on every progress report.
 */
function DetailsClock({ onVersion }: { onVersion: (version: number) => void }) {
  const { version } = useDetailsProgress();
  useEffect(() => {
    onVersion(version);
  }, [version, onVersion]);
  return null;
}

/** The status lines. They redraw on their own, so the grid does not. */
function WorkStatus() {
  const details = useDetailsProgress();
  const thumbnailProgress = useThumbnailProgress();
  return (
    <>
      {details.progress && (
        <span>
          Reading details {details.progress.done.toLocaleString("en-US")} of{" "}
          {details.progress.total.toLocaleString("en-US")}
          {details.progress.left && `, ${details.progress.left}`}
        </span>
      )}
      {thumbnailProgress && (
        <span>
          Making thumbnails {thumbnailProgress.done.toLocaleString("en-US")} of{" "}
          {thumbnailProgress.total.toLocaleString("en-US")}
          {thumbnailProgress.left && `, ${thumbnailProgress.left}`}
        </span>
      )}
    </>
  );
}

function Window({ saved }: { saved: Settings }) {
  const appInfo = useAppInfo();
  const [detailsVersion, setDetailsVersion] = useState(0);
  const onDetailsVersion = useCallback((version: number) => {
    setDetailsVersion((current) => (current === version ? current : version));
  }, []);
  // Folders are listed by date, and dates change as files are read.
  const { library, error, changes } = useLibrary(detailsVersion);
  const { toast, dismiss } = useNewPhotoToast();
  const [notice, setNotice] = useState<string | null>(null);
  const [saving, setSaving] = useState<SaveProgress | null>(null);
  const [duplicateProgress, setDuplicateProgress] = useState<DuplicateProgress | null>(null);
  const [duplicates, setDuplicates] = useState<DuplicateReport | null>(null);
  const [adding, setAdding] = useState(false);
  const [removing, setRemoving] = useState<LibraryFolder | null>(null);
  const [pendingMove, setPendingMove] = useState<PendingMove | null>(null);
  const [pendingRename, setPendingRename] = useState<{ id: number; name: string } | null>(null);
  const [pendingDelete, setPendingDelete] = useState<number[] | null>(null);
  const [pendingBatch, setPendingBatch] = useState<number[] | null>(null);
  const [pendingRotate, setPendingRotate] = useState<{ ids: number[]; turn: Turn } | null>(null);
  const [pendingExport, setPendingExport] = useState<number[] | null>(null);
  const [aboutShown, setAboutShown] = useState(false);
  const [settingsShown, setSettingsShown] = useState(false);
  const [managerOpen, setManagerOpen] = useState(false);
  const [listing, setListing] = useState<FolderListing>(saved.folderList ?? "date");
  /** All photos is the place until a folder is clicked or scrolled to. */
  const [pinnedAll, setPinnedAll] = useState(true);
  const [activeFolderId, setActiveFolderId] = useState<number | null>(null);
  const [jump, setJump] = useState<GridJump>({ token: 0, folderId: null });
  /** The folder a search asked the list to show. */
  const [folderFocus, setFolderFocus] = useState<FolderFocus | null>(null);
  const focusToken = useRef(0);
  /** Moves closed tree rows after a folder is renamed, from either place. */
  const retargetClosed = useRef<(done: FolderRenameDone) => void>(() => {});
  /** A search pick that is waiting for the grid's list to include it. */
  const pendingNav = useRef<NameHit | null>(null);
  const [sortKey, setSortKey] = useState(() =>
    SORTS.some(({ key }) => key === saved.sort)
      ? (saved.sort as string)
      : SORTS[0].key,
  );
  const [propertiesShown, setPropertiesShown] = useState(
    saved.propertiesShown ?? true,
  );
  const [showHidden, setShowHidden] = useState(saved.showHidden);
  const [media, setMedia] = useState<MediaChoice>(saved.media ?? "all");
  const [starredOnly, setStarredOnly] = useState(saved.starredOnly);
  const [geotaggedOnly, setGeotaggedOnly] = useState(saved.geotaggedOnly);
  const [top, setTop] = useState<TopFilterValue>(OPEN_TOP_FILTER);
  const [facts, setFacts] = useState<FilterFacts | null>(null);
  const [tileSize, setTileSize] = useState(() =>
    saved.tileSize === null
      ? TILE_SIZE.initial
      : nearestTileSize(saved.tileSize),
  );
  const [seenFolders, setSeenFolders] = useState<SeenFolders | null>(
    saved.seenFolders,
  );
  const [selection, setSelection] = useState<Selection>(NO_SELECTION);
  /** The item shown full-window, or null. Kept by its number, so a re-sort stays on it. */
  const [viewId, setViewId] = useState<number | null>(null);

  const libraryFolders = library?.libraryFolders ?? NO_FOLDERS;
  // A folder that has just been removed from the library cannot stay the
  // one the list is marking. The photos of the folders that remain stay
  // in the same scroll.
  if (
    library !== null &&
    activeFolderId !== null &&
    !libraryFolders.some(({ folders }) =>
      folders.some((folder) => folder.id === activeFolderId),
    )
  ) {
    setActiveFolderId(null);
    setPinnedAll(true);
    setJump((current) => ({ token: current.token + 1, folderId: null }));
  }
  const listView: View =
    pinnedAll || activeFolderId === null
      ? ALL_PHOTOS
      : { kind: "folder", folderId: activeFolderId };
  const sort = (SORTS.find(({ key }) => key === sortKey) ?? SORTS[0]).sort;
  const filter: ViewFilter = {
    media,
    starredOnly,
    geotaggedOnly,
    dateFromMs: top.dateFromMs,
    dateToMs: top.dateToMs,
    sizeFrom: top.sizeFrom,
    sizeTo: top.sizeTo,
    kinds: top.kinds,
    orientation: top.orientation,
    filename: top.filename,
  };
  const onTopFilter = useCallback((next: TopFilterValue) => {
    setTop(next);
    setViewId(null);
  }, []);
  useEffect(() => {
    if (library === null) return;
    let stale = false;
    const handle = window.setTimeout(() => {
      Promise.resolve()
        .then(() =>
          getFilterFacts(showHidden, {
            ...OPEN_FILTER,
            media,
            starredOnly,
            geotaggedOnly,
          }),
        )
        .then((next) => {
          if (!stale) setFacts(next);
        })
        .catch(() => {
          if (!stale) setFacts({ kinds: [], smallest: 0, largest: 0 });
        });
    }, 300);
    return () => {
      stale = true;
      window.clearTimeout(handle);
    };
  }, [library, changes, showHidden, media, starredOnly, geotaggedOnly]);
  const { loaded, error: viewError } = useView(
    sort,
    library === null ? null : changes,
    // Dates change as files are read, and with them the order by date.
    sort.by === "date" ? detailsVersion : 0,
    showHidden,
    filter,
  );
  // Files hidden until a list asked for after the leave-out arrives.
  // Delete uses this when the bin has taken a file. A move that skipped
  // nothing uses the same leave-out. The full list is what is slow; this is not.
  const [leftOut, setLeftOut] = useState<LeftOut | null>(null);
  const lastMoved = useRef<number[]>([]);
  useEffect(
    () =>
      onViewSettled((askedAt) => {
        setLeftOut((current) =>
          current !== null && askedAt > current.after ? null : current,
        );
      }),
    [],
  );
  const ordered = useMemo(() => {
    if (!loaded || library === null) return null;
    const folders = foldersInOrder(library.libraryFolders, listing, showHidden);
    const arranged = arrangeFolders(
      loaded.ids,
      loaded.runs,
      folders.map((folder) => ({ folderId: folder.folder.id, name: folder.name })),
    );
    return leftOut === null ? arranged : withoutItems(arranged, leftOut.ids);
  }, [loaded, library, listing, showHidden, leftOut]);
  const ids = ordered?.ids;
  // The folder of the chosen photo. The list scrolls to it. The grid does
  // not: All photos and the continuous scroll stay as they are.
  const selectedFolderId = useMemo(() => {
    if (!ordered || selection.cursor === null) return null;
    const index = ordered.ids.indexOf(selection.cursor);
    if (index < 0) return null;
    return runAt(ordered.runs, index)?.folderId ?? null;
  }, [ordered, selection.cursor]);

  // Items that have left the view, because their folder was removed, cannot
  // stay selected. Checked once each time the list of items changes.
  const [checkedIds, setCheckedIds] = useState(ids);
  if (ids !== checkedIds) {
    setCheckedIds(ids);
    if (ids) setSelection(keepOnlyInView(selection, ids));
  }

  const onOpenView = useCallback((next: View) => {
    if (next.kind === "all") {
      setPinnedAll(true);
      setActiveFolderId(null);
      setJump((current) => ({ token: current.token + 1, folderId: null }));
      return;
    }
    // Clicking a folder scrolls to it. The other folders stay in the scroll,
    // so the selection stays too: those photos have not left the view.
    setPinnedAll(false);
    setActiveFolderId(next.folderId);
    setJump((current) => ({ token: current.token + 1, folderId: next.folderId }));
    setSeenFolders((current) => {
      if (library === null || current === null) return current;
      const folder = folderById(library, next.folderId);
      if (!folder) return current;
      const noted = acknowledgeFolder(current, folder);
      if (noted !== current) remember("seenFolders", noted);
      return noted;
    });
  }, [library]);

  // Choosing a search result scrolls the grid there. A file also opens in
  // the window. The system player is not asked, so an online-only file is
  // not downloaded. Filters that would hide the result are cleared for
  // this session only, and that choice is not remembered.
  const land = useCallback((hit: NameHit, arranged: NonNullable<typeof ordered>): boolean => {
    if (hit.kind === "folder") {
      const folderId = hit.jumpFolderId;
      if (folderId === null) return true;
      if (!arranged.runs.some((run) => run.folderId === folderId)) return false;
      setPinnedAll(false);
      setActiveFolderId(folderId);
      setSelection(NO_SELECTION);
      setViewId(null);
      setJump((current) => ({ token: current.token + 1, folderId, itemId: null }));
      return true;
    }
    const index = arranged.ids.indexOf(hit.id);
    if (index < 0) return false;
    setPinnedAll(false);
    setActiveFolderId(hit.folderId);
    setSelection(selectOnly(arranged.ids, index));
    setViewId(hit.id);
    setJump((current) => ({
      token: current.token + 1,
      folderId: hit.folderId,
      itemId: hit.id,
    }));
    return true;
  }, []);

  useEffect(() => {
    const hit = pendingNav.current;
    if (!hit || !ordered) return;
    if (land(hit, ordered)) pendingNav.current = null;
  }, [ordered, land]);

  const onPickHit = useCallback(
    (hit: NameHit) => {
      pendingNav.current = hit;
      setMedia("all");
      setStarredOnly(false);
      setGeotaggedOnly(false);
      setTop(OPEN_TOP_FILTER);
      setDuplicates(null);
      focusToken.current += 1;
      setFolderFocus({
        token: focusToken.current,
        libraryFolderId: hit.libraryFolderId,
        relPath: hit.relPath,
        folderId: hit.jumpFolderId,
      });
      if (hit.kind === "folder" && library !== null) {
        const listed = library.libraryFolders.some(
          (entry) =>
            entry.id === hit.libraryFolderId &&
            entry.folders.some((folder) => folder.relPath === hit.relPath),
        );
        // By date does not list a folder that only holds other folders.
        // Tree does. The saved choice is left as it was.
        if (!listed) setListing("tree");
      }
      if (ordered && land(hit, ordered)) pendingNav.current = null;
    },
    [land, library, ordered],
  );

  const onFolderAtTop = useCallback((folderId: number | null) => {
    setPinnedAll(false);
    setActiveFolderId(folderId);
  }, []);

  const onListing = useCallback((next: FolderListing) => {
    setListing(next);
    remember("folderList", next);
  }, []);

  // The first library the window is shown is noted as already seen, so an
  // existing library does not turn bold all at once. After that, a folder
  // is bold until it is opened. Adjusted while rendering, the same way a
  // selection is kept inside the view.
  if (library !== null && seenFolders === null) {
    const noted = baselineFolders(library);
    setSeenFolders(noted);
    remember("seenFolders", noted);
  }

  // Resting on a folder, by scrolling to it, counts as opening it, so
  // photos that arrive while it is the one at the top are not marked as
  // unseen. A quick pass does not: the note waits until the scroll settles.
  useEffect(() => {
    if (pinnedAll || activeFolderId === null || library === null) return;
    const folder = folderById(library, activeFolderId);
    if (!folder) return;
    const handle = window.setTimeout(() => {
      setSeenFolders((current) => {
        if (current === null) return current;
        const noted = acknowledgeFolder(current, folder);
        if (noted !== current) remember("seenFolders", noted);
        return noted;
      });
    }, 400);
    return () => window.clearTimeout(handle);
  }, [pinnedAll, activeFolderId, library]);

  const changedFolders = useMemo(() => {
    if (library === null || seenFolders === null) return NO_CHANGED_FOLDERS;
    return changedFolderIds(library, seenFolders);
  }, [library, seenFolders]);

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

  const onSetWatch = useCallback(
    (libraryFolder: LibraryFolder, watch: boolean) => {
      void setLibraryFolderWatch(libraryFolder.id, watch).catch((error) =>
        setNotice(`The folder's setting could not be changed. ${String(error)}`),
      );
    },
    [],
  );
  const onRescan = useCallback((libraryFolder: LibraryFolder) => {
    void rescanLibraryFolder(libraryFolder.id).catch((error) =>
      setNotice(`The folder could not be checked. ${String(error)}`),
    );
  }, []);
  const onListChildren = useCallback(
    (libraryFolder: LibraryFolder, relPath: string) =>
      listChildFolders(libraryFolder.id, relPath),
    [],
  );
  const onSetIncluded = useCallback(
    (libraryFolder: LibraryFolder, relPath: string, included: boolean) =>
      setFolderIncluded(libraryFolder.id, relPath, included).catch((error) => {
        setNotice(`That folder could not be changed. ${String(error)}`);
        throw error;
      }),
    [],
  );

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

  // A copy of a large video takes a while: show how far it has got.
  useEffect(() => onSaveProgress(setSaving), []);
  useEffect(() => onDuplicateProgress(setDuplicateProgress), []);
  const tell = useCallback((message: string) => {
    setSaving(null);
    setNotice(message);
  }, []);

  /** Drops items the bin has taken, before the next full list arrives. */
  const dropDeleted = useCallback((removed: readonly number[]) => {
    if (removed.length === 0) return;
    setLeftOut((current) => leaveOut(current, removed, viewRequestsSoFar()));
    setViewId((current) =>
      current !== null && removed.includes(current) ? null : current,
    );
  }, []);

  function onMoveDone(result: MoveFinished) {
    // A skipped file stayed put. Hiding every requested id would hide that
    // one until a later list arrived, and the window is not told which
    // file stayed, so a partial move waits for the core's list.
    if (result.moved > 0 && result.skipped === 0 && pendingMove) {
      const moved =
        pendingMove.kind === "merge"
          ? idsInFolder(ordered, pendingMove.sourceFolderId)
          : pendingMove.ids;
      if (moved.length > 0) {
        lastMoved.current = [...moved];
        setLeftOut((current) => leaveOut(current, moved, viewRequestsSoFar()));
        setViewId((current) =>
          current !== null && moved.includes(current) ? null : current,
        );
      }
    }
    setPendingMove(null);
    tell(result.sentence);
  }

  function onUndoMove() {
    const hidden = lastMoved.current;
    undoMove()
      .then((done) => {
        // The files are back in the folder this leave-out was hiding them
        // from. Put those ids back, and leave a file the bin took hidden.
        if (done) {
          lastMoved.current = [];
          setLeftOut((current) => putBack(current, hidden));
        }
        tell(done?.sentence ?? "There is nothing to undo.");
      })
      .catch((error: unknown) => tell(String(error)));
  }

  const onCancelRemove = useCallback(() => setRemoving(null), []);
  const onCloseAbout = useCallback(() => setAboutShown(false), []);
  const onCloseSettings = useCallback(() => setSettingsShown(false), []);
  const onCloseManager = useCallback(() => setManagerOpen(false), []);
  const onDismissNotice = useCallback(() => setNotice(null), []);

  /** The Sort box and the grid's background menu both come through here. */
  function chooseSort(key: string) {
    if (key === sortKey) return;
    setSortKey(key);
    setViewId(null);
    remember("sort", key);
  }

  const filesFoundSoFar = libraryFolders.reduce(
    (count, { scan }) =>
      scan.state === "scanning" ? count + scan.filesFound : count,
    0,
  );
  const scanning = libraryFolders.some(({ scan }) => scan.state === "scanning");
  const viewerIndex =
    viewId !== null && ordered !== null ? ordered.ids.indexOf(viewId) : -1;

  return (
    <>
      <DetailsClock onVersion={onDetailsVersion} />
      <div className="app">
      <header className="toolbar">
        <button
          type="button"
          onClick={() => setManagerOpen(true)}
          disabled={library === null}
          title="See every folder you added, and whether it is watched or was added once."
        >
          <ManagerGlyph />
          Folder manager
        </button>
        <button
          type="button"
          className="primary"
          onClick={onAddFolder}
          disabled={adding || library === null}
        >
          <AddFolderGlyph />
          Add folder
        </button>
        <label className="toolbar-control">
          <SortGlyph />
          Sort
          <select
            value={sortKey}
            onChange={(event) => chooseSort(event.target.value)}
          >
            {SORTS.map(({ key, label }) => (
              <option key={key} value={key}>
                {label}
              </option>
            ))}
          </select>
        </label>
        <div className="filter-group" role="group" aria-label="What to show">
          {(
            [
              ["photos", "Photos", PhotoGlyph],
              ["videos", "Videos", VideoGlyph],
              ["all", "All", AllGlyph],
            ] as const
          ).map(([choice, label, Icon]) => (
            <button
              key={choice}
              type="button"
              aria-pressed={media === choice}
              onClick={() => {
                setMedia(choice);
                setViewId(null);
                remember("media", choice);
              }}
            >
              <Icon />
              {label}
            </button>
          ))}
        </div>
        <button
          type="button"
          aria-pressed={starredOnly}
          onClick={() => {
            setStarredOnly(!starredOnly);
            setViewId(null);
            remember("starredOnly", !starredOnly);
          }}
        >
          <StarGlyph filled={starredOnly} />
          Starred
        </button>
        <button
          type="button"
          disabled={libraryFolders.length === 0 || duplicateProgress !== null}
          onClick={() => {
            setDuplicates(null);
            setDuplicateProgress({ done: 0, total: 1, name: "" });
            // The scroll shows every folder, so the search covers every folder.
            findDuplicates(null)
              .then((report) => {
                setDuplicateProgress(null);
                if (report.cancelled) tell(report.sentence);
                else setDuplicates(report);
              })
              .catch((error: unknown) => {
                setDuplicateProgress(null);
                tell(String(error));
              });
          }}
        >
          <DuplicatesGlyph />
          Find duplicates
        </button>
        <button
          type="button"
          aria-pressed={geotaggedOnly}
          onClick={() => {
            setGeotaggedOnly(!geotaggedOnly);
            setViewId(null);
            remember("geotaggedOnly", !geotaggedOnly);
          }}
        >
          <GeotagGlyph />
          Geotagged
        </button>
        <TopFilters
          value={top}
          onChange={onTopFilter}
          facts={
            library === null ? { kinds: [], smallest: 0, largest: 0 } : facts
          }
          showHidden={showHidden}
          revision={changes}
          onPick={onPickHit}
        />
        <label className="toolbar-control">
          <input
            type="checkbox"
            checked={showHidden}
            onChange={(event) => {
              setShowHidden(event.target.checked);
              remember("showHidden", event.target.checked);
            }}
          />
          Show hidden
        </label>
        <button
          type="button"
          className="toolbar-end"
          aria-pressed={propertiesShown}
          onClick={() => {
            setPropertiesShown(!propertiesShown);
            remember("propertiesShown", !propertiesShown);
          }}
        >
          <PropertiesGlyph />
          Properties
        </button>
      </header>

      <div className="workspace">
        <aside className="sidebar">
          <FolderList
            libraryFolders={libraryFolders}
            totalItems={library?.totalItems ?? 0}
            view={listView}
            selectedFolderId={selectedFolderId}
            selectedId={selection.cursor}
            changedFolders={changedFolders}
            listing={listing}
            startClosed={saved.closedFolders}
            onListing={onListing}
            onOpen={onOpenView}
            focus={folderFocus}
            showHidden={showHidden}
            onNotice={tell}
            onHideFolder={(folderId, hidden) => {
              setFolderHidden(folderId, hidden).catch((error: unknown) =>
                tell(String(error)),
              );
            }}
            onDropItems={(folderId, ids) =>
              setPendingMove({ kind: "intoFolder", ids, folderId })
            }
            onRetargetReady={(retarget) => {
              retargetClosed.current = retarget;
            }}
            onMergeFolder={(sourceFolderId, destFolderId) =>
              setPendingMove({ kind: "merge", sourceFolderId, destFolderId })
            }
          />
        </aside>

        <main className="content">
          {duplicateProgress && (
            <p className="notice" role="status">
              <progress value={duplicateProgress.done} max={Math.max(duplicateProgress.total, 1)} />
              <span>
                Finding duplicates{" "}
                {duplicateProgress.total === 0
                  ? ""
                  : `${duplicateProgress.done.toLocaleString("en-US")} of ${duplicateProgress.total.toLocaleString("en-US")}`}
                {duplicateProgress.name ? `: ${duplicateProgress.name}` : ""}
              </span>
              <button type="button" onClick={() => void cancelFindDuplicates()}>
                Cancel
              </button>
            </p>
          )}
          {saving && viewerIndex < 0 && (
            <p className="notice" role="status">
              <progress value={saving.done} max={Math.max(saving.total, 1)} />
              <span>
                Saving {saving.index} of {saving.count}: {saving.name}
              </span>
              <button type="button" onClick={() => void cancelSave()}>
                Cancel
              </button>
            </p>
          )}
          {notice && viewerIndex < 0 && (
            <p className="notice notice-float" role="status">
              <span>{notice}</span>
              <button
                type="button"
                className="notice-close"
                aria-label="Close this message"
                title="Close this message"
                onClick={() => setNotice(null)}
              >
                ×
              </button>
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
                Choose “Add folder”, or open “Folder manager”, to pick a folder
                of photos and videos. Its subfolders are included.
              </p>
            </div>
          ) : viewError !== null ? (
            <div className="empty-state" role="alert">
              <h1>This view could not be shown</h1>
              <p>{viewError}</p>
            </div>
          ) : duplicates ? (
            <DuplicatesView
              report={duplicates}
              onClose={() => setDuplicates(null)}
              onRemoved={(sentence, removed) => {
                setDuplicates(null);
                if (removed) dropDeleted(removed);
                tell(sentence);
              }}
            />
          ) : !loaded || !ordered ? null : ordered.ids.length === 0 ? (
            <div className="empty-state">
              <h1>
                {scanning
                  ? "Scanning…"
                  : media !== "all" ||
                      starredOnly ||
                      geotaggedOnly ||
                      top.dateFromMs !== null ||
                      top.dateToMs !== null ||
                      top.kinds.length > 0 ||
                      top.sizeFrom !== null ||
                      top.sizeTo !== null ||
                      top.orientation !== "any" ||
                      top.filename.trim() !== ""
                    ? "Nothing matches"
                    : "No photos or videos here"}
              </h1>
            </div>
          ) : (
            <Grid
              viewKey={loaded.key}
              ids={ordered.ids}
              runs={ordered.runs}
              names={ordered.names}
              folderId={pinnedAll ? null : activeFolderId}
              jump={jump}
              onFolderAtTop={onFolderAtTop}
              tileSize={tileSize}
              sorts={SORTS}
              sortKey={sortKey}
              onSort={chooseSort}
              selection={selection}
              onSelectionChange={setSelection}
              onNotice={tell}
              hold={viewId !== null}
              onOpen={setViewId}
              onNewFolder={(itemIds, folderId) =>
                setPendingMove({
                  kind: "newFolder",
                  ids: itemIds,
                  suggested: `${folderLabel(libraryFolders, folderId)} 2`,
                })
              }
              onSplitHere={(itemIds, folderId) =>
                setPendingMove({
                  kind: "newFolder",
                  ids: itemIds,
                  suggested: `${folderLabel(libraryFolders, folderId)} 2`,
                })
              }
              onUndo={onUndoMove}
              onRename={(id, name) => setPendingRename({ id, name })}
              onDelete={(ids) => setPendingDelete(ids)}
              onBatchRename={(ids) => setPendingBatch(ids)}
              onRotate={(ids, turn) => setPendingRotate({ ids, turn })}
              onExport={(ids) => setPendingExport(ids)}
              changedFolders={changedFolders}
            />
          )}
        </main>

        {viewerIndex >= 0 && ordered !== null && viewId !== null && (
          <Viewer
            ids={ordered.ids}
            index={viewerIndex}
            runs={ordered.runs}
            folderId={runAt(ordered.runs, viewerIndex)?.folderId ?? null}
            onIndex={(index) => {
              setViewId(ordered.ids[index]);
              setSelection(selectOnly(ordered.ids, index));
            }}
            onClose={() => {
              const index = ordered.ids.indexOf(viewId);
              if (index >= 0) setSelection(selectOnly(ordered.ids, index));
              setViewId(null);
            }}
            onNotice={tell}
            notice={notice}
            saving={saving}
            onDismissNotice={onDismissNotice}
            actions={{
              onNotice: tell,
              onRename: (id, name) => setPendingRename({ id, name }),
              onBatchRename: (itemIds) => setPendingBatch(itemIds),
              onNewFolder: (itemIds, folderId) =>
                setPendingMove({
                  kind: "newFolder",
                  ids: itemIds,
                  suggested: `${folderLabel(libraryFolders, folderId)} 2`,
                }),
              onSplitHere: (itemIds, folderId) =>
                setPendingMove({
                  kind: "newFolder",
                  ids: itemIds,
                  suggested: `${folderLabel(libraryFolders, folderId)} 2`,
                }),
              onUndo: onUndoMove,
              onDelete: (itemIds) => setPendingDelete(itemIds),
              onRotate: (itemIds, turn) => setPendingRotate({ ids: itemIds, turn }),
              onExport: (itemIds) => setPendingExport(itemIds),
            }}
          />
        )}

        {propertiesShown && (
          <PropertiesPanel
            selection={selection}
            detailsVersion={detailsVersion}
          />
        )}
      </div>

      {toast && <PhotoToastCard toast={toast} onDismiss={dismiss} />}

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
        <WorkStatus />
        <div className="size-control">
          <svg
            className="size-icon"
            viewBox="0 0 16 16"
            width="16"
            height="16"
            aria-hidden="true"
            focusable="false"
          >
            <title>Smaller thumbnails</title>
            <rect x="0.5" y="0.5" width="6.5" height="6.5" rx="0.8" />
            <rect x="9" y="0.5" width="6.5" height="6.5" rx="0.8" />
            <rect x="0.5" y="9" width="6.5" height="6.5" rx="0.8" />
            <rect x="9" y="9" width="6.5" height="6.5" rx="0.8" />
          </svg>
          <input
            type="range"
            aria-label="Thumbnail size"
            min={TILE_SIZE.smallest}
            max={TILE_SIZE.largest}
            step={TILE_SIZE.step}
            value={tileSize}
            onChange={(event) => {
              const size = Number(event.target.value);
              setTileSize(size);
              remember("tileSize", size);
            }}
          />
          <svg
            className="size-icon size-icon-large"
            viewBox="0 0 22 16"
            width="22"
            height="16"
            aria-hidden="true"
            focusable="false"
          >
            <title>Larger thumbnails</title>
            <rect
              x="0.8"
              y="0.8"
              width="20.4"
              height="14.4"
              rx="1.4"
              fill="none"
              stroke="currentColor"
              strokeWidth="1.4"
            />
            <circle cx="6.2" cy="5.4" r="1.5" />
            <path d="M2.4 13.2 7.2 8.6l2.8 2.6 3.6-3.8 5.6 5.8z" />
          </svg>
        </div>
        <span className="status-version">
          {appInfo ? `Version ${appInfo.version}` : ""}
        </span>
        <button
          type="button"
          className="link"
          onClick={() => setSettingsShown(true)}
        >
          Settings
        </button>
        <button
          type="button"
          className="link"
          onClick={() => setAboutShown(true)}
        >
          About
        </button>
      </footer>

      {pendingMove && (
        <MoveDialog
          pending={pendingMove}
          onCancel={() => setPendingMove(null)}
          onDone={onMoveDone}
        />
      )}
      {pendingDelete && (
        <DeleteDialog
          ids={pendingDelete}
          onCancel={() => setPendingDelete(null)}
          onDone={(sentence, removed) => {
            setPendingDelete(null);
            if (removed) dropDeleted(removed);
            tell(sentence);
          }}
        />
      )}
      {pendingBatch && (
        <BatchDialog
          ids={pendingBatch}
          onCancel={() => setPendingBatch(null)}
          onDone={(sentence) => {
            setPendingBatch(null);
            tell(sentence);
          }}
        />
      )}
      {pendingExport && (
        <ExportDialog
          ids={pendingExport}
          onCancel={() => setPendingExport(null)}
          onDone={(sentence) => {
            setPendingExport(null);
            tell(sentence);
          }}
        />
      )}
      {pendingRotate && (
        <RotateDialog
          ids={pendingRotate.ids}
          turn={pendingRotate.turn}
          onCancel={() => setPendingRotate(null)}
          onDone={(sentence) => {
            setPendingRotate(null);
            tell(sentence);
          }}
        />
      )}
      {pendingRename && (
        <RenameDialog
          id={pendingRename.id}
          currentName={pendingRename.name}
          onCancel={() => setPendingRename(null)}
          onDone={(sentence) => {
            setPendingRename(null);
            tell(sentence);
          }}
        />
      )}
      {managerOpen && library && (
        <FolderManager
          folders={libraryFolders}
          adding={adding}
          notice={notice}
          escapeCloses={removing === null}
          onAdd={onAddFolder}
          onClose={onCloseManager}
          onSetWatch={onSetWatch}
          onRescan={onRescan}
          onRemove={setRemoving}
          onDismissNotice={onDismissNotice}
          onListChildren={onListChildren}
          onSetIncluded={onSetIncluded}
          onRenamed={(done) => {
            retargetClosed.current(done);
            tell(done.sentence);
          }}
        />
      )}
      {removing && (
        <RemoveFolderDialog
          libraryFolder={removing}
          onCancel={onCancelRemove}
          onConfirm={onConfirmRemove}
        />
      )}
      {settingsShown && <SettingsDialog onClose={onCloseSettings} />}
      {aboutShown && <AboutDialog appInfo={appInfo} onClose={onCloseAbout} />}
    </div>
    </>
  );
}

/** The items the grid is showing directly inside one folder. */
function idsInFolder(
  arranged: {
    ids: ArrayLike<number>;
    runs: readonly { folderId: number; start: number; count: number }[];
  } | null,
  folderId: number,
): number[] {
  if (!arranged) return [];
  const ids: number[] = [];
  for (const run of arranged.runs) {
    if (run.folderId !== folderId) continue;
    for (let index = 0; index < run.count; index++) ids.push(arranged.ids[run.start + index]);
  }
  return ids;
}

function folderLabel(libraryFolders: LibraryFolder[], folderId: number | null): string {
  if (folderId === null) return "New folder";
  for (const libraryFolder of libraryFolders) {
    const folder = libraryFolder.folders.find((item) => item.id === folderId);
    if (!folder) continue;
    if (folder.relPath === "") return libraryFolder.name;
    return folder.relPath.split("/").pop() || libraryFolder.name;
  }
  return "New folder";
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
