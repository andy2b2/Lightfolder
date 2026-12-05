import { useEffect, useRef } from "react";
import type { LibraryFolder } from "./core";
import { countOf, formatCount } from "./format";

interface FolderManagerProps {
  folders: LibraryFolder[];
  adding: boolean;
  /** A message from the last add, or null. Shown here because the window behind is covered. */
  notice: string | null;
  /** Escape closes this window, unless a confirmation is already open on top of it. */
  escapeCloses: boolean;
  onAdd: () => void;
  onClose: () => void;
  onSetWatch: (folder: LibraryFolder, watch: boolean) => void;
  onRescan: (folder: LibraryFolder) => void;
  onRemove: (folder: LibraryFolder) => void;
  onDismissNotice: () => void;
}

/**
 * What a row says at a glance. "Offline" wins over the setting, because a
 * missing drive is not being watched live even when the setting says so.
 * The setting itself stays on the two buttons.
 */
type Glance = "live" | "timed" | "once" | "offline";

const GLANCE_LABEL: Record<Glance, string> = {
  live: "Watching live",
  timed: "Checking every 15 minutes",
  once: "Added once",
  offline: "Offline",
};

function watched(folder: LibraryFolder): boolean {
  return folder.watch !== false;
}

function glanceOf(folder: LibraryFolder): Glance {
  if (folder.offline) return "offline";
  if (!watched(folder)) return "once";
  if (folder.pace === "timed") return "timed";
  return "live";
}

/** The sentences under a folder's path. An alert is something that went wrong. */
function detailsOf(folder: LibraryFolder): { text: string; alert: boolean }[] {
  const lines: { text: string; alert: boolean }[] = [];
  if (folder.scan.state === "scanning") {
    lines.push({
      text: `Scanning… ${countOf(folder.scan.filesFound, "file", "files")} found`,
      alert: false,
    });
  }
  if (folder.scan.state === "failed") {
    lines.push({
      text: `This folder could not be read. ${folder.scan.message}`,
      alert: true,
    });
  }
  if (folder.offline) {
    lines.push({
      text: "This folder could not be listed, so nothing was removed.",
      alert: true,
    });
  } else if (!watched(folder)) {
    lines.push({
      text: "Checked when you added it, and again only when you ask.",
      alert: false,
    });
  } else if (folder.pace === "timed") {
    lines.push({
      text: "Checked every 15 minutes while Lightfolder is open.",
      alert: false,
    });
  } else {
    lines.push({
      text: "Kept current while Lightfolder is open, and checked again each time it starts.",
      alert: false,
    });
  }
  if (folder.marksInIndexOnly) {
    lines.push({
      text: "Stars and hidden marks stay in the index only. This folder could not be written.",
      alert: false,
    });
  }
  return lines;
}

/**
 * The list of every folder that was added. Adding, removing, watching,
 * rescanning, and each folder's status live only here. The list on the left
 * is navigation: All photos, By date or Tree, and the folders that hold photos.
 */
export default function FolderManager({
  folders,
  adding,
  notice,
  escapeCloses,
  onAdd,
  onClose,
  onSetWatch,
  onRescan,
  onRemove,
  onDismissNotice,
}: FolderManagerProps) {
  const closeButton = useRef<HTMLButtonElement>(null);
  const focused = useRef(false);

  useEffect(() => {
    if (!focused.current) {
      focused.current = true;
      closeButton.current?.focus();
    }
    function onKeyDown(event: KeyboardEvent) {
      if (event.key === "Escape" && escapeCloses) onClose();
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onClose, escapeCloses]);

  const watching = folders.filter(watched).length;
  const addedOnce = folders.length - watching;

  return (
    <div className="dialog-backdrop">
      <div
        className="dialog folder-manager"
        role="dialog"
        aria-modal="true"
        aria-labelledby="folder-manager-title"
      >
        <h2 id="folder-manager-title">Folder manager</h2>
        <p>
          Every folder you added is listed here. <strong>Watch always</strong>{" "}
          keeps it up to date. <strong>Scan once</strong> means it was added
          once, and is checked again only when you ask. Removing a folder
          forgets it here and does not delete anything on disk.
        </p>
        {notice && (
          <p className="manager-notice" role="status">
            <span>{notice}</span>
            <button
              type="button"
              className="notice-close"
              aria-label="Close this message"
              onClick={onDismissNotice}
            >
              ×
            </button>
          </p>
        )}
        {folders.length === 0 ? (
          <p>No folders added yet.</p>
        ) : (
          <>
            <p className="manager-summary">
              {formatCount(watching)} watched · {formatCount(addedOnce)} added
              once
            </p>
            <ul className="manager-list" aria-label="Folders you added">
              {folders.map((folder) => {
                const glance = glanceOf(folder);
                const isWatched = watched(folder);
                return (
                  <li
                    key={folder.id}
                    className={`manager-row ${glance}`}
                    aria-label={`${folder.name}, ${GLANCE_LABEL[glance]}`}
                  >
                    <div className="manager-row-head">
                      <span className={`manager-badge ${glance}`}>
                        {GLANCE_LABEL[glance]}
                      </span>
                      <span className="manager-name" title={folder.path}>
                        {folder.name}
                      </span>
                      <span className="folder-count">
                        {formatCount(folder.itemCount)}
                      </span>
                    </div>
                    <p className="manager-path">{folder.path}</p>
                    {detailsOf(folder).map((line) => (
                      <p
                        key={line.text}
                        className={
                          line.alert ? "manager-detail warning" : "manager-detail"
                        }
                        role={line.alert ? "alert" : undefined}
                      >
                        {line.text}
                      </p>
                    ))}
                    <div className="manager-actions">
                      <div
                        className="manager-choice"
                        role="group"
                        aria-label={`Setting for ${folder.name}`}
                      >
                        <button
                          type="button"
                          aria-pressed={isWatched}
                          title="Checked again every time Lightfolder starts, and kept current while it is open."
                          onClick={() => {
                            if (!isWatched) onSetWatch(folder, true);
                          }}
                        >
                          Watch always
                        </button>
                        <button
                          type="button"
                          aria-pressed={!isWatched}
                          title="Checked only when added or when you ask."
                          onClick={() => {
                            if (isWatched) onSetWatch(folder, false);
                          }}
                        >
                          Scan once
                        </button>
                      </div>
                      <button type="button" onClick={() => onRescan(folder)}>
                        Rescan now
                      </button>
                      <button
                        type="button"
                        aria-label={`Remove ${folder.name} from library`}
                        onClick={() => onRemove(folder)}
                      >
                        Remove
                      </button>
                    </div>
                  </li>
                );
              })}
            </ul>
          </>
        )}
        <div className="dialog-buttons">
          <button type="button" ref={closeButton} onClick={onClose}>
            Close
          </button>
          <button
            type="button"
            className="primary"
            onClick={onAdd}
            disabled={adding}
          >
            Add folder
          </button>
        </div>
      </div>
    </div>
  );
}
