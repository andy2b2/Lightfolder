// Lightfolder's window is drawn by a web engine (WebView2 on Windows, the
// system's own on a Mac). Left alone, it behaves like a web browser in
// places: a right-click menu with "Save image as" (which would save the
// small thumbnail, not the photo), reload, back and forward, print, find,
// zoom, "view source", and dragging a picture out as a file. None of that
// belongs in the app, so the installed app turns it all off.
//
// When working on Lightfolder ("npm run tauri dev") it stays on: the web
// engine's menu is how its inspector is opened.

/** Keys with Ctrl (Cmd on a Mac) that a browser acts on and the app does not. */
const WITH_CONTROL = new Set([
  "r", // reload
  "p", // print
  "f", // find
  "g", // find again
  "u", // view source
  "s", // save the page
  "o", // open a file
  "j", // downloads
  "h", // history
  "n", // new window
  "t", // new tab
  "+", // zoom in
  "=",
  "-", // zoom out
  "_",
  "0", // zoom back
  "[", // back, on a Mac
  "]", // forward, on a Mac
]);

/** Keys a browser acts on by themselves. */
const ALONE = new Set([
  "F3", // find again
  "F5", // reload
  "F7", // move through the page with a text cursor
  "F12", // the inspector
  "BrowserBack",
  "BrowserForward",
  "BrowserRefresh",
  "BrowserSearch",
  "BrowserFavorites",
  "BrowserHome",
]);

/** Whether a key press is one a browser would act on. */
export function isBrowserShortcut(event: {
  key: string;
  ctrlKey: boolean;
  metaKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
}): boolean {
  if (ALONE.has(event.key)) return true;
  // Back and forward.
  if (event.altKey && (event.key === "ArrowLeft" || event.key === "ArrowRight")) {
    return true;
  }
  if (!(event.ctrlKey || event.metaKey)) return false;
  // The inspector and its relatives.
  if (event.shiftKey && ["i", "j", "c"].includes(event.key.toLowerCase())) {
    return true;
  }
  return WITH_CONTROL.has(event.key.toLowerCase());
}

/**
 * A drag Lightfolder started itself. Photo tiles and folder rows carry
 * `data-drag`. Everything else — a loose picture, selected words — is the
 * browser trying to drag a file out of the window.
 */
export function isAppDrag(event: Event): boolean {
  const target = event.target;
  if (!(target instanceof Element)) return false;
  const source = target.closest("[data-drag]");
  const kind = source?.getAttribute("data-drag");
  return kind === "items" || kind === "folder";
}

/**
 * Turns the browser's leftovers off in this window. Returns a function
 * that turns them back on.
 */
export function turnOffBrowserLeftovers(target: Window = window): () => void {
  const stop = (event: Event) => event.preventDefault();

  // The browser's right-click menu, everywhere. Lightfolder's own menu on
  // a tile, and on the photo in the full-window view, is drawn by the
  // window and is not affected.
  target.addEventListener("contextmenu", stop);
  // Dragging a picture, or selected words, out of the window as a file.
  // A photo tile and a folder row are draggable on purpose: that is how a
  // photo moves into another folder, and how one folder merges into another.
  const stopDrag = (event: Event) => {
    if (!isAppDrag(event)) event.preventDefault();
  };
  target.addEventListener("dragstart", stopDrag);

  const onKeyDown = (event: KeyboardEvent) => {
    if (isBrowserShortcut(event)) event.preventDefault();
  };
  // Before anything in the window sees the key.
  target.addEventListener("keydown", onKeyDown, true);

  // Ctrl with the mouse wheel zooms a web page.
  const onWheel = (event: WheelEvent) => {
    if (event.ctrlKey || event.metaKey) event.preventDefault();
  };
  target.addEventListener("wheel", onWheel, { passive: false });

  // The middle button starts a browser's "auto-scroll", and the buttons at
  // a mouse's side go back and forward.
  const onMouseButton = (event: MouseEvent) => {
    if (event.button === 1 || event.button === 3 || event.button === 4) {
      event.preventDefault();
    }
  };
  target.addEventListener("mousedown", onMouseButton);
  target.addEventListener("mouseup", onMouseButton);
  target.addEventListener("auxclick", onMouseButton);

  return () => {
    target.removeEventListener("contextmenu", stop);
    target.removeEventListener("dragstart", stopDrag);
    target.removeEventListener("keydown", onKeyDown, true);
    target.removeEventListener("wheel", onWheel);
    target.removeEventListener("mousedown", onMouseButton);
    target.removeEventListener("mouseup", onMouseButton);
    target.removeEventListener("auxclick", onMouseButton);
  };
}
