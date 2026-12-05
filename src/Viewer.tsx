import { useCallback, useEffect, useRef, useState } from "react";
import type { KeyboardEvent as ReactKey, MouseEvent, UIEvent } from "react";
import { runAt } from "./continuous";
import {
  cancelSave,
  openOriginal,
  programsFor,
  setHidden,
  thumbnailUrl,
  viewSide,
  viewUrl,
  type OpenWithProgram,
  type SaveProgress,
  type ThumbState,
} from "./core";
import type { FolderSpan } from "./gridLayout";
import { itemMenuItems, type ItemMenuActions } from "./itemMenu";
import StarBadge from "./StarBadge";
import TileMenu from "./TileMenu";
import { useElementSize } from "./useElementSize";
import { starItems, useItemDetails } from "./useItemDetails";
import { useThumbnails } from "./useThumbnails";

const STRIP_CELL = 84;

/**
 * One photo fitted to the window, with the current view's thumbnails along
 * the bottom (v1 plan, section 10). Opens with Enter, Space, or a
 * double-click on a photo. A video's double-click still opens the player.
 * A right-click on the photo opens the same menu as a right-click on its tile.
 */
export default function Viewer({
  ids,
  index,
  folderId,
  runs,
  onIndex,
  onClose,
  onNotice,
  notice,
  saving,
  onDismissNotice,
  actions,
}: {
  ids: Uint32Array;
  index: number;
  folderId: number | null;
  /** Each folder's place in `ids`, so Split stays inside the photo's folder. */
  runs: readonly FolderSpan[];
  onIndex: (index: number) => void;
  onClose: () => void;
  onNotice: (message: string) => void;
  /** A sentence from the last action, shown here because this view covers the grid. */
  notice: string | null;
  saving: SaveProgress | null;
  onDismissNotice: () => void;
  actions: ItemMenuActions;
}) {
  const dialog = useRef<HTMLDivElement>(null);
  const strip = useRef<HTMLDivElement>(null);
  const stripSize = useElementSize(strip);
  const [stripScroll, setStripScroll] = useState(0);
  const [side, setSide] = useState(viewSide);
  const [failedId, setFailedId] = useState<number | null>(null);
  const [photoReady, setPhotoReady] = useState<number | null>(null);
  /** The right-click menu, open on the photo it was asked for. */
  const [menu, setMenu] = useState<{ x: number; y: number; id: number } | null>(null);
  const [programs, setPrograms] = useState<{ id: number; list: OpenWithProgram[] } | null>(null);

  const first = Math.max(0, Math.floor(stripScroll / STRIP_CELL) - 3);
  const visibleCount = Math.ceil(stripSize.width / STRIP_CELL) + 6;
  const end = Math.min(ids.length, first + visibleCount);
  const around = {
    first: Math.max(0, Math.min(first, index - 1)),
    end: Math.min(ids.length, Math.max(end, index + 2)),
  };
  const detailsOf = useItemDetails(ids, around);
  const thumbOf = useThumbnails(ids, { first, end }, around, folderId);

  useEffect(() => {
    dialog.current?.focus();
  }, []);
  useEffect(() => {
    const onResize = () => setSide(viewSide());
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);
  useEffect(() => {
    const element = strip.current;
    if (!element) return;
    const left = index * STRIP_CELL;
    if (left < element.scrollLeft || left + STRIP_CELL > element.scrollLeft + element.clientWidth) {
      element.scrollLeft = Math.max(0, left - element.clientWidth / 2 + STRIP_CELL / 2);
    }
  }, [index]);

  // Asked only when Open with is opened. Listing the programs as the menu
  // appears would start a helper that takes the window's focus on Windows.
  function loadPrograms(itemId: number) {
    if (programs?.id === itemId) return;
    programsFor(itemId)
      .then((list) => setPrograms({ id: itemId, list }))
      .catch(() => setPrograms({ id: itemId, list: [] }));
  }

  const closeMenu = useCallback(() => {
    setMenu(null);
    // Back to the view, so the arrow keys go on moving between photos.
    dialog.current?.focus();
  }, []);

  const id = ids[index];
  // The menu belongs to the photo it was opened on. Moving to another
  // photo closes it, in this render, before it can act on the new one.
  if (menu !== null && menu.id !== id) setMenu(null);
  const details = detailsOf(id);
  const thumb = thumbOf(id);
  const video = details?.kind === "video";
  const blocked = blockedState(thumb?.state);
  const showMade = details?.kind === "photo" && !blocked;

  function step(by: number) {
    const next = index + by;
    if (next >= 0 && next < ids.length) onIndex(next);
  }

  // Only a photo whose thumbnail is already on disk. A cloud file, a file
  // that is too large, and a file not looked at yet are never requested.
  function mayPreload(at: number): boolean {
    if (at < 0 || at >= ids.length) return false;
    const item = ids[at];
    return detailsOf(item)?.kind === "photo" && thumbOf(item)?.state === "ready";
  }

  function onKeyDown(event: ReactKey) {
    // While the menu is open its own keys apply. Escape closes the menu
    // and leaves the photo up; the next Escape leaves the view.
    if (menu !== null) {
      if (event.key === "Escape") {
        event.preventDefault();
        closeMenu();
      }
      return;
    }
    if (event.key === "Escape") {
      event.preventDefault();
      onClose();
    } else if (event.key === "ArrowLeft") {
      event.preventDefault();
      step(-1);
    } else if (event.key === "ArrowRight") {
      event.preventDefault();
      step(1);
    } else if (event.key === "Home") {
      event.preventDefault();
      onIndex(0);
    } else if (event.key === "End") {
      event.preventDefault();
      onIndex(ids.length - 1);
    } else if (event.key === "s" || event.key === "h") {
      if (event.ctrlKey || event.metaKey || event.altKey) return;
      event.preventDefault();
      const command =
        event.key === "s"
          ? starItems([id], details?.starred !== true)
          : setHidden([id], !details?.hidden);
      command.catch((error: unknown) => onNotice(String(error)));
    }
  }

  // A right-click on the photo opens the same menu as its tile. The bar,
  // the previous and next buttons, and the filmstrip are not the photo.
  // The keyboard's menu key opens it for the photo on screen.
  function onContextMenu(event: MouseEvent<HTMLDivElement>) {
    const target = event.target as Element | null;
    if (target?.closest?.(".menu")) {
      event.preventDefault();
      return;
    }
    const onPicture = target?.closest?.(".viewer-picture") != null;
    const menuKey = event.button !== 2;
    if (!onPicture && !menuKey) return;
    event.preventDefault();
    let x = event.clientX;
    let y = event.clientY;
    if (!onPicture) {
      const area = dialog.current?.querySelector(".viewer-picture")?.getBoundingClientRect();
      if (area && area.width > 0) {
        x = area.left + area.width / 2;
        y = area.top + area.height / 2;
      }
    }
    setMenu({ x, y, id });
  }

  const menuItems =
    menu === null
      ? null
      : itemMenuItems({
          id: menu.id,
          several: false,
          video: detailsOf(menu.id)?.kind === "video",
          name: detailsOf(menu.id)?.name,
          chosen: [menu.id],
          ...sliceFrom(ids, runs, menu.id),
          programs: programs?.id === menu.id ? programs.list : [],
          onExpandOpenWith: () => loadPrograms(menu.id),
          allStarred: detailsOf(menu.id)?.starred === true,
          actions,
        });

  const name = details?.name ?? "";
  const cells = [];
  for (let at = first; at < end; at++) {
    const item = ids[at];
    const itemThumb = thumbOf(item);
    const itemDetails = detailsOf(item);
    const itemName = itemDetails?.name;
    cells.push(
      <button
        key={item}
        type="button"
        className={at === index ? "strip-cell current" : "strip-cell"}
        style={{ left: at * STRIP_CELL }}
        aria-current={at === index ? "true" : undefined}
        aria-label={
          itemName === undefined
            ? "Photo"
            : itemDetails?.starred
              ? `${itemName}, starred`
              : itemName
        }
        onClick={() => onIndex(at)}
      >
        {itemThumb && (itemThumb.state === "ready" || itemThumb.state === "readyCloud") && (
          <img alt="" src={thumbnailUrl(item, itemThumb.version)} draggable={false} />
        )}
        {itemDetails?.starred === true && <StarBadge className="strip-star" />}
      </button>,
    );
  }

  return (
    <div
      ref={dialog}
      className="viewer"
      role="dialog"
      aria-label={name ? (details?.starred ? `${name}, starred` : name) : "Photo"}
      tabIndex={-1}
      onKeyDown={onKeyDown}
      onContextMenu={onContextMenu}
    >
      <div className="viewer-bar">
        <button type="button" onClick={onClose}>
          Back
        </button>
        <span className="viewer-name">{name}</span>
        <span className="viewer-count">
          {index + 1} of {ids.length}
        </span>
        <button
          type="button"
          aria-pressed={details?.starred === true}
          onClick={() =>
            starItems([id], details?.starred !== true).catch((error: unknown) =>
              onNotice(String(error)),
            )
          }
        >
          {details?.starred ? "Starred" : "Star"}
        </button>
        <button
          type="button"
          aria-pressed={details?.hidden === true}
          onClick={() =>
            setHidden([id], details?.hidden !== true).catch((error: unknown) =>
              onNotice(String(error)),
            )
          }
        >
          {details?.hidden ? "Hidden" : "Hide"}
        </button>
      </div>
      {(saving || notice) && (
        <div className="viewer-notices">
          {saving && (
            <p className="notice" role="status">
              <progress value={saving.done} max={Math.max(saving.total, 1)} />
              <span>
                Saving {saving.index} of {saving.count}: {saving.name}
              </span>
              <button type="button" onClick={() => void cancelSave()}>
                Cancel
              </button>
            </p>
          )}
          {notice && (
            <p className="notice" role="status">
              <span>{notice}</span>
              <button
                type="button"
                className="notice-close"
                aria-label="Close this message"
                title="Close this message"
                onClick={onDismissNotice}
              >
                ×
              </button>
            </p>
          )}
        </div>
      )}
      <div className="viewer-stage">
        <button type="button" className="viewer-step" aria-label="Previous" onClick={() => step(-1)} disabled={index === 0}>
          ‹
        </button>
        <div className="viewer-picture">
          {details?.starred === true && <StarBadge className="viewer-star" />}
          {video ? (
            <>
              {blocked && <p className="viewer-note">{noteFor(thumb?.state)}</p>}
              <VideoFrame
                id={id}
                thumb={thumb}
                onOpen={() =>
                  openOriginal(id).catch((error) =>
                    onNotice(`The video could not be opened. ${String(error)}`),
                  )
                }
              />
            </>
          ) : blocked ? (
            <>
              {readyThumb(thumb) && (
                <img
                  className="viewer-placeholder"
                  alt=""
                  src={thumbnailUrl(id, thumb.version)}
                  draggable={false}
                />
              )}
              <p className="viewer-note">{noteFor(thumb?.state)}</p>
            </>
          ) : (
            <>
              {readyThumb(thumb) && photoReady !== id && (
                <img
                  className="viewer-placeholder"
                  alt=""
                  src={thumbnailUrl(id, thumb.version)}
                  draggable={false}
                />
              )}
              {showMade && failedId !== id && (
                <img
                  className="viewer-photo"
                  alt=""
                  src={viewUrl(id, side)}
                  draggable={false}
                  onLoad={() => setPhotoReady(id)}
                  onError={() => setFailedId(id)}
                />
              )}
              {failedId === id && (
                <p className="viewer-note">
                  This picture could not be shown here. Double-click it in the grid to open the
                  original file.
                </p>
              )}
              {mayPreload(index - 1) && (
                <img className="viewer-preload" alt="" src={viewUrl(ids[index - 1], side)} />
              )}
              {mayPreload(index + 1) && (
                <img className="viewer-preload" alt="" src={viewUrl(ids[index + 1], side)} />
              )}
            </>
          )}
        </div>
        <button
          type="button"
          className="viewer-step"
          aria-label="Next"
          onClick={() => step(1)}
          disabled={index + 1 >= ids.length}
        >
          ›
        </button>
      </div>
      <div
        ref={strip}
        className="filmstrip"
        onScroll={(event: UIEvent<HTMLDivElement>) => setStripScroll(event.currentTarget.scrollLeft)}
      >
        <div className="filmstrip-space" style={{ width: ids.length * STRIP_CELL }} />
        {cells}
      </div>
      {menu && menuItems && (
        <TileMenu
          x={menu.x}
          y={menu.y}
          items={menuItems}
          unavailable={null}
          onClose={closeMenu}
        />
      )}
    </div>
  );
}

/**
 * This photo and the ones after it in its folder. Later folders stay put,
 * the same rule as a right-click on a tile.
 */
function sliceFrom(
  ids: Uint32Array,
  runs: readonly FolderSpan[],
  id: number,
): { fromHere: number[]; folderId: number; canSplit: boolean } {
  const start = ids.indexOf(id);
  const run = start < 0 ? null : runAt(runs, start);
  if (run === null || start < 0) {
    return { fromHere: [id], folderId: 0, canSplit: false };
  }
  return {
    fromHere: Array.from(ids.subarray(start, run.start + run.count)),
    folderId: run.folderId,
    canSplit: true,
  };
}

function VideoFrame({
  id,
  thumb,
  onOpen,
}: {
  id: number;
  thumb: { state: ThumbState; version: number } | undefined;
  onOpen: () => void;
}) {
  return (
    <div className="viewer-video">
      {readyThumb(thumb) && <img alt="" src={thumbnailUrl(id, thumb.version)} draggable={false} />}
      <button type="button" onClick={onOpen}>
        Open in default player
      </button>
    </div>
  );
}

function readyThumb(
  thumb: { state: ThumbState; version: number } | undefined,
): thumb is { state: ThumbState; version: number } {
  return thumb?.state === "ready" || thumb?.state === "readyCloud";
}

function blockedState(state: ThumbState | undefined): boolean {
  return state === "cloud" || state === "readyCloud" || state === "tooLarge";
}

function noteFor(state: ThumbState | undefined): string {
  if (state === "tooLarge") {
    return "This picture is too large to open with the memory this computer has. The file itself is fine.";
  }
  return "This file is online only (OneDrive or iCloud). Lightfolder does not download it. Double-click it in the grid to open it, which will have it downloaded.";
}
