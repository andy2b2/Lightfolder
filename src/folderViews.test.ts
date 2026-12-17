import { expect, test } from "vitest";
import type { Folder, LibraryFolder } from "./core";
import {
  folderTree,
  foldersByDate,
  foldersInOrder,
  rowsInView,
  scrollTopToReveal,
  retargetClosedKeys,
  treeAncestorKeys,
  treeRows,
  type TreeNode,
} from "./folderViews";

const at = (year: number, month = 6, day = 15) =>
  Date.UTC(year, month - 1, day, 12);

function libraryFolder(
  id: number,
  path: string,
  folders: [relPath: string, dateMs: number | null][],
): LibraryFolder {
  const name = path.split(/[\\/]/).pop()!;
  return {
    id,
    path,
    name,
    itemCount: folders.length,
    scan: { state: "done" },
    folders: folders.map(
      ([relPath, dateMs], index): Folder => ({
        id: id * 100 + index,
        relPath,
        itemCount: 1,
        dateMs,
      }),
    ),
  };
}

test("by date, folders are grouped by year, newest first", () => {
  const groups = foldersByDate([
    libraryFolder(1, "/Users/me/Pictures", [
      ["", at(2018, 2)],
      ["Trips/Lisbon", at(2019, 3)],
      ["Trips/Skiing", at(2018, 1)],
      ["Birthday", at(2019, 9)],
    ]),
    libraryFolder(2, "/Volumes/USB/Old", [["Scans", at(1998)]]),
  ]);

  expect(
    groups.map(({ year, folders }) => [
      year,
      folders.map((folder) => folder.name),
    ]),
  ).toEqual([
    [2019, ["Birthday", "Lisbon"]],
    // Photos directly in a library folder go by that folder's name.
    [2018, ["Pictures", "Skiing"]],
    [1998, ["Scans"]],
  ]);
  expect(groups[0].folders[1].path).toBe("/Users/me/Pictures/Trips/Lisbon");
  expect(groups[1].folders[0].path).toBe("/Users/me/Pictures");
});

test("by date, a year is read from the date as the camera's clock had it", () => {
  // The last and the first second of a year, whatever this computer's
  // time zone.
  const groups = foldersByDate([
    libraryFolder(1, "/p", [
      ["New Year's Eve", Date.UTC(2019, 11, 31, 23, 59, 59)],
      ["New Year's Day", Date.UTC(2020, 0, 1, 0, 0, 0)],
    ]),
  ]);

  expect(groups.map((group) => group.year)).toEqual([2020, 2019]);
});

test("by date, folders with the same date are in name order, and undated ones come last", () => {
  const groups = foldersByDate([
    libraryFolder(1, "/p", [
      ["Day 10", at(2020)],
      ["Day 9", at(2020)],
      ["Mystery", null],
      ["day 1", at(2020)],
    ]),
  ]);

  expect(
    groups.map(({ year, folders }) => [
      year,
      folders.map((folder) => folder.name),
    ]),
  ).toEqual([
    [2020, ["day 1", "Day 9", "Day 10"]],
    [null, ["Mystery"]],
  ]);
});

/** A tree as indented text, with "*" marking folders that hold items. */
function drawn(nodes: TreeNode[], depth = 0): string[] {
  return nodes.flatMap((node) => [
    `${"  ".repeat(depth)}${node.name}${node.folder ? " *" : ""}`,
    ...drawn(node.children, depth + 1),
  ]);
}

test("the tree nests folders as they are on disk", () => {
  const tree = folderTree(
    libraryFolder(1, "/Users/me/Pictures", [
      ["", at(2018)],
      ["2018/Skiing", at(2018)],
      ["2019", at(2019)],
      ["2019/Lisbon", at(2019)],
      ["2019/Lisbon/Day 10", at(2019)],
      ["2019/Lisbon/Day 9", at(2019)],
    ]),
  );

  expect(drawn(tree)).toEqual([
    // Photos directly in the library folder.
    "Pictures *",
    // Holds no photos itself, only a folder that does.
    "2018",
    "  Skiing *",
    "2019 *",
    "  Lisbon *",
    "    Day 9 *",
    "    Day 10 *",
  ]);
  const lisbon = tree[2].children[0];
  expect(lisbon.path).toBe("/Users/me/Pictures/2019/Lisbon");
  expect(lisbon.folder?.relPath).toBe("2019/Lisbon");
  expect(tree[1].folder).toBeNull();
});

test("the tree's rows are in name order at every level", () => {
  // In path order "A B/x" comes before "A/x", because a space sorts
  // before a slash. Level by level, "A" comes before "A B".
  const tree = folderTree(
    libraryFolder(1, "/p", [
      ["A B/x", at(2020)],
      ["A/x", at(2020)],
      ["A/Y", at(2020)],
    ]),
  );

  expect(drawn(tree)).toEqual(["A", "  x *", "  Y *", "A B", "  x *"]);
});

test("every row of the tree has a key of its own, also across library folders", () => {
  const one = folderTree(libraryFolder(1, "/a", [["x/y", at(2020)]]));
  const two = folderTree(libraryFolder(2, "/b", [["x/y", at(2020)]]));
  const keys = (nodes: TreeNode[]): string[] =>
    nodes.flatMap((node) => [node.key, ...keys(node.children)]);

  const all = [...keys(one), ...keys(two)];
  expect(new Set(all).size).toBe(all.length);
  expect(all).toHaveLength(4);
});

test("Windows paths keep their backslashes", () => {
  const library = libraryFolder(1, "C:\\Users\\me\\Pictures", [
    ["2019/Lisbon", at(2019)],
  ]);

  expect(foldersByDate([library])[0].folders[0].path).toBe(
    "C:\\Users\\me\\Pictures\\2019\\Lisbon",
  );
  expect(folderTree(library)[0].children[0].path).toBe(
    "C:\\Users\\me\\Pictures\\2019\\Lisbon",
  );
  // A whole drive added as a library folder.
  expect(
    folderTree(libraryFolder(2, "D:\\", [["Photos", at(2019)]]))[0].path,
  ).toBe("D:\\Photos");
});

test("the tree's rows leave out what is inside a closed folder", () => {
  const tree = folderTree(
    libraryFolder(1, "/Users/me/Pictures", [
      ["2018/Skiing", at(2018)],
      ["2019/Lisbon", at(2019)],
      ["2019/Lisbon/Day 1", at(2019)],
      ["2020", at(2020)],
    ]),
  );
  const rows = (closed: string[]) =>
    treeRows(tree, new Set(closed)).map(
      ({ node, depth }) => "  ".repeat(depth) + node.name,
    );

  expect(rows([])).toEqual([
    "2018",
    "  Skiing",
    "2019",
    "  Lisbon",
    "    Day 1",
    "2020",
  ]);
  expect(rows(["1/2019"])).toEqual(["2018", "  Skiing", "2019", "2020"]);
  // Closing a folder inside a closed folder changes nothing until the
  // outer one is opened again.
  expect(rows(["1/2019", "1/2019/Lisbon"])).toEqual(rows(["1/2019"]));
  expect(rows(["1/2019/Lisbon"])).toEqual([
    "2018",
    "  Skiing",
    "2019",
    "  Lisbon",
    "2020",
  ]);
});

test("only the rows in view, and some either side, are to be drawn", () => {
  // 5,000 rows of 27 pixels, 600 pixels of them in view: 23 rows.
  const rows = (top: number, count = 5_000) => rowsInView(top, 600, count, 27);

  expect(rows(0)).toEqual({ first: 0, end: 50 });
  // Scrolled down to row 1,000.
  expect(rows(27_000)).toEqual({ first: 980, end: 1_050 });
  // Scrolling by a row or two draws nothing new.
  expect(rows(27_054)).toEqual(rows(27_000));
  expect(rows(27_300)).toEqual({ first: 990, end: 1_060 });
  // At the very end.
  expect(rows(5_000 * 27 - 600)).toEqual({ first: 4_950, end: 5_000 });
  // A short list is drawn whole.
  expect(rows(0, 7)).toEqual({ first: 0, end: 7 });
  expect(rows(0, 0)).toEqual({ first: 0, end: 0 });
});

test("the continuous scroll follows the list, including a closed branch", () => {
  const pictures = libraryFolder(1, "/Users/me/Pictures", [
    ["Trips/2019/Lisbon", at(2019)],
    ["Trips/2018/Skiing", at(2018)],
    ["Family", at(2020)],
  ]);
  const hidden = {
    ...pictures,
    folders: pictures.folders.map((folder) =>
      folder.relPath === "Family" ? { ...folder, hidden: true } : folder,
    ),
  };
  expect(foldersInOrder([pictures], "date", false).map((folder) => folder.name)).toEqual([
    "Family",
    "Lisbon",
    "Skiing",
  ]);
  expect(foldersInOrder([hidden], "date", false).map((folder) => folder.name)).toEqual([
    "Lisbon",
    "Skiing",
  ]);
  expect(foldersInOrder([pictures], "tree", false).map((folder) => folder.name)).toEqual([
    "Family",
    "Skiing",
    "Lisbon",
  ]);
});

test("closed tree rows follow a renamed folder", () => {
  expect(retargetClosedKeys(["1/Family", "1/Trips", "1/Trips/2019 Lisbon"], 1, "Trips", "Journeys")).toEqual([
    "1/Family",
    "1/Journeys",
    "1/Journeys/2019 Lisbon",
  ]);
  expect(retargetClosedKeys(["1/Trips", "2/Trips"], 1, "Trips", "Journeys")).toEqual([
    "1/Journeys",
    "2/Trips",
  ]);
  expect(retargetClosedKeys(["1/Family"], 1, "", "")).toEqual(["1/Family"]);
  expect(retargetClosedKeys(["1/Trip"], 1, "Trips", "Journeys")).toEqual(["1/Trip"]);
});

test("a folder's tree ancestors are the rows that contain it", () => {
  expect(treeAncestorKeys(1, "")).toEqual([]);
  expect(treeAncestorKeys(1, "Family")).toEqual([]);
  expect(treeAncestorKeys(1, "Trips/2018 Skiing")).toEqual(["1/Trips"]);
  expect(treeAncestorKeys(2, "Trips/2019 Lisbon/Day 2")).toEqual([
    "2/Trips",
    "2/Trips/2019 Lisbon",
  ]);
});

test("scrolling a row into view leaves a row that is already showing", () => {
  expect(scrollTopToReveal(0, 600, 100, 27)).toBe(0);
  expect(scrollTopToReveal(400, 600, 500, 27)).toBe(400);
  // Above the window: the row comes to the top, one row clear of the edge.
  expect(scrollTopToReveal(1_000, 600, 100, 27)).toBe(73);
  // Below the window: the row comes to the bottom, one row clear.
  expect(scrollTopToReveal(0, 600, 2_000, 27)).toBe(1_454);
  // Nothing has been measured, so the scroll stays where it was.
  expect(scrollTopToReveal(40, 0, 2_000, 27)).toBe(40);
});

test("a list that is out of view has no rows to draw", () => {
  const rows = (top: number) => rowsInView(top, 600, 5_000, 27);

  // The list starts 2,000 pixels below the top of what is in view.
  expect(rows(-2_000)).toEqual({ first: 0, end: 0 });
  // It starts just below what is in view: its first rows are ready.
  expect(rows(-700)).toEqual({ first: 0, end: 20 });
  // The whole list has been scrolled past.
  expect(rows(5_000 * 27 + 2_000)).toEqual({ first: 5_000, end: 5_000 });
});
