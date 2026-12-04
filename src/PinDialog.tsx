import { useEffect, useState } from "react";
import {
  hashPin,
  newSalt,
  pinIsAcceptable,
  pinMatches,
  type StoredPin,
} from "./hidePin";

/**
 * Asks for the PIN before a hidden folder is shown again. The first time,
 * the PIN is chosen here. Nothing is unhidden until the PIN is right.
 */
export default function PinDialog({
  stored,
  folderName,
  onCancel,
  onAccept,
}: {
  /** `null` when no PIN has been chosen yet. */
  stored: StoredPin | null;
  folderName: string;
  onCancel: () => void;
  /** Called with a newly chosen PIN, or `null` when an existing one matched. */
  onAccept: (created: StoredPin | null) => void;
}) {
  const choosing = stored === null;
  const [pin, setPin] = useState("");
  const [again, setAgain] = useState("");
  const [problem, setProblem] = useState<string | null>(null);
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
    if (!pinIsAcceptable(pin)) {
      setProblem("Use 4 to 8 digits.");
      return;
    }
    setBusy(true);
    try {
      if (choosing) {
        if (pin !== again) {
          setProblem("Type the same PIN in both boxes.");
          return;
        }
        const salt = newSalt();
        onAccept({ salt, hash: await hashPin(pin, salt) });
        return;
      }
      if (await pinMatches(pin, stored)) onAccept(null);
      else setProblem("That PIN is not right.");
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="dialog-backdrop pin-dialog">
      <form
        className="dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby="pin-title"
        onSubmit={onSubmit}
      >
        <h2 id="pin-title">{choosing ? "Choose a PIN" : "Enter your PIN"}</h2>
        <p>
          {choosing
            ? `Choose a PIN to show ${folderName} again. You will need it each time you unhide a folder. It stays on this computer.`
            : `Enter your PIN to show ${folderName} again.`}
        </p>
        <label className="toolbar-control">
          PIN
          <input
            aria-label="PIN"
            type="password"
            inputMode="numeric"
            autoComplete="off"
            value={pin}
            onChange={(event) => {
              setPin(event.target.value);
              setProblem(null);
            }}
          />
        </label>
        {choosing && (
          <label className="toolbar-control">
            PIN again
            <input
              aria-label="PIN again"
              type="password"
              inputMode="numeric"
              autoComplete="off"
              value={again}
              onChange={(event) => {
                setAgain(event.target.value);
                setProblem(null);
              }}
            />
          </label>
        )}
        {problem && (
          <p className="scan-failed" role="alert">
            {problem}
          </p>
        )}
        <div className="dialog-buttons">
          <button type="button" onClick={onCancel}>
            Cancel
          </button>
          <button type="submit" className="primary" disabled={busy}>
            Unhide
          </button>
        </div>
      </form>
    </div>
  );
}
