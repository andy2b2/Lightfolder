import { useEffect, useState } from "react";
import {
  commitBatchRename,
  previewBatchRename,
  type BatchPreview,
  type NamePiece,
} from "./core";

interface BatchDialogProps {
  ids: number[];
  onCancel: () => void;
  onDone: (sentence: string) => void;
}

const START: NamePiece[] = [
  { kind: "text", text: "" },
  { kind: "date" },
  { kind: "text", text: "_" },
  { kind: "counter" },
];

function pieceLabel(piece: NamePiece): string {
  if (piece.kind === "date") return "Date taken";
  if (piece.kind === "counter") return "Number";
  if (piece.kind === "original") return "Original name";
  return "Text";
}

/**
 * Shows the old name and the new name of every selected file, and waits
 * for a yes. A flagged name has to be fixed first. Nothing is renamed
 * until Rename is pressed.
 */
export default function BatchDialog({ ids, onCancel, onDone }: BatchDialogProps) {
  const [pieces, setPieces] = useState<NamePiece[]>(START);
  const [shown, setShown] = useState<{ key: string; preview: BatchPreview } | null>(null);
  const [busy, setBusy] = useState(false);
  const key = JSON.stringify(pieces);

  useEffect(() => {
    let cancel = false;
    previewBatchRename(ids, pieces)
      .then((next) => {
        if (!cancel) setShown({ key, preview: next });
      })
      .catch((error: unknown) => {
        if (!cancel) {
          const sentence = String(error);
          setShown({ key, preview: { rows: [], sentence, blocked: sentence } });
        }
      });
    return () => {
      cancel = true;
    };
  }, [ids, pieces, key]);

  useEffect(() => {
    function onKey(event: KeyboardEvent) {
      if (event.key === "Escape") onCancel();
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onCancel]);

  async function onSubmit(event: React.FormEvent) {
    event.preventDefault();
    if (busy || preview === null || preview.blocked !== null) return;
    setBusy(true);
    try {
      const done = await commitBatchRename(ids, pieces);
      onDone(done.sentence);
    } catch (error) {
      onDone(String(error));
    }
  }

  const preview = shown?.key === key ? shown.preview : null;
  const blocked = preview?.blocked != null;

  return (
    <div className="dialog-backdrop">
      <form
        className="dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby="batch-title"
        onSubmit={onSubmit}
      >
        <h2 id="batch-title">Rename these files?</h2>
        <ul className="batch-pieces">
          {pieces.map((piece, index) => (
            <li key={index}>
              {piece.kind === "text" ? (
                <input
                  aria-label={`Text ${index + 1}`}
                  value={piece.text}
                  onChange={(event) => {
                    const text = event.target.value;
                    setPieces((current) =>
                      current.map((item, at) => (at === index ? { kind: "text", text } : item)),
                    );
                  }}
                />
              ) : (
                <span>{pieceLabel(piece)}</span>
              )}
              <button
                type="button"
                onClick={() => setPieces((current) => current.filter((_, at) => at !== index))}
              >
                Remove
              </button>
            </li>
          ))}
        </ul>
        <div className="dialog-buttons">
          <button type="button" onClick={() => setPieces((current) => [...current, { kind: "text", text: "" }])}>
            Add text
          </button>
          <button type="button" onClick={() => setPieces((current) => [...current, { kind: "date" }])}>
            Add date
          </button>
          <button type="button" onClick={() => setPieces((current) => [...current, { kind: "counter" }])}>
            Add number
          </button>
          <button type="button" onClick={() => setPieces((current) => [...current, { kind: "original" }])}>
            Add original name
          </button>
        </div>
        <table>
          <tbody>
            {(preview?.rows ?? []).map((row) => (
              <tr key={row.id}>
                <td>{row.oldName}</td>
                <td>{row.newName}</td>
                <td>{row.problem ?? ""}</td>
              </tr>
            ))}
          </tbody>
        </table>
        <p>{preview === null ? "Checking what would change…" : preview.sentence}</p>
        <p>Nothing is changed until you choose Rename.</p>
        <div className="dialog-buttons">
          <button type="button" onClick={onCancel}>
            Cancel
          </button>
          <button type="submit" className="primary" disabled={blocked || preview === null || busy}>
            Rename
          </button>
        </div>
      </form>
    </div>
  );
}
