import { useEffect, useState } from "react";
import { commitDelete, previewDelete, type DeletePreview } from "./core";

interface DeleteDialogProps {
  ids: number[];
  onCancel: () => void;
  onDone: (sentence: string) => void;
}

/**
 * Shows exactly what a delete will do, and waits for a yes. Nothing is
 * deleted until Delete is pressed. Undo does not bring the files back.
 */
export default function DeleteDialog({ ids, onCancel, onDone }: DeleteDialogProps) {
  const [preview, setPreview] = useState<DeletePreview | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let cancel = false;
    previewDelete(ids)
      .then((next) => {
        if (!cancel) setPreview(next);
      })
      .catch((error: unknown) => {
        if (!cancel) {
          const sentence = String(error);
          setPreview({ sentence, count: 0, blocked: sentence });
        }
      });
    return () => {
      cancel = true;
    };
  }, [ids]);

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
      const done = await commitDelete(ids);
      onDone(done.sentence);
    } catch (error) {
      onDone(String(error));
    }
  }

  const blocked = preview?.blocked != null;

  return (
    <div className="dialog-backdrop">
      <form
        className="dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby="delete-title"
        onSubmit={onSubmit}
      >
        <h2 id="delete-title">Delete?</h2>
        <p>{preview === null ? "Checking what would change…" : preview.sentence}</p>
        <p>Nothing is deleted until you choose Delete.</p>
        <div className="dialog-buttons">
          <button type="button" onClick={onCancel}>
            Cancel
          </button>
          <button type="submit" className="primary" disabled={blocked || preview === null || busy}>
            Delete
          </button>
        </div>
      </form>
    </div>
  );
}
