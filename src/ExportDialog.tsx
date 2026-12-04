import { useEffect, useState } from "react";
import { exportPhotos } from "./core";

interface ExportDialogProps {
  ids: number[];
  onCancel: () => void;
  onDone: (sentence: string) => void;
}

/**
 * Asks for a size and a quality, then for a folder. Nothing is written
 * until the folder is chosen. The originals are only read.
 */
export default function ExportDialog({ ids, onCancel, onDone }: ExportDialogProps) {
  const [side, setSide] = useState("1600");
  const [quality, setQuality] = useState("90");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    function onKey(event: KeyboardEvent) {
      if (event.key === "Escape") onCancel();
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onCancel]);

  async function onSubmit(event: React.FormEvent) {
    event.preventDefault();
    if (busy) return;
    const longest = Number(side);
    const level = Number(quality);
    if (!Number.isInteger(longest) || longest < 16 || longest > 3840) return;
    if (!Number.isInteger(level) || level < 1 || level > 100) return;
    setBusy(true);
    try {
      const done = await exportPhotos(ids, longest, level);
      if (done.outcome === "cancelled") onCancel();
      else onDone(done.sentence);
    } catch (error) {
      onDone(String(error));
    }
  }

  return (
    <div className="dialog-backdrop">
      <form className="dialog" role="dialog" aria-modal="true" aria-labelledby="export-title" onSubmit={onSubmit}>
        <h2 id="export-title">Export copies?</h2>
        <p>
          Smaller JPEG copies will be written into a folder you pick. An ordinary video is
          skipped. A Live Photo movie, or another short .mov, is saved as a JPEG of its first
          frame. A name already there is left as it is. The originals are not changed.
        </p>
        <label className="toolbar-control">
          Longest side
          <input aria-label="Longest side" value={side} onChange={(event) => setSide(event.target.value)} />
        </label>
        <label className="toolbar-control">
          Quality
          <input aria-label="Quality" value={quality} onChange={(event) => setQuality(event.target.value)} />
        </label>
        <p>Nothing is written until you choose the folder.</p>
        <div className="dialog-buttons">
          <button type="button" onClick={onCancel}>
            Cancel
          </button>
          <button type="submit" className="primary" disabled={busy}>
            Export
          </button>
        </div>
      </form>
    </div>
  );
}
