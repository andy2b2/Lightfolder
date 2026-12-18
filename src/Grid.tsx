import {
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type DragEvent,
  type KeyboardEvent,
  type MouseEvent,
} from "react";
import { flushSync } from "react-dom";
import { usePlaying } from "./animations";
import { FolderMark } from "./ChromeIcons";
import Film from "./Film";
import {
  openOriginal,
  setHidden,
  thumbnailUrl,
  type ThumbState,
} from "./core";
import { beginItemDrag, endDrag, ITEM_DRAG } from "./dragging";
import { fittedInSquare } from "./fitted";
import { formatCount, formatDuration } from "./format";
import {
  contentTop,
  folderAt,
  folderOffset,
  layoutSections,
  scrollTopFor,
  SECTION_HEADER_HEIGHT,
  sectionAtIndex,
  sectionCellPosition,
  sectionItemsOnScreen,
  sectionMoveFrom,
  sectionTopToReveal,
  type FolderSpan,
  type Move,
} from "./gridLayout";
import {
  NO_SELECTION,
  selectAll,
  selectOnly,
  selectTo,
  toggle,
  type Selection,
} from "./selection";
import StarBadge from "./StarBadge";
import { useElementSize } from "./useElementSize";
import { starItems, useItemDetails } from "./useItemDetails";
import { noteGridRender } from "./gridRenders";
import { useThumbnails } from "./useThumbnails";
import { noteGridScroll } from "./useView";
import { itemMenuItems } from "./itemMenu";
import TileMenu from "./TileMenu";

/** The width of the frame around a tile's picture, as in App.css. */
const TILE_BORDER = 3;

/** Rows built above and below the window, ready before they scroll in. */
const EXTRA_ROWS = 3;

/** No folder is marked as changed until the window says otherwise. */
const NO_CHANGED_FOLDERS = new Set<number>();

/**
 * Tiles are placed relative to a row that only changes every this many
 * rows, so that scrolling moves no tile that is already built.
 */
const ROWS_PER_BLOCK = 500;

const MOVES: Record<string, Move> = {
  ArrowLeft: "left",
  ArrowRight: "right",
  ArrowUp: "up",
  ArrowDown: "down",
  PageUp: "pageUp",
  PageDown: "pageDown",
  Home: "first",
  End: "last",
};

/** One order from the Sort box, in the words the box uses. */
export interface GridSort {
  key: string;
  label: string;
}

/** Asked for when a folder in the list is clicked, or All photos. */
export interface GridJump {
  /** Grows by one each time a jump is asked for. 0 means none yet. */
  token: number;
  /** The folder to put at the top, or null to go back to the top of the library. */
  folderId: number | null;
  /** When set, scroll this photo or video into view instead of only its folder. */
  itemId?: number | null;
}

interface GridProps {
  /** Different for every sort order and filter. A new one starts again. */
  viewKey: string;
  /** The item numbers to show, folder by folder. */
  ids: Uint32Array;
  /** Where each folder's items sit in `ids`, in the order they are shown. */
  runs: readonly FolderSpan[];
  /** The heading for each run, in the same order. */
  names: readonly string[];
  /**
   * The folder whose thumbnails to make ahead of the rest, or null while
   * the whole library is the place being looked at.
   */
  folderId: number | null;
  /** Scroll this folder's heading to the top. Does not hide the other folders. */
  jump: GridJump;
  /** The folder the top of the window is in, after the person scrolls. */
  onFolderAtTop: (folderId: number | null) => void;
  /** The width and height of a tile's picture, in pixels. */
  tileSize: number;
  /** The Sort box's choices, in the order the box shows them. */
  sorts: readonly GridSort[];
  /** Which of `sorts` is in use. */
  sortKey: string;
  /** The same change the Sort box makes. */
  onSort: (key: string) => void;
  selection: Selection;
  onSelectionChange: (selection: Selection) => void;
  /**
   * Called with a sentence to show: something asked for was done, or went
   * wrong.
   */
  onNotice: (message: string) => void;
  /** While the full-window view is up, the grid stops asking for thumbnails. */
  hold: boolean;
  /** Enter or Space on the selected tile. */
  onOpen: (id: number) => void;
  /** Move these items into a new folder next to `folderId`. */
  onNewFolder: (ids: number[], folderId: number) => void;
  /** Move this item and everything after it in its folder, in the current order. */
  onSplitHere: (ids: number[], folderId: number) => void;
  /** Put the latest move back. */
  onUndo: () => void;
  /** Ask before renaming this one file. `name` is its name now. */
  onRename: (id: number, name: string) => void;
  onDelete: (ids: number[]) => void;
  /** Ask before renaming these files from one pattern. */
  onBatchRename: (ids: number[]) => void;
  /** Ask before turning these photos. */
  onRotate: (ids: number[], turn: "right" | "left") => void;
  /** Ask before writing smaller JPEG copies. */
  onExport: (ids: number[]) => void;
  /** Folders with photos added or changed since they were last opened. */
  changedFolders?: ReadonlySet<number>;
}

/** The right-click menu that is open. */
type OpenMenu =
  | {
      kind: "item";
      x: number;
      y: number;
      id: number;
      /** Several items are selected, this one among them. */
      several: boolean;
    }
  | {
      /** A right-click on empty space: the Sort box's orders. */
      kind: "sort";
      x: number;
      y: number;
    };

const ONE_AT_A_TIME = "Open, rename, and show in folder work on one item at a time.";

/** F2. A Mac sometimes reports the physical key (`code`) rather than the name. */
function isF2(event: { key: string; code: string; keyCode: number }): boolean {
  return event.key === "F2" || event.code === "F2" || event.keyCode === 113;
}

/** A small label carried with the pointer, so a group reads as one move. */
function showDragCount(data: DataTransfer, count: number) {
  if (typeof data.setDragImage !== "function") return;
  try {
    const label = count === 1 ? "1 file" : `${count.toLocaleString("en-US")} files`;
    const canvas = document.createElement("canvas");
    const ctx = canvas.getContext("2d");
    if (ctx === null) return;
    ctx.font = "600 13px sans-serif";
    const width = Math.ceil(ctx.measureText(label).width) + 20;
    canvas.width = width;
    canvas.height = 28;
    // Setting the size clears the canvas, and the font with it.
    ctx.font = "600 13px sans-serif";
    ctx.fillStyle = "#2b6cb0";
    ctx.fillRect(0, 0, width, 28);
    ctx.fillStyle = "#ffffff";
    ctx.fillText(label, 10, 18);
    data.setDragImage(canvas, 10, 14);
  } catch {
    // The drag still carries the files. The label is only a hint.
  }
}

/**
 * The thumbnail grid. Only the tiles in and near the window are ever built,
 * a couple of hundred at most, so a view of 50,000 items costs the same as
 * a view of 200.
 */
export default function Grid({
  viewKey,
  ids,
  runs,
  names,
  folderId,
  jump,
  onFolderAtTop,
  tileSize,
  sorts,
  sortKey,
  onSort,
  selection,
  onSelectionChange,
  onNotice,
  hold,
  onOpen,
  onNewFolder,
  onSplitHere,
  onUndo,
  onRename,
  onDelete,
  onBatchRename,
  onRotate,
  onExport,
  changedFolders = NO_CHANGED_FOLDERS,
}: GridProps) {
  useEffect(() => {
    noteGridRender();
  });
  const scroller = useRef<HTMLDivElement>(null);
  // A press on a photo that is already one of several selected. The group
  // stays until the press ends, so a drag can move all of them. A click
  // that never becomes a drag selects just that photo.
  const keepGroup = useRef<number | null>(null);
  const [menu, setMenu] = useState<OpenMenu | null>(null);
  const size = useElementSize(scroller);
  const [scrollTop, setScrollTop] = useState(0);

  const layout = useMemo(
    () => layoutSections(size.width, runs, tileSize),
    [size.width, runs, tileSize],
  );
  const top = contentTop(layout, scrollTop, size.height);
  const range = sectionItemsOnScreen(layout, top, size.height, EXTRA_ROWS);
  const detailsOf = useItemDetails(ids, range);
  // Thumbnails are made for the tiles in the window first, then for about a
  // screenful above and below, ready before they scroll in.
  const visible = sectionItemsOnScreen(layout, top, size.height, 0);
  const rowsOnScreen = Math.ceil(size.height / layout.cellHeight);
  const nearby = sectionItemsOnScreen(
    layout,
    top,
    size.height,
    Math.max(EXTRA_ROWS, rowsOnScreen),
  );
  const thumbOf = useThumbnails(ids, visible, nearby, folderId, hold);

  // Set when scrollTo moves the bar, so that move is not also reported as
  // the person scrolling to a different folder.
  const ignoreScroll = useRef(false);
  function scrollTo(newTop: number) {
    const target = scrollTopFor(layout, newTop, size.height);
    const element = scroller.current;
    if (!element || scrollTop === target) return;
    // The scroll event is what records the position. A real browser sends
    // it when the bar moves. The test browser does not, so it is sent here
    // when the browser did not.
    ignoreScroll.current = true;
    let sent = false;
    const mark = () => {
      sent = true;
    };
    element.addEventListener("scroll", mark);
    element.scrollTop = target;
    element.removeEventListener("scroll", mark);
    if (!sent) element.dispatchEvent(new Event("scroll"));
  }

  // The item at the top of the window, so it can be kept there when the
  // tile size, the window width, or the folder order changes.
  const topItem = useRef(0);
  const topId = useRef<number | null>(null);
  // Starts at 0, not at the current token: the grid may mount after a folder
  // was already chosen, and that jump still has to happen.
  const appliedJump = useRef(0);
  // The first measurement is the window appearing, not the person changing
  // the tile size. Scrolling then would hide the first folder's heading.
  const measured = useRef(false);
  const laidOut = useRef({ viewKey, layout, ids });
  useLayoutEffect(() => {
    const previous = laidOut.current;
    laidOut.current = { viewKey, layout, ids };
    if (jump.token !== appliedJump.current) {
      appliedJump.current = jump.token;
      const itemIndex = jump.itemId == null ? -1 : ids.indexOf(jump.itemId);
      if (itemIndex >= 0) {
        scrollTo(sectionTopToReveal(layout, itemIndex, 0, size.height));
      } else if (jump.folderId === null) scrollTo(0);
      else {
        const place = folderOffset(layout, jump.folderId);
        if (place !== null) scrollTo(place);
      }
      if (size.width > 0 && size.height > 0) measured.current = true;
      return;
    }
    if (previous.viewKey !== viewKey) {
      // A different sort or filter: stay on the keyboard's item. Otherwise
      // stay on the folder being looked at, so a sort does not jump back
      // to the start of the library.
      const cursor = selection.cursor === null ? -1 : ids.indexOf(selection.cursor);
      if (cursor >= 0) {
        scrollTo(sectionTopToReveal(layout, cursor, 0, size.height));
      } else if (folderId !== null) {
        const place = folderOffset(layout, folderId);
        if (place !== null) scrollTo(place);
      } else {
        scrollTo(0);
      }
      if (size.width > 0 && size.height > 0) measured.current = true;
      return;
    }
    if (
      previous.layout.columns !== layout.columns ||
      previous.layout.cellHeight !== layout.cellHeight
    ) {
      if (!measured.current) {
        measured.current = size.width > 0 && size.height > 0;
      } else {
        const place = sectionCellPosition(layout, topItem.current);
        scrollTo(place.y);
      }
      return;
    }
    // Dates arriving, or the folders being listed in a new order: keep the
    // photo that was at the top where it already sits. Putting it at the
    // top of the window would hide the folder heading and shift every
    // photo, so the next click would land on a different one.
    if (previous.ids !== ids && topId.current !== null) {
      const before = previous.ids.indexOf(topId.current);
      const after = ids.indexOf(topId.current);
      if (before >= 0 && after >= 0) {
        const oldY = sectionCellPosition(previous.layout, before).y;
        const newY = sectionCellPosition(layout, after).y;
        if (newY !== oldY) scrollTo(top + (newY - oldY));
      }
    }
    // Runs when the list or the layout changes, not on every selection.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [viewKey, layout, ids, jump]);
  useLayoutEffect(() => {
    if (visible.end > visible.first) {
      topItem.current = visible.first;
      topId.current = ids[visible.first] ?? null;
    }
  });

  function onMouseDown(event: MouseEvent<HTMLDivElement>) {
    if (event.button !== 0) return;
    const element = event.currentTarget;
    // A press on the scroll bar is not a click on the grid.
    if (event.clientX >= element.getBoundingClientRect().left + element.clientWidth) {
      return;
    }
    const tile = (event.target as Element).closest<HTMLElement>("[data-index]");
    const adding = event.ctrlKey || event.metaKey;
    if (!tile) {
      if (!adding && !event.shiftKey) onSelectionChange(NO_SELECTION);
      return;
    }
    const index = Number(tile.dataset.index);
    if (event.shiftKey) {
      keepGroup.current = null;
      onSelectionChange(selectTo(selection, ids, index, adding));
    } else if (adding) {
      keepGroup.current = null;
      onSelectionChange(toggle(selection, ids, index));
    } else if (selection.ids.has(ids[index]) && selection.ids.size > 1) {
      keepGroup.current = index;
      const onUp = () => {
        window.removeEventListener("mouseup", onUp);
        if (keepGroup.current !== index) return;
        keepGroup.current = null;
        onSelectionChange(selectOnly(ids, index));
      };
      window.addEventListener("mouseup", onUp);
    } else {
      keepGroup.current = null;
      onSelectionChange(selectOnly(ids, index));
    }
  }

  // Double-clicking a photo opens it fitted to the window. A video still
  // opens in the computer's player. A file whose kind is not known yet is
  // shown in the window, which does not download it.
  function onDoubleClick(event: MouseEvent<HTMLDivElement>) {
    if (event.button !== 0) return;
    const tile = (event.target as Element).closest<HTMLElement>("[data-index]");
    if (!tile) return;
    const id = ids[Number(tile.dataset.index)];
    if (detailsOf(id)?.kind === "video") {
      openOriginal(id).catch((error) =>
        onNotice(`The video could not be opened. ${String(error)}`),
      );
      return;
    }
    onOpen(id);
  }

  // A right-click on the drawn thumbnail opens Lightfolder's own menu for
  // that item. Like a file manager, it first selects the tile, unless the
  // tile is already part of what is selected. The white left inside the
  // square, the gap between tiles, and a folder heading are empty space:
  // they open the sort orders instead, and do not select or clear anything.
  function onContextMenu(event: MouseEvent<HTMLDivElement>) {
    const element = event.currentTarget;
    let tile = tileOfDrawnPicture(event.target);
    let { clientX: x, clientY: y } = event;
    if (!tile && event.button !== 2 && selection.cursor !== null) {
      // Asked for with the keyboard's menu key: the menu is for the item
      // the keyboard is on, and opens on its tile. A right-click is never
      // turned into that menu.
      tile = document.getElementById(`tile-${selection.cursor}`);
      if (tile) {
        const area = tile.getBoundingClientRect();
        x = area.left + area.width / 2;
        y = area.top + area.height / 2;
      }
    }
    if (!tile) {
      // The scroll bar is not the grid. Leaving its menu alone matches a
      // press there, which also does not act on the photos.
      const onScrollbar =
        event.clientX >= element.getBoundingClientRect().left + element.clientWidth;
      if (event.button === 2 && !onScrollbar) {
        event.preventDefault();
        setMenu({ kind: "sort", x, y });
      }
      return;
    }
    event.preventDefault();
    const index = Number(tile.dataset.index);
    const id = ids[index];
    const selected = selection.ids.has(id);
    if (!selected) onSelectionChange(selectOnly(ids, index));
    setMenu({ kind: "item", x, y, id, several: selected && selection.ids.size > 1 });
  }

  const closeMenu = useCallback(() => {
    setMenu(null);
    // Back to the grid, so that the arrow keys go on working.
    scroller.current?.focus();
  }, []);

  function menuItems(id: number, several: boolean) {
    const details = detailsOf(id);
    const chosen = several
      ? Array.from(ids).filter((item) => selection.ids.has(item))
      : [id];
    const start = ids.indexOf(id);
    const section = start < 0 ? null : sectionAtIndex(layout, start);
    // Split stays inside this folder. The photos after this one in later
    // folders are a different folder, and stay where they are.
    const fromHere =
      section === null || start < 0
        ? [id]
        : Array.from(ids.subarray(start, section.start + section.count));
    return itemMenuItems({
      id,
      several,
      video: details?.kind === "video",
      name: details?.name,
      chosen,
      fromHere,
      folderId: section?.folderId ?? 0,
      canSplit: section !== null && fromHere.length > 0,
      allStarred: chosen.every((item) => detailsOf(item)?.starred === true),
      actions: {
        onNotice,
        onRename,
        onBatchRename,
        onNewFolder,
        onSplitHere,
        onUndo,
        onDelete,
        onRotate,
        onExport,
      },
    });
  }

  function onDragStart(event: DragEvent<HTMLDivElement>) {
    const tile = (event.target as Element).closest<HTMLElement>("[data-index]");
    if (!tile) return;
    // A drag is not a click, so the group stays selected.
    keepGroup.current = null;
    const index = Number(tile.dataset.index);
    const id = ids[index];
    const chosen = selection.ids.has(id)
      ? Array.from(ids).filter((item) => selection.ids.has(item))
      : [id];
    const folders: number[] = [];
    for (const item of chosen) {
      const at = ids.indexOf(item);
      const section = at < 0 ? null : sectionAtIndex(layout, at);
      if (section !== null && !folders.includes(section.folderId)) {
        folders.push(section.folderId);
      }
    }
    const payload = chosen.join(",");
    event.dataTransfer.setData(ITEM_DRAG, payload);
    event.dataTransfer.setData("text/plain", `items:${payload}`);
    event.dataTransfer.effectAllowed = "move";
    beginItemDrag({ ids: chosen, folderIds: folders });
    // The installed app cancels every other drag. This one is ours.
    event.stopPropagation();
    showDragCount(event.dataTransfer, chosen.length);
  }

  function onDragEnd() {
    endDrag();
  }

  function onKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "z" && !event.shiftKey) {
      event.preventDefault();
      onUndo();
      return;
    }
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "a") {
      event.preventDefault();
      onSelectionChange(selectAll(selection, ids));
      return;
    }
    if (event.key === "Delete" && menu === null && selection.ids.size > 0) {
      event.preventDefault();
      onDelete([...selection.ids]);
      return;
    }
    if (isF2(event) && menu === null && selection.ids.size === 1 && selection.cursor !== null) {
      event.preventDefault();
      onRename(selection.cursor, detailsOf(selection.cursor)?.name ?? "");
      return;
    }
    if (event.key === "Escape") {
      onSelectionChange(NO_SELECTION);
      return;
    }
    if (
      (event.key === "s" || event.key === "h") &&
      !event.ctrlKey &&
      !event.metaKey &&
      !event.altKey &&
      selection.ids.size > 0
    ) {
      event.preventDefault();
      const ids = [...selection.ids];
      const on =
        event.key === "s"
          ? ids.some((id) => detailsOf(id)?.starred !== true)
          : ids.some((id) => !detailsOf(id)?.hidden);
      const command = event.key === "s" ? starItems(ids, on) : setHidden(ids, on);
      command.catch((error: unknown) => onNotice(String(error)));
      return;
    }
    if (
      (event.key === "Enter" || event.key === " ") &&
      !event.ctrlKey &&
      !event.metaKey &&
      !event.altKey &&
      !event.shiftKey &&
      menu === null &&
      selection.cursor !== null
    ) {
      event.preventDefault();
      onOpen(selection.cursor);
      return;
    }
    const move = MOVES[event.key];
    if (!move || event.ctrlKey || event.metaKey || event.altKey) return;
    event.preventDefault();
    const from = selection.cursor === null ? -1 : ids.indexOf(selection.cursor);
    const to = sectionMoveFrom(layout, from, move, size.height);
    if (to < 0) return;
    onSelectionChange(
      event.shiftKey ? selectTo(selection, ids, to) : selectOnly(ids, to),
    );
    const newTop = sectionTopToReveal(layout, to, top, size.height);
    if (newTop !== top) scrollTo(newTop);
  }

  // See ROWS_PER_BLOCK. In a grid too tall for the browser, `top` runs ahead
  // of `scrollTop`, and the difference is taken off here. The block is
  // measured in pixels, because a folder heading means rows are not one
  // unbroken grid.
  const blockPixels = ROWS_PER_BLOCK * layout.cellHeight;
  const anchor = range.end > range.first ? sectionCellPosition(layout, range.first).y : top;
  const blockOrigin = blockPixels > 0 ? Math.floor(anchor / blockPixels) * blockPixels : 0;
  const blockY = blockOrigin - (top - scrollTop);

  const headers = [];
  const paddedTop = top - EXTRA_ROWS * layout.cellHeight;
  const paddedBottom = top + size.height + EXTRA_ROWS * layout.cellHeight;
  for (let index = 0; index < layout.sections.length; index++) {
    const section = layout.sections[index];
    const headingBottom = section.top + SECTION_HEADER_HEIGHT;
    if (headingBottom <= paddedTop || section.top >= paddedBottom) continue;
    headers.push(
      <h2
        key={section.folderId}
        className="section-header"
        aria-label={names[index] ?? "Folder"}
        style={{
          width: size.width,
          transform: `translateY(${section.top - blockOrigin}px)`,
        }}
      >
        <FolderMark changed={changedFolders.has(section.folderId)} />
        <span className="section-name">{names[index] ?? "Folder"}</span>
        <span className="section-count">{formatCount(section.count)}</span>
      </h2>,
    );
  }

  const tiles = [];
  for (let index = range.first; index < range.end; index++) {
    const id = ids[index];
    const details = detailsOf(id);
    const thumb = thumbOf(id);
    const { x, y } = sectionCellPosition(layout, index);
    tiles.push(
      <Tile
        // The picture stays with the photo. Keying the slot instead left the
        // old picture in place when the sort changed: the mark moved, and the
        // photos did not.
        key={`tile-${id}`}
        index={index}
        id={id}
        x={x}
        y={y - blockOrigin}
        count={ids.length}
        name={details?.name}
        video={details?.kind === "video"}
        lengthMs={details?.durationMs ?? null}
        starred={details?.starred === true}
        hidden={details?.hidden === true}
        thumbState={thumb?.state}
        thumbVersion={thumb?.version ?? 0}
        // A moving picture plays only while its tile is in the window,
        // not in the rows kept ready above and below.
        mayPlay={
          thumb?.animated === true &&
          index >= visible.first &&
          index < visible.end
        }
        pictureSide={tileSize - TILE_BORDER * 2}
        selected={selection.ids.has(id)}
        cursor={selection.cursor === id}
      />,
    );
  }

  const cursorOnScreen =
    selection.cursor !== null &&
    tiles.some((tile) => tile.props.id === selection.cursor);

  return (
    <>
      <div
        ref={scroller}
        className="grid"
        role="listbox"
        aria-label="Photos and videos"
        aria-multiselectable="true"
        aria-activedescendant={
          cursorOnScreen ? `tile-${selection.cursor}` : undefined
        }
        tabIndex={0}
        inert={hold}
        onScroll={(event) => {
          noteGridScroll();
          // Straight away, not when React next gets round to it: the new
          // tiles must be in place before this frame is drawn.
          const next = event.currentTarget.scrollTop;
          const fromUs = ignoreScroll.current;
          ignoreScroll.current = false;
          flushSync(() => setScrollTop(next));
          if (!fromUs) {
            onFolderAtTop(folderAt(layout, contentTop(layout, next, size.height)));
          }
        }}
        onMouseDown={onMouseDown}
        onDoubleClick={onDoubleClick}
        onContextMenu={onContextMenu}
        onDragStart={onDragStart}
        onDragEnd={onDragEnd}
        onKeyDown={onKeyDown}
        style={
          {
            "--tile-size": `${tileSize}px`,
            "--cell-width": `${layout.cellWidth}px`,
            "--cell-height": `${layout.cellHeight}px`,
          } as CSSProperties
        }
      >
        <div className="grid-space" style={{ height: layout.scrollHeight }}>
          <div
            className="grid-window"
            style={{ transform: `translateY(${blockY}px)` }}
          >
            {headers}
            {tiles}
          </div>
        </div>
      </div>
      {/* Beside the grid, not inside it: a press in the menu is not a press on the grid. */}
      {menu?.kind === "item" && (
        <TileMenu
          x={menu.x}
          y={menu.y}
          items={menuItems(menu.id, menu.several)}
          unavailable={null}
          note={menu.several ? ONE_AT_A_TIME : null}
          onClose={closeMenu}
        />
      )}
      {menu?.kind === "sort" && (
        <TileMenu
          x={menu.x}
          y={menu.y}
          label="Sort"
          items={sorts.map(({ key, label }) => ({
            label,
            checked: key === sortKey,
            onChoose: () => onSort(key),
          }))}
          unavailable={null}
          onClose={closeMenu}
        />
      )}
    </>
  );
}

/**
 * The tile whose picture is under the pointer, or null.
 *
 * A tile's cell is a square. A wide or tall photo only fills part of it,
 * and the rest is the page showing through. That white, the gap that the
 * cell includes around the square, and anything that is not a tile at all
 * are empty space. The photo's own rectangle counts, and so does the chrome
 * that sits on it: the star, a video's length, and the small cloud. Until
 * the picture has been drawn at its own shape, the grey square is the tile.
 */
function tileOfDrawnPicture(target: EventTarget | null): HTMLElement | null {
  if (!(target instanceof Element)) return null;
  const tile = target.closest<HTMLElement>("[data-index]");
  if (tile === null) return null;
  if (
    target.closest(
      ".tile-image, .tile-film, .tile-animation, .tile-on-photo, .tile-star, .tile-video, .tile-online, .tile-mark",
    ) !== null
  ) {
    return tile;
  }
  const picture = tile.querySelector(".tile-picture");
  if (
    picture !== null &&
    tile.querySelector(".tile-image.fitted") === null &&
    picture.contains(target)
  ) {
    return tile;
  }
  return null;
}

const CLOUD_NOTE =
  "This file is online only (OneDrive or iCloud). Lightfolder does not download it. Its thumbnail appears once the file is on this computer. Choosing Open, or double-clicking a video, starts the program your computer uses, and that program downloads the file.";
const WENT_ONLINE_NOTE =
  "This file is online only now (OneDrive or iCloud). Its thumbnail was made while the file was on this computer. Lightfolder does not download it. Choosing Open, or double-clicking a video, starts the program your computer uses, and that program downloads the file.";
const UNREADABLE_NOTE =
  "Lightfolder could not read this file as a picture. Another program may: choose Open to open it in the one your computer uses for this kind of file.";
const TOO_LARGE_NOTE =
  "This picture is too large for the memory limit, so it has no thumbnail. The file itself is fine.";
const UNREADABLE_VIDEO_NOTE =
  "Lightfolder could not get a picture from this video. It may still play: double-click it to open it in your video player.";

/**
 * Lets go of a thumbnail's picture as soon as its tile leaves the grid.
 * Without this the web engine keeps the picture, opened out in memory,
 * until it next tidies up, and scrolling far makes that hundreds of
 * megabytes.
 */
function releaseWhenGone(image: HTMLImageElement | null) {
  if (image === null) return;
  return () => image.removeAttribute("src");
}

interface TileProps {
  index: number;
  id: number;
  x: number;
  y: number;
  count: number;
  /** Missing while the details are on their way. */
  name: string | undefined;
  video: boolean;
  /** A video's length, or `null` if it is not known. */
  lengthMs: number | null;
  starred: boolean;
  hidden: boolean;
  /** Missing until the core has said what the tile should show. */
  thumbState: ThumbState | undefined;
  thumbVersion: number;
  /** The file is a moving picture, and the tile is on screen. */
  mayPlay: boolean;
  /** The width and height of the square the thumbnail is fitted in. */
  pictureSide: number;
  selected: boolean;
  cursor: boolean;
}

/**
 * One tile: the item's thumbnail, with no file name under it. The name is
 * still the tile's label, for someone who cannot see the picture, and it
 * is shown in the properties panel. Until the thumbnail arrives, and for
 * files that have none, it is a neutral square
 * of the same size, so nothing ever moves. Once the picture has loaded it
 * is drawn at its own shape, with the shadow and the selection on that
 * shape, so a wide or tall photo does not sit in a white square. A starred
 * photo carries a small gold star in a corner. A video carries a badge in
 * the corner: a play triangle and, once it is known, how long the video lasts.
 * A file that went online only after its thumbnail was made keeps the
 * thumbnail and carries a small cloud in another corner. A file that
 * cannot be read as a picture, or is too large to open on this computer,
 * shows a crossed-out frame, and says which when pointed at. A moving
 * picture (an animated GIF, WebP or PNG) plays over its thumbnail while
 * the tile is on screen; see `animations.ts`.
 */
const Tile = memo(function Tile({
  index,
  id,
  x,
  y,
  count,
  name,
  video,
  lengthMs,
  starred,
  hidden,
  thumbState,
  thumbVersion,
  mayPlay,
  pictureSide,
  selected,
  cursor,
}: TileProps) {
  const wentOnline = thumbState === "readyCloud";
  const src =
    thumbState === "ready" || wentOnline
      ? thumbnailUrl(id, thumbVersion)
      : null;
  // Which address has finished loading, and which failed to.
  const [shown, setShown] = useState<string | null>(null);
  const [broken, setBroken] = useState<string | null>(null);
  // The picture's own width and height, so the frame can follow the photo
  // instead of the square. Kept with the address it was measured from.
  const [measured, setMeasured] = useState<{
    src: string;
    width: number;
    height: number;
  } | null>(null);
  const imageRef = useRef<HTMLImageElement | null>(null);
  const holdImage = useCallback((image: HTMLImageElement | null) => {
    imageRef.current = image;
    return releaseWhenGone(image);
  }, []);
  // A picture already in memory has finished loading before the tile
  // could be told, so measure it here as well as on load.
  useLayoutEffect(() => {
    const image = imageRef.current;
    if (!src || image === null || !image.complete) return;
    const width = image.naturalWidth;
    const height = image.naturalHeight;
    if (width > 0 && height > 0) {
      setMeasured({ src, width, height });
      setShown(src);
    }
  }, [src]);
  // A moving picture plays over its thumbnail; see `Film`.
  const playing = usePlaying(mayPlay && thumbState === "ready", id);
  const cloud = thumbState === "cloud";
  const tooLarge = thumbState === "tooLarge";
  const unreadable =
    thumbState === "failed" || tooLarge || (src !== null && broken === src);
  const natural = measured !== null && measured.src === src ? measured : null;
  // The photo's own rectangle inside the square. Unknown until the picture
  // has been measured, and unused when there is no picture to frame.
  const fit =
    src !== null && shown === src && !unreadable && natural
      ? fittedInSquare(natural.width, natural.height, pictureSide)
      : null;
  const frameStyle: CSSProperties | undefined = fit
    ? { left: fit.left, top: fit.top, width: fit.width, height: fit.height }
    : undefined;

  let className = "tile";
  if (selected) className += " selected";
  if (cursor) className += " cursor";
  if (hidden) className += " hidden";
  let pictureClass = "tile-picture";
  if (src !== null && shown === src) pictureClass += " has-image";
  const length = video && lengthMs !== null ? formatDuration(lengthMs) : null;

  let label = name ?? "Loading";
  if (video) label += length === null ? ", video" : `, video, ${length}`;
  if (cloud || wentOnline) label += ", online only";
  if (tooLarge) label += ", too large for the memory limit";
  else if (unreadable) label += ", could not be read";
  if (starred) label += ", starred";
  const unreadableNote = tooLarge
    ? TOO_LARGE_NOTE
    : video
      ? UNREADABLE_VIDEO_NOTE
      : UNREADABLE_NOTE;
  // The star, the small cloud, and the video's length sit on the photo
  // once its shape is known, and on the square until then.
  const photoMarks = (
    <>
      {starred && <StarBadge className="tile-star" />}
      {wentOnline && !unreadable && (
        <span className="tile-online" aria-hidden="true">
          <svg viewBox="0 0 24 24">
            <path d="M7 18.5h10a4 4 0 0 0 .6-7.96 5.5 5.5 0 0 0-10.6-1.3A4.75 4.75 0 0 0 7 18.5Z" />
          </svg>
        </span>
      )}
      {video && (
        <span className="tile-video" aria-hidden="true">
          {length}
        </span>
      )}
    </>
  );

  return (
    <div
      id={`tile-${id}`}
      className={className}
      role="option"
      aria-selected={selected}
      aria-label={label}
      aria-posinset={index + 1}
      aria-setsize={count}
      data-index={index}
      data-drag="items"
      data-thumb={unreadable && !tooLarge ? "failed" : thumbState}
      draggable
      style={{ transform: `translate(${x}px, ${y}px)` }}
    >
      <div
        className={pictureClass}
        title={
          cloud
            ? CLOUD_NOTE
            : unreadable
              ? unreadableNote
              : wentOnline
                ? WENT_ONLINE_NOTE
                : undefined
        }
      >
        {src !== null && !unreadable && (
          <img
            ref={holdImage}
            className={fit ? "tile-image fitted" : "tile-image"}
            style={frameStyle}
            src={src}
            alt=""
            draggable={false}
            decoding="async"
            onLoad={(event) => {
              const image = event.currentTarget;
              const width = image.naturalWidth;
              const height = image.naturalHeight;
              if (width > 0 && height > 0) {
                setMeasured({ src, width, height });
              }
              setShown(src);
            }}
            onError={() => {
              setMeasured(null);
              setBroken(src);
            }}
          />
        )}
        {playing && src !== null && !unreadable && (
          <Film
            key={`${id}:${thumbVersion}`}
            id={id}
            version={thumbVersion}
            side={pictureSide}
          />
        )}
        {frameStyle ? (
          <div className="tile-on-photo" style={frameStyle}>
            {photoMarks}
          </div>
        ) : (
          photoMarks
        )}
        {cloud && (
          <svg className="tile-mark" viewBox="0 0 24 24" aria-hidden="true">
            <path d="M7 18.5h10a4 4 0 0 0 .6-7.96 5.5 5.5 0 0 0-10.6-1.3A4.75 4.75 0 0 0 7 18.5Z" />
          </svg>
        )}
        {unreadable && (
          <svg className="tile-mark" viewBox="0 0 24 24" aria-hidden="true">
            {video ? (
              // A strip of film.
              <path d="M4 5.5h16v13H4zM8 5.5v13M16 5.5v13M4 9.8h4M4 14.2h4M16 9.8h4M16 14.2h4" />
            ) : (
              <path d="M4 5.5h16v13H4zM4.5 18 19.5 6" />
            )}
          </svg>
        )}
      </div>
    </div>
  );
});
