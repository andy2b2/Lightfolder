import { useEffect, useState } from "react";
import { getViewItems, type Sort, type View, type ViewFilter } from "./core";

/** The ordered item numbers of one view, and which view and sort they are for. */
export interface LoadedView {
  key: string;
  ids: Uint32Array;
  /** The folder the items are in, or `null` for a view across folders. */
  folderId: number | null;
}

export interface ViewState {
  /** Null until the first answer arrives. */
  loaded: LoadedView | null;
  error: string | null;
}

/** Text that is different for every combination of view and sort order. */
export function viewKey(view: View, sort: Sort, filter?: ViewFilter): string {
  const where = view.kind === "all" ? "all" : `folder ${view.folderId}`;
  const order = `${where}, by ${sort.by}${sort.descending ? ", reversed" : ""}`;
  if (filter === undefined) return order;
  const dates =
    filter.fromMs === undefined && filter.toMs === undefined
      ? ""
      : ` ${filter.fromMs ?? ""}..${filter.toMs ?? ""}`;
  return `${order}; ${filter.media}${filter.starredOnly ? " starred" : ""}${filter.geotaggedOnly ? " placed" : ""}${dates}`;
}

function sameItems(a: Uint32Array, b: Uint32Array): boolean {
  if (a.length !== b.length) return false;
  for (let index = 0; index < a.length; index++) {
    if (a[index] !== b[index]) return false;
  }
  return true;
}

/**
 * Keeps the list of items for a view up to date: asks the core when the
 * view or sort changes, and again whenever `libraryChanges` or `refresh`
 * does. `libraryChanges` is `null` until the library has been loaded, and
 * nothing is asked until then.
 *
 * The previous list stays in place until the new one arrives, and is kept
 * as the very same object when nothing in it changed, so the grid does not
 * redo work during a scan of some other folder.
 */
export function useView(
  view: View,
  sort: Sort,
  libraryChanges: number | null,
  refresh = 0,
  showHidden = false,
  filter?: ViewFilter,
): ViewState {
  const [state, setState] = useState<ViewState>({ loaded: null, error: null });
  const key = `${viewKey(view, sort, filter)}:${showHidden ? "hidden" : "shown"}`;
  const folderId = view.kind === "folder" ? view.folderId : null;

  useEffect(() => {
    if (libraryChanges === null) return;
    let stale = false;
    getViewItems(view, sort, showHidden, filter)
      .then((ids) => {
        if (stale) return;
        setState((previous) =>
          previous.loaded?.key === key && sameItems(previous.loaded.ids, ids)
            ? previous
            : { loaded: { key, ids, folderId }, error: null },
        );
      })
      .catch((error: unknown) => {
        if (!stale) setState({ loaded: null, error: String(error) });
      });
    return () => {
      stale = true;
    };
    // `key` stands in for `view`, `sort`, and `filter`, which are new objects each time.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key, libraryChanges, refresh, showHidden]);

  return state;
}
