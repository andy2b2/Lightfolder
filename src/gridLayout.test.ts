import { expect, test } from "vitest";
import {
  CAPTION_HEIGHT,
  cellPosition,
  contentTop,
  folderAt,
  itemsOnScreen,
  layoutGrid,
  layoutSections,
  MAX_SCROLL_HEIGHT,
  moveFrom,
  scrollTopFor,
  SECTION_HEADER_HEIGHT,
  sectionItemsOnScreen,
  sectionMoveFrom,
  TILE_GAP,
  topToReveal,
} from "./gridLayout";

const CELL = 100 + CAPTION_HEIGHT + TILE_GAP; // the height of a row of 100-pixel tiles

test("fits as many columns as the width allows, and at least one", () => {
  // 5 tiles of 100 need 5 * 108 + 8 = 548 pixels.
  expect(layoutGrid(548, 50_000, 100).columns).toBe(5);
  expect(layoutGrid(547, 50_000, 100).columns).toBe(4);
  expect(layoutGrid(50, 50_000, 100).columns).toBe(1);
  expect(layoutGrid(0, 50_000, 100).columns).toBe(1);
});

test("shares spare width between the columns", () => {
  const layout = layoutGrid(608, 10, 100);
  expect(layout.columns).toBe(5);
  expect(layout.cellWidth).toBe(120);
  expect(cellPosition(layout, 0)).toEqual({ x: 8, y: 8 });
  expect(cellPosition(layout, 4)).toEqual({ x: 488, y: 8 });
  expect(cellPosition(layout, 5)).toEqual({ x: 8, y: 8 + CELL });
});

test("the height covers every row, including a short last one", () => {
  expect(layoutGrid(548, 0, 100)).toMatchObject({ rows: 0, contentHeight: 0 });
  expect(layoutGrid(548, 5, 100)).toMatchObject({
    rows: 1,
    contentHeight: CELL + TILE_GAP,
  });
  expect(layoutGrid(548, 6, 100).rows).toBe(2);
  expect(layoutGrid(548, 50_000, 100)).toMatchObject({
    rows: 10_000,
    contentHeight: 10_000 * CELL + TILE_GAP,
    scrollHeight: 10_000 * CELL + TILE_GAP,
  });
});

test("only the rows in and near the window are on screen", () => {
  const layout = layoutGrid(548, 50_000, 100);
  // A 600-pixel window at the very top shows rows 0 to 5.
  expect(itemsOnScreen(layout, 0, 600, 0)).toEqual({ first: 0, end: 30 });
  expect(itemsOnScreen(layout, 0, 600, 2)).toEqual({ first: 0, end: 40 });
  // Scrolled so that row 1,000 is at the top.
  const top = 1_000 * CELL + TILE_GAP;
  expect(itemsOnScreen(layout, top, 600, 0)).toEqual({ first: 5_000, end: 5_030 });
  expect(itemsOnScreen(layout, top, 600, 2)).toEqual({ first: 4_990, end: 5_040 });
  // At the very end, nothing past the last item.
  const end = layout.contentHeight - 600;
  expect(itemsOnScreen(layout, end, 600, 2).end).toBe(50_000);
});

test("an empty view or a window with no height has nothing on screen", () => {
  expect(itemsOnScreen(layoutGrid(548, 0, 100), 0, 600, 2)).toEqual({ first: 0, end: 0 });
  expect(itemsOnScreen(layoutGrid(548, 100, 100), 0, 0, 2)).toEqual({ first: 0, end: 0 });
});

test("the number of tiles built does not grow with the size of the view", () => {
  const built = (count: number) => {
    const layout = layoutGrid(1_600, count, 96);
    const range = itemsOnScreen(layout, layout.contentHeight / 2, 1_000, 3);
    return range.end - range.first;
  };
  expect(built(50_000)).toBe(built(500_000));
  // Shorter rows, with no name under the picture, fit a few more tiles.
  // Still a windowful, not the whole library.
  expect(built(500_000)).toBeLessThan(280);
});

test("scrolls just far enough to bring an item fully into the window", () => {
  const layout = layoutGrid(548, 50_000, 100);
  // Item 0 is visible at the top: no move.
  expect(topToReveal(layout, 0, 0, 600)).toBe(0);
  // Row 5 starts below a 600-pixel window: its
  // bottom edge is brought to the bottom of the window.
  expect(topToReveal(layout, 25, 0, 600)).toBe(6 * CELL + TILE_GAP - 600);
  // Row 2, with the window further down: its top edge goes to the top.
  expect(topToReveal(layout, 10, 5_000, 600)).toBe(2 * CELL);
});

test("the arrow keys move by one tile or one row and stop at the edges", () => {
  const layout = layoutGrid(548, 13, 100); // 5 columns: rows of 5, 5, and 3
  const move = (from: number, key: Parameters<typeof moveFrom>[2]) =>
    moveFrom(layout, from, key, 600);

  expect(move(6, "right")).toBe(7);
  expect(move(6, "left")).toBe(5);
  expect(move(6, "up")).toBe(1);
  expect(move(6, "down")).toBe(11);
  expect(move(0, "left")).toBe(0);
  expect(move(12, "right")).toBe(12);
  expect(move(2, "up")).toBe(2);
  expect(move(11, "down")).toBe(11);
  // Below item 9 there is no item 14: go to the last one instead.
  expect(move(9, "down")).toBe(12);
  expect(move(6, "first")).toBe(0);
  expect(move(6, "last")).toBe(12);
  // With nothing to move from, start at the first item.
  expect(move(-1, "right")).toBe(0);
  expect(move(-1, "last")).toBe(12);
});

test("Page Up and Page Down move by a window of rows, staying in the column", () => {
  const layout = layoutGrid(548, 50_000, 100);
  // A 600-pixel window holds 5 whole rows of 108 pixels.
  expect(moveFrom(layout, 7, "pageDown", 600)).toBe(32);
  expect(moveFrom(layout, 32, "pageUp", 600)).toBe(7);
  expect(moveFrom(layout, 7, "pageUp", 600)).toBe(2);
  expect(moveFrom(layout, 49_992, "pageDown", 600)).toBe(49_997);
});

test("nothing moves in an empty view", () => {
  expect(moveFrom(layoutGrid(548, 0, 100), -1, "right", 600)).toBe(-1);
});

test("a grid taller than the browser allows is scrolled proportionally", () => {
  // 2 million items in one column of 320-pixel tiles is 700 million pixels.
  const layout = layoutGrid(400, 2_000_000, 320);
  expect(layout.contentHeight).toBeGreaterThan(MAX_SCROLL_HEIGHT);
  expect(layout.scrollHeight).toBe(MAX_SCROLL_HEIGHT);

  const viewport = 800;
  const bottom = layout.scrollHeight - viewport;
  expect(contentTop(layout, 0, viewport)).toBe(0);
  expect(contentTop(layout, bottom, viewport)).toBe(layout.contentHeight - viewport);
  // The very last item is on screen at the end of the scroll bar.
  const range = itemsOnScreen(layout, contentTop(layout, bottom, viewport), viewport, 0);
  expect(range.end).toBe(2_000_000);

  // Going to a place and reading the place back agree.
  const somewhere = 123_456_789;
  const scrollTop = scrollTopFor(layout, somewhere, viewport);
  expect(scrollTop).toBeLessThanOrEqual(bottom);
  expect(contentTop(layout, scrollTop, viewport)).toBeCloseTo(somewhere, 3);
});

test("two folders do not share a row, and a heading sits above each", () => {
  const layout = layoutSections(
    548,
    [
      { folderId: 1, start: 0, count: 7 },
      { folderId: 2, start: 7, count: 3 },
    ],
    100,
  );
  // 5 columns. The first folder takes two rows, then a heading, then the next.
  expect(layout.sections[0].rows).toBe(2);
  expect(layout.sections[1].top).toBe(SECTION_HEADER_HEIGHT + 2 * CELL);
  expect(layout.sections[1].rows).toBe(1);
  // Down from the last row of the first folder enters the second, same column.
  expect(sectionMoveFrom(layout, 5, "down", 600)).toBe(7);
  expect(sectionMoveFrom(layout, 6, "down", 600)).toBe(8);
  // And stops at the end of the last folder.
  expect(sectionMoveFrom(layout, 9, "down", 600)).toBe(9);
  expect(sectionMoveFrom(layout, 9, "right", 600)).toBe(9);
  // The folder at the top of the window is the one the window is in.
  expect(folderAt(layout, 0)).toBe(1);
  expect(folderAt(layout, layout.sections[1].top)).toBe(2);
});

test("a continuous list taller than the browser still reaches the last item", () => {
  const layout = layoutSections(
    400,
    [{ folderId: 1, start: 0, count: 2_000_000 }],
    320,
  );
  expect(layout.scrollHeight).toBe(MAX_SCROLL_HEIGHT);
  const viewport = 800;
  const bottom = layout.scrollHeight - viewport;
  const range = sectionItemsOnScreen(
    layout,
    contentTop(layout, bottom, viewport),
    viewport,
    0,
  );
  expect(range.end).toBe(2_000_000);
  // How many tiles are built does not grow with the library.
  const screen = sectionItemsOnScreen(layout, 0, viewport, 3);
  expect(screen.end - screen.first).toBeLessThan(20);
});

test("an ordinary grid scrolls one pixel per pixel", () => {
  const layout = layoutGrid(548, 50_000, 100);
  expect(contentTop(layout, 12_345, 600)).toBe(12_345);
  expect(scrollTopFor(layout, 12_345, 600)).toBe(12_345);
  // Past either end is held at the end.
  expect(contentTop(layout, -50, 600)).toBe(0);
  expect(scrollTopFor(layout, 1e12, 600)).toBe(layout.contentHeight - 600);
});
