import { describe, expect, test } from "vitest";
import {
  beginFolderDrag,
  beginItemDrag,
  dragMayDropOn,
  droppedIds,
  endDrag,
  ITEM_DRAG,
  itemsMayMoveTo,
} from "./dragging";

function transfer(entries: Record<string, string> = {}): DataTransfer {
  const stored = new Map(Object.entries(entries));
  return {
    setData(type: string, value: string) {
      stored.set(type, value);
    },
    getData(type: string) {
      return stored.get(type) ?? "";
    },
    get types() {
      return [...stored.keys()];
    },
    effectAllowed: "move",
    dropEffect: "none",
    setDragImage() {},
    clearData() {
      stored.clear();
    },
    files: [] as unknown as FileList,
    items: [] as unknown as DataTransferItemList,
  } as DataTransfer;
}

describe("a photo drop", () => {
  test("refuses the folder every dragged photo is already in", () => {
    expect(itemsMayMoveTo(12, { ids: [3], folderIds: [12] })).toBe(false);
    expect(itemsMayMoveTo(12, { ids: [3, 4], folderIds: [12] })).toBe(false);
  });

  test("allows another folder, including one that holds only some of the group", () => {
    expect(itemsMayMoveTo(11, { ids: [3], folderIds: [12] })).toBe(true);
    expect(itemsMayMoveTo(12, { ids: [3, 1], folderIds: [12, 11] })).toBe(true);
  });

  test("refuses a folder dropped on itself, and allows a different one", () => {
    beginFolderDrag(11);
    expect(dragMayDropOn(11, transfer())).toBe(false);
    expect(dragMayDropOn(12, transfer())).toBe(true);
    endDrag();
  });

  test("uses the drag in progress, then forgets it", () => {
    beginItemDrag({ ids: [3, 4], folderIds: [12] });
    expect(dragMayDropOn(12, transfer())).toBe(false);
    expect(dragMayDropOn(11, transfer())).toBe(true);
    endDrag();
    expect(dragMayDropOn(11, transfer())).toBe(false);
  });

  test("reads the item numbers this app put on the drag", () => {
    const data = transfer({ [ITEM_DRAG]: "3,4", "text/plain": "items:3,4" });
    expect(droppedIds(data)).toEqual([3, 4]);
  });
});
