import {
  copyFullPath,
  copyItem,
  openOriginal,
  openWith,
  openWithProgram,
  saveCopy,
  saveSelected,
  showInFolder,
  type OpenWithProgram,
} from "./core";
import { fileManagerName } from "./format";
import type { TileMenuItem } from "./TileMenu";
import { starItems } from "./useItemDetails";

/** What a menu row asks the window to do. The grid and the full view share these. */
export interface ItemMenuActions {
  onNotice: (message: string) => void;
  onRename: (id: number, name: string) => void;
  onBatchRename: (ids: number[]) => void;
  onNewFolder: (ids: number[], folderId: number) => void;
  onSplitHere: (ids: number[], folderId: number) => void;
  onUndo: () => void;
  onDelete: (ids: number[]) => void;
  onRotate: (ids: number[], turn: "right" | "left") => void;
  onExport: (ids: number[]) => void;
}

/**
 * The rows of Lightfolder's menu for one photo or video. The grid and the
 * full-window view both use this list, in this order, so a right-click in
 * either place offers the same things. A video's save row says "video".
 */
export function itemMenuItems(input: {
  id: number;
  several: boolean;
  /** True when the file is a video. A file whose kind is not known yet is not. */
  video: boolean;
  /** The file's name, or undefined while it is still being read. */
  name: string | undefined;
  /** The items the action applies to: this one, or the selection in view order. */
  chosen: number[];
  /** This item and the ones after it in its folder. */
  fromHere: number[];
  /** The folder those items belong to. 0 when the folder is not known. */
  folderId: number;
  /** Split needs a folder. A missing folder greys the row out. */
  canSplit: boolean;
  /** Programs for Open with, once they have been asked for. Empty until then. */
  programs: OpenWithProgram[];
  onExpandOpenWith: () => void;
  /**
   * Every item the row would change is already starred, so the row says
   * Unstar. Otherwise it says Star and stars each one that is not.
   */
  allStarred: boolean;
  actions: ItemMenuActions;
}): TileMenuItem[] {
  const {
    id,
    several,
    video,
    name,
    chosen,
    fromHere,
    folderId,
    canSplit,
    programs,
    onExpandOpenWith,
    allStarred,
    actions,
  } = input;
  const { onNotice } = actions;

  return [
    {
      label: "Open",
      disabled: several,
      onChoose: () => {
        openOriginal(id).catch((error) => onNotice(String(error)));
      },
    },
    {
      label: "Open with",
      disabled: several,
      onChoose: () => {
        openWith(id).catch((error) => onNotice(String(error)));
      },
      onExpand: () => {
        if (!several) onExpandOpenWith();
      },
      children: [
        ...programs.map((program) => ({
          label: program.name,
          onChoose: () => {
            openWithProgram(id, program.token).catch((error) => onNotice(String(error)));
          },
        })),
        {
          label: "Choose another program…",
          onChoose: () => {
            openWith(id).catch((error) => onNotice(String(error)));
          },
        },
      ],
    },
    {
      label: "Rename…",
      disabled: several,
      onChoose: () => actions.onRename(id, name ?? ""),
    },
    {
      label: "Batch rename…",
      disabled: !several,
      onChoose: () => actions.onBatchRename(chosen),
    },
    {
      label: "Move to new folder…",
      onChoose: () => actions.onNewFolder(chosen, folderId),
    },
    {
      label: "Split folder here",
      disabled: !canSplit,
      onChoose: () => {
        if (canSplit) actions.onSplitHere(fromHere, folderId);
      },
    },
    {
      label: several ? "Save the selected as…" : video ? "Save video as…" : "Save image as…",
      onChoose: () => {
        const finished = several ? saveSelected(chosen) : saveCopy(id);
        finished
          .then((result) => {
            if (result.outcome === "cancelled") return;
            if (result.outcome === "saved") {
              const what =
                name === undefined || name === result.name ? result.name : `${name} as ${result.name}`;
              onNotice(`Saved a copy of ${what} in ${result.folder}`);
              return;
            }
            const skipped =
              result.skipped > 0
                ? ` ${result.skipped} were left as they were (already there, or online only).`
                : "";
            const lead = result.stopped ? "Stopped. " : "";
            onNotice(`${lead}Saved ${result.saved} in ${result.folder}.${skipped}`);
          })
          .catch((error) => onNotice(String(error)));
      },
    },
    {
      label: `Show in ${fileManagerName()}`,
      disabled: several,
      onChoose: () => {
        showInFolder(id).catch((error) => onNotice(String(error)));
      },
    },
    {
      label: "Copy full path",
      disabled: several,
      onChoose: () => {
        copyFullPath(id)
          .then(() => onNotice("Copied the path."))
          .catch((error) => onNotice(String(error)));
      },
    },
    {
      // After Copy full path, and before Delete. The installer counts downs
      // from the top to reach Save and Show in Explorer or Finder, and End
      // is Undo. Copy sits where neither of those moves.
      label: "Copy",
      disabled: several,
      onChoose: () => {
        copyItem(id)
          .then((message) => onNotice(message))
          .catch((error) => onNotice(String(error)));
      },
    },
    {
      label: "Delete",
      onChoose: () => actions.onDelete(chosen),
    },
    {
      label: "Rotate right",
      onChoose: () => actions.onRotate(chosen, "right"),
    },
    {
      label: "Rotate left",
      onChoose: () => actions.onRotate(chosen, "left"),
    },
    {
      label: "Export…",
      onChoose: () => actions.onExport(chosen),
    },
    {
      // Before Undo. The installer counts downs from the top to reach Save
      // and Show, and End is Undo. Star sits where neither of those moves.
      label: allStarred ? "Unstar" : "Star",
      onChoose: () => {
        starItems(chosen, !allStarred).catch((error: unknown) => onNotice(String(error)));
      },
    },
    {
      label: "Undo",
      onChoose: () => actions.onUndo(),
    },
  ];
}
