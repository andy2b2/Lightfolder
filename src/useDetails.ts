import { useEffect, useState } from "react";
import {
  getItemProperties,
  onDetailsProgress,
  type DetailsProgress,
  type ItemProperties,
} from "./core";
import { TimeLeft } from "./timeLeft";

/**
 * While files are being read in the background, the order of a view sorted
 * by date is brought up to date this often at most.
 */
const REFRESH_MS = 2_000;
/**
 * While the item shown is cloud-only, the core is asked again this often,
 * so its details appear soon after the file reaches this computer. Asking
 * only looks at the file's marks; it never downloads anything.
 */
const CLOUD_RECHECK_MS = 5_000;

export interface DetailsState {
  /**
   * How far the reading has got, or `null` when nothing is being read.
   * `left` is "about 2 minutes left", or `null` when it is too soon to say
   * or the reading is nearly over.
   */
  progress: (DetailsProgress & { left: string | null }) | null;
  /**
   * Goes up when files have been read since it last did. Dates may have
   * changed, so a view sorted by date, and the properties on show, are
   * fetched again.
   */
  version: number;
}

/** Follows the core's reading of what is inside each file. */
export function useDetailsProgress(): DetailsState {
  const [state, setState] = useState<DetailsState>({
    progress: null,
    version: 0,
  });

  useEffect(() => {
    let lastRefresh = 0;
    const timeLeft = new TimeLeft();
    return onDetailsProgress((latest) => {
      const finished = latest.done >= latest.total;
      const left = timeLeft.add(latest.done, latest.total);
      const now = Date.now();
      const refresh = finished || now - lastRefresh >= REFRESH_MS;
      if (refresh) lastRefresh = now;
      setState((previous) => ({
        progress: finished ? null : { ...latest, left },
        version: refresh ? previous.version + 1 : previous.version,
      }));
    });
  }, []);

  return state;
}

/**
 * The properties of one item, or `null` while they are on their way, when
 * there is no item, or when the item has left the library. Fetched again
 * whenever `version` changes.
 */
export function useItemProperties(
  id: number | null,
  version: number,
): ItemProperties | null {
  const [loaded, setLoaded] = useState<ItemProperties | null>(null);
  const [recheck, setRecheck] = useState(0);

  useEffect(() => {
    if (id === null) return;
    let stale = false;
    let timer: ReturnType<typeof setTimeout> | null = null;
    getItemProperties(id)
      .then((properties) => {
        if (stale) return;
        setLoaded(properties);
        if (properties?.details === "cloud") {
          timer = setTimeout(
            () => setRecheck((count) => count + 1),
            CLOUD_RECHECK_MS,
          );
        }
      })
      .catch(() => {
        if (!stale) setLoaded(null);
      });
    return () => {
      stale = true;
      if (timer !== null) clearTimeout(timer);
    };
  }, [id, version, recheck]);

  // What was loaded for another item is not shown for this one.
  return loaded !== null && loaded.id === id ? loaded : null;
}
