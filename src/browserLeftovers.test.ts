import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { isAppDrag, isBrowserShortcut, turnOffBrowserLeftovers } from "./browserLeftovers";

function key(
  key: string,
  held: Partial<Pick<KeyboardEvent, "ctrlKey" | "metaKey" | "altKey" | "shiftKey">> = {},
) {
  return { key, ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, ...held };
}

describe("browser shortcuts", () => {
  it.each([
    ["reload", key("F5")],
    ["reload", key("r", { ctrlKey: true })],
    ["reload on a Mac", key("r", { metaKey: true })],
    ["reload, skipping what is kept", key("R", { ctrlKey: true, shiftKey: true })],
    ["back", key("ArrowLeft", { altKey: true })],
    ["forward", key("ArrowRight", { altKey: true })],
    ["back on a Mac", key("[", { metaKey: true })],
    ["forward on a Mac", key("]", { metaKey: true })],
    ["the keyboard's own Back key", key("BrowserBack")],
    ["print", key("p", { ctrlKey: true })],
    ["find", key("f", { ctrlKey: true })],
    ["find again", key("g", { ctrlKey: true })],
    ["find again", key("F3")],
    ["zoom in", key("+", { ctrlKey: true })],
    ["zoom in without Shift", key("=", { ctrlKey: true })],
    ["zoom out", key("-", { ctrlKey: true })],
    ["zoom back", key("0", { ctrlKey: true })],
    ["view source", key("u", { ctrlKey: true })],
    ["save the page", key("s", { ctrlKey: true })],
    ["the inspector", key("F12")],
    ["the inspector", key("I", { ctrlKey: true, shiftKey: true })],
  ])("counts %s as the browser's", (_what, press) => {
    expect(isBrowserShortcut(press)).toBe(true);
  });

  it.each([
    ["select all", key("a", { ctrlKey: true })],
    ["copy", key("c", { ctrlKey: true })],
    ["moving through the grid", key("ArrowLeft")],
    ["moving through the grid", key("PageDown")],
    ["typing", key("r")],
    ["typing", key("f")],
    ["leaving a dialog", key("Escape")],
    ["full screen", key("F11")],
  ])("leaves %s to the app", (_what, press) => {
    expect(isBrowserShortcut(press)).toBe(false);
  });
});

describe("with the browser's leftovers turned off", () => {
  let turnBackOn: () => void;
  beforeEach(() => {
    turnBackOn = turnOffBrowserLeftovers();
  });
  afterEach(() => turnBackOn());

  function stopped(event: Event, on: Element = document.body) {
    return !on.dispatchEvent(event);
  }
  const press = (key: string, held: KeyboardEventInit = {}) =>
    new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...held });
  const mouse = (kind: string, init: MouseEventInit = {}) =>
    new MouseEvent(kind, { bubbles: true, cancelable: true, ...init });

  it("shows no browser menu on a right-click, anywhere", () => {
    expect(stopped(mouse("contextmenu", { button: 2 }))).toBe(true);
    const picture = document.body.appendChild(document.createElement("img"));
    expect(stopped(mouse("contextmenu", { button: 2 }), picture)).toBe(true);
    picture.remove();
  });

  it("lets nothing be dragged out of the window, except a photo or a folder", () => {
    expect(stopped(new Event("dragstart", { bubbles: true, cancelable: true }))).toBe(true);
    const picture = document.body.appendChild(document.createElement("img"));
    expect(stopped(new Event("dragstart", { bubbles: true, cancelable: true }), picture)).toBe(
      true,
    );
    picture.remove();

    const tile = document.body.appendChild(document.createElement("div"));
    tile.dataset.drag = "items";
    expect(stopped(new Event("dragstart", { bubbles: true, cancelable: true }), tile)).toBe(
      false,
    );
    const inside = tile.appendChild(document.createElement("img"));
    expect(stopped(new Event("dragstart", { bubbles: true, cancelable: true }), inside)).toBe(
      false,
    );
    tile.remove();

    const folder = document.body.appendChild(document.createElement("button"));
    folder.dataset.drag = "folder";
    expect(stopped(new Event("dragstart", { bubbles: true, cancelable: true }), folder)).toBe(
      false,
    );
    folder.remove();
  });

  it("recognises a photo or folder drag, and not a loose picture", () => {
    const tile = document.body.appendChild(document.createElement("div"));
    tile.dataset.drag = "items";
    const picture = tile.appendChild(document.createElement("img"));
    const event = new Event("dragstart", { bubbles: true, cancelable: true });
    picture.dispatchEvent(event);
    expect(isAppDrag(event)).toBe(true);
    expect(event.defaultPrevented).toBe(false);
    tile.remove();

    const loose = document.body.appendChild(document.createElement("img"));
    const other = new Event("dragstart", { bubbles: true, cancelable: true });
    loose.dispatchEvent(other);
    expect(isAppDrag(other)).toBe(false);
    expect(other.defaultPrevented).toBe(true);
    loose.remove();
  });

  it("stops reload, print, find, and zoom keys, and leaves the app's keys", () => {
    expect(stopped(press("F5"))).toBe(true);
    expect(stopped(press("p", { ctrlKey: true }))).toBe(true);
    expect(stopped(press("f", { metaKey: true }))).toBe(true);
    expect(stopped(press("=", { ctrlKey: true }))).toBe(true);
    expect(stopped(press("a", { ctrlKey: true }))).toBe(false);
    expect(stopped(press("PageDown"))).toBe(false);
  });

  it("stops zooming with the mouse wheel, and leaves scrolling", () => {
    const wheel = (init: WheelEventInit) =>
      new WheelEvent("wheel", { bubbles: true, cancelable: true, deltaY: 100, ...init });
    expect(stopped(wheel({ ctrlKey: true }))).toBe(true);
    expect(stopped(wheel({}))).toBe(false);
  });

  it("stops the middle and side mouse buttons, and leaves the others", () => {
    expect(stopped(mouse("mousedown", { button: 1 }))).toBe(true);
    expect(stopped(mouse("mouseup", { button: 3 }))).toBe(true);
    expect(stopped(mouse("mouseup", { button: 4 }))).toBe(true);
    expect(stopped(mouse("mousedown", { button: 0 }))).toBe(false);
    expect(stopped(mouse("mousedown", { button: 2 }))).toBe(false);
  });

  it("can be turned back on", () => {
    turnBackOn();
    expect(stopped(mouse("contextmenu", { button: 2 }))).toBe(false);
    expect(stopped(press("F5"))).toBe(false);
  });
});
