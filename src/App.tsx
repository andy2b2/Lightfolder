import { useCallback, useEffect, useState } from "react";
import {
  addFolder,
  getAppInfo,
  removeLibraryFolder,
  type AppInfo,
  type LibraryFolder,
} from "./core";
import FolderList from "./FolderList";
import { countOf } from "./format";
import RemoveFolderDialog from "./RemoveFolderDialog";
import { useLibrary } from "./useLibrary";

export default function App() {
  const appInfo = useAppInfo();
  const { library, error } = useLibrary();
  const [notice, setNotice] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);
  const [removing, setRemoving] = useState<LibraryFolder | null>(null);

  async function onAddFolder() {
    setNotice(null);
    setAdding(true);
    try {
      const result = await addFolder();
      if (result.outcome === "alreadyInLibrary") {
        setNotice("That folder is already in your library.");
      }
    } catch (error) {
      setNotice(`The folder could not be added. ${String(error)}`);
    } finally {
      setAdding(false);
    }
  }

  async function onConfirmRemove() {
    if (!removing) return;
    const libraryFolderId = removing.id;
    setRemoving(null);
    setNotice(null);
    try {
      await removeLibraryFolder(libraryFolderId);
    } catch (error) {
      setNotice(`The folder could not be removed. ${String(error)}`);
    }
  }

  const onCancelRemove = useCallback(() => setRemoving(null), []);

  const libraryFolders = library?.libraryFolders ?? [];
  const folderCount = libraryFolders.reduce(
    (count, libraryFolder) => count + libraryFolder.folders.length,
    0,
  );
  const filesFoundSoFar = libraryFolders.reduce(
    (count, { scan }) =>
      scan.state === "scanning" ? count + scan.filesFound : count,
    0,
  );
  const scanning = libraryFolders.some(({ scan }) => scan.state === "scanning");

  return (
    <div className="app">
      <header className="toolbar">
        <button
          type="button"
          className="primary"
          onClick={onAddFolder}
          disabled={adding || library === null}
        >
          Add folder
        </button>
      </header>

      <div className="workspace">
        <aside className="sidebar">
          <FolderList libraryFolders={libraryFolders} onRemove={setRemoving} />
        </aside>

        <main className="content">
          {notice && (
            <p className="notice" role="status">
              {notice}
            </p>
          )}
          {error !== null ? (
            <div className="empty-state" role="alert">
              <h1>Lightfolder could not open its index</h1>
              <p>{error}</p>
            </div>
          ) : library === null ? null : libraryFolders.length === 0 ? (
            <div className="empty-state">
              <h1>No folders yet</h1>
              <p>
                Choose “Add folder” to pick a folder of photos and videos. Its
                subfolders are included.
              </p>
            </div>
          ) : (
            <div className="empty-state">
              <h1>
                {countOf(library.totalItems, "photo or video", "photos and videos")}
              </h1>
              <p>
                In {countOf(folderCount, "folder", "folders")}. Thumbnails come
                in a later version.
              </p>
            </div>
          )}
        </main>
      </div>

      <footer className="status-bar">
        <span>{library ? countOf(library.totalItems, "item", "items") : ""}</span>
        <span role="status">
          {scanning
            ? `Scanning… ${countOf(filesFoundSoFar, "file", "files")} found`
            : ""}
        </span>
        <span className="status-version">
          {appInfo ? `Version ${appInfo.version}` : ""}
        </span>
      </footer>

      {removing && (
        <RemoveFolderDialog
          libraryFolder={removing}
          onCancel={onCancelRemove}
          onConfirm={onConfirmRemove}
        />
      )}
    </div>
  );
}

function useAppInfo(): AppInfo | null {
  const [appInfo, setAppInfo] = useState<AppInfo | null>(null);

  useEffect(() => {
    let cancelled = false;
    getAppInfo()
      .then((info) => {
        if (!cancelled) setAppInfo(info);
      })
      .catch(() => {
        // The core is unreachable when the UI runs in a plain web browser
        // ("npm run dev"). The window still works; it just shows no version.
      });
    return () => {
      cancelled = true;
    };
  }, []);

  return appInfo;
}
