// Takes items out of the grid the moment a delete or a move has succeeded,
// instead of waiting for the next full list. That list is slow on a large
// library, and a scan started by the change keeps asking for it again, so
// the old thumbnails would otherwise stay up until the scan settles.
//
// A list asked for after the leave-out is the truth again. A file put back
// from the Recycle Bin or Trash therefore shows up when that later list
// arrives. Undo of a delete still does not reach into the bin. Undo of a
// move calls `putBack` for the ids that moved, and leaves any deleted ids
// hidden.

import type { ArrangedFolders } from "./continuous";

/** Items left out of the grid until a later list from the core is the truth. */
export interface LeftOut {
  ids: ReadonlySet<number>;
  /**
   * How many continuous lists had been asked for when these items were
   * left out. A list asked for after this replaces the omission.
   */
  after: number;
}

/**
 * Adds `ids` to the items left out. An empty addition changes nothing.
 * Asking again for ids already left out still moves `after` forward, so a
 * list that was already on its way is not treated as newer than this leave-out.
 */
export function leaveOut(
  current: LeftOut | null,
  ids: readonly number[],
  asked: number,
): LeftOut | null {
  if (ids.length === 0) return current;
  const next = new Set(current?.ids);
  let added = false;
  for (const id of ids) {
    if (!next.has(id)) {
      next.add(id);
      added = true;
    }
  }
  if (!added) {
    if (current !== null && asked > current.after) {
      return { ids: current.ids, after: asked };
    }
    return current;
  }
  return {
    ids: next,
    after: current === null ? asked : Math.max(current.after, asked),
  };
}

/**
 * Shows `ids` again. Undo of a move uses this so those photos can return
 * before the next full list, without also revealing a file the bin has
 * taken. The same object is returned when none of `ids` were left out.
 */
export function putBack(current: LeftOut | null, ids: readonly number[]): LeftOut | null {
  if (current === null || ids.length === 0) return current;
  const next = new Set(current.ids);
  for (const id of ids) next.delete(id);
  if (next.size === current.ids.size) return current;
  if (next.size === 0) return null;
  return { ids: next, after: current.after };
}

/**
 * Drops `gone` from an arranged grid. A folder that loses its last item
 * loses its heading too. What remains stays in the same order. The same
 * object is returned when nothing in it was left out, so the grid does
 * not lay itself out again.
 */
export function withoutItems(
  arranged: ArrangedFolders,
  gone: ReadonlySet<number>,
): ArrangedFolders {
  if (gone.size === 0) return arranged;
  let hiding = false;
  for (let index = 0; index < arranged.ids.length; index++) {
    if (gone.has(arranged.ids[index])) {
      hiding = true;
      break;
    }
  }
  if (!hiding) return arranged;

  const kept: number[] = [];
  const runs = [];
  const names: string[] = [];
  for (let index = 0; index < arranged.runs.length; index++) {
    const run = arranged.runs[index];
    const start = kept.length;
    for (let item = 0; item < run.count; item++) {
      const id = arranged.ids[run.start + item];
      if (!gone.has(id)) kept.push(id);
    }
    const count = kept.length - start;
    if (count === 0) continue;
    runs.push({ folderId: run.folderId, start, count });
    names.push(arranged.names[index]);
  }
  return { ids: Uint32Array.from(kept), runs, names };
}
