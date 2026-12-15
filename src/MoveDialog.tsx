import { useEffect, useState } from "react";
import {
  commitMove,
  previewMove,
  type MoveAsk,
  type MovePreview,
} from "./core";

/** A move the person has asked for, before the folder name is filled in. */
export type PendingMove =
  | { kind: "intoFolder"; ids: number[]; folderId: number }
  | { kind: "newFolder"; ids: number[]; suggested: string }
  | { kind: "merge"; sourceFolderId: number; destFolderId: number };

/** What a finished move, or a move that failed, reports to the window. */
export interface MoveFinished {
  sentence: string;
  /** Files that left their folder. Zero when the move did not happen. */
  moved: number;
  /** Files that were left where they were. */
  skipped: number;
}

interface MoveDialogProps {
  pending: PendingMove;
  onCancel: () => void;
  onDone: (result: MoveFinished) => void;
}

function askFor(pending: PendingMove, name: string): MoveAsk {
  if (pending.kind === "newFolder") {
    return { kind: "newFolder", ids: pending.ids, name };
  }
  if (pending.kind === "intoFolder") {
    return { kind: "intoFolder", ids: pending.ids, folderId: pending.folderId };
  }
  return {
    kind: "merge",
    sourceFolderId: pending.sourceFolderId,
    destFolderId: pending.destFolderId,
  };
}

/**
 * Shows exactly what a move will do, and waits for a yes. Nothing is
 * changed until Move is pressed.
 */
export default function MoveDialog({ pending, onCancel, onDone }: MoveDialogProps) {
  const [name, setName] = useState(pending.kind === "newFolder" ? pending.suggested : "");
  const [shown, setShown] = useState<{ name: string; preview: MovePreview } | null>(null);
  const [busy, setBusy] = useState(false);
  const preview = shown?.name === name ? shown.preview : null;

  useEffect(() => {
    let cancel = false;
    previewMove(askFor(pending, name))
      .then((next) => {
        if (!cancel) setShown({ name, preview: next });
      })
      .catch((error: unknown) => {
        if (!cancel) {
          const sentence = String(error);
          setShown({
            name,
            preview: { sentence, count: 0, renamed: 0, blocked: sentence },
          });
        }
      });
    return () => {
      cancel = true;
    };
  }, [pending, name]);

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
      const done = await commitMove(askFor(pending, name));
      onDone({ sentence: done.sentence, moved: done.moved, skipped: done.skipped });
    } catch (error) {
      onDone({ sentence: String(error), moved: 0, skipped: 0 });
    }
  }

  const blocked = preview?.blocked != null;

  return (
    <div className="dialog-backdrop">
      <form
        className="dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby="move-title"
        onSubmit={onSubmit}
      >
        <h2 id="move-title">Move files?</h2>
        {pending.kind === "newFolder" && (
          <label className="toolbar-control">
            New folder
            <input
              aria-label="New folder name"
              value={name}
              onChange={(event) => setName(event.target.value)}
              autoFocus
            />
          </label>
        )}
        <p>{preview === null ? "Checking what would change…" : preview.sentence}</p>
        <p>Nothing is changed until you choose Move.</p>
        <div className="dialog-buttons">
          <button type="button" onClick={onCancel}>
            Cancel
          </button>
          <button type="submit" className="primary" disabled={blocked || preview === null || busy}>
            Move
          </button>
        </div>
      </form>
    </div>
  );
}
