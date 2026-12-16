import type { ShapeChoice } from "./core";

/** How many steps the size slider uses. The ends are the exact file sizes. */
export const SIZE_STEPS = 1000;

/** The filters the top bar adds, apart from Photos / Videos / All and Starred. */
export interface TopFilterValue {
  dateFromMs: number | null;
  dateToMs: number | null;
  kinds: string[];
  sizeFrom: number | null;
  sizeTo: number | null;
  orientation: ShapeChoice;
  /**
   * A piece of a file name. The search box does not set this: it finds
   * folders and files and jumps to them. Empty means every name.
   */
  filename: string;
}

export const OPEN_TOP_FILTER: TopFilterValue = {
  dateFromMs: null,
  dateToMs: null,
  kinds: [],
  sizeFrom: null,
  sizeTo: null,
  orientation: "any",
  filename: "",
};

export type DatePreset =
  | "today"
  | "yesterday"
  | "last7"
  | "last30"
  | "thisYear"
  | "lastYear";

export const DATE_PRESETS: { id: DatePreset; label: string }[] = [
  { id: "today", label: "Today" },
  { id: "yesterday", label: "Yesterday" },
  { id: "last7", label: "Last 7 days" },
  { id: "last30", label: "Last 30 days" },
  { id: "thisYear", label: "This year" },
  { id: "lastYear", label: "Last year" },
];

/**
 * A calendar day as the core stores dates: milliseconds from the start of
 * 1970 to that clock time, with no time zone.
 */
export function wallClockStart(year: number, monthIndex: number, day: number): number {
  return Date.UTC(year, monthIndex, day, 0, 0, 0, 0);
}

export function wallClockEnd(year: number, monthIndex: number, day: number): number {
  return Date.UTC(year, monthIndex, day, 23, 59, 59, 999);
}

export interface DateBounds {
  fromMs: number;
  toMs: number;
}

/** The inclusive range a preset covers, on the computer's own calendar. */
export function presetRange(preset: DatePreset, now: Date): DateBounds {
  const year = now.getFullYear();
  const month = now.getMonth();
  const day = now.getDate();
  const shifted = (offset: number) => {
    const date = new Date(year, month, day + offset);
    return {
      year: date.getFullYear(),
      month: date.getMonth(),
      day: date.getDate(),
    };
  };
  if (preset === "today") {
    return { fromMs: wallClockStart(year, month, day), toMs: wallClockEnd(year, month, day) };
  }
  if (preset === "yesterday") {
    const when = shifted(-1);
    return {
      fromMs: wallClockStart(when.year, when.month, when.day),
      toMs: wallClockEnd(when.year, when.month, when.day),
    };
  }
  if (preset === "last7" || preset === "last30") {
    const when = shifted(preset === "last7" ? -6 : -29);
    return {
      fromMs: wallClockStart(when.year, when.month, when.day),
      toMs: wallClockEnd(year, month, day),
    };
  }
  if (preset === "lastYear") {
    return { fromMs: wallClockStart(year - 1, 0, 1), toMs: wallClockEnd(year - 1, 11, 31) };
  }
  return { fromMs: wallClockStart(year, 0, 1), toMs: wallClockEnd(year, 11, 31) };
}

/** `YYYY-MM-DD` for a wall-clock millisecond, for a date field. */
export function wallClockToInput(ms: number): string {
  const date = new Date(ms);
  const month = String(date.getUTCMonth() + 1).padStart(2, "0");
  const day = String(date.getUTCDate()).padStart(2, "0");
  return `${date.getUTCFullYear()}-${month}-${day}`;
}

/** The start or end of the calendar day a date field names, or null. */
export function inputToWallClock(value: string, end: boolean): number | null {
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(value);
  if (!match) return null;
  const year = Number(match[1]);
  const month = Number(match[2]) - 1;
  const day = Number(match[3]);
  if (month < 0 || month > 11 || day < 1 || day > 31) return null;
  return end ? wallClockEnd(year, month, day) : wallClockStart(year, month, day);
}

/** A short label for the Date button. */
export function dateButtonLabel(fromMs: number | null, toMs: number | null): string {
  if (fromMs === null && toMs === null) return "Date";
  const from = fromMs === null ? "Start" : wallClockToInput(fromMs);
  const to = toMs === null ? "End" : wallClockToInput(toMs);
  if (from === to) return from;
  return `${from} – ${to}`;
}

function logOf(size: number): number {
  return Math.log(Math.max(size, 1));
}

/** Where a file size sits on the slider. The ends are exact. */
export function sizeToStep(size: number, smallest: number, largest: number): number {
  if (largest <= smallest) return 0;
  const span = logOf(largest) - logOf(smallest);
  if (span === 0) return 0;
  const t = (logOf(size) - logOf(smallest)) / span;
  return Math.round(Math.min(1, Math.max(0, t)) * SIZE_STEPS);
}

/** The file size at a slider step. The ends are the exact library sizes. */
export function stepToSize(step: number, smallest: number, largest: number): number {
  if (step <= 0 || largest <= smallest) return smallest;
  if (step >= SIZE_STEPS) return largest;
  const span = logOf(largest) - logOf(smallest);
  return Math.round(Math.exp(logOf(smallest) + span * (step / SIZE_STEPS)));
}

/**
 * The size bounds to send. Both handles at the ends means no size filter,
 * so a library whose largest file grows does not start hiding it.
 */
export function sizeBounds(
  lowStep: number,
  highStep: number,
  smallest: number,
  largest: number,
): { from: number | null; to: number | null } {
  const low = Math.min(lowStep, highStep);
  const high = Math.max(lowStep, highStep);
  return {
    from: low <= 0 ? null : stepToSize(low, smallest, largest),
    to: high >= SIZE_STEPS ? null : stepToSize(high, smallest, largest),
  };
}
