import type { LibraryFolder } from "./core";
import { countOf, formatCount } from "./format";

interface FolderListProps {
  libraryFolders: LibraryFolder[];
  onRemove: (libraryFolder: LibraryFolder) => void;
}

/** The left-hand list: each library folder, then the folders inside it that hold photos or videos. */
export default function FolderList({
  libraryFolders,
  onRemove,
}: FolderListProps) {
  return (
    <nav className="folder-list" aria-label="Folders">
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
              <li key={folder.id} className="folder">
                <span className="folder-name" title={folder.relPath}>
                  {folder.relPath === ""
                    ? libraryFolder.name
                    : folder.relPath.replaceAll("/", " / ")}
                </span>
                <span className="folder-count">
                  {formatCount(folder.itemCount)}
                </span>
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
