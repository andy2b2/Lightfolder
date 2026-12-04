import {
  memo,
  useCallback,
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
import Film from "./Film";
import {
  copyFullPath,
  openOriginal,
  openWith,
  openWithProgram,
  programsFor,
  saveCopy,
  saveSelected,
  setHidden,
  setStarred,
  showInFolder,
  thumbnailUrl,
  type OpenWithProgram,
  type ThumbState,
} from "./core";
import { ITEM_DRAG } from "./dragging";
import { fileManagerName, formatDuration } from "./format";
import {
  cellPosition,
  contentTop,
  itemsOnScreen,
  layoutGrid,
  moveFrom,
  scrollTopFor,
  TILE_GAP,
  topToReveal,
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
import { useElementSize } from "./useElementSize";
import { useItemDetails } from "./useItemDetails";
import { useThumbnails } from "./useThumbnails";
import TileMenu, { type TileMenuItem } from "./TileMenu";

/** The width of the frame around a tile's picture, as in App.css. */
const TILE_BORDER = 3;

/** Rows built above and below the window, ready before they scroll in. */
const EXTRA_ROWS = 3;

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

interface GridProps {
  /** Different for every view and sort order; see `viewKey`. */
  viewKey: string;
  /** The item numbers to show, in order. */
  ids: Uint32Array;
  /** The folder the view shows, or `null` for a view across folders. */
  folderId: number | null;
  /** The width and height of a tile's picture, in pixels. */
  tileSize: number;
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
  /** Move these items into a new folder next to the open one. */
  onNewFolder: (ids: number[]) => void;
  /** Move this item and everything after it, in the current order. */
  onSplitHere: (ids: number[]) => void;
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
}

/** The right-click menu that is open: where, and for which item. */
interface OpenMenu {
  x: number;
  y: number;
  id: number;
  /** Several items are selected, this one among them. */
  several: boolean;
}

const ONE_AT_A_TIME = "Open, rename, and show in folder work on one item at a time.";

/**
 * The thumbnail grid. Only the tiles in and near the window are ever built,
 * a couple of hundred at most, so a view of 50,000 items costs the same as
 * a view of 200.
 */
export default function Grid({
  viewKey,
  ids,
  folderId,
  tileSize,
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
}: GridProps) {
  const scroller = useRef<HTMLDivElement>(null);
  const [menu, setMenu] = useState<OpenMenu | null>(null);
  const [programs, setPrograms] = useState<{
    id: number;
    list: OpenWithProgram[];
  } | null>(null);

  // Asked only when Open with is opened. Listing the programs looks them
  // up by the file's ending, and doing that as the menu appears would
  // start a helper program that takes the window's focus on Windows, so
  // the keys that follow would miss the menu.
  function loadPrograms(id: number) {
    if (programs?.id === id) return;
    programsFor(id)
      .then((list) => setPrograms({ id, list }))
      .catch(() => setPrograms({ id, list: [] }));
  }
  const size = useElementSize(scroller);
  const [scrollTop, setScrollTop] = useState(0);

  const layout = useMemo(
    () => layoutGrid(size.width, ids.length, tileSize),
    [size.width, ids.length, tileSize],
  );
  const top = contentTop(layout, scrollTop, size.height);
  const range = itemsOnScreen(layout, top, size.height, EXTRA_ROWS);
  const detailsOf = useItemDetails(ids, range);
  // Thumbnails are made for the tiles in the window first, then for about a
  // screenful above and below, ready before they scroll in.
  const visible = itemsOnScreen(layout, top, size.height, 0);
  const rowsOnScreen = Math.ceil(size.height / layout.cellHeight);
  const nearby = itemsOnScreen(
    layout,
    top,
    size.height,
    Math.max(EXTRA_ROWS, rowsOnScreen),
  );
  const thumbOf = useThumbnails(ids, visible, nearby, folderId, hold);

  function scrollTo(newTop: number) {
    const target = scrollTopFor(layout, newTop, size.height);
    if (scroller.current) scroller.current.scrollTop = target;
    setScrollTop(target);
  }

  // The item at the top left of the window, so it can be kept there when
  // the tile size or the window width changes.
  const topItem = useRef(0);
  const laidOut = useRef({ viewKey, layout });
  useLayoutEffect(() => {
    const previous = laidOut.current;
    laidOut.current = { viewKey, layout };
    if (previous.viewKey !== viewKey) {
      // A different view or sort: go to the keyboard's item, or the top.
      const cursor = selection.cursor === null ? -1 : ids.indexOf(selection.cursor);
      scrollTo(cursor < 0 ? 0 : topToReveal(layout, cursor, 0, size.height));
    } else if (
      previous.layout.columns !== layout.columns ||
      previous.layout.cellHeight !== layout.cellHeight
    ) {
      scrollTo(cellPosition(layout, topItem.current).y - TILE_GAP);
    }
    // Runs when the view or the layout changes, not on every selection.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [viewKey, layout]);
  useLayoutEffect(() => {
    const firstRow = Math.max(0, Math.floor((top - TILE_GAP) / layout.cellHeight));
    topItem.current = Math.min(firstRow * layout.columns, Math.max(0, ids.length - 1));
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
      onSelectionChange(selectTo(selection, ids, index, adding));
    } else if (adding) {
      onSelectionChange(toggle(selection, ids, index));
    } else {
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

  // A right-click on a tile opens Lightfolder's own menu for that item.
  // Like a file manager, it first selects the tile, unless the tile is
  // already part of what is selected.
  function onContextMenu(event: MouseEvent<HTMLDivElement>) {
    let tile = (event.target as Element).closest<HTMLElement>("[data-index]");
    let { clientX: x, clientY: y } = event;
    if (!tile && event.button !== 2 && selection.cursor !== null) {
      // Asked for with the keyboard's menu key: the menu is for the item
      // the keyboard is on, and opens on its tile.
      tile = document.getElementById(`tile-${selection.cursor}`);
      if (tile) {
        const area = tile.getBoundingClientRect();
        x = area.left + area.width / 2;
        y = area.top + area.height / 2;
      }
    }
    if (!tile) return;
    event.preventDefault();
    const index = Number(tile.dataset.index);
    const id = ids[index];
    const selected = selection.ids.has(id);
    if (!selected) onSelectionChange(selectOnly(ids, index));
    setMenu({ x, y, id, several: selected && selection.ids.size > 1 });
  }

  const closeMenu = useCallback(() => {
    setMenu(null);
    // Back to the grid, so that the arrow keys go on working.
    scroller.current?.focus();
  }, []);

  function menuItems(id: number, several: boolean): TileMenuItem[] {
    const video = detailsOf(id)?.kind === "video";
    const chosen = several
      ? Array.from(ids).filter((item) => selection.ids.has(item))
      : [id];
    const start = ids.indexOf(id);
    const fromHere = start < 0 ? [id] : Array.from(ids.subarray(start));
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
          if (!several) loadPrograms(id);
        },
        children: [
          ...(several || programs?.id !== id ? [] : programs.list).map((program) => ({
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
        onChoose: () => onRename(id, detailsOf(id)?.name ?? ""),
      },
      {
        label: "Batch rename…",
        disabled: !several,
        onChoose: () => onBatchRename(chosen),
      },
      {
        label: "Move to new folder…",
        onChoose: () => onNewFolder(chosen),
      },
      {
        label: "Split folder here",
        disabled: folderId === null || fromHere.length === 0,
        onChoose: () => onSplitHere(fromHere),
      },
      {
        label: several ? "Save the selected as…" : video ? "Save video as…" : "Save image as…",
        onChoose: () => {
          const finished = several ? saveSelected(chosen) : saveCopy(id);
          finished
            .then((result) => {
              if (result.outcome === "cancelled") return;
              if (result.outcome === "saved") {
                const original = detailsOf(id)?.name;
                const what =
                  original === undefined || original === result.name
                    ? result.name
                    : `${original} as ${result.name}`;
                onNotice(`Saved a copy of ${what} in ${result.folder}`);
                return;
              }
              const skipped =
                result.skipped > 0
                  ? ` ${result.skipped} were left as they were (already there, or online only).`
                  : "";
              const lead = result.stopped ? "Stopped. " : "";
              onNotice(
                `${lead}Saved ${result.saved} in ${result.folder}.${skipped}`,
              );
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
        label: "Delete",
        onChoose: () => onDelete(chosen),
      },
      {
        label: "Rotate right",
        onChoose: () => onRotate(chosen, "right"),
      },
      {
        label: "Rotate left",
        onChoose: () => onRotate(chosen, "left"),
      },
      {
        label: "Export…",
        onChoose: () => onExport(chosen),
      },
      {
        label: "Undo",
        onChoose: () => onUndo(),
      },
    ];
  }

  function onDragStart(event: DragEvent<HTMLDivElement>) {
    const tile = (event.target as Element).closest<HTMLElement>("[data-index]");
    if (!tile) return;
    const index = Number(tile.dataset.index);
    const id = ids[index];
    const chosen = selection.ids.has(id)
      ? Array.from(ids).filter((item) => selection.ids.has(item))
      : [id];
    const payload = chosen.join(",");
    event.dataTransfer.setData(ITEM_DRAG, payload);
    event.dataTransfer.setData("text/plain", `items:${payload}`);
    event.dataTransfer.effectAllowed = "move";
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
    if (event.key === "F2" && menu === null && selection.ids.size === 1 && selection.cursor !== null) {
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
      const mark = event.key === "s" ? "starred" : "hidden";
      const on = ids.some((id) => !detailsOf(id)?.[mark]);
      const command = event.key === "s" ? setStarred(ids, on) : setHidden(ids, on);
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
    const to = moveFrom(layout, from, move, size.height);
    if (to < 0) return;
    onSelectionChange(
      event.shiftKey ? selectTo(selection, ids, to) : selectOnly(ids, to),
    );
    const newTop = topToReveal(layout, to, top, size.height);
    if (newTop !== top) scrollTo(newTop);
  }

  // See ROWS_PER_BLOCK. In a grid too tall for the browser, `top` runs ahead
  // of `scrollTop`, and the difference is taken off here.
  const firstRow = Math.floor(range.first / layout.columns);
  const blockRow = firstRow - (firstRow % ROWS_PER_BLOCK);
  const blockY = blockRow * layout.cellHeight - (top - scrollTop);

  const tiles = [];
  for (let index = range.first; index < range.end; index++) {
    const id = ids[index];
    const details = detailsOf(id);
    const thumb = thumbOf(id);
    const { x, y } = cellPosition(layout, index);
    tiles.push(
      <Tile
        key={index}
        index={index}
        id={id}
        x={x}
        y={y - blockRow * layout.cellHeight}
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
          // Straight away, not when React next gets round to it: the new
          // tiles must be in place before this frame is drawn.
          const { scrollTop } = event.currentTarget;
          flushSync(() => setScrollTop(scrollTop));
        }}
        onMouseDown={onMouseDown}
        onDoubleClick={onDoubleClick}
        onContextMenu={onContextMenu}
        onDragStart={onDragStart}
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
            {tiles}
          </div>
        </div>
      </div>
      {/* Beside the grid, not inside it: a press in the menu is not a press on the grid. */}
      {menu && (
        <TileMenu
          x={menu.x}
          y={menu.y}
          items={menuItems(menu.id, menu.several)}
          unavailable={null}
          note={menu.several ? ONE_AT_A_TIME : null}
          onClose={closeMenu}
        />
      )}
    </>
  );
}

const CLOUD_NOTE =
  "This file is online only (OneDrive or iCloud). Lightfolder does not download it. Its thumbnail appears once the file is on this computer. Choosing Open, or double-clicking a video, starts the program your computer uses, and that program downloads the file.";
const WENT_ONLINE_NOTE =
  "This file is online only now (OneDrive or iCloud). Its thumbnail was made while the file was on this computer. Lightfolder does not download it. Choosing Open, or double-clicking a video, starts the program your computer uses, and that program downloads the file.";
const UNREADABLE_NOTE =
  "Lightfolder could not read this file as a picture. Another program may: choose Open to open it in the one your computer uses for this kind of file.";
const TOO_LARGE_NOTE =
  "This picture is too large to open with the memory this computer has, so it has no thumbnail. The file itself is fine.";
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
 * of the same size, so nothing ever moves. A video carries a badge in the
 * corner: a play triangle and, once it is known, how long the video lasts.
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
  // A moving picture plays over its thumbnail; see `Film`.
  const playing = usePlaying(mayPlay && thumbState === "ready", id);
  const cloud = thumbState === "cloud";
  const tooLarge = thumbState === "tooLarge";
  const unreadable =
    thumbState === "failed" || tooLarge || (src !== null && broken === src);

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
  if (tooLarge) label += ", too large to open on this computer";
  else if (unreadable) label += ", could not be read";
  if (starred) label += ", starred";
  const unreadableNote = tooLarge
    ? TOO_LARGE_NOTE
    : video
      ? UNREADABLE_VIDEO_NOTE
      : UNREADABLE_NOTE;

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
            ref={releaseWhenGone}
            className="tile-image"
            src={src}
            alt=""
            decoding="async"
            onLoad={() => setShown(src)}
            onError={() => setBroken(src)}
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
        {starred && (
          <span className="tile-star" aria-hidden="true">
            ★
          </span>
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
      </div>
    </div>
  );
});
