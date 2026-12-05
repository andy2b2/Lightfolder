import { useEffect, useRef, useState } from "react";
import type { FilterFacts, ShapeChoice } from "./core";
import {
  DATE_PRESETS,
  dateButtonLabel,
  inputToWallClock,
  presetRange,
  SIZE_STEPS,
  sizeBounds,
  sizeToStep,
  wallClockToInput,
  type DatePreset,
  type TopFilterValue,
} from "./filters";
import { formatBytes } from "./format";

interface Props {
  value: TopFilterValue;
  onChange: (next: TopFilterValue) => void;
  facts: FilterFacts | null;
}

/**
 * Date, type, size, orientation, and filename. Photos / Videos / All and
 * Starred stay where they are. Nothing here is remembered: the next time
 * the app opens, the grid is the whole library again.
 */
export default function TopFilters({ value, onChange, facts }: Props) {
  const [open, setOpen] = useState<"date" | "type" | null>(null);
  const root = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (open === null) return;
    function onPointer(event: PointerEvent) {
      if (!root.current?.contains(event.target as Node)) setOpen(null);
    }
    function onKey(event: KeyboardEvent) {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      setOpen(null);
    }
    document.addEventListener("pointerdown", onPointer);
    document.addEventListener("keydown", onKey, true);
    return () => {
      document.removeEventListener("pointerdown", onPointer);
      document.removeEventListener("keydown", onKey, true);
    };
  }, [open]);

  const [draft, setDraft] = useState(value.filename);
  useEffect(() => {
    if (draft === value.filename) return;
    const handle = window.setTimeout(() => {
      onChange({ ...value, filename: draft });
    }, 250);
    return () => window.clearTimeout(handle);
  }, [draft, value, onChange]);

  function applyDates(fromMs: number | null, toMs: number | null) {
    if (fromMs !== null && toMs !== null && fromMs > toMs) {
      onChange({ ...value, dateFromMs: toMs, dateToMs: fromMs });
      return;
    }
    onChange({ ...value, dateFromMs: fromMs, dateToMs: toMs });
  }

  function choosePreset(preset: DatePreset) {
    const range = presetRange(preset, new Date());
    applyDates(range.fromMs, range.toMs);
    setOpen(null);
  }

  const dateOn = value.dateFromMs !== null || value.dateToMs !== null;
  const typeOn = value.kinds.length > 0;
  const smallest = facts?.smallest ?? 0;
  const largest = facts?.largest ?? 0;
  const canSize = facts !== null && largest > smallest;
  const low =
    !canSize || value.sizeFrom === null
      ? 0
      : sizeToStep(value.sizeFrom, smallest, largest);
  const high =
    !canSize || value.sizeTo === null
      ? SIZE_STEPS
      : sizeToStep(value.sizeTo, smallest, largest);
  const sizeText =
    value.sizeFrom === null && value.sizeTo === null
      ? "Any size"
      : `${formatBytes(value.sizeFrom ?? smallest)} – ${formatBytes(value.sizeTo ?? largest)}`;

  function moveSize(nextLow: number, nextHigh: number) {
    const bounds = sizeBounds(nextLow, nextHigh, smallest, largest);
    onChange({
      ...value,
      sizeFrom: bounds.from,
      sizeTo: bounds.to,
    });
  }

  const typeLabel =
    value.kinds.length === 0
      ? "Type"
      : value.kinds.length === 1
        ? `Type · ${facts?.kinds.find((kind) => kind.id === value.kinds[0])?.label ?? "1"}`
        : `Type · ${value.kinds.length}`;

  return (
    <div className="top-filters" ref={root}>
      <div className="filter-pop">
        <button
          type="button"
          aria-expanded={open === "date"}
          aria-pressed={dateOn}
          title="Show files from a range of dates. The date is the one the camera wrote, or the file's modified time when it has none."
          onClick={() => setOpen(open === "date" ? null : "date")}
        >
          {dateButtonLabel(value.dateFromMs, value.dateToMs)}
        </button>
        {open === "date" && (
          <div className="filter-panel" role="group" aria-label="Date range">
            <div className="preset-row">
              {DATE_PRESETS.map((preset) => (
                <button
                  key={preset.id}
                  type="button"
                  onClick={() => choosePreset(preset.id)}
                >
                  {preset.label}
                </button>
              ))}
            </div>
            <label className="toolbar-control">
              From
              <input
                type="date"
                value={value.dateFromMs === null ? "" : wallClockToInput(value.dateFromMs)}
                onChange={(event) =>
                  applyDates(
                    event.target.value === ""
                      ? null
                      : inputToWallClock(event.target.value, false),
                    value.dateToMs,
                  )
                }
              />
            </label>
            <label className="toolbar-control">
              To
              <input
                type="date"
                value={value.dateToMs === null ? "" : wallClockToInput(value.dateToMs)}
                onChange={(event) =>
                  applyDates(
                    value.dateFromMs,
                    event.target.value === ""
                      ? null
                      : inputToWallClock(event.target.value, true),
                  )
                }
              />
            </label>
            <button
              type="button"
              disabled={!dateOn}
              onClick={() => applyDates(null, null)}
            >
              Clear dates
            </button>
          </div>
        )}
      </div>

      <div className="filter-pop">
        <button
          type="button"
          aria-expanded={open === "type"}
          aria-pressed={typeOn}
          title="Show only some kinds of file. The list is the kinds in the library."
          onClick={() => setOpen(open === "type" ? null : "type")}
        >
          {typeLabel}
        </button>
        {open === "type" && (
          <div className="filter-panel" role="group" aria-label="Kinds of file">
            {facts === null ? (
              <p>Looking through the library…</p>
            ) : facts.kinds.length === 0 ? (
              <p>No files yet.</p>
            ) : (
              facts.kinds.map((kind) => (
                <label key={kind.id} className="kind-row">
                  <input
                    type="checkbox"
                    checked={value.kinds.includes(kind.id)}
                    onChange={() => {
                      const has = value.kinds.includes(kind.id);
                      const kinds = has
                        ? value.kinds.filter((id) => id !== kind.id)
                        : [...value.kinds, kind.id];
                      onChange({ ...value, kinds });
                    }}
                  />
                  {kind.label}
                </label>
              ))
            )}
          </div>
        )}
      </div>

      <label className="toolbar-control size-filter" title={sizeText}>
        Size
        <span className="size-range">
          <input
            type="range"
            min={0}
            max={SIZE_STEPS}
            value={low}
            disabled={!canSize}
            aria-label="Smallest size"
            onChange={(event) => moveSize(Number(event.target.value), high)}
          />
          <input
            type="range"
            min={0}
            max={SIZE_STEPS}
            value={high}
            disabled={!canSize}
            aria-label="Largest size"
            onChange={(event) => moveSize(low, Number(event.target.value))}
          />
        </span>
        <span className="size-readout">{canSize ? sizeText : ""}</span>
      </label>

      <label className="toolbar-control">
        Orientation
        <select
          aria-label="Orientation"
          value={value.orientation}
          title="Landscape, portrait, or square, after the camera's turn. A file whose width is not known yet stays out."
          onChange={(event) =>
            onChange({
              ...value,
              orientation: event.target.value as ShapeChoice,
            })
          }
        >
          <option value="any">Any</option>
          <option value="landscape">Landscape</option>
          <option value="portrait">Portrait</option>
          <option value="square">Square</option>
        </select>
      </label>

      <label className="toolbar-control">
        Filename
        <input
          type="search"
          value={draft}
          spellCheck={false}
          placeholder="Any name"
          onChange={(event) => setDraft(event.target.value)}
        />
      </label>
    </div>
  );
}
