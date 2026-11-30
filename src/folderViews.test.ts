import { expect, test } from "vitest";
import type { Folder, LibraryFolder } from "./core";
import { folderTree, foldersByDate, type TreeNode } from "./folderViews";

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
