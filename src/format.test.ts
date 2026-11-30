import { expect, test } from "vitest";
import {
  fileManagerName,
  formatBytes,
  formatCoordinates,
  formatDateTime,
  formatDuration,
  formatExposureTime,
  formatFNumber,
  formatFocalLength,
} from "./format";

test("file sizes are shown in the unit that suits them", () => {
  expect(formatBytes(0)).toBe("0 bytes");
  expect(formatBytes(1)).toBe("1 byte");
  expect(formatBytes(850)).toBe("850 bytes");
  expect(formatBytes(1024)).toBe("1 KB");
  expect(formatBytes(12_345)).toBe("12 KB");
  expect(formatBytes(4_404_019)).toBe("4.2 MB");
  expect(formatBytes(25 * 1024 * 1024)).toBe("25 MB");
  expect(formatBytes(1024 * 1024 - 1)).toBe("1 MB");
  expect(formatBytes(1.3 * 1024 ** 3)).toBe("1.3 GB");
  expect(formatBytes(5000 * 1024 ** 4)).toBe("5000 TB");
});

test("a date taken is shown as the camera wrote it, whatever this computer's time zone", () => {
  // 12 March 2019, 14:05:09 on the camera's clock.
  const taken = Date.UTC(2019, 2, 12, 14, 5, 9);

  expect(formatDateTime(taken, "en-US")).toBe("Mar 12, 2019, 2:05:09 PM");
  expect(formatDateTime(taken, "en-GB")).toBe("12 Mar 2019, 14:05:09");
  // Midnight stays on its own day.
  expect(formatDateTime(Date.UTC(2020, 0, 1), "en-GB")).toBe(
    "1 Jan 2020, 00:00:00",
  );
});

test("video lengths are shown in minutes and seconds, with hours when needed", () => {
  expect(formatDuration(0)).toBe("0:00");
  expect(formatDuration(42_000)).toBe("0:42");
  expect(formatDuration(42_600)).toBe("0:43");
  expect(formatDuration(725_000)).toBe("12:05");
  expect(formatDuration(3_723_000)).toBe("1:02:03");
});

test("exposure settings are written the way photographers write them", () => {
  expect(formatExposureTime(1 / 250)).toBe("1/250 s");
  expect(formatExposureTime(0.005847953216374269)).toBe("1/171 s");
  expect(formatExposureTime(1 / 4)).toBe("1/4 s");
  expect(formatExposureTime(0.4)).toBe("0.4 s");
  expect(formatExposureTime(2)).toBe("2 s");
  expect(formatExposureTime(30)).toBe("30 s");

  expect(formatFNumber(2.8)).toBe("f/2.8");
  expect(formatFNumber(8)).toBe("f/8");
  expect(formatFNumber(1.75)).toBe("f/1.8");

  expect(formatFocalLength(50)).toBe("50 mm");
  expect(formatFocalLength(4.2)).toBe("4.2 mm");
});

test("a position says north or south and east or west", () => {
  expect(formatCoordinates(38.7223, -9.1393)).toBe("38.7223° N, 9.1393° W");
  expect(formatCoordinates(-33.8568, 151.2153)).toBe("33.8568° S, 151.2153° E");
});

test("the file manager is called what the system calls it", () => {
  expect(
    fileManagerName(
      "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36 Edg/141.0.0.0",
    ),
  ).toBe("Explorer");
  expect(
    fileManagerName(
      "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)",
    ),
  ).toBe("Finder");
  expect(
    fileManagerName("Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15"),
  ).toBe("folder");
});
