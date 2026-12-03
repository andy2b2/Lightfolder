import { expect, test } from "vitest";
import { baselineFolders, changedFolderIds, folderStamp, readSeenFolders } from "./folderSeen";
import type { Folder, Library } from "./core";

const folder = (
  id: number,
  itemCount: number,
  modifiedNs: number,
): Folder => ({
  id,
  relPath: `f${id}`,
  itemCount,
  dateMs: 1,
  modifiedNs,
});

function libraryOf(folders: Folder[]): Library {
  return {
    totalItems: folders.reduce((sum, folder) => sum + folder.itemCount, 0),
    libraryFolders: [
      {
        id: 1,
        path: "/Photos",
        name: "Photos",
        itemCount: folders.reduce((sum, folder) => sum + folder.itemCount, 0),
        scan: { state: "done" },
        folders,
      },
    ],
  };
}

test("a folder's stamp is its count and its newest modified time", () => {
  expect(folderStamp(folder(1, 4, 90))).toBe("4:90");
  expect(folderStamp({ itemCount: 2 })).toBe("2:0");
});

test("the first note of a library bolds nothing, and a later change does", () => {
  const library = libraryOf([folder(7, 3, 10), folder(8, 1, 20)]);
  const seen = baselineFolders(library);
  expect(changedFolderIds(library, seen).size).toBe(0);

  const withOneMore = libraryOf([folder(7, 4, 10), folder(8, 1, 20)]);
  expect([...changedFolderIds(withOneMore, seen)]).toEqual([7]);

  const edited = libraryOf([folder(7, 3, 11), folder(8, 1, 20)]);
  expect([...changedFolderIds(edited, seen)]).toEqual([7]);

  // A camera date arriving does not, on its own, change the stamp.
  const dated = libraryOf([
    { ...folder(7, 3, 10), dateMs: 99 },
    folder(8, 1, 20),
  ]);
  expect(changedFolderIds(dated, seen).size).toBe(0);
});

test("a folder that was not in the note is bold, and one that was is not", () => {
  const seen = baselineFolders(libraryOf([folder(7, 3, 10)]));
  const later = libraryOf([folder(7, 3, 10), folder(9, 2, 30)]);
  expect([...changedFolderIds(later, seen)]).toEqual([9]);
});

test("a remembered note that is not a map of stamps is ignored", () => {
  expect(readSeenFolders(undefined)).toBeNull();
  expect(readSeenFolders("7:3:10")).toBeNull();
  expect(readSeenFolders({ nope: 1 })).toBeNull();
  expect(readSeenFolders({ "7": "3:10", extra: true })).toEqual({ "7": "3:10" });
  expect(readSeenFolders({})).toEqual({});
});
