import { useEffect, useState, useSyncExternalStore } from "react";
import {
  getItemDetails,
  onDetailsProgress,
  onThumbnailsChanged,
  type ItemDetails,
} from "./core";
import type { ItemRange } from "./gridLayout";

/** Details are remembered for about this many items; a few dozen screenfuls. */
const REMEMBERED = 5_000;

/**
 * Fetches details (the name, the kind, and a video's length) for the tiles
 * on screen, and only those. Returns a function that gives the details of
 * an item, or `undefined` while they are on their way.
 */
export function useItemDetails(
  view: Uint32Array,
  range: ItemRange,
): (id: number) => ItemDetails | undefined {
  const [fetcher] = useState(() => new DetailsFetcher());
  // Re-draws the grid each time a batch of details arrives.
  useSyncExternalStore(fetcher.onArrival, fetcher.arrivals);
  useEffect(() => fetcher.listen(), [fetcher]);

  const { first, end } = range;
  useEffect(() => {
    fetcher.want(view, { first, end });
  }, [fetcher, view, first, end]);

  return fetcher.detailsOf;
}

/**
 * Asks the core about items, one request at a time. While scrolling fast,
 * the tiles that flew past are never asked about: when a request comes
 * back, the next one asks for whatever is on screen by then.
 */
class DetailsFetcher {
  /** `null` records an item the core says no longer exists. */
  private known = new Map<number, ItemDetails | null>();
  private wanted: { view: Uint32Array; range: ItemRange } | null = null;
  /** Whether videos on screen with no length should be asked about again. */
  private lengthsMayHaveArrived = false;
  private asking = false;
  private arrived = 0;
  private listeners = new Set<() => void>();

  detailsOf = (id: number): ItemDetails | undefined =>
    this.known.get(id) ?? undefined;

  onArrival = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  arrivals = (): number => this.arrived;

  want(view: Uint32Array, range: ItemRange) {
    this.wanted = { view, range };
    this.ask();
  }

  /**
   * A video's length is found some time after its tile is first shown:
   * when the file's details are read, or when its thumbnail is made. The
   * core says when either has happened, and the videos on screen that
   * still have no length are then asked about again.
   */
  listen(): () => void {
    const again = () => {
      this.lengthsMayHaveArrived = true;
      this.ask();
    };
    const stopDetails = onDetailsProgress(again);
    const stopThumbnails = onThumbnailsChanged(again);
    return () => {
      stopDetails();
      stopThumbnails();
    };
  }

  private ask() {
    if (this.asking || !this.wanted) return;
    const { view, range } = this.wanted;
    const again = this.lengthsMayHaveArrived;
    this.lengthsMayHaveArrived = false;
    const missing: number[] = [];
    for (let index = range.first; index < range.end; index++) {
      const id = view[index];
      const known = this.known.get(id);
      if (
        known === undefined ||
        (again && known?.kind === "video" && known.durationMs === null)
      ) {
        missing.push(id);
      }
    }
    if (missing.length === 0) return;

    this.asking = true;
    getItemDetails(missing)
      .then((details) => {
        if (this.known.size + missing.length > REMEMBERED) this.forgetOffScreen();
        for (const id of missing) this.known.set(id, null);
        for (const item of details) this.known.set(item.id, item);
        this.asking = false;
        this.arrived += 1;
        for (const listener of this.listeners) listener();
        this.ask();
      })
      .catch(() => {
        // The tiles stay as they are. Scrolling asks again.
        this.asking = false;
      });
  }

  private forgetOffScreen() {
    const keep = new Map<number, ItemDetails | null>();
    if (this.wanted) {
      const { view, range } = this.wanted;
      for (let index = range.first; index < range.end; index++) {
        const details = this.known.get(view[index]);
        if (details !== undefined) keep.set(view[index], details);
      }
    }
    this.known = keep;
  }
}
