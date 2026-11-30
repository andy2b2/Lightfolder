import { useEffect, useRef } from "react";
import type { LibraryFolder } from "./core";
import { countOf } from "./format";

interface RemoveFolderDialogProps {
  libraryFolder: LibraryFolder;
  onCancel: () => void;
  onConfirm: () => void;
}

/** Asks before a folder is removed from the library, and says the files stay. */
export default function RemoveFolderDialog({
  libraryFolder,
  onCancel,
  onConfirm,
}: RemoveFolderDialogProps) {
  const cancelButton = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    cancelButton.current?.focus();
    function onKeyDown(event: KeyboardEvent) {
      if (event.key === "Escape") onCancel();
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onCancel]);

  return (
    <div className="dialog-backdrop">
      <div
        className="dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby="remove-folder-title"
      >
        <h2 id="remove-folder-title">
          Remove “{libraryFolder.name}” from Lightfolder?
        </h2>
        <p>
          Lightfolder will forget this folder and its{" "}
          {countOf(libraryFolder.itemCount, "photo or video", "photos and videos")}
          .
        </p>
        <p>
          <strong>Nothing on your disk is deleted or changed.</strong> You can
          add the folder again at any time.
        </p>
        <p className="dialog-path">{libraryFolder.path}</p>
        <div className="dialog-buttons">
          <button type="button" ref={cancelButton} onClick={onCancel}>
            Cancel
          </button>
          <button type="button" className="primary" onClick={onConfirm}>
            Remove from library
          </button>
        </div>
      </div>
    </div>
  );
}
