// The arithmetic behind the grid. Every tile is the same size, so where tile
// number N goes, and which tiles are on screen, is worked out with a few
// sums instead of by building 50,000 tiles and asking the browser.

/** Space between tiles, and around the edge of the grid. */
export const TILE_GAP = 8;
/**
 * Room under each tile's picture. File names are not shown under
 * thumbnails, so this is 0 and a row is only the picture plus the gap.
 */
export const CAPTION_HEIGHT = 0;

/**
 * The tallest scrolling area the grid asks the browser for, in pixels.
 * Browsers silently cut off anything taller than about 16 to 33 million
 * pixels. A grid that needs more is scrolled proportionally instead; see
 * `contentTop`.
 */
export const MAX_SCROLL_HEIGHT = 10_000_000;

export interface GridLayout {
  count: number;
  columns: number;
  rows: number;
  cellWidth: number;
  cellHeight: number;
  /** How tall all the rows are together, edges included. */
  contentHeight: number;
  /** How tall the scrolling area is. Less than `contentHeight` for huge grids. */
  scrollHeight: number;
}

export function layoutGrid(
  width: number,
  count: number,
  tileSize: number,
): GridLayout {
  const usable = Math.max(0, width - TILE_GAP);
  const columns = Math.max(1, Math.floor(usable / (tileSize + TILE_GAP)));
  const rows = Math.ceil(count / columns);
  // Any width left over is shared out between the columns.
  const cellWidth = Math.max(tileSize + TILE_GAP, Math.floor(usable / columns));
  const cellHeight = tileSize + CAPTION_HEIGHT + TILE_GAP;
  const contentHeight = rows === 0 ? 0 : rows * cellHeight + TILE_GAP;
  return {
    count,
    columns,
    rows,
    cellWidth,
    cellHeight,
    contentHeight,
    scrollHeight: Math.min(contentHeight, MAX_SCROLL_HEIGHT),
  };
}

/** How far the grid can be scrolled, in content pixels. */
function maxContentTop(layout: GridLayout, viewportHeight: number): number {
  return Math.max(0, layout.contentHeight - viewportHeight);
}

/** How far the scrolling area can be scrolled, in scroll bar pixels. */
function maxScrollTop(layout: GridLayout, viewportHeight: number): number {
  return Math.max(0, layout.scrollHeight - viewportHeight);
}

/**
 * Which part of the content is at the top of the window for a given scroll
 * bar position. The two are the same except in a grid too tall for the
 * browser, where the scroll bar's travel is stretched over the content.
 */
export function contentTop(
  layout: GridLayout,
  scrollTop: number,
  viewportHeight: number,
): number {
  const maxScroll = maxScrollTop(layout, viewportHeight);
  const maxContent = maxContentTop(layout, viewportHeight);
  if (maxScroll <= 0) return 0;
  const clamped = Math.min(Math.max(scrollTop, 0), maxScroll);
  if (maxContent === maxScroll) return clamped;
  return (clamped / maxScroll) * maxContent;
}

/** The scroll bar position that puts `top` at the top of the window. */
export function scrollTopFor(
  layout: GridLayout,
  top: number,
  viewportHeight: number,
): number {
  const maxScroll = maxScrollTop(layout, viewportHeight);
  const maxContent = maxContentTop(layout, viewportHeight);
  if (maxContent <= 0) return 0;
  const clamped = Math.min(Math.max(top, 0), maxContent);
  if (maxContent === maxScroll) return clamped;
  return (clamped / maxContent) * maxScroll;
}

export interface ItemRange {
  /** The first item to build. */
  first: number;
  /** One past the last item to build. */
  end: number;
}

/**
 * The items in the rows on screen, plus `extraRows` above and below so
 * tiles are ready just before they scroll into view.
 */
export function itemsOnScreen(
  layout: GridLayout,
  top: number,
  viewportHeight: number,
  extraRows: number,
): ItemRange {
  if (layout.count === 0 || viewportHeight <= 0) return { first: 0, end: 0 };
  const firstRow = Math.floor((top - TILE_GAP) / layout.cellHeight) - extraRows;
  const lastRow =
    Math.floor((top + viewportHeight - TILE_GAP) / layout.cellHeight) +
    extraRows;
  const first = Math.max(0, firstRow) * layout.columns;
  const end = Math.min(layout.count, (lastRow + 1) * layout.columns);
  return { first: Math.min(first, end), end };
}

/** Where a tile's cell starts, in content pixels. */
export function cellPosition(
  layout: GridLayout,
  index: number,
): { x: number; y: number } {
  return {
    x: TILE_GAP + (index % layout.columns) * layout.cellWidth,
    y: TILE_GAP + Math.floor(index / layout.columns) * layout.cellHeight,
  };
}

/**
 * The content position to scroll to so that an item is fully on screen,
 * moving as little as possible. Returns `top` unchanged if it already is.
 */
export function topToReveal(
  layout: GridLayout,
  index: number,
  top: number,
  viewportHeight: number,
): number {
  const { y } = cellPosition(layout, index);
  const above = y - TILE_GAP;
  const below = y + layout.cellHeight;
  if (above < top) return above;
  if (below > top + viewportHeight) {
    return Math.min(above, below - viewportHeight);
  }
  return top;
}

/** How many whole rows fit in the window; at least one. */
export function rowsPerPage(layout: GridLayout, viewportHeight: number): number {
  return Math.max(1, Math.floor(viewportHeight / layout.cellHeight));
}

export type Move =
  | "left"
  | "right"
  | "up"
  | "down"
  | "pageUp"
  | "pageDown"
  | "first"
  | "last";

/**
 * Which item the keyboard moves to from `index`. Moving off an edge stays
 * put, except that moving down from the last full row goes to the last item.
 */
export function moveFrom(
  layout: GridLayout,
  index: number,
  move: Move,
  viewportHeight: number,
): number {
  const last = layout.count - 1;
  if (last < 0) return -1;
  if (index < 0) return move === "last" ? last : 0;

  const vertical = (rows: number): number => {
    const target = index + rows * layout.columns;
    if (target >= 0 && target <= last) return target;
    const column = index % layout.columns;
    if (rows < 0) return column;
    const lastRowStart = Math.floor(last / layout.columns) * layout.columns;
    const sameColumn = lastRowStart + column;
    if (sameColumn <= last) return sameColumn;
    // The last row is short. Go to its end, unless already on the row above.
    return index >= lastRowStart ? index : last;
  };

  switch (move) {
    case "left":
      return Math.max(0, index - 1);
    case "right":
      return Math.min(last, index + 1);
    case "up":
      return index - layout.columns >= 0 ? index - layout.columns : index;
    case "down":
      return vertical(1);
    case "pageUp":
      return vertical(-rowsPerPage(layout, viewportHeight));
    case "pageDown":
      return vertical(rowsPerPage(layout, viewportHeight));
    case "first":
      return 0;
    case "last":
      return last;
  }
}
