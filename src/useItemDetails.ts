import { useEffect, useState, useSyncExternalStore } from "react";
import {
  getItemDetails,
  onDetailsProgress,
  onThumbnailsChanged,
  setStarred,
  type ItemDetails,
} from "./core";
import type { ItemRange } from "./gridLayout";

/** Details are remembered for about this many items; a few dozen screenfuls. */
const REMEMBERED = 5_000;

/**
 * A star the window has just set. The core's answer for a tile is remembered,
 * and it is not asked again merely because a star changed, so without this
 * the star would stay as it was until that tile was forgotten. The grid and
 * the full-window view share it: starring in one shows in the other.
 */
interface StarNote {
  starred: boolean;
  /** How many stars had been set when this one was. */
  at: number;
}

let starNotes = new Map<number, StarNote>();
let starClock = 0;
let starVersion = 0;
const starListeners = new Set<() => void>();

function publishStars() {
  starVersion += 1;
  for (const listener of starListeners) listener();
}

function onStarNotes(listener: () => void): () => void {
  starListeners.add(listener);
  return () => {
    starListeners.delete(listener);
  };
}

function starNotesVersion(): number {
  return starVersion;
}

function notedStar(id: number): boolean | undefined {
  return starNotes.get(id)?.starred;
}

/** Remember a star the window just set, before the core has answered. */
function noteStars(ids: number[], starred: boolean): number {
  const at = ++starClock;
  for (const id of ids) starNotes.set(id, { starred, at });
  publishStars();
  return at;
}

/**
 * Forget a note from one attempt, and only if a later attempt has not
 * replaced it. Used when the core refuses that attempt.
 */
function dropStarsFrom(ids: number[], at: number) {
  let changed = false;
  for (const id of ids) {
    if (starNotes.get(id)?.at === at) {
      starNotes.delete(id);
      changed = true;
    }
  }
  if (changed) publishStars();
}

/** Drops every star the window has set. Tests start from a clean library. */
export function forgetStarNotes() {
  starNotes = new Map();
  starClock = 0;
}

/**
 * An answer asked for after a note was taken already includes that star.
 * The note can go, so a later change read from the core is not hidden.
 */
function takeStarsConfirmedBy(ids: number[], askedAt: number) {
  for (const id of ids) {
    const note = starNotes.get(id);
    if (note !== undefined && note.at <= askedAt) starNotes.delete(id);
  }
}

/**
 * Puts a noted star onto details the core has already sent.
 * `revision` is the count of star changes, read so a new star redraws a tile
 * whose details are already remembered.
 */
function withStarNote(
  details: ItemDetails | undefined,
  revision: number,
): ItemDetails | undefined {
  if (details === undefined) return undefined;
  const starred = revision < 0 ? undefined : notedStar(details.id);
  if (starred === undefined || details.starred === starred) return details;
  return { ...details, starred };
}

/**
 * Stars or unstars items, and shows that star at once. If the core refuses,
 * the star goes back to what the core last said.
 */
export function starItems(ids: number[], starred: boolean): Promise<void> {
  const at = noteStars(ids, starred);
  return setStarred(ids, starred).catch((error: unknown) => {
    dropStarsFrom(ids, at);
    throw error;
  });
}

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
  // Re-draws when a star is set, which does not by itself fetch details again.
  const starRevision = useSyncExternalStore(onStarNotes, starNotesVersion);
  useEffect(() => fetcher.listen(), [fetcher]);

  const { first, end } = range;
  useEffect(() => {
    fetcher.want(view, { first, end });
  }, [fetcher, view, first, end]);

  return (id: number) => withStarNote(fetcher.detailsOf(id), starRevision);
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
  private againTimer: ReturnType<typeof setTimeout> | null = null;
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
      // Progress arrives several times a second while the backlog runs.
      // Asking again on each one would keep a request in flight during a scroll.
      if (this.againTimer !== null) return;
      this.againTimer = setTimeout(() => {
        this.againTimer = null;
        this.ask();
      }, 400);
    };
    const stopDetails = onDetailsProgress(again);
    const stopThumbnails = onThumbnailsChanged(again);
    return () => {
      stopDetails();
      stopThumbnails();
      if (this.againTimer !== null) clearTimeout(this.againTimer);
      this.againTimer = null;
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
    const askedAt = starClock;
    getItemDetails(missing)
      .then((details) => {
        if (this.known.size + missing.length > REMEMBERED) this.forgetOffScreen();
        for (const id of missing) this.known.set(id, null);
        for (const item of details) this.known.set(item.id, item);
        takeStarsConfirmedBy(
          details.map((item) => item.id),
          askedAt,
        );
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
