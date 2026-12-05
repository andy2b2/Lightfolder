import { useEffect, useState } from "react";
import {
  commitDeleteFolder,
  previewDeleteFolder,
  type FolderDeletePreview,
  type FolderDeleteTarget,
} from "./core";

interface FolderDeleteDialogProps {
  target: FolderDeleteTarget;
  onCancel: () => void;
  onDone: (sentence: string) => void;
}

/**
 * Asks before a folder is deleted from disk. Nothing is deleted until
 * Delete folder from disk is pressed. The folder goes to the Recycle Bin
 * or Trash. This is not Hide, and it is not Remove from library.
 */
export default function FolderDeleteDialog({
  target,
  onCancel,
  onDone,
}: FolderDeleteDialogProps) {
  const [preview, setPreview] = useState<FolderDeletePreview | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let cancel = false;
    previewDeleteFolder(target)
      .then((next) => {
        if (!cancel) setPreview(next);
      })
      .catch((error: unknown) => {
        if (!cancel) {
          const sentence = String(error);
          setPreview({ sentence, name: "", path: "", count: 0, blocked: sentence });
        }
      });
    return () => {
      cancel = true;
    };
  }, [target]);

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
      const done = await commitDeleteFolder(target);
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
        aria-labelledby="delete-folder-title"
        onSubmit={onSubmit}
      >
        <h2 id="delete-folder-title">Delete folder from disk?</h2>
        <p>{preview === null ? "Checking what would change…" : preview.sentence}</p>
        {preview?.path ? <p className="dialog-path">{preview.path}</p> : null}
        <p>Nothing is deleted until you choose Delete folder from disk.</p>
        <div className="dialog-buttons">
          <button type="button" onClick={onCancel}>
            Cancel
          </button>
          <button type="submit" className="primary" disabled={blocked || preview === null || busy}>
            Delete folder from disk
          </button>
        </div>
      </form>
    </div>
  );
}
