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

let playing = 0;
/** Tiles on screen that found every place taken, oldest first. */
const waiting = new Set<() => void>();

function takePlace(): boolean {
  if (playing >= MOST_PLAYING) return false;
  playing += 1;
  return true;
}

function givePlaceBack() {
  playing -= 1;
  // The tile that has waited longest is told to try.
  for (const tryAgain of waiting) {
    waiting.delete(tryAgain);
    tryAgain();
    break;
  }
}

/**
 * Whether a tile's moving picture should be playing now. `wanted` says the
 * tile holds one and is on screen.
 */
export function usePlaying(wanted: boolean): boolean {
  const [playingNow, setPlayingNow] = useState(false);
  useEffect(() => {
    if (!wanted) return;
    let has = false;
    const start = () => {
      if (takePlace()) {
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
      if (has) givePlaceBack();
    };
  }, [wanted]);
  return wanted && playingNow;
}
