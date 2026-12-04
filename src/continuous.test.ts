import { expect, test } from "vitest";
import { arrangeFolders } from "./continuous";

test("folders follow the list, and an empty one is left out", () => {
  const ids = new Uint32Array([1, 2, 3, 4, 5]);
  const arranged = arrangeFolders(
    ids,
    [
      { folderId: 11, start: 0, count: 2 },
      { folderId: 12, start: 2, count: 3 },
      { folderId: 13, start: 5, count: 0 },
    ],
    [
      { folderId: 12, name: "Lisbon" },
      { folderId: 11, name: "Skiing" },
      { folderId: 13, name: "Empty" },
    ],
  );
  expect([...arranged.ids]).toEqual([3, 4, 5, 1, 2]);
  expect(arranged.names).toEqual(["Lisbon", "Skiing"]);
  expect(arranged.runs).toEqual([
    { folderId: 12, start: 0, count: 3 },
    { folderId: 11, start: 3, count: 2 },
  ]);
});
