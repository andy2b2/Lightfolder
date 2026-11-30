import type { LibraryFolder, View } from "./core";
import { countOf, formatCount } from "./format";

interface FolderListProps {
  libraryFolders: LibraryFolder[];
  totalItems: number;
  /** The view the grid is showing, which is marked in the list. */
  view: View;
  onOpen: (view: View) => void;
  onRemove: (libraryFolder: LibraryFolder) => void;
}

/**
 * The left-hand list: "All photos", then each library folder with the
 * folders inside it that hold photos or videos. Clicking a row shows it in
 * the grid.
 */
export default function FolderList({
  libraryFolders,
  totalItems,
  view,
  onOpen,
  onRemove,
}: FolderListProps) {
  if (libraryFolders.length === 0) return null;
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
      {libraryFolders.map((libraryFolder) => (
        <section key={libraryFolder.id} aria-label={libraryFolder.name}>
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
          <ul>
            {libraryFolder.folders.map((folder) => (
              <li key={folder.id}>
                <button
                  type="button"
                  className="folder"
                  aria-current={
                    view.kind === "folder" && view.folderId === folder.id
                      ? "true"
                      : undefined
                  }
                  onClick={() => onOpen({ kind: "folder", folderId: folder.id })}
                >
                  <span className="folder-name" title={folder.relPath}>
                    {folder.relPath === ""
                      ? libraryFolder.name
                      : folder.relPath.replaceAll("/", " / ")}
                  </span>
                  <span className="folder-count">
                    {formatCount(folder.itemCount)}
                  </span>
                </button>
              </li>
            ))}
          </ul>
        </section>
      ))}
    </nav>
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
