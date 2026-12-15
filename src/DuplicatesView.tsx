import { useState } from "react";
import {
  removeDuplicateCopies,
  showInFolder,
  type DuplicateReport,
} from "./core";

interface DuplicatesViewProps {
  report: DuplicateReport;
  onClose: () => void;
  onRemoved: (sentence: string, removed?: number[]) => void;
}

/**
 * The sets a search found. One copy in each set is marked keep. Ticking
 * every copy is refused, and nothing is removed until the button is pressed.
 */
export default function DuplicatesView({ report, onClose, onRemoved }: DuplicatesViewProps) {
  const [ticked, setTicked] = useState<number[]>([]);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  const blocked = report.sets.some((set) => set.files.every((file) => ticked.includes(file.id)));

  function toggle(id: number) {
    setTicked((current) =>
      current.includes(id) ? current.filter((item) => item !== id) : [...current, id],
    );
  }

  async function onRemove() {
    if (busy || ticked.length === 0 || blocked) return;
    setBusy(true);
    try {
      const done = await removeDuplicateCopies(
        report.sets.map((set) => set.files.map((file) => file.id)),
        ticked,
      );
      onRemoved(done.sentence, done.removed);
    } catch (error) {
      setProblem(String(error));
      setBusy(false);
    }
  }

  return (
    <div className="duplicates">
      <div className="duplicates-bar">
        <h2>Duplicates</h2>
        <p>{report.sentence}</p>
        <button type="button" onClick={onClose}>
          Back
        </button>
        <button type="button" className="primary" disabled={busy || ticked.length === 0 || blocked} onClick={() => void onRemove()}>
          Move ticked to Recycle Bin or Trash
        </button>
      </div>
      {blocked && <p className="notice">One copy in each set has to stay.</p>}
      {problem && <p className="notice">{problem}</p>}
      {report.sets.length === 0 ? (
        <p>Nothing to show.</p>
      ) : (
        report.sets.map((set) => (
          <ul key={set.keepId} className="duplicate-set" aria-label={`Set ${set.keepId}`}>
            {set.files.map((file) => (
              <li key={file.id}>
                <label>
                  <input
                    type="checkbox"
                    checked={ticked.includes(file.id)}
                    onChange={() => toggle(file.id)}
                    aria-label={`Remove ${file.name}`}
                  />
                  {file.name}
                </label>
                <span>{file.folder}</span>
                <span>{file.dateMs === null ? "No date" : new Date(file.dateMs).toLocaleString()}</span>
                <span>{file.starred ? "Starred" : ""}</span>
                {file.id === set.keepId && <span>Keep</span>}
                <button type="button" onClick={() => void showInFolder(file.id)}>
                  Show in folder
                </button>
              </li>
            ))}
          </ul>
        ))
      )}
    </div>
  );
}
