import { expect, test } from "vitest";
import type { ArrangedFolders } from "./continuous";
import { leaveOut, putBack, withoutItems } from "./gridNow";

function arranged(): ArrangedFolders {
  return {
    ids: new Uint32Array([1, 2, 3, 4, 5]),
    runs: [
      { folderId: 11, start: 0, count: 2 },
      { folderId: 12, start: 2, count: 3 },
    ],
    names: ["Skiing", "Lisbon"],
  };
}

test("leaving items out drops them and a folder that is then empty", () => {
  const grid = arranged();
  const next = withoutItems(grid, new Set([1, 2, 4]));
  expect([...next.ids]).toEqual([3, 5]);
  expect(next.names).toEqual(["Lisbon"]);
  expect(next.runs).toEqual([{ folderId: 12, start: 0, count: 2 }]);
  // Nothing to drop: the grid keeps the same object.
  expect(withoutItems(grid, new Set([9]))).toBe(grid);
  expect(withoutItems(grid, new Set())).toBe(grid);
});

test("a later leave-out is not answered by a list already asked for", () => {
  const first = leaveOut(null, [7], 3);
  expect(first).toEqual({ ids: new Set([7]), after: 3 });
  const again = leaveOut(first, [7, 8], 4);
  expect(again?.ids).toEqual(new Set([7, 8]));
  expect(again?.after).toBe(4);
  // The same ids, asked no later, stay the same object.
  expect(leaveOut(again, [8], 4)).toBe(again);
  expect(leaveOut(again, [], 9)).toBe(again);
  expect(leaveOut(null, [], 1)).toBeNull();
});

test("putting a move back shows those items and keeps a deleted one hidden", () => {
  const both = leaveOut(null, [7, 8], 3);
  const back = putBack(both, [7]);
  expect(back?.ids).toEqual(new Set([8]));
  expect(back?.after).toBe(3);
  expect(putBack(back, [8])).toBeNull();
  expect(putBack(both, [9])).toBe(both);
  expect(putBack(null, [7])).toBeNull();
  expect(putBack(both, [])).toBe(both);
});
