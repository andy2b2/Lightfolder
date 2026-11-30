import { expect, test } from "vitest";
import {
  keepOnlyInView,
  NO_SELECTION,
  selectAll,
  selectOnly,
  selectTo,
  toggle,
} from "./selection";

// Item numbers 10, 20, ... 100, in that order.
const view = new Uint32Array([10, 20, 30, 40, 50, 60, 70, 80, 90, 100]);

const selected = (selection: { ids: ReadonlySet<number> }) =>
  [...selection.ids].sort((a, b) => a - b);

test("a click selects one item and nothing else", () => {
  const selection = selectOnly(view, 3);
  expect(selected(selection)).toEqual([40]);
  expect(selection.anchor).toBe(40);
  expect(selection.cursor).toBe(40);
});

test("a Ctrl-click adds an item, and a second one takes it out again", () => {
  let selection = selectOnly(view, 1);
  selection = toggle(selection, view, 4);
  expect(selected(selection)).toEqual([20, 50]);
  selection = toggle(selection, view, 1);
  expect(selected(selection)).toEqual([50]);
  expect(selection.cursor).toBe(20);
});

test("a Shift-click selects from the first click to this one, in either direction", () => {
  const start = selectOnly(view, 4);
  expect(selected(selectTo(start, view, 7))).toEqual([50, 60, 70, 80]);
  expect(selected(selectTo(start, view, 2))).toEqual([30, 40, 50]);
});

test("a second Shift-click replaces the range; the starting point stays", () => {
  let selection = selectOnly(view, 4);
  selection = selectTo(selection, view, 8);
  selection = selectTo(selection, view, 5);
  expect(selected(selection)).toEqual([50, 60]);
  expect(selection.anchor).toBe(50);
  expect(selection.cursor).toBe(60);
});

test("Ctrl+Shift-click adds a range to what is already selected", () => {
  let selection = selectOnly(view, 0);
  selection = toggle(selection, view, 5);
  selection = selectTo(selection, view, 7, true);
  expect(selected(selection)).toEqual([10, 60, 70, 80]);
});

test("a Shift-click with nothing selected selects just that item", () => {
  expect(selected(selectTo(NO_SELECTION, view, 6))).toEqual([70]);
});

test("select all takes every item and keeps the keyboard's place", () => {
  const selection = selectAll(selectOnly(view, 3), view);
  expect(selection.ids.size).toBe(10);
  expect(selection.cursor).toBe(40);
  expect(selectAll(NO_SELECTION, view).cursor).toBe(10);
  expect(selectAll(NO_SELECTION, new Uint32Array())).toBe(NO_SELECTION);
});

test("a range follows the order on screen, whatever the item numbers are", () => {
  const reversed = new Uint32Array([...view].reverse());
  const selection = selectTo(selectOnly(reversed, 0), reversed, 2);
  expect(selected(selection)).toEqual([80, 90, 100]);
});

test("items that have left the view are dropped from the selection", () => {
  const selection = selectTo(selectOnly(view, 0), view, 9);
  const smaller = new Uint32Array([20, 40, 60]);

  const kept = keepOnlyInView(selection, smaller);

  expect(selected(kept)).toEqual([20, 40, 60]);
  expect(kept.anchor).toBeNull();
  expect(kept.cursor).toBeNull();
});

test("a selection that is still all there is left exactly as it was", () => {
  const selection = selectTo(selectOnly(view, 2), view, 4);
  expect(keepOnlyInView(selection, view)).toBe(selection);
  expect(keepOnlyInView(NO_SELECTION, view)).toBe(NO_SELECTION);
});

test("selecting 50,000 items is quick", () => {
  const big = Uint32Array.from({ length: 50_000 }, (_, index) => index + 1);
  const started = performance.now();
  const selection = selectTo(selectOnly(big, 0), big, 49_999);
  const all = selectAll(NO_SELECTION, big);
  const elapsed = performance.now() - started;
  expect(selection.ids.size).toBe(50_000);
  expect(all.ids.size).toBe(50_000);
  // The plan asks for "instant". This allows for a slow test machine.
  expect(elapsed).toBeLessThan(200);
});
