// Puts the core's per-folder lists into the order the folder list is
// showing, so the grid and the list agree about where a folder sits.

import type { FolderRun } from "./core";
import type { FolderSpan } from "./gridLayout";

export interface ArrangedFolders {
  ids: Uint32Array;
  runs: FolderSpan[];
  /** The heading for each run, in the same order. */
  names: string[];
}

/**
 * Copies `ids` so that folders follow `order` (folder numbers, as the list
 * shows them). A folder with nothing in this view is left out: it has no
 * place in the scroll. A folder the list does not mention keeps its items,
 * after the ones the list does mention.
 */
export function arrangeFolders(
  ids: Uint32Array,
  runs: readonly FolderRun[],
  order: readonly { folderId: number; name: string }[],
): ArrangedFolders {
  const byId = new Map(runs.map((run) => [run.folderId, run]));
  const next = new Uint32Array(ids.length);
  const arranged: FolderSpan[] = [];
  const names: string[] = [];
  const used = new Set<number>();
  let cursor = 0;

  const take = (run: FolderRun, name: string) => {
    if (run.count === 0 || used.has(run.folderId)) return;
    next.set(ids.subarray(run.start, run.start + run.count), cursor);
    arranged.push({ folderId: run.folderId, start: cursor, count: run.count });
    names.push(name);
    cursor += run.count;
    used.add(run.folderId);
  };

  for (const folder of order) {
    const run = byId.get(folder.folderId);
    if (run) take(run, folder.name);
  }
  for (const run of runs) {
    if (!used.has(run.folderId)) take(run, "Folder");
  }

  return {
    ids: cursor === next.length ? next : next.slice(0, cursor),
    runs: arranged,
    names,
  };
}

/** The folder an item index belongs to, or null. */
export function runAt(runs: readonly FolderSpan[], index: number): FolderSpan | null {
  let low = 0;
  let high = runs.length - 1;
  while (low <= high) {
    const mid = (low + high) >> 1;
    const run = runs[mid];
    if (index < run.start) high = mid - 1;
    else if (index >= run.start + run.count) low = mid + 1;
    else return run;
  }
  return null;
}
