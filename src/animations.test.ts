import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import {
  itemsPlaying,
  MOST_PLAYING,
  usePlaying,
  WAIT_BEFORE_PLAYING_MS,
} from "./animations";

beforeEach(() => {
  vi.useFakeTimers();
});
afterEach(() => {
  vi.useRealTimers();
});

const pass = (ms: number) => act(() => vi.advanceTimersByTime(ms));
let nextId = 1;
/** A tile of an item of its own. */
const tile = (wanted: boolean) => {
  const id = nextId++;
  return renderHook(({ wanted }) => usePlaying(wanted, id), {
    initialProps: { wanted },
  });
};

test("a tile plays only after it has been on screen a moment", () => {
  const { result } = tile(true);
  expect(result.current).toBe(false);

  pass(WAIT_BEFORE_PLAYING_MS - 1);
  expect(result.current).toBe(false);

  pass(1);
  expect(result.current).toBe(true);
});

test("a tile that scrolls past never starts, and one that leaves stops at once", () => {
  const { result, rerender } = tile(true);
  pass(WAIT_BEFORE_PLAYING_MS - 1);
  rerender({ wanted: false });
  pass(WAIT_BEFORE_PLAYING_MS * 2);
  expect(result.current).toBe(false);

  // Back on screen, it waits its moment again from the start.
  rerender({ wanted: true });
  pass(WAIT_BEFORE_PLAYING_MS - 1);
  expect(result.current).toBe(false);
  pass(1);
  expect(result.current).toBe(true);

  rerender({ wanted: false });
  expect(result.current).toBe(false);
});

test("the items that have a place can be named, for the core to be told", () => {
  const first = renderHook(() => usePlaying(true, 501));
  const second = renderHook(() => usePlaying(true, 502));
  renderHook(() => usePlaying(false, 503));
  expect(itemsPlaying()).toEqual([]);

  pass(WAIT_BEFORE_PLAYING_MS);
  expect(itemsPlaying()).toEqual([501, 502]);

  first.unmount();
  expect(itemsPlaying()).toEqual([502]);
  second.unmount();
  expect(itemsPlaying()).toEqual([]);
});

test("a tile that holds no moving picture never plays", () => {
  const { result } = tile(false);
  pass(WAIT_BEFORE_PLAYING_MS * 10);
  expect(result.current).toBe(false);
});

test("no more than so many play at once, and those waiting take the places given back, longest wait first", () => {
  const tiles = Array.from({ length: MOST_PLAYING + 3 }, () => {
    const one = tile(true);
    // Each a little after the one before.
    pass(1);
    return one;
  });
  pass(WAIT_BEFORE_PLAYING_MS);
  const playing = () => tiles.map((one) => one.result.current);

  expect(playing()).toEqual([
    ...Array<boolean>(MOST_PLAYING).fill(true),
    false,
    false,
    false,
  ]);

  // Two leave the screen, one of them for good.
  tiles[0].rerender({ wanted: false });
  tiles[5].unmount();
  act(() => {});

  // (The tile that is gone still says what it said last.)
  const stillThere = playing().filter((_, index) => index !== 5);
  expect(stillThere.filter(Boolean)).toHaveLength(MOST_PLAYING);
  expect(playing().slice(MOST_PLAYING)).toEqual([true, true, false]);
  expect(tiles[0].result.current).toBe(false);

  // A tile that gave up waiting is not handed a place later.
  tiles[MOST_PLAYING + 2].unmount();
  tiles[1].unmount();
  act(() => {});
  const late = tile(true);
  pass(WAIT_BEFORE_PLAYING_MS);
  expect(late.result.current).toBe(true);

  // With everything gone, every place is free again.
  for (const one of [...tiles, late]) one.unmount();
  const fresh = Array.from({ length: MOST_PLAYING }, () => tile(true));
  pass(WAIT_BEFORE_PLAYING_MS);
  expect(fresh.every((one) => one.result.current)).toBe(true);
  for (const one of fresh) one.unmount();
});
