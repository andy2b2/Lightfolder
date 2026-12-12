import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { ChildFolder, LibraryFolder } from "./core";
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
  /** The folders directly inside an added folder. `relPath` is empty at the top. */
  onListChildren: (folder: LibraryFolder, relPath: string) => Promise<ChildFolder[]>;
  /** Include a folder, or leave it and everything inside it out. Nothing on disk changes. */
  onSetIncluded: (
    folder: LibraryFolder,
    relPath: string,
    included: boolean,
  ) => Promise<void>;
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
 * The list of every folder that was added, and the folders inside each one.
 * Adding, removing, watching, rescanning, and each folder's status live only
 * here. The list on the left is navigation.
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
  onListChildren,
  onSetIncluded,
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
          Every folder you added is listed here, with the folders inside it.
          Those start included. Clear a box to leave that folder, and
          everything inside it, out. Nothing on disk is deleted, and listing
          the folders does not download a file that is only online.{" "}
          <strong>Watch always</strong> keeps an added folder up to date.{" "}
          <strong>Scan once</strong> means it was added once, and is checked
          again only when you ask. Removing a folder forgets it here and does
          not delete anything on disk.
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
                    {!folder.offline && (
                      <InclusionTree
                        folder={folder}
                        onListChildren={onListChildren}
                        onSetIncluded={onSetIncluded}
                      />
                    )}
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

function parentRel(relPath: string): string {
  const slash = relPath.lastIndexOf("/");
  return slash === -1 ? "" : relPath.slice(0, slash);
}

function IncludeBox({
  name,
  included,
  partial,
  onChange,
}: {
  name: string;
  included: boolean;
  partial: boolean;
  onChange: (included: boolean) => void;
}) {
  const box = useRef<HTMLInputElement>(null);
  // `checked` clears the mixed mark, so it is put back after that write.
  useLayoutEffect(() => {
    if (box.current) box.current.indeterminate = partial;
  }, [partial]);
  return (
    <label className="include-box">
      <input
        ref={box}
        type="checkbox"
        checked={included && !partial}
        onChange={() => onChange(!included)}
      />
      <span>{name}</span>
    </label>
  );
}

/**
 * The folders inside one that was added. Every one starts included.
 * Clearing a box leaves that folder, and everything inside it, out.
 */
function InclusionTree({
  folder,
  onListChildren,
  onSetIncluded,
}: {
  folder: LibraryFolder;
  onListChildren: (folder: LibraryFolder, relPath: string) => Promise<ChildFolder[]>;
  onSetIncluded: (
    folder: LibraryFolder,
    relPath: string,
    included: boolean,
  ) => Promise<void>;
}) {
  const [nodes, setNodes] = useState<Record<string, ChildFolder[] | "error">>({});
  const [open, setOpen] = useState<Record<string, boolean>>({});

  useEffect(() => {
    let cancelled = false;
    onListChildren(folder, "")
      .then((children) => {
        if (!cancelled) setNodes((current) => ({ ...current, "": children }));
      })
      .catch(() => {
        if (!cancelled) setNodes((current) => ({ ...current, "": "error" }));
      });
    return () => {
      cancelled = true;
    };
  }, [folder, onListChildren]);

  async function reload(relPath: string) {
    const children = await onListChildren(folder, relPath);
    setNodes((current) => ({ ...current, [relPath]: children }));
  }

  async function onExpand(relPath: string) {
    const willOpen = open[relPath] !== true;
    setOpen((current) => ({ ...current, [relPath]: willOpen }));
    if (willOpen && nodes[relPath] === undefined) {
      try {
        await reload(relPath);
      } catch {
        setNodes((current) => ({ ...current, [relPath]: "error" }));
      }
    }
  }

  async function onToggle(relPath: string, included: boolean) {
    await onSetIncluded(folder, relPath, included);
    const parent = parentRel(relPath);
    try {
      const children = await onListChildren(folder, parent);
      setNodes((current) => {
        const next = { ...current };
        for (const key of Object.keys(next)) {
          if (key === relPath || key.startsWith(`${relPath}/`)) delete next[key];
        }
        next[parent] = children;
        return next;
      });
    } catch {
      setNodes((current) => ({ ...current, [parent]: "error" }));
    }
  }

  const top = nodes[""];
  if (top === undefined) return null;
  if (top === "error") {
    return (
      <p className="manager-detail warning" role="alert">
        The folders inside could not be listed.
      </p>
    );
  }
  if (top.length === 0) return null;

  return (
    <div role="tree" aria-label={`Folders inside ${folder.name}`}>
      <InclusionLevel
        relPath=""
        level={1}
        nodes={nodes}
        open={open}
        onExpand={(relPath) => void onExpand(relPath)}
        onToggle={(relPath, included) => void onToggle(relPath, included)}
      />
    </div>
  );
}

function InclusionLevel({
  relPath,
  level,
  nodes,
  open,
  onExpand,
  onToggle,
}: {
  relPath: string;
  level: number;
  nodes: Record<string, ChildFolder[] | "error">;
  open: Record<string, boolean>;
  onExpand: (relPath: string) => void;
  onToggle: (relPath: string, included: boolean) => void;
}) {
  const children = nodes[relPath];
  if (!children || children === "error") return null;
  return (
    <>
      {children.map((child) => {
        const loaded = nodes[child.relPath];
        const leaf = Array.isArray(loaded) && loaded.length === 0;
        const expanded = open[child.relPath] === true;
        return (
          <div key={child.relPath} role="treeitem" aria-level={level}>
            <div
              className="manager-tree-row"
              style={{ paddingLeft: (level - 1) * 16 }}
            >
              {leaf ? (
                <span className="twist-spacer" />
              ) : (
                <button
                  type="button"
                  className="twist"
                  aria-expanded={expanded}
                  aria-label={`Show the folders inside ${child.name}`}
                  onClick={() => onExpand(child.relPath)}
                >
                  {expanded ? "▾" : "▸"}
                </button>
              )}
              <IncludeBox
                name={child.name}
                included={child.included}
                partial={child.partial}
                onChange={(included) => onToggle(child.relPath, included)}
              />
            </div>
            {expanded && loaded === "error" && (
              <p className="manager-detail warning" role="alert">
                The folders inside could not be listed.
              </p>
            )}
            {expanded && (
              <InclusionLevel
                relPath={child.relPath}
                level={level + 1}
                nodes={nodes}
                open={open}
                onExpand={onExpand}
                onToggle={onToggle}
              />
            )}
          </div>
        );
      })}
    </>
  );
}
