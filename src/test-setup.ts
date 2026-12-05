import "@testing-library/jest-dom/vitest";
import { cleanup } from "@testing-library/react";
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach } from "vitest";
import { forgetUnsavedSettings } from "./settings";
import { forgetStarNotes } from "./useItemDetails";

afterEach(() => {
  cleanup();
  // A setting changed at the end of one test must not be written during
  // the next. A star set in one test must not mark the next test's photos.
  forgetUnsavedSettings();
  forgetStarNotes();
  clearMocks();
});

// The test browser (jsdom) does no layout, so every element measures 0 by 0
// and the grid would have no room for tiles. Give the grid a fixed size.
export const GRID_SIZE = { width: 800, height: 600 };

class ResizeObserverStub {
  observe() {}
  unobserve() {}
  disconnect() {}
}
globalThis.ResizeObserver = ResizeObserverStub;

for (const [property, size] of [
  ["clientWidth", GRID_SIZE.width],
  ["clientHeight", GRID_SIZE.height],
] as const) {
  Object.defineProperty(HTMLElement.prototype, property, {
    configurable: true,
    get(this: HTMLElement) {
      return this.classList.contains("grid") ? size : 0;
    },
  });
}
