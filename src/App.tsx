import { useEffect, useState } from "react";
import { getAppInfo, type AppInfo } from "./core";

export default function App() {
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

  return (
    <div className="app">
      <main className="empty-state">
        <h1>Lightfolder</h1>
        <p>No photos yet. Adding folders comes in the next version.</p>
      </main>
      <footer className="status-bar">
        {appInfo ? `Version ${appInfo.version}` : "\u00a0"}
      </footer>
    </div>
  );
}
