const numberFormat = new Intl.NumberFormat();

/** 51204 becomes "51,204" (or the local equivalent). */
export function formatCount(count: number): string {
  return numberFormat.format(count);
}

/** "1 item", "2 items", "51,204 items". */
export function countOf(count: number, one: string, many: string): string {
  return `${formatCount(count)} ${count === 1 ? one : many}`;
}

/** At most one figure after the point, and none if it would be a zero. */
function short(value: number): string {
  return String(Math.round(value * 10) / 10);
}

/** A file size: "850 bytes", "12 KB", "4.2 MB", "1.3 GB". */
export function formatBytes(bytes: number): string {
  if (bytes < 1024) return countOf(bytes, "byte", "bytes");
  const units = ["KB", "MB", "GB", "TB"];
  let value = bytes / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  // Rounding can reach the next unit: 1023.99 KB is shown as 1 MB.
  if (Math.round(value * 10) / 10 >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value < 10 ? short(value) : Math.round(value)} ${units[unit]}`;
}

/**
 * A date and time of day kept the way the core keeps dates taken:
 * milliseconds from the start of 1970 to what the clock on the wall
 * showed, with no time zone. "Mar 12, 2019, 2:05:09 PM", or the local
 * equivalent.
 */
export function formatDateTime(wallClockMs: number, locale?: string): string {
  // Reading the number as universal time gives back exactly the date and
  // time of day that were written down.
  return new Intl.DateTimeFormat(locale, {
    dateStyle: "medium",
    timeStyle: "medium",
    timeZone: "UTC",
  }).format(wallClockMs);
}

/** A video's length: "0:42", "12:05", "1:02:03". */
export function formatDuration(milliseconds: number): string {
  const total = Math.round(milliseconds / 1000);
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  const seconds = String(total % 60).padStart(2, "0");
  return hours > 0
    ? `${hours}:${String(minutes).padStart(2, "0")}:${seconds}`
    : `${minutes}:${seconds}`;
}

/** How long the shutter was open: "1/250 s", "0.4 s", "30 s". */
export function formatExposureTime(seconds: number): string {
  // Photographers write short times as a fraction and long ones plainly.
  return seconds < 0.3
    ? `1/${Math.round(1 / seconds)} s`
    : `${short(seconds)} s`;
}

/** The lens opening: "f/2.8", "f/8". */
export function formatFNumber(fNumber: number): string {
  return `f/${short(fNumber)}`;
}

/** "50 mm", "4.2 mm". */
export function formatFocalLength(millimetres: number): string {
  return `${short(millimetres)} mm`;
}

/** A place on the globe: "38.7223° N, 9.1393° W". */
export function formatCoordinates(latitude: number, longitude: number): string {
  const part = (degrees: number, positive: string, negative: string) =>
    `${Math.abs(degrees).toFixed(4)}° ${degrees < 0 ? negative : positive}`;
  return `${part(latitude, "N", "S")}, ${part(longitude, "E", "W")}`;
}

/**
 * What the computer's file manager is called: "Explorer" on Windows and
 * "Finder" on a Mac. Elsewhere (Linux, where Lightfolder is only worked
 * on) it is plainly "folder", as in "Show in folder".
 */
export function fileManagerName(userAgent: string = navigator.userAgent): string {
  if (/Windows/i.test(userAgent)) return "Explorer";
  if (/Mac/i.test(userAgent)) return "Finder";
  return "folder";
}
