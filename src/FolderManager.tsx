import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import type { ChildFolder, FolderRenameDone, LibraryFolder } from "./core";
import FolderRenameDialog from "./FolderRenameDialog";
import { countOf, formatCount } from "./format";
import TileMenu from "./TileMenu";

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
  /** A folder was renamed, or the rename was refused. */
  onRenamed: (done: FolderRenameDone) => void;
}

/**
 * What a row says at a glance. "Offline" wins over the setting, because a
 * missing drive is not being watched live even when the setting says so.
 * The setting itself stays on the two radios.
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

/** Lines that add something the radios do not already say. An alert is something that went wrong. */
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
  }
  if (folder.marksInIndexOnly) {
    lines.push({
      text: "Stars and hidden marks stay in the index only. This folder could not be written.",
      alert: false,
    });
  }
  return lines;
}

function FolderGlyph() {
  return (
    <svg className="folder-glyph" viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
      <path
        fill="#f4c542"
        stroke="#c49212"
        strokeWidth="0.6"
        d="M1.6 4.3c0-.7.5-1.2 1.2-1.2h3.1l1.2 1.3h6c.7 0 1.2.5 1.2 1.2v6c0 .7-.5 1.2-1.2 1.2H2.8c-.7 0-1.2-.5-1.2-1.2V4.3z"
      />
    </svg>
  );
}

function ScanOnceIcon() {
  return (
    <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
      <circle cx="8" cy="8" r="7" fill="#2f9e44" />
      <path
        d="M4.6 8.2 7 10.5 11.5 5.5"
        fill="none"
        stroke="#fff"
        strokeWidth="1.8"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}

function WatchIcon() {
  return (
    <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
      <circle cx="8" cy="8" r="7" fill="#1c7ed6" />
      <path
        d="M8 4.3a3.7 3.7 0 0 1 3.1 1.7"
        fill="none"
        stroke="#fff"
        strokeWidth="1.4"
        strokeLinecap="round"
      />
      <path
        d="M11.3 4.2v2.2H9.1"
        fill="none"
        stroke="#fff"
        strokeWidth="1.4"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      <path
        d="M8 11.7a3.7 3.7 0 0 1-3.1-1.7"
        fill="none"
        stroke="#fff"
        strokeWidth="1.4"
        strokeLinecap="round"
      />
      <path
        d="M4.7 11.8V9.6h2.2"
        fill="none"
        stroke="#fff"
        strokeWidth="1.4"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}

function RemoveIcon() {
  return (
    <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
      <circle cx="8" cy="8" r="7" fill="#e03131" />
      <path
        d="M5.3 5.3 10.7 10.7M10.7 5.3 5.3 10.7"
        fill="none"
        stroke="#fff"
        strokeWidth="1.8"
        strokeLinecap="round"
      />
    </svg>
  );
}

function OfflineIcon() {
  return (
    <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
      <circle cx="8" cy="8" r="6.2" fill="#fff8e8" stroke="#c47d00" strokeWidth="1.6" />
      <path d="M8 4.7v4" stroke="#c47d00" strokeWidth="1.6" strokeLinecap="round" />
      <circle cx="8" cy="11.1" r="0.8" fill="#c47d00" />
    </svg>
  );
}

function StatusIcon({ glance }: { glance: Glance }) {
  if (glance === "offline") return <OfflineIcon />;
  if (glance === "once") return <ScanOnceIcon />;
  return <WatchIcon />;
}

/**
 * The list of every folder that was added, and the folders inside each one.
 * The left pane is that tree. Clicking a row selects that folder. The
 * include box is only the box. The right pane is the selected folder:
 * Scan once, Watch always, Rescan now, and Remove. Those choices belong
 * to the folder that was added, even when a folder inside it is selected.
 * The list on the left of the main window is navigation.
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
  onRenamed,
}: FolderManagerProps) {
  const closeButton = useRef<HTMLButtonElement>(null);
  const focused = useRef(false);
  // `relPath` is empty when the added folder itself is the selected row.
  const [picked, setPicked] = useState<{ id: number; relPath: string } | null>(null);
  const [menu, setMenu] = useState<{
    x: number;
    y: number;
    name: string;
    libraryFolderId: number;
    relPath: string;
  } | null>(null);
  const [renaming, setRenaming] = useState<{
    name: string;
    libraryFolderId: number;
    relPath: string;
  } | null>(null);

  useEffect(() => {
    if (!focused.current) {
      focused.current = true;
      closeButton.current?.focus();
    }
    function onKeyDown(event: KeyboardEvent) {
      if (event.key === "Escape" && escapeCloses && renaming === null) onClose();
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onClose, escapeCloses, renaming]);

  const watching = folders.filter(watched).length;
  const addedOnce = folders.length - watching;
  const selected =
    folders.find((folder) => folder.id === picked?.id) ?? folders[0] ?? null;
  const pickedRel = selected && picked?.id === selected.id ? picked.relPath : "";

  return (
    <div className="dialog-backdrop">
      <div
        className="dialog folder-manager"
        role="dialog"
        aria-modal="true"
        aria-labelledby="folder-manager-title"
      >
        <h2 id="folder-manager-title">Folder manager</h2>
        <p className="manager-lead">
          Choose Scan once or Watch always for the selected folder.
          <br />
          Clear a box to leave a folder out. Nothing on disk is deleted.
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
          <div className="manager-split">
            <div className="manager-list-pane">
              <div className="manager-pane-head">
                <span className="manager-pane-label">Folder list</span>
                <span className="manager-summary">
                  {formatCount(watching)} watched · {formatCount(addedOnce)} added
                  once
                </span>
              </div>
              <ul className="manager-list" aria-label="Folders you added">
                {folders.map((folder) => {
                  const glance = glanceOf(folder);
                  const isThis = selected?.id === folder.id;
                  const rootChosen = isThis && pickedRel === "";
                  return (
                    <li
                      key={folder.id}
                      className="manager-root"
                      aria-label={`${folder.name}, ${GLANCE_LABEL[glance]}`}
                      aria-current={rootChosen ? "true" : undefined}
                      tabIndex={0}
                      data-folder-name={folder.name}
                      onClick={() => setPicked({ id: folder.id, relPath: "" })}
                      onContextMenu={(event) => {
                        event.preventDefault();
                        setMenu({
                          x: event.clientX,
                          y: event.clientY,
                          name: folder.name,
                          libraryFolderId: folder.id,
                          relPath: "",
                        });
                      }}
                      onKeyDown={(event) => {
                        if (event.target !== event.currentTarget) return;
                        if (event.key === "F2") {
                          event.preventDefault();
                          setRenaming({
                            name: folder.name,
                            libraryFolderId: folder.id,
                            relPath: "",
                          });
                          return;
                        }
                        if (event.key === "Enter" || event.key === " ") {
                          event.preventDefault();
                          setPicked({ id: folder.id, relPath: "" });
                        }
                      }}
                    >
                      <div
                        className={
                          rootChosen ? "manager-root-row is-selected" : "manager-root-row"
                        }
                      >
                        <span className="manager-status-icon" title={GLANCE_LABEL[glance]}>
                          <StatusIcon glance={glance} />
                        </span>
                        <FolderGlyph />
                        <span className="manager-name" title={folder.path}>
                          {folder.name}
                        </span>
                        {glance === "timed" && <span className="manager-pace">15 min</span>}
                        {folder.scan.state === "scanning" && (
                          <span className="manager-pace">Scanning…</span>
                        )}
                        {folder.scan.state === "failed" && (
                          <span className="manager-fail" title="This folder could not be read" />
                        )}
                        <span className="folder-count">{formatCount(folder.itemCount)}</span>
                      </div>
                      {!folder.offline && (
                        <InclusionTree
                          folder={folder}
                          selectedRelPath={isThis ? pickedRel : ""}
                          onSelect={(relPath) => setPicked({ id: folder.id, relPath })}
                          onListChildren={onListChildren}
                          onSetIncluded={onSetIncluded}
                          onAskRename={(relPath, name, x, y) =>
                            setMenu({
                              x,
                              y,
                              name,
                              libraryFolderId: folder.id,
                              relPath,
                            })
                          }
                          onRenameKey={(relPath, name) =>
                            setRenaming({
                              name,
                              libraryFolderId: folder.id,
                              relPath,
                            })
                          }
                        />
                      )}
                    </li>
                  );
                })}
              </ul>
            </div>
            {selected && (
              <FolderActions
                folder={selected}
                inside={
                  pickedRel === ""
                    ? null
                    : {
                        name: nameFromRel(pickedRel),
                        path: pathInside(selected, pickedRel),
                      }
                }
                onSetWatch={onSetWatch}
                onRescan={onRescan}
                onRemove={onRemove}
              />
            )}
          </div>
        )}
        {menu &&
          createPortal(
            <TileMenu
              x={menu.x}
              y={menu.y}
              label="For this folder"
              items={[
                {
                  label: "Rename",
                  onChoose: () =>
                    setRenaming({
                      name: menu.name,
                      libraryFolderId: menu.libraryFolderId,
                      relPath: menu.relPath,
                    }),
                },
              ]}
              unavailable={null}
              onClose={() => setMenu(null)}
            />,
            document.body,
          )}
        {renaming &&
          createPortal(
            <FolderRenameDialog
              target={{
                libraryFolderId: renaming.libraryFolderId,
                relPath: renaming.relPath,
              }}
              currentName={renaming.name}
              onCancel={() => setRenaming(null)}
              onDone={(done) => {
                setRenaming(null);
                onRenamed(done);
              }}
            />,
            document.body,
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

function FolderActions({
  folder,
  inside,
  onSetWatch,
  onRescan,
  onRemove,
}: {
  folder: LibraryFolder;
  /** A folder inside `folder`. The choices below stay `folder`'s. */
  inside: { name: string; path: string } | null;
  onSetWatch: (folder: LibraryFolder, watch: boolean) => void;
  onRescan: (folder: LibraryFolder) => void;
  onRemove: (folder: LibraryFolder) => void;
}) {
  const glance = glanceOf(folder);
  const isWatched = watched(folder);
  return (
    <aside className="manager-side" role="region" aria-label="For the current folder">
      <p className="manager-current-name">{inside ? inside.name : folder.name}</p>
      <p className="manager-path">{inside ? inside.path : folder.path}</p>
      {inside && (
        <p className="manager-detail">
          Scan once, Watch always, and Remove are for {folder.name}.
        </p>
      )}
      <fieldset className="manager-modes">
        <legend>{inside ? `For ${folder.name}` : "For the current folder"}</legend>
        <div role="group" aria-label={`Setting for ${folder.name}`}>
          <label className="mode" title="Checked when you added it, and again only when you ask.">
            <input
              type="radio"
              name="folder-watch"
              checked={!isWatched}
              onChange={() => {
                if (isWatched) onSetWatch(folder, false);
              }}
            />
            <ScanOnceIcon />
            <span>Scan once</span>
          </label>
          <label
            className="mode"
            title="Kept current while Lightfolder is open. A network folder is checked every 15 minutes."
          >
            <input
              type="radio"
              name="folder-watch"
              checked={isWatched}
              onChange={() => {
                if (!isWatched) onSetWatch(folder, true);
              }}
            />
            <WatchIcon />
            <span>Watch always</span>
          </label>
          <button
            type="button"
            className="mode mode-remove"
            aria-label={`Remove ${folder.name} from library`}
            title="Forgets this folder here. Nothing on disk is deleted."
            onClick={() => onRemove(folder)}
          >
            <span className="mode-radio" aria-hidden="true" />
            <RemoveIcon />
            <span>Remove</span>
          </button>
        </div>
      </fieldset>
      <button type="button" className="manager-rescan" onClick={() => onRescan(folder)}>
        Rescan now
      </button>
      <div className="manager-status">
        <p className="manager-glance">
          {inside ? `${folder.name}: ${GLANCE_LABEL[glance]}` : GLANCE_LABEL[glance]}
        </p>
        {detailsOf(folder).map((line) => (
          <p
            key={line.text}
            className={line.alert ? "manager-detail warning" : "manager-detail"}
            role={line.alert ? "alert" : undefined}
          >
            {line.text}
          </p>
        ))}
      </div>
    </aside>
  );
}

function parentRel(relPath: string): string {
  const slash = relPath.lastIndexOf("/");
  return slash === -1 ? "" : relPath.slice(0, slash);
}

function nameFromRel(relPath: string): string {
  const slash = relPath.lastIndexOf("/");
  return slash === -1 ? relPath : relPath.slice(slash + 1);
}

/** The path on disk of a folder inside an added one. Names in `relPath` use "/". */
function pathInside(folder: LibraryFolder, relPath: string): string {
  const separator = folder.path.includes("\\") && !folder.path.includes("/") ? "\\" : "/";
  const start = folder.path.endsWith(separator) ? folder.path : folder.path + separator;
  return start + relPath.replaceAll("/", separator);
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
    <label className="include-box" onClick={(event) => event.stopPropagation()}>
      <input
        ref={box}
        type="checkbox"
        aria-label={name}
        checked={included && !partial}
        onChange={() => onChange(!included)}
      />
    </label>
  );
}

/**
 * The folders inside one that was added. Every one starts included.
 * Clearing a box leaves that folder, and everything inside it, out.
 */
function InclusionTree({
  folder,
  selectedRelPath,
  onSelect,
  onListChildren,
  onSetIncluded,
  onAskRename,
  onRenameKey,
}: {
  folder: LibraryFolder;
  /** Which folder inside this one is selected. Empty when none is. */
  selectedRelPath: string;
  onSelect: (relPath: string) => void;
  onListChildren: (folder: LibraryFolder, relPath: string) => Promise<ChildFolder[]>;
  onSetIncluded: (
    folder: LibraryFolder,
    relPath: string,
    included: boolean,
  ) => Promise<void>;
  onAskRename: (relPath: string, name: string, x: number, y: number) => void;
  onRenameKey: (relPath: string, name: string) => void;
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
    <div className="manager-children" role="tree" aria-label={`Folders inside ${folder.name}`}>
      <InclusionLevel
        relPath=""
        level={1}
        nodes={nodes}
        open={open}
        selectedRelPath={selectedRelPath}
        onExpand={(relPath) => void onExpand(relPath)}
        onToggle={(relPath, included) => void onToggle(relPath, included)}
        onSelect={onSelect}
        onAskRename={onAskRename}
        onRenameKey={onRenameKey}
      />
    </div>
  );
}

function InclusionLevel({
  relPath,
  level,
  nodes,
  open,
  selectedRelPath,
  onExpand,
  onToggle,
  onSelect,
  onAskRename,
  onRenameKey,
}: {
  relPath: string;
  level: number;
  nodes: Record<string, ChildFolder[] | "error">;
  open: Record<string, boolean>;
  selectedRelPath: string;
  onExpand: (relPath: string) => void;
  onToggle: (relPath: string, included: boolean) => void;
  onSelect: (relPath: string) => void;
  onAskRename: (relPath: string, name: string, x: number, y: number) => void;
  onRenameKey: (relPath: string, name: string) => void;
}) {
  const children = nodes[relPath];
  if (!children || children === "error") return null;
  return (
    <>
      {children.map((child) => {
        const loaded = nodes[child.relPath];
        const leaf = Array.isArray(loaded) && loaded.length === 0;
        const expanded = open[child.relPath] === true;
        const chosen = selectedRelPath === child.relPath;
        return (
          <div
            key={child.relPath}
            role="treeitem"
            aria-level={level}
            aria-current={chosen ? "true" : undefined}
          >
            <div
              className={chosen ? "manager-tree-row is-selected" : "manager-tree-row"}
              style={{ paddingLeft: (level - 1) * 16 }}
              tabIndex={0}
              onClick={(event) => {
                event.stopPropagation();
                const target = event.target as HTMLElement;
                if (target.closest(".include-box")) return;
                onSelect(child.relPath);
              }}
              onContextMenu={(event) => {
                event.preventDefault();
                event.stopPropagation();
                onAskRename(child.relPath, child.name, event.clientX, event.clientY);
              }}
              onKeyDown={(event) => {
                if (event.target !== event.currentTarget) return;
                if (event.key === "F2") {
                  event.preventDefault();
                  event.stopPropagation();
                  onRenameKey(child.relPath, child.name);
                  return;
                }
                if (event.key === "Enter" || event.key === " ") {
                  event.preventDefault();
                  event.stopPropagation();
                  onSelect(child.relPath);
                }
              }}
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
              <span className={child.included ? "include-name" : "include-name left-out"}>
                <FolderGlyph />
                <span>{child.name}</span>
              </span>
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
                selectedRelPath={selectedRelPath}
                onExpand={onExpand}
                onToggle={onToggle}
                onSelect={onSelect}
                onAskRename={onAskRename}
                onRenameKey={onRenameKey}
              />
            )}
          </div>
        );
      })}
    </>
  );
}
