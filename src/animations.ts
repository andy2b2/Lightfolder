// Which moving pictures (animated GIF, WebP and PNG) are playing in the
// grid. A tile plays only while it is on screen, only after it has been
// there a moment, and only so many play at once, so that a folder full of
// them costs a fixed amount of memory and work and scrolling stays smooth.
// The rest keep their still thumbnails.

import { useEffect, useState } from "react";

/** No more than this many moving pictures play at once. */
export const MOST_PLAYING = 12;
/**
 * A tile starts playing after it has been on screen this long, so that
 * nothing is started for tiles scrolling past.
 */
export const WAIT_BEFORE_PLAYING_MS = 350;

/** The items whose tiles have a place: playing, or about to. */
const playing = new Set<number>();
/** Tiles on screen that found every place taken, oldest first. */
const waiting = new Set<() => void>();

/** The items playing now, or about to. */
export function itemsPlaying(): number[] {
  return [...playing];
}

function takePlace(id: number): boolean {
  if (playing.size >= MOST_PLAYING || playing.has(id)) return false;
  playing.add(id);
  return true;
}

function givePlaceBack(id: number) {
  playing.delete(id);
  // The tile that has waited longest is told to try.
  for (const tryAgain of waiting) {
    waiting.delete(tryAgain);
    tryAgain();
    break;
  }
}

/**
 * Whether a tile's moving picture should be playing now. `wanted` says the
 * tile holds one and is on screen; `id` is its item.
 */
export function usePlaying(wanted: boolean, id: number): boolean {
  const [playingNow, setPlayingNow] = useState(false);
  useEffect(() => {
    if (!wanted) return;
    let has = false;
    const start = () => {
      if (takePlace(id)) {
        has = true;
        setPlayingNow(true);
      } else {
        waiting.add(start);
      }
    };
    const timer = setTimeout(start, WAIT_BEFORE_PLAYING_MS);
    return () => {
      clearTimeout(timer);
      waiting.delete(start);
      setPlayingNow(false);
      if (has) givePlaceBack(id);
    };
  }, [wanted, id]);
  return wanted && playingNow;
}
