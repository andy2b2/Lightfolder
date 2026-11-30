import { useEffect, useRef, useState } from "react";
import { getLibrary, onLibraryChanged, type Library } from "./core";

export interface LibraryState {
  /** Null until the first answer arrives. */
  library: Library | null;
  /** Why the library could not be loaded, if it could not. */
  error: string | null;
  /**
   * Goes up each time the library is loaded because the core said that
   * folders or items changed, and not when only `refresh` asked for it.
   */
  changes: number;
}

/**
 * Keeps an up-to-date copy of the library: loads it once, then again each
 * time the core says something changed, and each time `refresh` changes.
 *
 * `refresh` is for the dates of folders, which move as the core reads what
 * is inside each file without the library itself changing.
 */
export function useLibrary(refresh = 0): LibraryState {
  const [state, setState] = useState<LibraryState>({
    library: null,
    error: null,
    changes: 0,
  });
  const reload = useRef<(() => void) | null>(null);

  useEffect(() => {
    let stopped = false;
    let loading = false;
    let askedWhileLoading = false;
    // Whether the core has said that something changed since the last load
    // began.
    let changed = true;

    async function load() {
      if (loading) {
        askedWhileLoading = true;
        return;
      }
      loading = true;
      do {
        askedWhileLoading = false;
        const counts = changed ? 1 : 0;
        changed = false;
        try {
          const library = await getLibrary();
          if (!stopped) {
            setState(({ changes }) => ({
              library,
              error: null,
              changes: changes + counts,
            }));
          }
        } catch (error) {
          if (!stopped) {
            setState(({ changes }) => ({
              library: null,
              error: String(error),
              changes: changes + counts,
            }));
          }
        }
      } while (askedWhileLoading && !stopped);
      loading = false;
    }

    const stopListening = onLibraryChanged(() => {
      changed = true;
      void load();
    });
    reload.current = () => void load();
    void load();
    return () => {
      stopped = true;
      reload.current = null;
      stopListening();
    };
  }, []);

  useEffect(() => {
    if (refresh !== 0) reload.current?.();
  }, [refresh]);

  return state;
}
