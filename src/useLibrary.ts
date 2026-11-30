import { useEffect, useState } from "react";
import { getLibrary, onLibraryChanged, type Library } from "./core";

export interface LibraryState {
  /** Null until the first answer arrives. */
  library: Library | null;
  /** Why the library could not be loaded, if it could not. */
  error: string | null;
}

/**
 * Keeps an up-to-date copy of the library: loads it once, then again each
 * time the core says something changed.
 */
export function useLibrary(): LibraryState {
  const [state, setState] = useState<LibraryState>({
    library: null,
    error: null,
  });

  useEffect(() => {
    let stopped = false;
    let loading = false;
    let changedWhileLoading = false;

    async function load() {
      if (loading) {
        changedWhileLoading = true;
        return;
      }
      loading = true;
      do {
        changedWhileLoading = false;
        try {
          const library = await getLibrary();
          if (!stopped) setState({ library, error: null });
        } catch (error) {
          if (!stopped) setState({ library: null, error: String(error) });
        }
      } while (changedWhileLoading && !stopped);
      loading = false;
    }

    const stopListening = onLibraryChanged(() => void load());
    void load();
    return () => {
      stopped = true;
      stopListening();
    };
  }, []);

  return state;
}
