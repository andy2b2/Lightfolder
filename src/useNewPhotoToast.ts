import { useCallback, useEffect, useRef, useState } from "react";
import { onNewPhotos } from "./core";
import { foldToast, type PhotoToast } from "./newPhotoToast";

/** Keeps a single toast. Further arrivals update it until it is dismissed. */
export function useNewPhotoToast(): {
  toast: PhotoToast | null;
  dismiss: () => void;
} {
  const [toast, setToast] = useState<PhotoToast | null>(null);
  const current = useRef<PhotoToast | null>(null);
  useEffect(
    () =>
      onNewPhotos((arrival) => {
        const next = foldToast(current.current, arrival);
        current.current = next;
        setToast(next);
      }),
    [],
  );
  const dismiss = useCallback(() => {
    current.current = null;
    setToast(null);
  }, []);
  return { toast, dismiss };
}
