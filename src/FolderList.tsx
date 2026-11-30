import { useMemo, useState } from "react";
import type { Folder, LibraryFolder, View } from "./core";
import {
  folderTree,
  foldersByDate,
  type ListedFolder,
  type TreeNode,
} from "./folderViews";
import { countOf, formatCount } from "./format";

/** The two ways the folders can be listed. */
type Listing = "date" | "tree";

const LISTINGS: { listing: Listing; label: string; title: string }[] = [
  {
    listing: "date",
    label: "By date",
    title: "One list of every folder, grouped by year, newest first",
  },
  {
    listing: "tree",
    label: "Tree",
    title: "Folders inside one another, as they are on disk",
  },
];

/** How far each level of the tree is set in from the one above, in pixels. */
const TREE_INDENT = 14;

interface FolderListProps {
  libraryFolders: LibraryFolder[];
  totalItems: number;
  /** The view the grid is showing, which is marked in the list. */
  view: View;
  onOpen: (view: View) => void;
  onRemove: (libraryFolder: LibraryFolder) => void;
}

/**
 * The left-hand list: "All photos", then the folders that hold photos or
 * videos, either by date or as a tree. Clicking a folder shows it in the
 * grid.
 */
export default function FolderList({
  libraryFolders,
  totalItems,
  view,
  onOpen,
  onRemove,
}: FolderListProps) {
  const [listing, setListing] = useState<Listing>("date");
  // Rows of the tree that have been closed. Everything starts open.
  const [closed, setClosed] = useState<ReadonlySet<string>>(new Set());

  if (libraryFolders.length === 0) return null;

  const openFolderId = view.kind === "folder" ? view.folderId : null;
  const openFolder = (folder: Folder) =>
    onOpen({ kind: "folder", folderId: folder.id });
  const toggle = (key: string) =>
    setClosed((previous) => {
      const next = new Set(previous);
      if (!next.delete(key)) next.add(key);
      return next;
    });

  return (
    <nav className="folder-list" aria-label="Folders">
      <button
        type="button"
        className="folder all-photos"
        aria-current={view.kind === "all" ? "true" : undefined}
        onClick={() => onOpen({ kind: "all" })}
      >
        <span className="folder-name">All photos</span>
        <span className="folder-count">{formatCount(totalItems)}</span>
      </button>
      <div
        className="folder-listings"
        role="group"
        aria-label="How folders are listed"
      >
        {LISTINGS.map((option) => (
          <button
            key={option.listing}
            type="button"
            title={option.title}
            aria-pressed={listing === option.listing}
            onClick={() => setListing(option.listing)}
          >
            {option.label}
          </button>
        ))}
      </div>
      {listing === "date" ? (
        <FoldersByDate
          libraryFolders={libraryFolders}
          openFolderId={openFolderId}
          onOpen={openFolder}
          onRemove={onRemove}
        />
      ) : (
        libraryFolders.map((libraryFolder) => (
          <section key={libraryFolder.id} aria-label={libraryFolder.name}>
            <LibraryFolderHeader
              libraryFolder={libraryFolder}
              onRemove={onRemove}
            />
            <FolderTree
              libraryFolder={libraryFolder}
              openFolderId={openFolderId}
              closed={closed}
              onOpen={openFolder}
              onToggle={toggle}
            />
          </section>
        ))
      )}
    </nav>
  );
}

interface FoldersByDateProps {
  libraryFolders: LibraryFolder[];
  openFolderId: number | null;
  onOpen: (folder: Folder) => void;
  onRemove: (libraryFolder: LibraryFolder) => void;
}

function FoldersByDate({
  libraryFolders,
  openFolderId,
  onOpen,
  onRemove,
}: FoldersByDateProps) {
  const groups = useMemo(() => foldersByDate(libraryFolders), [libraryFolders]);
  return (
    <div className="by-date">
      {/* This list mixes the folders of every library folder, so the
          library folders themselves, with how their scan is going and the
          way to remove them, are listed first. */}
      <section aria-label="Library folders">
        {libraryFolders.map((libraryFolder) => (
          <LibraryFolderHeader
            key={libraryFolder.id}
            libraryFolder={libraryFolder}
            onRemove={onRemove}
          />
        ))}
      </section>
      {groups.map(({ year, folders }) => {
        const heading = year === null ? "No date" : String(year);
        return (
          <section key={heading} aria-label={heading}>
            <h2 className="year-heading">{heading}</h2>
            <ul>
              {folders.map((listed) => (
                <li key={listed.folder.id}>
                  <FolderButton
                    listed={listed}
                    open={listed.folder.id === openFolderId}
                    onOpen={onOpen}
                  />
                </li>
              ))}
            </ul>
          </section>
        );
      })}
    </div>
  );
}

interface FolderTreeProps {
  libraryFolder: LibraryFolder;
  openFolderId: number | null;
  closed: ReadonlySet<string>;
  onOpen: (folder: Folder) => void;
  onToggle: (key: string) => void;
}

function FolderTree({ libraryFolder, ...rest }: FolderTreeProps) {
  const nodes = useMemo(() => folderTree(libraryFolder), [libraryFolder]);
  if (nodes.length === 0) return null;
  return <TreeRows nodes={nodes} depth={0} {...rest} />;
}

interface TreeRowsProps extends Omit<FolderTreeProps, "libraryFolder"> {
  nodes: TreeNode[];
  depth: number;
}

function TreeRows({ nodes, depth, ...rest }: TreeRowsProps) {
  const { openFolderId, closed, onOpen, onToggle } = rest;
  const indent = { paddingLeft: 8 + depth * TREE_INDENT };
  return (
    <ul>
      {nodes.map((node) => {
        const hasChildren = node.children.length > 0;
        const expanded = hasChildren && !closed.has(node.key);
        const arrow = expanded ? "▾" : "▸";
        return (
          <li key={node.key}>
            {node.folder === null ? (
              // A folder that only holds other folders: there is nothing
              // of its own to show, so clicking it opens or closes it.
              <button
                type="button"
                className="tree-row tree-branch"
                style={indent}
                title={node.path}
                aria-expanded={expanded}
                onClick={() => onToggle(node.key)}
              >
                <span className="tree-arrow" aria-hidden="true">
                  {arrow}
                </span>
                <span className="folder-name">{node.name}</span>
              </button>
            ) : (
              <div className="tree-row" style={indent}>
                {hasChildren ? (
                  <button
                    type="button"
                    className="tree-arrow"
                    aria-expanded={expanded}
                    aria-label={`Folders inside ${node.name}`}
                    onClick={() => onToggle(node.key)}
                  >
                    {arrow}
                  </button>
                ) : (
                  <span className="tree-arrow" aria-hidden="true" />
                )}
                <FolderButton
                  listed={{
                    folder: node.folder,
                    name: node.name,
                    path: node.path,
                  }}
                  open={node.folder.id === openFolderId}
                  onOpen={onOpen}
                />
              </div>
            )}
            {expanded && (
              <TreeRows nodes={node.children} depth={depth + 1} {...rest} />
            )}
          </li>
        );
      })}
    </ul>
  );
}

interface FolderButtonProps {
  listed: ListedFolder;
  /** Whether the grid is showing this folder. */
  open: boolean;
  onOpen: (folder: Folder) => void;
}

function FolderButton({ listed, open, onOpen }: FolderButtonProps) {
  return (
    <button
      type="button"
      className="folder"
      aria-current={open ? "true" : undefined}
      onClick={() => onOpen(listed.folder)}
    >
      <span className="folder-name" title={listed.path}>
        {listed.name}
      </span>
      <span className="folder-count">
        {formatCount(listed.folder.itemCount)}
      </span>
    </button>
  );
}

interface LibraryFolderHeaderProps {
  libraryFolder: LibraryFolder;
  onRemove: (libraryFolder: LibraryFolder) => void;
}

function LibraryFolderHeader({
  libraryFolder,
  onRemove,
}: LibraryFolderHeaderProps) {
  return (
    <>
      <header className="library-folder">
        <span className="folder-name" title={libraryFolder.path}>
          {libraryFolder.name}
        </span>
        <span className="folder-count">
          {formatCount(libraryFolder.itemCount)}
        </span>
        <button
          type="button"
          className="icon-button"
          title="Remove from library"
          aria-label={`Remove ${libraryFolder.name} from library`}
          onClick={() => onRemove(libraryFolder)}
        >
          ×
        </button>
      </header>
      <ScanLine libraryFolder={libraryFolder} />
    </>
  );
}

function ScanLine({ libraryFolder }: { libraryFolder: LibraryFolder }) {
  const { scan } = libraryFolder;
  if (scan.state === "scanning") {
    return (
      <p className="scan-line">
        Scanning… {countOf(scan.filesFound, "file", "files")} found
      </p>
    );
  }
  if (scan.state === "failed") {
    return (
      <p className="scan-line scan-failed" role="alert">
        This folder could not be read. {scan.message}
      </p>
    );
  }
  if (libraryFolder.itemCount === 0) {
    return <p className="scan-line">No photos or videos found.</p>;
  }
  return null;
}
