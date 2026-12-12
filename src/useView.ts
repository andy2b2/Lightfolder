import { useEffect, useState } from "react";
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

/**
 * Keeps the continuous list up to date: every folder's items, each folder
 * sorted on its own. Asks again when the sort or the filter changes, and
 * whenever `libraryChanges` or `refresh` does. `libraryChanges` is `null`
 * until the library has been loaded, and nothing is asked until then.
 *
 * The previous list stays in place until the new one arrives, and is kept
 * as the very same object when nothing in it changed, so the grid does not
 * redo work during a scan of some other folder. The window, not this list,
 * decides which folder comes first.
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

  useEffect(() => {
    if (libraryChanges === null) return;
    let stale = false;
    getContinuousItems(sort, showHidden, filter)
      .then(({ ids, runs }) => {
        if (stale) return;
        setState((previous) =>
          previous.loaded?.key === key &&
          sameItems(previous.loaded.ids, ids) &&
          sameRuns(previous.loaded.runs, runs)
            ? previous
            : { loaded: { key, ids, runs }, error: null },
        );
      })
      .catch((error: unknown) => {
        if (!stale) setState({ loaded: null, error: String(error) });
      });
    return () => {
      stale = true;
    };
    // `key` stands in for `sort` and `filter`, which are new objects each time.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key, libraryChanges, refresh, showHidden]);

  return state;
}
