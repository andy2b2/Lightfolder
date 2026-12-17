import { useEffect, useRef, useState, type FormEvent } from "react";
import {
  commitRenameFolder,
  previewRenameFolder,
  type FolderRenameDone,
  type FolderRenamePreview,
  type FolderRenameTarget,
} from "./core";

interface FolderRenameDialogProps {
  target: FolderRenameTarget;
  /** The folder's name now. */
  currentName: string;
  onCancel: () => void;
  onDone: (done: FolderRenameDone) => void;
}

/**
 * Asks before a folder is renamed. Nothing changes until Rename is pressed.
 * Enter confirms and Escape cancels.
 */
export default function FolderRenameDialog({
  target,
  currentName,
  onCancel,
  onDone,
}: FolderRenameDialogProps) {
  const [name, setName] = useState(currentName);
  const [shown, setShown] = useState<{ name: string; preview: FolderRenamePreview } | null>(null);
  const [busy, setBusy] = useState(false);
  const field = useRef<HTMLInputElement>(null);
  const preview = shown?.name === name ? shown.preview : null;

  useEffect(() => {
    field.current?.select();
  }, []);

  useEffect(() => {
    let cancel = false;
    previewRenameFolder(target, name)
      .then((next) => {
        if (!cancel) setShown({ name, preview: next });
      })
      .catch((error: unknown) => {
        if (!cancel) {
          const sentence = String(error);
          setShown({
            name,
            preview: { sentence, name: currentName, path: "", blocked: sentence },
          });
        }
      });
    return () => {
      cancel = true;
    };
  }, [target, name, currentName]);

  useEffect(() => {
    function onKey(event: KeyboardEvent) {
      if (event.key === "Escape") onCancel();
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onCancel]);

  async function onSubmit(event: FormEvent) {
    event.preventDefault();
    if (busy || preview === null || preview.blocked !== null) return;
    setBusy(true);
    try {
      onDone(await commitRenameFolder(target, name));
    } catch (error) {
      onDone({
        sentence: String(error),
        renamed: false,
        libraryFolderId: null,
        oldRel: "",
        newRel: "",
      });
    }
  }

  const blocked = preview?.blocked != null;

  return (
    <div className="dialog-backdrop">
      <form
        className="dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby="rename-folder-title"
        onSubmit={onSubmit}
      >
        <h2 id="rename-folder-title">Rename folder?</h2>
        <label className="toolbar-control">
          Name
          <input
            ref={field}
            aria-label="New folder name"
            value={name}
            onChange={(event) => setName(event.target.value)}
            autoFocus
            spellCheck={false}
          />
        </label>
        <p>{preview === null ? "Checking the name…" : preview.sentence}</p>
        {preview?.path ? <p className="dialog-path">{preview.path}</p> : null}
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
