/** Carried while photos are dragged onto a folder. */
export const ITEM_DRAG = "application/x-lightfolder-items";

/** Carried while a folder is dragged onto another folder, to merge them. */
export const FOLDER_DRAG = "application/x-lightfolder-folder";

/** Photos being dragged, and the folders they already live in. */
export interface ItemDrag {
  ids: number[];
  folderIds: number[];
}

type ActiveDrag = { kind: "items"; drag: ItemDrag } | { kind: "folder"; folderId: number };

/** The drag this window started. Set while it is in progress, then cleared. */
let active: ActiveDrag | null = null;

/** Remember a photo drag so a folder can refuse one that would not move anything. */
export function beginItemDrag(drag: ItemDrag): void {
  active = { kind: "items", drag };
}

/** Remember a folder drag so a folder can refuse being dropped on itself. */
export function beginFolderDrag(folderId: number): void {
  active = { kind: "folder", folderId };
}

/** The drag is over, whether or not it landed. */
export function endDrag(): void {
  active = null;
}

/**
 * Whether these photos may be moved into `folderId`. They may not when
 * every one of them is already in that folder: nothing would move, and a
 * move onto the same place is the harmful case to refuse.
 */
export function itemsMayMoveTo(folderId: number, drag: ItemDrag): boolean {
  if (drag.ids.length === 0) return false;
  if (drag.folderIds.length === 1 && drag.folderIds[0] === folderId) return false;
  return true;
}

/**
 * Whether the drag in progress may land on this folder. A drag from
 * outside this window is not one of ours. A same-folder photo drop, and a
 * folder dropped on itself, are refused here so the highlight never offers
 * them. The move preview still refuses a no-op if this check is missed.
 */
export function dragMayDropOn(folderId: number, data: DataTransfer): boolean {
  if (active?.kind === "items") return itemsMayMoveTo(folderId, active.drag);
  if (active?.kind === "folder") return active.folderId !== folderId;
  if (!isOurDrag(data)) return false;
  const source = droppedFolder(data);
  if (source !== null) return source !== folderId;
  return data.types.includes(ITEM_DRAG);
}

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
