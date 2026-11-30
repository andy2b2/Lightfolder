// Stands in for the Rust core in UI tests. Tests change `library` to act out
// what the core would do, then emit "library-changed" as the core does.

import { mockConvertFileSrc, mockIPC } from "@tauri-apps/api/mocks";
import type {
  AddFolderResult,
  ItemDetails,
  Library,
  Sort,
  ThumbInfo,
  ThumbState,
  View,
} from "../core";

export interface FakeCore {
  library: Library;
  addFolderResult: AddFolderResult;
  /**
   * What the core says about an item's thumbnail. To begin with, every
   * photo has one and no video does.
   */
  thumbStateOf: (item: ItemDetails) => ThumbState;
  /** Every call the UI made, as [command, arguments]. */
  calls: [string, unknown][];
}

interface FakeItem extends ItemDetails {
  folderId: number;
}

/**
 * Invents the items a library would hold: each folder gets as many as its
 * count says, named IMG_0001.jpg and up, with every tenth one a video.
 * Item numbers run 1, 2, 3 and so on through the folders in order.
 */
function itemsOf(library: Library): FakeItem[] {
  const items: FakeItem[] = [];
  for (const libraryFolder of library.libraryFolders) {
    for (const folder of libraryFolder.folders) {
      for (let number = 1; number <= folder.itemCount; number++) {
        const video = number % 10 === 0;
        const padded = String(number).padStart(4, "0");
        items.push({
          id: items.length + 1,
          name: video ? `MOV_${padded}.mp4` : `IMG_${padded}.jpg`,
          kind: video ? "video" : "photo",
          folderId: folder.id,
        });
      }
    }
  }
  return items;
}

/** Name order with numbers in number order, as the real core sorts. */
const byName = new Intl.Collator("en", { numeric: true });

export function fakeCore(library: Library): FakeCore {
  const core: FakeCore = {
    library,
    addFolderResult: { outcome: "cancelled" },
    thumbStateOf: (item) => (item.kind === "photo" ? "ready" : "unsupported"),
    calls: [],
  };

  let itemsFor: Library | null = null;
  let items: FakeItem[] = [];
  const currentItems = () => {
    if (itemsFor !== core.library) {
      itemsFor = core.library;
      items = itemsOf(core.library);
    }
    return items;
  };

  mockConvertFileSrc("linux");
  mockIPC(
    (command, args) => {
      core.calls.push([command, args]);
      switch (command) {
        case "app_info":
          return { name: "Lightfolder", version: "9.8.7" };
        case "get_library":
          return core.library;
        case "add_folder":
          return core.addFolderResult;
        case "remove_library_folder":
          return null;
        case "get_view_items": {
          const { view, sort } = args as { view: View; sort: Sort };
          const inView = currentItems().filter(
            (item) => view.kind === "all" || item.folderId === view.folderId,
          );
          inView.sort(
            (a, b) => byName.compare(a.name, b.name) || a.id - b.id,
          );
          if (sort.descending) inView.reverse();
          return new Uint32Array(inView.map((item) => item.id)).buffer;
        }
        case "get_item_details": {
          const { ids } = args as { ids: number[] };
          const all = currentItems();
          return ids.flatMap((id) => {
            const item = all[id - 1];
            return item
              ? [{ id: item.id, name: item.name, kind: item.kind }]
              : [];
          });
        }
        case "request_thumbnails": {
          const { visible, nearby } = args as {
            visible: number[];
            nearby: number[];
          };
          const all = currentItems();
          return [...visible, ...nearby].flatMap((id): ThumbInfo[] => {
            const item = all[id - 1];
            if (!item) return [];
            const state = core.thumbStateOf(item);
            return [{ id, state, version: state === "ready" ? 1 : 0 }];
          });
        }
        default:
          throw new Error(`the UI called an unknown command: ${command}`);
      }
    },
    { shouldMockEvents: true },
  );
  return core;
}

export function callsTo(core: FakeCore, command: string) {
  return core.calls.filter(([name]) => name === command);
}
