import { useEffect, useState } from "react";
import { commitRename, previewRename, type MovePreview } from "./core";

interface RenameDialogProps {
  id: number;
  /** The file's name now, including its ending. */
  currentName: string;
  onCancel: () => void;
  onDone: (sentence: string) => void;
}

function stemOf(name: string): string {
  const dot = name.lastIndexOf(".");
  return dot <= 0 ? name : name.slice(0, dot);
}

function endingOf(name: string): string {
  const dot = name.lastIndexOf(".");
  return dot <= 0 ? "" : name.slice(dot);
}

/**
 * Shows exactly what a rename will do, and waits for a yes. The ending
 * cannot be edited. Nothing is changed until Rename is pressed.
 */
export default function RenameDialog({ id, currentName, onCancel, onDone }: RenameDialogProps) {
  const ending = endingOf(currentName);
  const [stem, setStem] = useState(stemOf(currentName));
  const name = ending === "" ? stem : `${stem}${ending}`;
  const [shown, setShown] = useState<{ name: string; preview: MovePreview } | null>(null);
  const [busy, setBusy] = useState(false);
  const preview = shown?.name === name ? shown.preview : null;

  useEffect(() => {
    let cancel = false;
    previewRename(id, name)
      .then((next) => {
        if (!cancel) setShown({ name, preview: next });
      })
      .catch((error: unknown) => {
        if (!cancel) {
          const sentence = String(error);
          setShown({
            name,
            preview: { sentence, count: 0, renamed: 0, blocked: sentence },
          });
        }
      });
    return () => {
      cancel = true;
    };
  }, [id, name]);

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
      const done = await commitRename(id, name);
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
        aria-labelledby="rename-title"
        onSubmit={onSubmit}
      >
        <h2 id="rename-title">Rename?</h2>
        <label className="toolbar-control">
          Name
          <input aria-label="New file name" value={stem} onChange={(event) => setStem(event.target.value)} autoFocus />
          {ending !== "" && <span>{ending}</span>}
        </label>
        <p>{preview === null ? "Checking what would change…" : preview.sentence}</p>
        <p>Nothing is changed until you choose Rename.</p>
        <div className="dialog-buttons">
          <button type="button" onClick={onCancel}>
            Cancel
          </button>
          <button type="submit" className="primary" disabled={blocked || preview === null || busy}>
            Rename
          </button>
        </div>
      </form>
    </div>
  );
}
