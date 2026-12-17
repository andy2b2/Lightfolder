import { useEffect, useRef, useState } from "react";
import { getBackgroundLimits, type BackgroundLimits } from "./core";
import { remember } from "./settings";

interface SettingsDialogProps {
  onClose: () => void;
}

/** Shown if the allowance cannot be fetched. The same numbers a new window uses. */
const USUAL: BackgroundLimits = {
  processors: 2,
  memoryMb: 512,
  maxProcessors: 8,
  minMemoryMb: 256,
  maxMemoryMb: 2048,
  unlimited: false,
};

function memoryLabel(mb: number): string {
  if (mb >= 1024 && mb % 1024 === 0) return `${mb / 1024} GB`;
  return `${mb} MB`;
}

/**
 * How hard thumbnail making, scans, and reading details may work.
 * The choice is remembered with the other window settings.
 */
export default function SettingsDialog({ onClose }: SettingsDialogProps) {
  const closeButton = useRef<HTMLButtonElement>(null);
  const [limits, setLimits] = useState<BackgroundLimits | null>(null);

  useEffect(() => {
    closeButton.current?.focus();
    function onKeyDown(event: KeyboardEvent) {
      if (event.key === "Escape") onClose();
    }
    window.addEventListener("keydown", onKeyDown);
    let cancelled = false;
    getBackgroundLimits()
      .then((next) => {
        if (!cancelled) setLimits(next);
      })
      .catch(() => {
        if (!cancelled) setLimits(USUAL);
      });
    return () => {
      cancelled = true;
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [onClose]);

  return (
    <div className="dialog-backdrop">
      <div
        className="dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby="settings-title"
      >
        <h2 id="settings-title">Settings</h2>
        <p>Background work</p>
        {limits && (
          <>
            <div className="limit-row">
              <label htmlFor="work-processors">Processors</label>
              <input
                id="work-processors"
                type="range"
                min={1}
                max={Math.max(1, limits.maxProcessors)}
                step={1}
                value={limits.processors}
                disabled={limits.unlimited}
                onChange={(event) => {
                  const processors = Number(event.target.value);
                  setLimits({ ...limits, processors });
                  remember("workProcessors", processors);
                }}
              />
              <span className="limit-value">{limits.processors}</span>
            </div>
            <div className="limit-row">
              <label htmlFor="work-memory">Memory</label>
              <input
                id="work-memory"
                type="range"
                min={limits.minMemoryMb}
                max={Math.max(limits.minMemoryMb, limits.maxMemoryMb)}
                step={64}
                value={limits.memoryMb}
                disabled={limits.unlimited}
                onChange={(event) => {
                  const memoryMb = Number(event.target.value);
                  setLimits({ ...limits, memoryMb });
                  remember("workMemoryMb", memoryMb);
                }}
              />
              <span className="limit-value">{memoryLabel(limits.memoryMb)}</span>
            </div>
            <label className="limit-check">
              <input
                type="checkbox"
                checked={limits.unlimited}
                onChange={(event) => {
                  const unlimited = event.target.checked;
                  setLimits({ ...limits, unlimited });
                  remember("workUnlimited", unlimited);
                }}
              />
              No limits
            </label>
          </>
        )}
        <p>
          {limits?.unlimited
            ? "Indexing and thumbnails use the whole computer."
            : "Thumbnails, scans, and details use these."}
        </p>
        <p>Photos on screen still go first.</p>
        <p>Photos and videos are not changed.</p>
        <div className="dialog-buttons">
          <button type="button" ref={closeButton} onClick={onClose}>
            Close
          </button>
        </div>
      </div>
    </div>
  );
}
