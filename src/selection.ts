// Which items are selected. The selection is a set of item numbers, not
// positions, so it survives a change of sort order.

export interface Selection {
  ids: ReadonlySet<number>;
  /** The item a Shift-click or Shift-arrow range starts from. */
  anchor: number | null;
  /** The item the keyboard is on. */
  cursor: number | null;
}

export const NO_SELECTION: Selection = {
  ids: new Set(),
  anchor: null,
  cursor: null,
};

/** Selects one item and nothing else. A plain click, or an arrow key. */
export function selectOnly(view: Uint32Array, index: number): Selection {
  const id = view[index];
  if (id === undefined) return NO_SELECTION;
  return { ids: new Set([id]), anchor: id, cursor: id };
}

/** Adds an item to the selection, or takes it out. A Ctrl or Cmd-click. */
export function toggle(
  selection: Selection,
  view: Uint32Array,
  index: number,
): Selection {
  const id = view[index];
  if (id === undefined) return selection;
  const ids = new Set(selection.ids);
  if (!ids.delete(id)) ids.add(id);
  return { ids, anchor: id, cursor: id };
}

/**
 * Selects everything from the anchor to an item. A Shift-click or a
 * Shift-arrow. With `keep`, what was already selected stays selected.
 */
export function selectTo(
  selection: Selection,
  view: Uint32Array,
  index: number,
  keep = false,
): Selection {
  const id = view[index];
  if (id === undefined) return selection;
  const anchorIndex =
    selection.anchor === null ? -1 : view.indexOf(selection.anchor);
  if (anchorIndex < 0) return selectOnly(view, index);

  const ids = keep ? new Set(selection.ids) : new Set<number>();
  const from = Math.min(anchorIndex, index);
  const to = Math.max(anchorIndex, index);
  for (let position = from; position <= to; position++) {
    ids.add(view[position]);
  }
  return { ids, anchor: selection.anchor, cursor: id };
}

/** Selects every item in the view. Ctrl or Cmd+A. */
export function selectAll(selection: Selection, view: Uint32Array): Selection {
  if (view.length === 0) return NO_SELECTION;
  return {
    ids: new Set(view),
    anchor: selection.anchor ?? view[0],
    cursor: selection.cursor ?? view[0],
  };
}

/**
 * Drops anything that is no longer in the view, such as items from a
 * folder that was just removed. Returns the same object if nothing changed.
 */
export function keepOnlyInView(
  selection: Selection,
  view: Uint32Array,
): Selection {
  if (selection.ids.size === 0 && selection.cursor === null) return selection;
  const inView = new Set(view);
  const ids = new Set<number>();
  for (const id of selection.ids) {
    if (inView.has(id)) ids.add(id);
  }
  const keep = (id: number | null) => (id !== null && inView.has(id) ? id : null);
  const anchor = keep(selection.anchor);
  const cursor = keep(selection.cursor);
  if (
    ids.size === selection.ids.size &&
    anchor === selection.anchor &&
    cursor === selection.cursor
  ) {
    return selection;
  }
  return { ids, anchor, cursor };
}
