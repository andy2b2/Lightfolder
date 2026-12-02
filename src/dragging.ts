/** Carried while photos are dragged onto a folder. */
export const ITEM_DRAG = "application/x-lightfolder-items";

/** Carried while a folder is dragged onto another folder, to merge them. */
export const FOLDER_DRAG = "application/x-lightfolder-folder";

/** The item numbers in a drop, from this app's own drag. */
export function droppedIds(data: DataTransfer): number[] | null {
  const custom = data.getData(ITEM_DRAG);
  const plain = data.getData("text/plain");
  const text = custom || (plain.startsWith("items:") ? plain.slice("items:".length) : "");
  if (!text) return null;
  const ids = text
    .split(",")
    .map((part) => Number(part))
    .filter((id) => Number.isInteger(id) && id > 0);
  return ids.length > 0 ? ids : null;
}

/** The folder number in a drop, from this app's own drag. */
export function droppedFolder(data: DataTransfer): number | null {
  const custom = data.getData(FOLDER_DRAG);
  const plain = data.getData("text/plain");
  const text = custom || (plain.startsWith("folder:") ? plain.slice("folder:".length) : "");
  const id = Number(text);
  return Number.isInteger(id) && id > 0 ? id : null;
}

/** Whether a drag over the folder list is one this app started. */
export function isOurDrag(data: DataTransfer): boolean {
  const types = data.types;
  return types.includes(ITEM_DRAG) || types.includes(FOLDER_DRAG) || types.includes("text/plain");
}
