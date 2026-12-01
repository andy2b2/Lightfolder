import { useEffect, useState, useSyncExternalStore } from "react";
import {
  onThumbnailProgress,
  onThumbnailsChanged,
  requestThumbnails,
  type ThumbInfo,
  type ThumbnailProgress,
} from "./core";
import type { ItemRange } from "./gridLayout";
import { TimeLeft } from "./timeLeft";

/** Thumbnail states are remembered for about this many items. */
const REMEMBERED = 5_000;
/**
 * While a tile on screen is cloud-only, the core is asked again this often,
 * so its thumbnail appears soon after the file reaches this computer.
 * Asking only reads the file's attributes; it never downloads anything.
 */
const CLOUD_RECHECK_MS = 5_000;

interface Wanted {
  view: Uint32Array;
  /** The tiles in the window. */
  visible: ItemRange;
  /** Those, and the tiles just above and below. */
  nearby: ItemRange;
  folderId: number | null;
}

/**
 * Tells the core which tiles are on screen and which are just off it, so it
 * makes their thumbnails first, and keeps track of what each tile should
 * show. Returns a function that gives an item's thumbnail state, or
 * `undefined` before the core has answered.
 */
export function useThumbnails(
  view: Uint32Array,
  visible: ItemRange,
  nearby: ItemRange,
  folderId: number | null,
  paused = false,
): (id: number) => ThumbInfo | undefined {
  const [fetcher] = useState(() => new ThumbnailFetcher());
  // Re-draws the grid each time thumbnails arrive.
  useSyncExternalStore(fetcher.onArrival, fetcher.arrivals);
  useEffect(() => fetcher.listen(), [fetcher]);

  const { first, end } = visible;
  const { first: nearbyFirst, end: nearbyEnd } = nearby;
  useEffect(() => {
    if (paused) {
      fetcher.pause();
      return;
    }
    fetcher.want({
      view,
      visible: { first, end },
      nearby: { first: nearbyFirst, end: nearbyEnd },
      folderId,
    });
  }, [fetcher, view, first, end, nearbyFirst, nearbyEnd, folderId, paused]);

  return fetcher.thumbOf;
}

/**
 * Asks the core one request at a time. While scrolling fast, the tiles that
 * flew past are never asked about: when an answer comes back, the next
 * request names whatever is on screen by then.
 */
class ThumbnailFetcher {
  private known = new Map<number, ThumbInfo>();
  private wanted: Wanted | null = null;
  /** What the request in flight, or the last one answered, asked for. */
  private asked: Wanted | null = null;
  private asking = false;
  private recheck: ReturnType<typeof setTimeout> | null = null;
  private arrived = 0;
  private listeners = new Set<() => void>();

  thumbOf = (id: number): ThumbInfo | undefined => this.known.get(id);

  onArrival = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  arrivals = (): number => this.arrived;

  /** Starts listening for finished thumbnails. Returns how to stop. */
  listen(): () => void {
    const stop = onThumbnailsChanged((tiles) => {
      for (const tile of tiles) this.learn(tile);
      this.announce();
      this.recheckCloudTilesLater();
    });
    // Coming back to the window is when a file may have gone online only,
    // or come back, in the meantime: "free up space" is chosen in Explorer
    // or Finder. Asking again has the core look at the marks of the files
    // on screen.
    const cameBack = () => this.ask(true);
    window.addEventListener("focus", cameBack);
    return () => {
      stop();
      window.removeEventListener("focus", cameBack);
      if (this.recheck !== null) clearTimeout(this.recheck);
      this.recheck = null;
    };
  }

  want(wanted: Wanted) {
    this.wanted = wanted;
    this.ask();
  }

  /** Stops asking. Used while the full-window view is up, so its filmstrip is the one asking. */
  pause() {
    this.wanted = null;
    if (this.recheck !== null) clearTimeout(this.recheck);
    this.recheck = null;
  }

  private ask(again = false) {
    if (this.asking || !this.wanted) return;
    const wanted = this.wanted;
    if (!again && this.asked && sameRequest(this.asked, wanted)) return;
    // Before the grid has been measured there are no tiles to ask about.
    if (!this.asked && wanted.nearby.first === wanted.nearby.end) return;

    const { view, visible, nearby } = wanted;
    const visibleIds = Array.from(view.subarray(visible.first, visible.end));
    const nearbyIds = [
      ...view.subarray(nearby.first, Math.min(visible.first, nearby.end)),
      ...view.subarray(Math.max(visible.end, nearby.first), nearby.end),
    ];

    this.asking = true;
    this.asked = wanted;
    if (this.recheck !== null) clearTimeout(this.recheck);
    this.recheck = null;
    requestThumbnails(visibleIds, nearbyIds, wanted.folderId)
      .then((tiles) => {
        if (this.known.size + tiles.length > REMEMBERED) this.forgetOffScreen();
        for (const tile of tiles) this.learn(tile);
        this.asking = false;
        this.announce();
        this.recheckCloudTilesLater();
        this.ask();
      })
      .catch(() => {
        // The tiles stay as placeholders. Scrolling asks again.
        this.asking = false;
        this.asked = null;
      });
  }

  /**
   * Remembers what the core said about a tile, unless something newer is
   * already known. The news that a thumbnail has finished can arrive
   * before the answer that still calls it waiting; without this the tile
   * would then wait for ever, because the core has said its last word.
   */
  private learn(tile: ThumbInfo) {
    const before = this.known.get(tile.id);
    if (before !== undefined && before.seq > tile.seq) return;
    this.known.set(tile.id, tile);
  }

  private announce() {
    this.arrived += 1;
    for (const listener of this.listeners) listener();
  }

  private recheckCloudTilesLater() {
    if (this.recheck !== null || !this.wanted) return;
    const { view, visible } = this.wanted;
    let anyCloud = false;
    for (let index = visible.first; index < visible.end; index++) {
      const state = this.known.get(view[index])?.state;
      if (state === "cloud" || state === "readyCloud") {
        anyCloud = true;
        break;
      }
    }
    if (!anyCloud) return;
    this.recheck = setTimeout(() => {
      this.recheck = null;
      this.ask(true);
    }, CLOUD_RECHECK_MS);
  }

  private forgetOffScreen() {
    const keep = new Map<number, ThumbInfo>();
    if (this.wanted) {
      const { view, nearby } = this.wanted;
      for (let index = nearby.first; index < nearby.end; index++) {
        const tile = this.known.get(view[index]);
        if (tile !== undefined) keep.set(view[index], tile);
      }
    }
    this.known = keep;
  }
}

function sameRequest(a: Wanted, b: Wanted): boolean {
  return (
    a.view === b.view &&
    a.folderId === b.folderId &&
    a.visible.first === b.visible.first &&
    a.visible.end === b.visible.end &&
    a.nearby.first === b.nearby.first &&
    a.nearby.end === b.nearby.end
  );
}

/** How far background work has got, and about how long it will still take. */
export interface ThumbnailProgressShown extends ThumbnailProgress {
  /** "about 12 minutes left", or `null` when it is too soon to say. */
  left: string | null;
}

/**
 * How far the background thumbnail work has got, or `null` when there is
 * nothing being made.
 */
export function useThumbnailProgress(): ThumbnailProgressShown | null {
  const [progress, setProgress] = useState<ThumbnailProgressShown | null>(
    null,
  );
  useEffect(() => {
    const timeLeft = new TimeLeft();
    return onThumbnailProgress((latest) => {
      const left = timeLeft.add(latest.done, latest.total);
      setProgress(latest.done < latest.total ? { ...latest, left } : null);
    });
  }, []);
  return progress;
}
