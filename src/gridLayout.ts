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

/** What the scroll bar needs to know. Both layouts have these. */
interface ScrollLayout {
  contentHeight: number;
  scrollHeight: number;
}

/** How far the grid can be scrolled, in content pixels. */
function maxContentTop(layout: ScrollLayout, viewportHeight: number): number {
  return Math.max(0, layout.contentHeight - viewportHeight);
}

/** How far the scrolling area can be scrolled, in scroll bar pixels. */
function maxScrollTop(layout: ScrollLayout, viewportHeight: number): number {
  return Math.max(0, layout.scrollHeight - viewportHeight);
}

/**
 * Which part of the content is at the top of the window for a given scroll
 * bar position. The two are the same except in a grid too tall for the
 * browser, where the scroll bar's travel is stretched over the content.
 */
export function contentTop(
  layout: ScrollLayout,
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
  layout: ScrollLayout,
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

/**
 * How tall a folder's heading is, in pixels. Each folder in the continuous
 * grid starts with one, and its photos start on the next row, so a short
 * last row never runs on into the next folder.
 */
export const SECTION_HEADER_HEIGHT = 36;

/** One folder's photos in the continuous grid, before they are placed. */
export interface FolderSpan {
  folderId: number;
  /** Index of this folder's first item in the flat list. */
  start: number;
  count: number;
}

/** One folder after it has been given a place in the scroll. */
export interface PlacedFolder extends FolderSpan {
  /** Where the heading starts, in content pixels. */
  top: number;
  /** The heading plus this folder's rows. */
  height: number;
  rows: number;
}

/**
 * The continuous grid: one heading and one block of tiles per folder.
 * `contentHeight` and `scrollHeight` mean the same as on `GridLayout`, so
 * a grid that is too tall for the browser still scrolls proportionally.
 */
export interface SectionLayout {
  count: number;
  columns: number;
  cellWidth: number;
  cellHeight: number;
  sections: PlacedFolder[];
  contentHeight: number;
  scrollHeight: number;
}

/** Lays the folders out one under another, each with its own rows. */
export function layoutSections(
  width: number,
  spans: readonly FolderSpan[],
  tileSize: number,
): SectionLayout {
  const usable = Math.max(0, width - TILE_GAP);
  const columns = Math.max(1, Math.floor(usable / (tileSize + TILE_GAP)));
  const cellWidth = Math.max(tileSize + TILE_GAP, Math.floor(usable / columns));
  const cellHeight = tileSize + CAPTION_HEIGHT + TILE_GAP;
  const sections: PlacedFolder[] = [];
  let top = 0;
  let count = 0;
  for (const span of spans) {
    const rows = span.count === 0 ? 0 : Math.ceil(span.count / columns);
    const height = SECTION_HEADER_HEIGHT + rows * cellHeight;
    sections.push({ ...span, top, height, rows });
    top += height;
    count += span.count;
  }
  const contentHeight = top === 0 ? 0 : top + TILE_GAP;
  return {
    count,
    columns,
    cellWidth,
    cellHeight,
    sections,
    contentHeight,
    scrollHeight: Math.min(contentHeight, MAX_SCROLL_HEIGHT),
  };
}

/** The folder that contains item `index`, or null if there is no such item. */
export function sectionAtIndex(
  layout: SectionLayout,
  index: number,
): PlacedFolder | null {
  const { sections } = layout;
  let low = 0;
  let high = sections.length - 1;
  while (low <= high) {
    const mid = (low + high) >> 1;
    const section = sections[mid];
    if (index < section.start) high = mid - 1;
    else if (index >= section.start + section.count) low = mid + 1;
    else return section;
  }
  return null;
}

/** Where a tile's cell starts. Each folder's first row begins under its heading. */
export function sectionCellPosition(
  layout: SectionLayout,
  index: number,
): { x: number; y: number } {
  const section = sectionAtIndex(layout, index);
  if (!section) return { x: TILE_GAP, y: 0 };
  const local = index - section.start;
  return {
    x: TILE_GAP + (local % layout.columns) * layout.cellWidth,
    y:
      section.top +
      SECTION_HEADER_HEIGHT +
      Math.floor(local / layout.columns) * layout.cellHeight,
  };
}

/** The items in the rows on screen, plus `extraRows` above and below. */
export function sectionItemsOnScreen(
  layout: SectionLayout,
  top: number,
  viewportHeight: number,
  extraRows: number,
): ItemRange {
  if (layout.count === 0 || viewportHeight <= 0 || layout.sections.length === 0) {
    return { first: 0, end: 0 };
  }
  const pad = extraRows * layout.cellHeight;
  const viewTop = top - pad;
  const viewBottom = top + viewportHeight + pad;
  let first = layout.count;
  let end = 0;
  // The first folder whose block reaches into the window, then the ones
  // after it until a folder starts below the window.
  let index = 0;
  const { sections } = layout;
  {
    let low = 0;
    let high = sections.length - 1;
    while (low <= high) {
      const mid = (low + high) >> 1;
      if (sections[mid].top + sections[mid].height > viewTop) {
        index = mid;
        high = mid - 1;
      } else {
        low = mid + 1;
      }
    }
  }
  for (let cursor = index; cursor < sections.length; cursor++) {
    const section = sections[cursor];
    if (section.top >= viewBottom) break;
    if (section.rows === 0) continue;
    const origin = section.top + SECTION_HEADER_HEIGHT;
    if (origin >= viewBottom) continue;
    let firstRow = Math.floor((viewTop - origin) / layout.cellHeight);
    let lastRow = Math.floor((viewBottom - 1 - origin) / layout.cellHeight);
    if (firstRow < 0) firstRow = 0;
    if (lastRow >= section.rows) lastRow = section.rows - 1;
    if (lastRow < firstRow) continue;
    const start = section.start + firstRow * layout.columns;
    const stop = Math.min(
      section.start + section.count,
      section.start + (lastRow + 1) * layout.columns,
    );
    if (start < first) first = start;
    if (stop > end) end = stop;
  }
  if (end <= first) return { first: 0, end: 0 };
  return { first, end };
}

/**
 * The content position to scroll to so that an item is fully on screen,
 * moving as little as possible. Returns `top` unchanged if it already is.
 */
export function sectionTopToReveal(
  layout: SectionLayout,
  index: number,
  top: number,
  viewportHeight: number,
): number {
  const section = sectionAtIndex(layout, index);
  const { y } = sectionCellPosition(layout, index);
  // The first row of a folder brings its heading with it, so Home shows
  // the heading and not only the first picture.
  const firstRow =
    section !== null && index - section.start < layout.columns;
  const above = firstRow && section ? section.top : y;
  const below = y + layout.cellHeight;
  if (above < top) return above;
  if (below > top + viewportHeight) {
    return Math.min(above, below - viewportHeight);
  }
  return top;
}

/** Where a folder's heading starts, or null if that folder has nothing to show. */
export function folderOffset(layout: SectionLayout, folderId: number): number | null {
  const section = layout.sections.find((item) => item.folderId === folderId);
  return section ? section.top : null;
}

/**
 * The folder whose heading is at the top of the window, or the one the
 * window is part way through. Null when there are no folders.
 */
export function folderAt(layout: SectionLayout, top: number): number | null {
  const { sections } = layout;
  if (sections.length === 0) return null;
  let found = 0;
  for (let index = 0; index < sections.length; index++) {
    if (sections[index].top <= top + 0.5) found = index;
    else break;
  }
  return sections[found].folderId;
}

/** The item at `row` and `column` of a folder, or its last item if the column is past the end. */
function itemOnRow(section: PlacedFolder, columns: number, row: number, column: number): number {
  const local = row * columns + column;
  if (local < section.count) return section.start + local;
  return section.start + section.count - 1;
}

/**
 * Which item the keyboard moves to. Left and right step through the flat
 * list, so they cross from one folder into the next. Up and down stay in
 * the column and, at the last row of a folder, move into the next folder.
 */
export function sectionMoveFrom(
  layout: SectionLayout,
  index: number,
  move: Move,
  viewportHeight: number,
): number {
  const last = layout.count - 1;
  if (last < 0) return -1;
  if (index < 0) return move === "last" ? last : 0;

  const step = (from: number, down: boolean): number => {
    const section = sectionAtIndex(layout, from);
    if (!section) return from;
    const local = from - section.start;
    const row = Math.floor(local / layout.columns);
    const column = local % layout.columns;
    if (down) {
      if (row + 1 < section.rows) {
        return itemOnRow(section, layout.columns, row + 1, column);
      }
      const place = layout.sections.indexOf(section);
      for (let next = place + 1; next < layout.sections.length; next++) {
        const following = layout.sections[next];
        if (following.rows > 0) {
          return itemOnRow(following, layout.columns, 0, column);
        }
      }
      return from;
    }
    if (row > 0) return itemOnRow(section, layout.columns, row - 1, column);
    const place = layout.sections.indexOf(section);
    for (let previous = place - 1; previous >= 0; previous--) {
      const earlier = layout.sections[previous];
      if (earlier.rows > 0) {
        return itemOnRow(earlier, layout.columns, earlier.rows - 1, column);
      }
    }
    return from;
  };

  const pages = Math.max(1, Math.floor(viewportHeight / layout.cellHeight));
  const repeat = (times: number, down: boolean): number => {
    let cursor = index;
    for (let stepIndex = 0; stepIndex < times; stepIndex++) {
      const next = step(cursor, down);
      if (next === cursor) break;
      cursor = next;
    }
    return cursor;
  };

  switch (move) {
    case "left":
      return Math.max(0, index - 1);
    case "right":
      return Math.min(last, index + 1);
    case "up":
      return step(index, false);
    case "down":
      return step(index, true);
    case "pageUp":
      return repeat(pages, false);
    case "pageDown":
      return repeat(pages, true);
    case "first":
      return 0;
    case "last":
      return last;
  }
}
