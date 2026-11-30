import { mockIPC } from "@tauri-apps/api/mocks";
import { expect, test } from "vitest";
import { getViewItems } from "./core";

const view = { kind: "all" } as const;
const sort = { by: "name", descending: false } as const;

// Item numbers 1, 258, and 70,000, four bytes each, lowest byte first.
const bytes = [1, 0, 0, 0, 2, 1, 0, 0, 112, 17, 1, 0];

test("item numbers are read from raw bytes", async () => {
  mockIPC(() => new Uint8Array(bytes).buffer);

  expect([...(await getViewItems(view, sort))]).toEqual([1, 258, 70_000]);
});

test("item numbers are also read when the bytes arrive as a list of numbers", async () => {
  mockIPC(() => bytes);

  expect([...(await getViewItems(view, sort))]).toEqual([1, 258, 70_000]);
});

test("an empty view is an empty list", async () => {
  mockIPC(() => new ArrayBuffer(0));

  expect(await getViewItems(view, sort)).toHaveLength(0);
});
