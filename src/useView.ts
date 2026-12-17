import { useEffect, useRef, useState } from "react";
import {
  getContinuousItems,
  type FolderRun,
  type Sort,
  type ViewFilter,
} from "./core";

/** The items of every folder, each folder sorted on its own, in core order. */
export interface LoadedContinuous {
  key: string;
  ids: Uint32Array;
  runs: FolderRun[];
}

export interface ViewState {
  /** Null until the first answer arrives. */
  loaded: LoadedContinuous | null;
  error: string | null;
}

/** Text that is different for every combination of sort order and filter. */
export function continuousKey(sort: Sort, showHidden: boolean, filter?: ViewFilter): string {
  const order = `by ${sort.by}${sort.descending ? ", reversed" : ""}`;
  const hidden = showHidden ? "hidden" : "shown";
  if (filter === undefined) return `${order}; ${hidden}`;
  const kinds = [...filter.kinds].sort().join(",");
  return `${order}; ${hidden}; ${filter.media}${filter.starredOnly ? " starred" : ""}${filter.geotaggedOnly ? " placed" : ""}; ${filter.dateFromMs ?? ""}..${filter.dateToMs ?? ""}; ${filter.sizeFrom ?? ""}..${filter.sizeTo ?? ""}; ${kinds}; ${filter.orientation}; ${filter.filename}`;
}

function sameItems(a: Uint32Array, b: Uint32Array): boolean {
  if (a.length !== b.length) return false;
  for (let index = 0; index < a.length; index++) {
    if (a[index] !== b[index]) return false;
  }
  return true;
}

function sameRuns(a: readonly FolderRun[], b: readonly FolderRun[]): boolean {
  if (a.length !== b.length) return false;
  for (let index = 0; index < a.length; index++) {
    if (
      a[index].folderId !== b[index].folderId ||
      a[index].start !== b[index].start ||
      a[index].count !== b[index].count
    ) {
      return false;
    }
  }
  return true;
}

/** How many continuous lists have been asked for. A later ask has a higher number. */
let viewRequests = 0;

/**
 * While the grid is moving, a new list waits. Dates arriving in the
 * background would otherwise jump the scroll. A pause this long means the
 * scroll has settled.
 */
const SCROLL_SETTLE_MS = 150;
let lastScrollAt = 0;

/** The grid moved. A list that is on its way waits until the scroll settles. */
export function noteGridScroll() {
  lastScrollAt = Date.now();
}

/** The count of continuous lists asked for so far. */
export function viewRequestsSoFar(): number {
  return viewRequests;
}

type Settled = (askedAt: number) => void;
const settledListeners = new Set<Settled>();

/**
 * Calls `listener` when a continuous list that was asked for has arrived,
 * including one that changed nothing. `askedAt` is the value
 * `viewRequestsSoFar` had while that list was being asked for.
 * Returns how to stop listening.
 */
export function onViewSettled(listener: Settled): () => void {
  settledListeners.add(listener);
  return () => {
    settledListeners.delete(listener);
  };
}

function noteSettled(askedAt: number) {
  for (const listener of settledListeners) listener(askedAt);
}

/**
 * Keeps the continuous list up to date: every folder's items, each folder
 * sorted on its own. Asks again when the sort or the filter changes, and
 * whenever `libraryChanges` or `refresh` does. `libraryChanges` is `null`
 * until the library has been loaded, and nothing is asked until then.
 *
 * The previous list stays in place until the new one arrives, and is kept
 * as the very same object when nothing in it changed, so the grid does not
 * redo work during a scan of some other folder. A new sort or filter is
 * shown as soon as it arrives. A refresh of the same list waits until a
 * scroll has settled, so dates read in the background do not jump the
 * window. A list that changed nothing
 * is still reported through `onViewSettled`, so a deletion can stop hiding
 * items once a list asked for after it has arrived. The window, not this
 * list, decides which folder comes first.
 */
export function useView(
  sort: Sort,
  libraryChanges: number | null,
  refresh = 0,
  showHidden = false,
  filter?: ViewFilter,
): ViewState {
  const [state, setState] = useState<ViewState>({ loaded: null, error: null });
  const key = continuousKey(sort, showHidden, filter);
  const shown = useRef(false);
  const shownKey = useRef<string | null>(null);

  useEffect(() => {
    if (libraryChanges === null) return;
    let stale = false;
    const askedAt = ++viewRequests;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const deliver = (ids: Uint32Array, runs: FolderRun[]) => {
      if (stale) return;
      // A sort or a filter is what was just asked for, so it is shown at
      // once. A refresh of the same list, arriving while the grid is still
      // moving, waits so newly read dates do not jump the scroll.
      const sameList = shown.current && shownKey.current === key;
      const wait = sameList ? SCROLL_SETTLE_MS - (Date.now() - lastScrollAt) : 0;
      if (wait > 0) {
        if (timer !== undefined) clearTimeout(timer);
        timer = setTimeout(() => deliver(ids, runs), wait);
        return;
      }
      shown.current = true;
      shownKey.current = key;
      setState((previous) =>
        previous.loaded?.key === key &&
        sameItems(previous.loaded.ids, ids) &&
        sameRuns(previous.loaded.runs, runs)
          ? previous
          : { loaded: { key, ids, runs }, error: null },
      );
      noteSettled(askedAt);
    };
    getContinuousItems(sort, showHidden, filter)
      .then(({ ids, runs }) => deliver(ids, runs))
      .catch((error: unknown) => {
        if (!stale) setState({ loaded: null, error: String(error) });
      });
    return () => {
      stale = true;
      if (timer !== undefined) clearTimeout(timer);
    };
    // `key` stands in for `sort` and `filter`, which are new objects each time.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key, libraryChanges, refresh, showHidden]);

  return state;
}
