// Stands in for the Rust core in UI tests. Tests change `library` to act out
// what the core would do, then emit "library-changed" as the core does.

import { mockConvertFileSrc, mockIPC } from "@tauri-apps/api/mocks";
import type {
  AddFolderResult,
  AnimationInfo,
  ItemDetails,
  ItemProperties,
  Library,
  LiveFrame,
  LivePhotoExport,
  SaveCopyResult,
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
  thumbStateOf: (item: FakeItem) => ThumbState;
  /**
   * Whether the core says an item is a moving picture that can play in
   * its tile. To begin with, none is.
   */
  animatedOf: (item: FakeItem) => boolean;
  /**
   * The film the core makes of an item's moving picture. To begin with,
   * four pictures of 400 by 200, two in a row, a tenth of a second each.
   */
  animationOf: (item: FakeItem) => AnimationInfo | null;
  /**
   * How long the core says a video lasts, for its tile's badge. To begin
   * with it does not know, as before the file has been read.
   */
  lengthOf: (item: FakeItem) => number | null;
  /** Set to make opening a video fail, with this as the reason. */
  openOriginalProblem: string | null;
  /** Set to make starring fail, with this as the reason. */
  starProblem: string | null;
  /**
   * What "Save image as…" comes to: where the copy was saved, `null` if the
   * save dialog was closed, or a sentence saying why it failed. To begin
   * with the copy is saved under the item's own name in /home/me/Desktop.
   */
  saveCopyOutcome: (item: FakeItem) => SaveCopyResult | string;
  /** Set to make showing an item in its folder fail, with this as the reason. */
  showInFolderProblem: string | null;
  /** Set to make Copy fail, with this as the reason. Otherwise it copies. */
  copyProblem: string | null;
  /** Set so deleting a folder from disk is refused, with a sentence. */
  folderDeleteBlocked: string | null;
  /** Set so renaming a folder is refused, with a sentence. */
  folderRenameBlocked: string | null;
  /**
   * The items `commit_delete` says it removed. Null means every item that
   * was asked for. A shorter list is a delete that left some as they were.
   */
  deleteRemoved: number[] | null;
  /**
   * What is remembered about how the window was left, by name. Empty to
   * begin with, as on the first run. What the window asks to be
   * remembered lands here too.
   */
  settings: Record<string, string>;
  /** Set to make fetching what was remembered fail, with this as the reason. */
  settingsProblem: string | null;
  /**
   * What the core says about an item for the properties panel. To begin
   * with, every photo was taken with the same camera a minute after the
   * one before, and every video is 42 seconds long. A test may answer
   * with a promise to make the core slow.
   */
  propertiesOf: (
    item: FakeItem,
  ) => ItemProperties | null | Promise<ItemProperties | null>;
  /**
   * The number on the last thumbnail answer. News a test sends with
   * `emit("thumbnails-changed", …)` should carry a higher `seq`, as the
   * real core's does; `newsSeq()` gives one.
   */
  lastSeq: number;
  newsSeq: () => number;
  /**
   * When set, answers about thumbnails are held back until this settles,
   * as when the news of a finished thumbnail overtakes the answer.
   */
  delayThumbnailAnswer: Promise<void> | null;
  /**
   * Live Photo movies the export window is told about. None to begin
   * with, so an export of ordinary photos has no frame to choose.
   */
  livePhotos: LivePhotoExport[];
  /** The frame the export window is shown while its slider moves. */
  liveFrame: LiveFrame;
  /**
   * Folders directly inside an added folder, keyed by `${id}:${relPath}`.
   * Empty until a test fills it in. The boxes are worked out from `excluded`.
   */
  childFolders: Record<string, { name: string; relPath: string }[]>;
  /** Folders left out, keyed by the added folder's id. */
  excluded: Record<number, string[]>;
  /**
   * What undo reports. `null` means there is nothing to undo, which is
   * how it starts.
   */
  undoMoveResult: { moved: number; skipped: number; sentence: string } | null;
  /**
   * What a confirmed move reports. Unset, a move of one file into
   * "Skiing 2" is reported, and nothing is skipped.
   */
  moveResult: { moved: number; skipped: number; sentence: string } | null;
  /** Every call the UI made, as [command, arguments]. */
  calls: [string, unknown][];
  /** The invented items, for tests that change one. */
  items: () => FakeItem[];
}

export interface FakeItem extends Omit<ItemDetails, "durationMs"> {
  folderId: number;
  /** The full path of the folder. */
  folder: string;
  size: number;
  /** The date it is sorted by. Tests may change it. */
  dateMs: number;
}

/** 12 March 2019, 14:05:09: when the first invented item was taken. */
export const FIRST_DATE_MS = Date.UTC(2019, 2, 12, 14, 5, 9);

/**
 * Invents the items a library would hold: each folder gets as many as its
 * count says, named IMG_0001.jpg and up, with every tenth one a video.
 * Item numbers run 1, 2, 3 and so on through the folders in order.
 *
 * The photos were taken in the order of their names, a minute apart, and
 * the videos after all the photos, so sorting by date gives the same order
 * as sorting by name. Sizes go up and down with no pattern.
 */
function itemsOf(library: Library): FakeItem[] {
  const items: FakeItem[] = [];
  for (const libraryFolder of library.libraryFolders) {
    for (const folder of libraryFolder.folders) {
      for (let number = 1; number <= folder.itemCount; number++) {
        const video = number % 10 === 0;
        const padded = String(number).padStart(4, "0");
        const id = items.length + 1;
        items.push({
          id,
          name: video ? `MOV_${padded}.mp4` : `IMG_${padded}.jpg`,
          kind: video ? "video" : "photo",
          folderId: folder.id,
          folder: [libraryFolder.path, ...folder.relPath.split("/")]
            .filter((part) => part !== "")
            .join("/"),
          size: 1_000_000 + ((id * 7919) % 5000) * 1000,
          dateMs:
            FIRST_DATE_MS + ((video ? 1_000_000 : 0) + number - 1) * 60_000,
        });
      }
    }
  }
  return items;
}

/** Name order with numbers in number order, as the real core sorts. */
const byName = new Intl.Collator("en", { numeric: true });

function kindId(name: string): string | null {
  const extension = name.split(".").pop()?.toLowerCase() ?? "";
  if (extension === name.toLowerCase()) return null;
  if (extension === "jpg" || extension === "jpeg" || extension === "jpe") return "jpeg";
  if (extension === "heic" || extension === "heif") return "heic";
  if (extension === "tif" || extension === "tiff") return "tiff";
  if (extension === "png") return "png";
  return extension;
}

function passesFilter(
  item: FakeItem,
  filter?: {
    media?: string;
    starredOnly?: boolean;
    geotaggedOnly?: boolean;
    dateFromMs?: number | null;
    dateToMs?: number | null;
    sizeFrom?: number | null;
    sizeTo?: number | null;
    kinds?: string[];
    orientation?: string;
    filename?: string;
  },
): boolean {
  if (filter?.media === "photos" && item.kind !== "photo") return false;
  if (filter?.media === "videos" && item.kind !== "video") return false;
  if (filter?.starredOnly && item.starred !== true) return false;
  // The stand-in treats every photo as placed on a map, and no video.
  if (filter?.geotaggedOnly && item.kind !== "photo") return false;
  if (filter?.dateFromMs != null && item.dateMs < filter.dateFromMs) return false;
  if (filter?.dateToMs != null && item.dateMs > filter.dateToMs) return false;
  if (filter?.sizeFrom != null && item.size < filter.sizeFrom) return false;
  if (filter?.sizeTo != null && item.size > filter.sizeTo) return false;
  if (filter?.kinds && filter.kinds.length > 0) {
    const kind = kindId(item.name);
    if (kind === null || !filter.kinds.includes(kind)) return false;
  }
  if (filter?.orientation && filter.orientation !== "any") {
    // The stand-in has no stored width, so every photo and video counts as landscape.
    if (filter.orientation !== "landscape") return false;
  }
  const filename = filter?.filename?.trim().toLowerCase();
  if (filename && !item.name.toLowerCase().includes(filename)) return false;
  return true;
}

function sortItems(items: FakeItem[], sort: Sort) {
  const inNameOrder = (a: FakeItem, b: FakeItem) =>
    byName.compare(a.name, b.name) || a.id - b.id;
  items.sort((a, b) =>
    sort.by === "date"
      ? a.dateMs - b.dateMs || inNameOrder(a, b)
      : sort.by === "size"
        ? a.size - b.size || inNameOrder(a, b)
        : inNameOrder(a, b),
  );
  if (sort.descending) items.reverse();
}

/**
 * A stand-in for the core's name search. Substring, case, and word order
 * only: the real ranking, including typos and accents, is tested in Rust.
 * Folders come first. A folder that only holds other folders is named from
 * the path of a folder inside it, as the tree shows it.
 */
function searchNames(
  library: Library,
  items: FakeItem[],
  query: string,
  showHidden: boolean,
) {
  const text = query.trim().toLowerCase();
  const words = text.split(/\s+/).filter((word) => word !== "");
  if (words.length === 0) return [];
  const score = (name: string) => {
    const folded = name.toLowerCase();
    if (folded === text) return 900;
    if (words.length === 1) {
      const word = words[0];
      if (folded.startsWith(word)) return 800;
      if (folded.split(/[^a-z0-9]+/).includes(word)) return 700;
      if (folded.includes(word)) return 500;
      return null;
    }
    return words.every((word) => folded.includes(word)) ? 400 : null;
  };
  type Hit = {
    kind: "folder" | "file";
    id: number;
    name: string;
    place: string;
    folderId: number;
    libraryFolderId: number;
    relPath: string;
    jumpFolderId: number | null;
    score: number;
  };
  const hits: Hit[] = [];
  for (const libraryFolder of library.libraryFolders) {
    const visible = libraryFolder.folders.filter((folder) => showHidden || folder.hidden !== true);
    const covered = (rel: string) =>
      libraryFolder.folders.some(
        (folder) =>
          folder.hidden === true &&
          !showHidden &&
          (folder.relPath === "" ||
            rel === folder.relPath ||
            rel.startsWith(`${folder.relPath}/`)),
      );
    const known = new Set(visible.map((folder) => folder.relPath));
    const rows: { rel: string; id: number | null }[] = visible
      .filter((folder) => !covered(folder.relPath))
      .map((folder) => ({ rel: folder.relPath, id: folder.id }));
    for (const folder of visible) {
      const parts = folder.relPath.split("/").filter((part) => part !== "");
      for (let depth = 1; depth < parts.length; depth++) {
        const rel = parts.slice(0, depth).join("/");
        if (!known.has(rel) && !covered(rel)) {
          known.add(rel);
          rows.push({ rel, id: null });
        }
      }
    }
    if (!known.has("") && visible.length > 0 && !covered("")) {
      rows.push({ rel: "", id: null });
    }
    const jumpFor = (rel: string) => {
      const children = visible
        .filter(
          (folder) =>
            !covered(folder.relPath) &&
            (rel === "" || folder.relPath === rel || folder.relPath.startsWith(`${rel}/`)),
        )
        .sort((a, b) => a.relPath.localeCompare(b.relPath));
      return children[0]?.id ?? null;
    };
    for (const row of rows) {
      const name =
        row.rel === "" ? libraryFolder.name : (row.rel.split("/").pop() ?? libraryFolder.name);
      const ranked = score(name);
      const jumpFolderId = row.id ?? jumpFor(row.rel);
      if (ranked === null || jumpFolderId === null) continue;
      const place =
        row.rel === ""
          ? ""
          : [libraryFolder.name, ...row.rel.split("/").slice(0, -1).filter((part) => part !== "")]
              .join(" / ");
      hits.push({
        kind: "folder",
        id: row.id ?? jumpFolderId,
        name,
        place,
        folderId: jumpFolderId,
        libraryFolderId: libraryFolder.id,
        relPath: row.rel,
        jumpFolderId,
        score: ranked,
      });
    }
  }
  const folders = hits
    .sort((a, b) => b.score - a.score || a.name.localeCompare(b.name) || a.id - b.id)
    .slice(0, 12)
    .map(withoutScore);
  const files = items
    .filter((item) => {
      if (!showHidden && item.hidden === true) return false;
      const ranked = score(item.name);
      return ranked !== null;
    })
    .map((item) => {
      const libraryFolder = library.libraryFolders.find((entry) =>
        entry.folders.some((folder) => folder.id === item.folderId),
      );
      const folder = libraryFolder?.folders.find((entry) => entry.id === item.folderId);
      const rel = folder?.relPath ?? "";
      const place = libraryFolder
        ? [libraryFolder.name, ...rel.split("/").filter((part) => part !== "")].join(" / ")
        : "";
      return {
        kind: "file" as const,
        id: item.id,
        name: item.name,
        place,
        folderId: item.folderId,
        libraryFolderId: libraryFolder?.id ?? 0,
        relPath: rel,
        jumpFolderId: item.folderId,
        score: score(item.name) ?? 0,
      };
    })
    .sort((a, b) => b.score - a.score || a.name.localeCompare(b.name) || a.id - b.id)
    .slice(0, 12)
    .map(withoutScore);
  return [...folders, ...files];
}

function withoutScore<Hit extends { score: number }>(hit: Hit): Omit<Hit, "score"> {
  const { score, ...rest } = hit;
  void score;
  return rest;
}

/** The same bytes `decodeContinuous` reads. */
function encodeContinuous(runs: { folderId: number; ids: number[] }[]): ArrayBuffer {
  const itemCount = runs.reduce((sum, run) => sum + run.ids.length, 0);
  const bytes = new Uint8Array(4 + runs.length * 8 + itemCount * 4);
  const view = new DataView(bytes.buffer);
  view.setUint32(0, runs.length, true);
  runs.forEach((run, index) => {
    view.setUint32(4 + index * 8, run.folderId, true);
    view.setUint32(8 + index * 8, run.ids.length, true);
  });
  let at = 4 + runs.length * 8;
  for (const run of runs) {
    for (const id of run.ids) {
      view.setUint32(at, id, true);
      at += 4;
    }
  }
  return bytes.buffer;
}

export function fakeCore(library: Library): FakeCore {
  const core: FakeCore = {
    library,
    addFolderResult: { outcome: "cancelled" },
    thumbStateOf: (item) => (item.kind === "photo" ? "ready" : "unsupported"),
    lengthOf: () => null,
    openOriginalProblem: null,
    starProblem: null,
    saveCopyOutcome: (item) => ({
      outcome: "saved",
      name: item.name,
      folder: "/home/me/Desktop",
    }),
    showInFolderProblem: null,
    copyProblem: null,
    folderDeleteBlocked: null,
    folderRenameBlocked: null,
    deleteRemoved: null,
    settings: {},
    settingsProblem: null,
    propertiesOf: (item) => ({
      id: item.id,
      name: item.name,
      kind: item.kind,
      folder: item.folder,
      size: item.size,
      details: "read",
      dateMs: item.dateMs,
      dateSource: item.kind === "photo" ? "taken" : "recorded",
      width: item.kind === "photo" ? 4032 : 1920,
      height: item.kind === "photo" ? 3024 : 1080,
      durationMs: item.kind === "photo" ? null : 42_000,
      camera: item.kind === "photo" ? "Canon EOS 5D Mark II" : null,
      lens: item.kind === "photo" ? "EF24-105mm f/4L IS USM" : null,
      exposureSeconds: item.kind === "photo" ? 1 / 250 : null,
      fNumber: item.kind === "photo" ? 2.8 : null,
      iso: item.kind === "photo" ? 100 : null,
      focalLengthMm: item.kind === "photo" ? 50 : null,
      latitude: item.kind === "photo" ? 38.7223 : null,
      longitude: item.kind === "photo" ? -9.1393 : null,
    }),
    lastSeq: 0,
    newsSeq: () => {
      core.lastSeq += 1;
      return core.lastSeq;
    },
    animatedOf: () => false,
    animationOf: () => ({
      columns: 2,
      rows: 2,
      width: 400,
      height: 200,
      margin: 4,
      delaysMs: [100, 100, 100, 100],
    }),
    delayThumbnailAnswer: null,
    livePhotos: [],
    liveFrame: {
      state: "ok",
      durationMs: 3_000,
      jpeg: "ok",
    },
    undoMoveResult: null,
    moveResult: null,
    calls: [],
    childFolders: {},
    excluded: {},
    items: () => currentItems(),
  };

  let itemsFor: Library | null = null;
  let items: FakeItem[] = [];
  function currentItems() {
    if (itemsFor !== core.library) {
      itemsFor = core.library;
      items = itemsOf(core.library);
    }
    return items;
  }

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
          const { view, sort, filter } = args as {
            view: View;
            sort: Sort;
            filter?: {
              media?: string;
              starredOnly?: boolean;
              geotaggedOnly?: boolean;
            };
          };
          const inView = currentItems().filter((item) => {
            if (view.kind !== "all" && item.folderId !== view.folderId) return false;
            return passesFilter(item, filter);
          });
          sortItems(inView, sort);
          return new Uint32Array(inView.map((item) => item.id)).buffer;
        }
        case "search_names": {
          const { query, showHidden } = args as { query?: string; showHidden?: boolean };
          return searchNames(core.library, currentItems(), query ?? "", showHidden === true);
        }
        case "get_filter_facts": {
          const { filter } = args as {
            filter?: { media?: string; starredOnly?: boolean; geotaggedOnly?: boolean };
          };
          const visible = currentItems().filter((item) =>
            passesFilter(item, {
              media: filter?.media,
              starredOnly: filter?.starredOnly,
              geotaggedOnly: filter?.geotaggedOnly,
            }),
          );
          const counts = new Map<string, { label: string; count: number }>();
          for (const item of visible) {
            const id = kindId(item.name);
            if (!id) continue;
            const label =
              id === "jpeg" ? "JPEG" : id === "heic" ? "HEIC" : id === "tiff" ? "TIFF" : id.toUpperCase();
            const entry = counts.get(id) ?? { label, count: 0 };
            entry.count += 1;
            counts.set(id, entry);
          }
          const kinds = [...counts.entries()]
            .map(([id, entry]) => ({ id, label: entry.label, count: entry.count }))
            .sort((a, b) => b.count - a.count || a.label.localeCompare(b.label));
          const sizes = visible.map((item) => item.size);
          return {
            kinds,
            smallest: sizes.length === 0 ? 0 : Math.min(...sizes),
            largest: sizes.length === 0 ? 0 : Math.max(...sizes),
          };
        }
        case "get_continuous_items": {
          const { sort, filter } = args as {
            sort: Sort;
            filter?: {
              media?: string;
              starredOnly?: boolean;
              geotaggedOnly?: boolean;
            };
          };
          const groups = new Map<number, FakeItem[]>();
          for (const item of currentItems()) {
            if (!passesFilter(item, filter)) continue;
            const group = groups.get(item.folderId) ?? [];
            group.push(item);
            groups.set(item.folderId, group);
          }
          const runs = [...groups.entries()]
            .sort((a, b) => a[0] - b[0])
            .map(([folderId, group]) => {
              sortItems(group, sort);
              return { folderId, ids: group.map((item) => item.id) };
            });
          return encodeContinuous(runs);
        }
        case "get_item_details": {
          const { ids } = args as { ids: number[] };
          const all = currentItems();
          return ids.flatMap((id) => {
            const item = all[id - 1];
            return item
              ? [
                  {
                    id: item.id,
                    name: item.name,
                    kind: item.kind,
                    durationMs:
                      item.kind === "video" ? core.lengthOf(item) : null,
                    starred: item.starred === true,
                  },
                ]
              : [];
          });
        }
        case "request_thumbnails": {
          const { visible, nearby } = args as {
            visible: number[];
            nearby: number[];
          };
          const all = currentItems();
          core.lastSeq += 1;
          const seq = core.lastSeq;
          const answer = [...visible, ...nearby].flatMap((id): ThumbInfo[] => {
            const item = all[id - 1];
            if (!item) return [];
            const state = core.thumbStateOf(item);
            const made = state === "ready" || state === "readyCloud";
            const animated = state === "ready" && core.animatedOf(item);
            return [{ id, state, version: made ? 1 : 0, animated, seq }];
          });
          return core.delayThumbnailAnswer
            ? core.delayThumbnailAnswer.then(() => answer)
            : answer;
        }
        case "toast_thumbnail": {
          const { id } = args as { id: number };
          const item = currentItems()[id - 1];
          const state = item ? core.thumbStateOf(item) : "cloud";
          const made = state === "ready" || state === "readyCloud";
          return {
            id,
            state,
            version: made ? 1 : 0,
            animated: false,
            seq: core.newsSeq(),
          };
        }
        case "get_animation": {
          const { id } = args as { id: number };
          const item = currentItems()[id - 1];
          return item ? core.animationOf(item) : null;
        }
        case "get_item_properties": {
          const { id } = args as { id: number };
          const item = currentItems()[id - 1];
          return item ? core.propertiesOf(item) : null;
        }
        case "open_original":
          if (core.openOriginalProblem !== null) throw core.openOriginalProblem;
          return null;
        case "open_web_page":
          return null;
        case "save_copy": {
          const { id } = args as { id: number };
          const outcome = core.saveCopyOutcome(currentItems()[id - 1]);
          if (typeof outcome === "string") throw outcome;
          return outcome;
        }
        case "save_selected": {
          const { ids } = args as { ids: number[] };
          return {
            outcome: "done",
            folder: "C:\\Saved",
            saved: ids.length,
            skipped: 0,
            stopped: false,
          };
        }
        case "cancel_save":
          return null;
        case "find_duplicates":
          return {
            sets: [
              {
                keepId: 2,
                files: [
                  {
                    id: 1,
                    name: "a.jpg",
                    folder: "Lisbon",
                    dateMs: Date.UTC(2019, 2, 12, 14),
                    starred: false,
                  },
                  {
                    id: 2,
                    name: "b.jpg",
                    folder: "Skiing",
                    dateMs: Date.UTC(2018, 2, 12, 14),
                    starred: true,
                  },
                ],
              },
            ],
            lookedAt: 2,
            skipped: 0,
            cancelled: false,
            sentence: "Found 1 set of identical files.",
          };
        case "cancel_find_duplicates":
          return null;
        case "remove_duplicate_copies": {
          const { ticked } = args as { ticked: number[] };
          return {
            deleted: ticked.length,
            skipped: 0,
            sentence:
              ticked.length === 1
                ? "Moved 1 file to the Recycle Bin or Trash."
                : `Moved ${ticked.length} files to the Recycle Bin or Trash.`,
            removed: ticked,
          };
        }
        case "get_settings":
          if (core.settingsProblem !== null) throw core.settingsProblem;
          return { ...core.settings };
        case "get_background_limits": {
          const processors =
            "workProcessors" in core.settings
              ? (JSON.parse(core.settings.workProcessors) as number)
              : 2;
          const memoryMb =
            "workMemoryMb" in core.settings
              ? (JSON.parse(core.settings.workMemoryMb) as number)
              : 512;
          const unlimited =
            "workUnlimited" in core.settings
              ? (JSON.parse(core.settings.workUnlimited) as boolean)
              : false;
          return {
            processors,
            memoryMb,
            maxProcessors: 8,
            minMemoryMb: 256,
            maxMemoryMb: 2048,
            unlimited,
          };
        }
        case "remember_setting": {
          const { name, value } = args as { name: string; value: string };
          core.settings[name] = value;
          return null;
        }
        case "set_starred": {
          if (core.starProblem !== null) throw core.starProblem;
          const { ids, starred } = args as { ids: number[]; starred: boolean };
          for (const id of ids) {
            const item = currentItems()[id - 1];
            if (item) item.starred = starred;
          }
          return null;
        }
        case "list_child_folders": {
          const { libraryFolderId, relPath } = args as {
            libraryFolderId: number;
            relPath: string;
          };
          const rows = core.childFolders[`${libraryFolderId}:${relPath}`] ?? [];
          const excluded = core.excluded[libraryFolderId] ?? [];
          return rows.map((row) => {
            const included = !excluded.some(
              (path) => row.relPath === path || row.relPath.startsWith(`${path}/`),
            );
            const partial =
              included &&
              excluded.some((path) => path.startsWith(`${row.relPath}/`));
            return { ...row, included, partial };
          });
        }
        case "set_folder_included": {
          const { libraryFolderId, relPath, included } = args as {
            libraryFolderId: number;
            relPath: string;
            included: boolean;
          };
          const current = core.excluded[libraryFolderId] ?? [];
          const next = current.filter(
            (path) => path !== relPath && !path.startsWith(`${relPath}/`),
          );
          if (!included) next.push(relPath);
          core.excluded[libraryFolderId] = next;
          return null;
        }
        case "set_library_folder_watch":
        case "rescan_library_folder":
        case "set_hidden":
        case "set_folder_hidden":
          return null;
        case "preview_move":
          return {
            sentence: "Move 1 file from Skiing into a new folder named Skiing 2, next to Skiing.",
            count: 1,
            renamed: 0,
            blocked: null,
          };
        case "commit_move":
          return (
            core.moveResult ?? {
              moved: 1,
              skipped: 0,
              sentence: "Moved 1 file to Skiing 2.",
            }
          );
        case "undo_move":
          return core.undoMoveResult;
        case "preview_rename":
          return {
            sentence: "Rename IMG_0009.jpg to trip.jpg.",
            count: 1,
            renamed: 0,
            blocked: null,
          };
        case "commit_rename":
          return { moved: 1, skipped: 0, sentence: "Renamed IMG_0009.jpg to trip.jpg." };
        case "preview_batch_rename":
          return {
            rows: [
              { id: 9, oldName: "IMG_0009.jpg", newName: "Lisbon_2019-03-12_001.jpg", problem: null },
              { id: 10, oldName: "IMG_0010.mp4", newName: "Lisbon_2019-03-12_002.mp4", problem: null },
            ],
            sentence: "Rename 2 files.",
            blocked: null,
          };
        case "commit_batch_rename":
          return { moved: 2, skipped: 0, sentence: "Renamed 2 files." };
        case "preview_rotate":
          return {
            sentence: "Turn 1 photo a quarter turn to the right.",
            blocked: null,
            count: 1,
          };
        case "commit_rotate":
          return { moved: 1, skipped: 0, sentence: "Turned 1 photo." };
        case "export_photos":
          return {
            outcome: "done",
            folder: "/home/me/Desktop",
            saved: 1,
            skipped: 0,
            stopped: false,
            sentence: "Exported 1 photo.",
          };
        case "live_photos_for_export":
          return core.livePhotos;
        case "live_photo_frame":
          return core.liveFrame;
        case "open_with":
          return null;
        case "item_path":
          return "C:\\Pictures\\Skiing\\IMG_0009.jpg";
        case "copy_item": {
          if (core.copyProblem !== null) throw core.copyProblem;
          const ids = (args as { ids?: number[] }).ids ?? [];
          return ids.length > 1 ? `Copied ${ids.length} files.` : "Copied the file.";
        }
        case "preview_delete":
          return {
            sentence:
              "1 file goes to the Recycle Bin or Trash when you confirm. Undo will not bring it back.",
            count: 1,
            blocked: null,
          };
        case "commit_delete": {
          const { ids } = args as { ids: number[] };
          const removed = core.deleteRemoved ?? ids;
          const deleted = removed.length;
          const skipped = Math.max(0, ids.length - deleted);
          let sentence =
            deleted === 0
              ? "Nothing was deleted."
              : deleted === 1
                ? "Deleted 1 file. It is in the Recycle Bin or Trash."
                : `Deleted ${deleted} files. They are in the Recycle Bin or Trash.`;
          if (skipped > 0) sentence += ` ${skipped} left as they were.`;
          return { deleted, skipped, sentence, removed };
        }
        case "preview_delete_folder":
          if (core.folderDeleteBlocked !== null) {
            return {
              sentence: core.folderDeleteBlocked,
              name: "Family",
              path: "/Users/me/Pictures/Family",
              count: 0,
              blocked: core.folderDeleteBlocked,
            };
          }
          return {
            sentence:
              '"Family" goes to the Recycle Bin or Trash when you confirm. This is not Hide, and it is not Remove from library. Undo will not bring it back.',
            name: "Family",
            path: "/Users/me/Pictures/Family",
            count: 11,
            blocked: null,
          };
        case "commit_delete_folder":
          return {
            deleted: 1,
            skipped: 0,
            sentence:
              'Deleted the folder "Family". It is in the Recycle Bin or Trash. Restore it from there to get it back. Undo will not bring it back.',
            removed: [],
          };
        case "preview_rename_folder": {
          const asked = args as { name?: string; folderId?: number; relPath?: string };
          const typed = (asked.name ?? "").trim();
          const current =
            asked.folderId === 14
              ? "Family"
              : asked.relPath
                ? (asked.relPath.split("/").pop() ?? "Pictures")
                : "Pictures";
          const path = `/Users/me/Pictures/${current}`;
          if (core.folderRenameBlocked !== null) {
            return {
              sentence: core.folderRenameBlocked,
              name: current,
              path,
              blocked: core.folderRenameBlocked,
            };
          }
          if (typed === "") {
            return {
              sentence: "The name is empty.",
              name: current,
              path,
              blocked: "The name is empty.",
            };
          }
          if (typed.includes("/") || typed.includes("\\")) {
            return {
              sentence: "That name cannot be used.",
              name: current,
              path,
              blocked: "That name cannot be used.",
            };
          }
          if (typed === current) {
            return {
              sentence: "That is already its name.",
              name: current,
              path,
              blocked: "That is already its name.",
            };
          }
          return {
            sentence: `Rename "${current}" to "${typed}".`,
            name: typed,
            path: path.replace(/[^/]+$/, typed),
            blocked: null,
          };
        }
        case "commit_rename_folder": {
          const asked = args as {
            name?: string;
            folderId?: number;
            libraryFolderId?: number;
            relPath?: string;
          };
          if (core.folderRenameBlocked !== null) {
            return {
              sentence: core.folderRenameBlocked,
              renamed: false,
              libraryFolderId: null,
              oldRel: "",
              newRel: "",
            };
          }
          const typed = (asked.name ?? "").trim();
          const oldRel =
            asked.folderId === 14 ? "Family" : (asked.relPath ?? "");
          const leaf = oldRel === "" ? "Pictures" : (oldRel.split("/").pop() ?? typed);
          const parent = oldRel.includes("/") ? oldRel.slice(0, oldRel.lastIndexOf("/")) : "";
          const newRel = oldRel === "" ? "" : parent === "" ? typed : `${parent}/${typed}`;
          return {
            sentence: `Renamed "${leaf}" to "${typed}".`,
            renamed: true,
            libraryFolderId: asked.libraryFolderId ?? 1,
            oldRel,
            newRel,
          };
        }
        case "show_in_folder":
          if (core.showInFolderProblem !== null) throw core.showInFolderProblem;
          return null;
        case "show_folder":
          if (core.showInFolderProblem !== null) throw core.showInFolderProblem;
          return null;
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
