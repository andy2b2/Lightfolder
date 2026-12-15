import type { NewPhotos } from "./core";

/**
 * One toast. Arrivals fold into it until it is dismissed, so a burst of
 * files is the latest name plus a count, not a stack of cards.
 */
export type PhotoToast = NewPhotos;

/**
 * Folds a check's new files into the toast that is already up.
 * A dismissed toast is `null`, and the next arrival starts a fresh one.
 * Files from more than one folder are labelled Recents.
 */
export function foldToast(current: PhotoToast | null, arrival: NewPhotos): PhotoToast {
  if (current === null) return { ...arrival };
  const sameFolder =
    current.folderKey !== "" &&
    arrival.folderKey !== "" &&
    current.folderKey === arrival.folderKey;
  return {
    id: arrival.id,
    name: arrival.name,
    label: sameFolder ? arrival.label : "Recents",
    folderKey: sameFolder ? current.folderKey : "",
    folderId: arrival.folderId,
    count: current.count + arrival.count,
  };
}
