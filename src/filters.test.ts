import { expect, test } from "vitest";
import {
  inputToWallClock,
  presetRange,
  sizeBounds,
  SIZE_STEPS,
  stepToSize,
  wallClockToInput,
} from "./filters";

test("a date preset is a calendar day, not a time zone", () => {
  const now = new Date(2026, 11, 4, 23, 30);
  const today = presetRange("today", now);
  expect(wallClockToInput(today.fromMs)).toBe("2026-12-04");
  expect(wallClockToInput(today.toMs)).toBe("2026-12-04");
  expect(today.toMs - today.fromMs).toBe(86_400_000 - 1);

  const yesterday = presetRange("yesterday", now);
  expect(wallClockToInput(yesterday.fromMs)).toBe("2026-12-03");

  const year = presetRange("thisYear", now);
  expect(wallClockToInput(year.fromMs)).toBe("2026-01-01");
  expect(wallClockToInput(year.toMs)).toBe("2026-12-31");

  const lastYear = presetRange("lastYear", now);
  expect(wallClockToInput(lastYear.fromMs)).toBe("2025-01-01");
  expect(wallClockToInput(lastYear.toMs)).toBe("2025-12-31");

  expect(inputToWallClock("2020-01-02", false)).toBe(Date.UTC(2020, 0, 2));
  expect(inputToWallClock("2020-01-02", true)).toBe(Date.UTC(2020, 0, 2, 23, 59, 59, 999));
  expect(inputToWallClock("nope", false)).toBeNull();
});

test("the size slider is logarithmic and the ends mean any size", () => {
  expect(sizeBounds(0, SIZE_STEPS, 1_000, 1_000_000_000)).toEqual({
    from: null,
    to: null,
  });
  const middle = stepToSize(SIZE_STEPS / 2, 1_000, 1_000_000);
  expect(middle).toBeGreaterThan(10_000);
  expect(middle).toBeLessThan(100_000);
  const inward = sizeBounds(SIZE_STEPS / 2, SIZE_STEPS, 1_000, 1_000_000);
  expect(inward.from).toBe(middle);
  expect(inward.to).toBeNull();
});
