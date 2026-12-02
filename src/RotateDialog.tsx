import { useEffect, useState } from "react";
import { commitRotate, previewRotate, type RotatePreview, type Turn } from "./core";

interface RotateDialogProps {
  ids: number[];
  turn: Turn;
  onCancel: () => void;
  onDone: (sentence: string) => void;
}

/**
 * Says which way the photos will turn, and waits. Nothing is turned until
 * Turn is pressed.
 */
export default function RotateDialog({ ids, turn, onCancel, onDone }: RotateDialogProps) {
  const [preview, setPreview] = useState<RotatePreview | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let cancel = false;
    previewRotate(ids, turn)
      .then((next) => {
        if (!cancel) setPreview(next);
      })
      .catch((error: unknown) => {
        if (!cancel) {
          const sentence = String(error);
          setPreview({ sentence, blocked: sentence, count: 0 });
        }
      });
    return () => {
      cancel = true;
    };
  }, [ids, turn]);

  useEffect(() => {
    function onKey(event: KeyboardEvent) {
      if (event.key === "Escape") onCancel();
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onCancel]);

  async function onSubmit(event: React.FormEvent) {
    event.preventDefault();
    if (busy || preview === null || preview.blocked !== null) return;
    setBusy(true);
    try {
      const done = await commitRotate(ids, turn);
      onDone(done.sentence);
    } catch (error) {
      onDone(String(error));
    }
  }

  const blocked = preview?.blocked != null;
  const title = turn === "right" ? "Turn right?" : "Turn left?";

  return (
    <div className="dialog-backdrop">
      <form className="dialog" role="dialog" aria-modal="true" aria-labelledby="rotate-title" onSubmit={onSubmit}>
        <h2 id="rotate-title">{title}</h2>
        <p>{preview === null ? "Checking what would change…" : preview.sentence}</p>
        <p>Nothing is changed until you choose Turn.</p>
        <div className="dialog-buttons">
          <button type="button" onClick={onCancel}>
            Cancel
          </button>
          <button type="submit" className="primary" disabled={blocked || preview === null || busy}>
            Turn
          </button>
        </div>
      </form>
    </div>
  );
}
