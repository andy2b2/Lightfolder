// Tests of the grid inside the whole app, against a stand-in core.
// The grid is given a fixed 800 by 600 pixel area; see `test-setup.ts`.

import { emit } from "@tauri-apps/api/event";
import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { expect, test, vi } from "vitest";
import { MOST_PLAYING, WAIT_BEFORE_PLAYING_MS } from "./animations";
import App from "./App";
import { turnOffBrowserLeftovers } from "./browserLeftovers";
import { OPEN_FILTER, type Library } from "./core";
import { endDrag } from "./dragging";
import { gridRenderCount } from "./gridRenders";
import { callsTo, fakeCore, type FakeCore } from "./testing/fakeCore";

/** A date in the given year, for the folder list to group by. */
const during = (year: number) => Date.UTC(year, 2, 12, 14);

/** 50,000 items, in a folder of 12 and a folder of 49,988. */
const bigLibrary: Library = {
  totalItems: 50_000,
  libraryFolders: [
    {
      id: 1,
      path: "/Users/me/Pictures",
      name: "Pictures",
      itemCount: 50_000,
      scan: { state: "done" },
      folders: [
        {
          id: 11,
          relPath: "2018/Skiing",
          itemCount: 12,
          dateMs: during(2018),
        },
        {
          id: 12,
          relPath: "2019/Lisbon",
          itemCount: 49_988,
          dateMs: during(2019),
        },
      ],
    },
  ],
};

/**
 * Opens the app. It opens sorted by date taken, and the stand-in core's
 * items were taken in name order, so the tiles are in name order too.
 */
async function openApp(library: Library = bigLibrary) {
  const core = fakeCore(library);
  render(<App />);
  const grid = await screen.findByRole("listbox", {
    name: "Photos and videos",
  });
  await waitForNames();
  return { core, grid };
}

const tiles = () =>
  within(screen.getByRole("listbox")).queryAllByRole("option");
const tileNames = () => tiles().map((tile) => tile.getAttribute("aria-label"));
const selectedNames = () =>
  tiles()
    .filter((tile) => tile.getAttribute("aria-selected") === "true")
    .map((tile) => tile.getAttribute("aria-label"));
const tile = (position: number) =>
  tiles().find(
    (tile) => tile.getAttribute("aria-posinset") === String(position),
  )!;

/** Waits until every tile on screen has its name. */
async function waitForNames() {
  await waitFor(() => {
    expect(tiles().length).toBeGreaterThan(0);
    expect(tileNames()).not.toContain("Loading");
  });
}

function scrollTo(grid: HTMLElement, scrollTop: number) {
  grid.scrollTop = scrollTop;
  fireEvent.scroll(grid);
}

test("builds only the tiles on screen, however many items there are", async () => {
  const { core } = await openApp();

  expect(screen.getByText("50,000 items")).toBeInTheDocument();
  // 800 pixels fit 4 tiles of 160 across; 600 pixels show 4 rows, and 3
  // more are kept ready below.
  expect(tiles()).toHaveLength(28);
  expect(tile(1)).toHaveAttribute("aria-setsize", "50000");
  // The core was asked about those tiles, not about 50,000.
  const asked = callsTo(core, "get_item_details").flatMap(
    ([, args]) => (args as { ids: number[] }).ids,
  );
  expect(asked).toHaveLength(28);
});

test("each folder stays together, newest folder first", async () => {
  await openApp();

  // Lisbon (2019) is before Skiing (2018). Its own photos are in name order.
  expect(screen.getByRole("heading", { name: "Lisbon" })).toBeInTheDocument();
  expect(
    screen.getByRole("heading", { name: "Lisbon" }).querySelector(".folder-glyph"),
  ).not.toBeNull();
  expect(tileNames().slice(0, 4)).toEqual([
    "IMG_0001.jpg",
    "IMG_0002.jpg",
    "IMG_0003.jpg",
    "IMG_0004.jpg",
  ]);
});

test("scrolling shows the tiles for that part of the view, to the very end", async () => {
  const { grid } = await openApp();

  // A heading of 36, then rows of 168 (a 160-pixel picture and the gap).
  // Row 6,000 of the first folder starts just under that heading.
  scrollTo(grid, 36 + 6_000 * 168);
  await waitForNames();
  expect(tile(24_001)).toBeInTheDocument();
  expect(tileNames()).not.toContain("IMG_0001.jpg");
  expect(tiles().length).toBeLessThan(50);

  // The last item is the last of the older folder, after every later folder.
  scrollTo(grid, 72 + 12_500 * 168 - 600);
  await waitForNames();
  expect(tile(50_000)).toHaveAttribute("aria-label", "MOV_0010.mp4, video");
});

/** Six photos in one folder, so a reverse keeps every picture on screen. */
const sixPhotos: Library = {
  totalItems: 6,
  libraryFolders: [
    {
      id: 1,
      path: "/Users/me/Pictures",
      name: "Pictures",
      itemCount: 6,
      scan: { state: "done" },
      folders: [{ id: 11, relPath: "Trip", itemCount: 6, dateMs: during(2019) }],
    },
  ],
};

/**
 * Loads the first photo's picture, then applies `choose`. The picture must
 * stay on that photo and move to its new place, still shown.
 */
async function expectPictureToMove(choose: () => void) {
  const core = fakeCore(sixPhotos);
  core.thumbStateOf = () => "ready";
  render(<App />);
  await screen.findByRole("listbox", { name: "Photos and videos" });
  await waitForNames();
  await waitFor(() => expect(imageOf(tile(1))).not.toBeNull());
  const picture = imageOf(tile(1))!;
  loadPicture(tile(1), 400, 300);
  expect(tile(1).querySelector(".tile-picture")).toHaveClass("has-image");

  choose();

  await waitFor(() =>
    expect(tile(1)).toHaveAttribute("aria-label", "IMG_0006.jpg"),
  );
  const moved = screen.getByRole("option", {
    name: (name) => name === "IMG_0001.jpg",
  });
  // The picture that already loaded stays on that photo, still shown, in its
  // new place. It must not stay in the first slot, hidden, under the next photo.
  expect(moved).toHaveAttribute("aria-posinset", "6");
  expect(moved.contains(picture)).toBe(true);
  expect(imageOf(moved)).toBe(picture);
  expect(moved.querySelector(".tile-picture")).toHaveClass("has-image");
  expect(tile(1).contains(picture)).toBe(false);
  expect(callsTo(core, "get_continuous_items").at(-1)?.[1]).toMatchObject({
    sort: { by: "name", descending: true },
  });
  return core;
}

test("the Sort box moves a loaded picture with its photo", async () => {
  await expectPictureToMove(() => {
    fireEvent.change(screen.getByRole("combobox", { name: "Sort" }), {
      target: { value: "name-z-a" },
    });
  });
  expect(screen.getByRole("combobox", { name: "Sort" })).toHaveValue("name-z-a");
});

test("the empty-space menu moves a loaded picture with its photo", async () => {
  const core = await expectPictureToMove(() => {
    const space = screen.getByRole("listbox").querySelector(".grid-space");
    fireEvent.contextMenu(space!, { button: 2, clientX: 12, clientY: 400 });
    fireEvent.click(screen.getByRole("menuitemradio", { name: "Name, Z to A" }));
  });
  expect(screen.getByRole("combobox", { name: "Sort" })).toHaveValue("name-z-a");
  expect(screen.queryByRole("menu")).toBeNull();
  await waitFor(() => {
    const saved = callsTo(core, "remember_setting").find(
      ([, args]) => (args as { name: string }).name === "sort",
    );
    expect(saved?.[1]).toEqual({ name: "sort", value: '"name-z-a"' });
  });
});

test("the Sort box reverses the order", async () => {
  const { core } = await openApp();

  fireEvent.change(screen.getByRole("combobox", { name: "Sort" }), {
    target: { value: "name-z-a" },
  });

  await waitFor(() =>
    expect(tile(1)).toHaveAttribute("aria-label", "MOV_49980.mp4, video"),
  );
  expect(tileNames().slice(0, 3)).toEqual([
    "MOV_49980.mp4, video",
    "MOV_49970.mp4, video",
    "MOV_49960.mp4, video",
  ]);
  expect(callsTo(core, "get_continuous_items").at(-1)).toEqual([
    "get_continuous_items",
    { sort: { by: "name", descending: true }, showHidden: false, filter: OPEN_FILTER },
  ]);
});

test("click selects one; Ctrl-click adds; Shift-click selects a range", async () => {
  await openApp();

  fireEvent.mouseDown(tile(3));
  expect(selectedNames()).toEqual(["IMG_0003.jpg"]);
  expect(screen.getByText("1 selected")).toBeInTheDocument();

  fireEvent.mouseDown(tile(6), { ctrlKey: true });
  expect(tile(3)).toHaveAttribute("aria-selected", "true");
  expect(tile(6)).toHaveAttribute("aria-selected", "true");
  expect(screen.getByText("2 selected")).toBeInTheDocument();

  fireEvent.mouseDown(tile(10), { shiftKey: true });
  expect(
    tiles()
      .filter((tile) => tile.getAttribute("aria-selected") === "true")
      .map((tile) => tile.getAttribute("aria-posinset")),
  ).toEqual(["6", "7", "8", "9", "10"]);
  expect(screen.getByText("5 selected")).toBeInTheDocument();

  fireEvent.mouseDown(tile(1));
  expect(screen.getByText("1 selected")).toBeInTheDocument();
});

test("Cmd-click works like Ctrl-click, for Mac keyboards", async () => {
  await openApp();

  fireEvent.mouseDown(tile(1));
  fireEvent.mouseDown(tile(2), { metaKey: true });

  expect(screen.getByText("2 selected")).toBeInTheDocument();
});

test("a click on the empty space between tiles clears the selection", async () => {
  const { grid } = await openApp();
  fireEvent.mouseDown(tile(2));
  expect(screen.getByText("1 selected")).toBeInTheDocument();

  fireEvent.mouseDown(grid, { clientX: 5, clientY: 5 });

  expect(screen.queryByText(/selected$/)).toBeNull();
});

test("a press on the scroll bar leaves the selection alone", async () => {
  const { grid } = await openApp();
  fireEvent.mouseDown(tile(2));

  // The grid's own area is 800 pixels wide; the scroll bar is beyond it.
  fireEvent.mouseDown(grid, { clientX: 805, clientY: 300 });

  expect(screen.getByText("1 selected")).toBeInTheDocument();
});

test("S stars the selection and H hides it", async () => {
  const { core, grid } = await openApp();
  fireEvent.keyDown(grid, { key: "ArrowRight" });
  fireEvent.keyDown(grid, { key: "s" });
  const starred = callsTo(core, "set_starred").at(-1)![1] as {
    ids: number[];
    starred: boolean;
  };
  expect(starred.starred).toBe(true);
  expect(starred.ids).toHaveLength(1);
  expect(selectedNames()[0]).toContain(", starred");
  expect(
    tiles()
      .find((item) => item.getAttribute("aria-selected") === "true")
      ?.querySelector(".tile-star"),
  ).not.toBeNull();
  fireEvent.keyDown(grid, { key: "h" });
  expect(
    (callsTo(core, "set_hidden").at(-1)![1] as { hidden: boolean }).hidden,
  ).toBe(true);
});

test("Photos, Videos, and Starred narrow what the grid asks for", async () => {
  const { core } = await openApp();
  fireEvent.click(screen.getByRole("button", { name: /^Photos$/ }));
  await waitFor(() => {
    const last = callsTo(core, "get_continuous_items").at(-1)![1] as {
      filter: { media: string };
    };
    expect(last.filter.media).toBe("photos");
  });
  fireEvent.click(screen.getByRole("button", { name: /^Starred$/ }));
  await waitFor(() => {
    const last = callsTo(core, "get_continuous_items").at(-1)![1] as {
      filter: { starredOnly: boolean };
    };
    expect(last.filter.starredOnly).toBe(true);
  });
  expect(screen.queryByRole("slider", { name: "From" })).not.toBeInTheDocument();
  expect(screen.queryByRole("slider", { name: "Until" })).not.toBeInTheDocument();
  expect(screen.getByRole("slider", { name: "Thumbnail size" })).toBeInTheDocument();
});

test("the top bar filters narrow what the grid asks for", async () => {
  const { core } = await openApp();
  fireEvent.click(screen.getByRole("button", { name: "Date" }));
  fireEvent.click(screen.getByRole("button", { name: "Today" }));
  await waitFor(() => {
    const last = callsTo(core, "get_continuous_items").at(-1)![1] as {
      filter: { dateFromMs: number; dateToMs: number };
    };
    expect(last.filter.dateToMs - last.filter.dateFromMs).toBe(86_400_000 - 1);
  });

  fireEvent.click(screen.getByRole("button", { name: "Type" }));
  fireEvent.click(await screen.findByRole("checkbox", { name: "JPEG" }));
  await waitFor(() => {
    const last = callsTo(core, "get_continuous_items").at(-1)![1] as {
      filter: { kinds: string[] };
    };
    expect(last.filter.kinds).toEqual(["jpeg"]);
  });

  fireEvent.change(screen.getByRole("combobox", { name: "Orientation" }), {
    target: { value: "landscape" },
  });
  await waitFor(() => {
    const last = callsTo(core, "get_continuous_items").at(-1)![1] as {
      filter: { orientation: string };
    };
    expect(last.filter.orientation).toBe("landscape");
  });

  fireEvent.change(screen.getByRole("searchbox", { name: "Search" }), {
    target: { value: "IMG_0002" },
  });
  await waitFor(() => expect(callsTo(core, "search_names").length).toBeGreaterThan(0));
  const asked = callsTo(core, "get_continuous_items").at(-1)![1] as {
    filter: { filename: string };
  };
  // The search finds a file and jumps to it. It does not hide the rest.
  expect(asked.filter.filename).toBe("");

  fireEvent.change(screen.getByRole("slider", { name: "Smallest size" }), {
    target: { value: "400" },
  });
  await waitFor(() => {
    const last = callsTo(core, "get_continuous_items").at(-1)![1] as {
      filter: { sizeFrom: number | null };
    };
    expect(last.filter.sizeFrom).not.toBeNull();
  });
  expect(screen.queryByRole("slider", { name: "From" })).not.toBeInTheDocument();
  expect(screen.queryByRole("slider", { name: "Until" })).not.toBeInTheDocument();
});

test("Show hidden asks for the hidden items", async () => {
  const { core } = await openApp();
  fireEvent.click(screen.getByRole("checkbox", { name: "Show hidden" }));
  await waitFor(() => {
    const last = callsTo(core, "get_continuous_items").at(-1)![1] as {
      showHidden: boolean;
    };
    expect(last.showHidden).toBe(true);
  });
});

test("the arrow keys move between tiles, and Shift extends the selection", async () => {
  const { grid } = await openApp();

  fireEvent.keyDown(grid, { key: "ArrowRight" });
  expect(tile(1)).toHaveAttribute("aria-selected", "true");
  fireEvent.keyDown(grid, { key: "ArrowRight" });
  fireEvent.keyDown(grid, { key: "ArrowDown" });
  // Four tiles across, so "down" from tile 2 is tile 6.
  expect(tile(6)).toHaveAttribute("aria-selected", "true");
  expect(screen.getByText("1 selected")).toBeInTheDocument();
  expect(grid).toHaveAttribute("aria-activedescendant", tile(6).id);

  fireEvent.keyDown(grid, { key: "ArrowRight", shiftKey: true });
  fireEvent.keyDown(grid, { key: "ArrowDown", shiftKey: true });
  expect(screen.getByText("6 selected")).toBeInTheDocument();

  fireEvent.keyDown(grid, { key: "ArrowLeft" });
  expect(tile(10)).toHaveAttribute("aria-selected", "true");
  expect(screen.getByText("1 selected")).toBeInTheDocument();
});

test("End jumps to the last item and scrolls it into view; Home goes back", async () => {
  const { grid } = await openApp();

  fireEvent.keyDown(grid, { key: "End" });
  await waitForNames();
  expect(tile(50_000)).toHaveAttribute("aria-selected", "true");
  expect(grid.scrollTop).toBe(72 + 12_500 * 168 - 600);

  fireEvent.keyDown(grid, { key: "Home" });
  await waitForNames();
  expect(tile(1)).toHaveAttribute("aria-selected", "true");
  expect(grid.scrollTop).toBe(0);
});

test("Shift+End selects from the current tile to the end, straight away", async () => {
  const { grid } = await openApp();
  fireEvent.mouseDown(tile(3));

  fireEvent.keyDown(grid, { key: "End", shiftKey: true });

  expect(screen.getByText("49,998 selected")).toBeInTheDocument();
});

test("Ctrl+A selects everything in the view, and Escape lets go", async () => {
  const { grid } = await openApp();

  fireEvent.keyDown(grid, { key: "a", ctrlKey: true });
  expect(screen.getByText("50,000 selected")).toBeInTheDocument();
  expect(selectedNames()).toHaveLength(tiles().length);

  fireEvent.keyDown(grid, { key: "Escape" });
  expect(screen.queryByText(/selected$/)).toBeNull();

  fireEvent.keyDown(grid, { key: "A", metaKey: true });
  expect(screen.getByText("50,000 selected")).toBeInTheDocument();
});

test("the size slider makes tiles bigger or smaller and keeps the place", async () => {
  const { grid } = await openApp();
  scrollTo(grid, 36 + 6_000 * 168);
  await waitForNames();
  expect(tile(24_001)).toBeInTheDocument();

  fireEvent.change(screen.getByRole("slider", { name: "Thumbnail size" }), {
    target: { value: "96" },
  });
  await waitForNames();

  // 96-pixel tiles: 7 across, in rows of 104 pixels, under the same heading.
  expect(grid.style.getPropertyValue("--tile-size")).toBe("96px");
  expect(tile(24_002).style.transform).not.toBe(tile(24_001).style.transform);
  // Item 24,001 was at the top left. Its row is still the top one.
  expect(grid.scrollTop).toBe(36 + Math.floor(24_000 / 7) * 104);
  expect(tile(24_001)).toBeInTheDocument();
});

test("the selection survives a change of sort order, and stays in view", async () => {
  const { grid } = await openApp();
  fireEvent.mouseDown(tile(3));
  expect(selectedNames()).toEqual(["IMG_0003.jpg"]);

  fireEvent.change(screen.getByRole("combobox", { name: "Sort" }), {
    target: { value: "name-z-a" },
  });

  // Reversed, the third item of the first folder is third from that folder's end.
  await waitFor(() => expect(grid.scrollTop).toBeGreaterThan(0));
  await waitForNames();
  expect(screen.getByText("1 selected")).toBeInTheDocument();
  expect(tile(49_986)).toHaveAttribute("aria-selected", "true");
  expect(tile(49_986)).toHaveAttribute("aria-label", "IMG_0003.jpg");
});

test("clicking a folder scrolls to it and leaves every other folder in the list", async () => {
  const { core, grid } = await openApp();
  fireEvent.mouseDown(tile(1));
  const asked = callsTo(core, "get_continuous_items").length;

  fireEvent.click(screen.getByRole("button", { name: /^Skiing/ }));

  await waitFor(() =>
    expect(screen.getByRole("heading", { name: "Skiing" })).toBeInTheDocument(),
  );
  await waitForNames();
  // The status stays the whole library. The other folder was not filtered out.
  expect(screen.getByText("50,000 items")).toBeInTheDocument();
  expect(screen.queryByText("12 items")).toBeNull();
  expect(tileNames()).toContain("MOV_0010.mp4, video");
  expect(screen.getByText("1 selected")).toBeInTheDocument();
  expect(
    screen.getByRole("button", { name: /^Skiing/ }),
  ).toHaveAttribute("aria-current", "true");
  expect(callsTo(core, "get_continuous_items")).toHaveLength(asked);

  fireEvent.click(screen.getByRole("button", { name: /^All photos/ }));
  await waitFor(() => expect(grid.scrollTop).toBe(0));
  expect(screen.getByRole("heading", { name: "Lisbon" })).toBeInTheDocument();
  expect(
    screen.getByRole("button", { name: /^All photos/ }),
  ).toHaveAttribute("aria-current", "true");
});

test("videos are marked, so they can be told from photos before thumbnails exist", async () => {
  await openApp();
  fireEvent.click(screen.getByRole("button", { name: /^Skiing/ }));
  await waitFor(() =>
    expect(screen.getByRole("heading", { name: "Skiing" })).toBeInTheDocument(),
  );
  await waitForNames();

  const video = screen.getByRole("option", { name: "MOV_0010.mp4, video" });
  const photo = screen.getByRole("option", { name: "IMG_0009.jpg" });
  expect(video.querySelector(".tile-video")).not.toBeNull();
  expect(photo.querySelector(".tile-video")).toBeNull();
});

test("the grid follows a scan: new items appear and the selection stays", async () => {
  const { core } = await openApp({
    totalItems: 12,
    libraryFolders: [
      {
        ...bigLibrary.libraryFolders[0],
        itemCount: 12,
        scan: { state: "scanning", filesFound: 12 },
        folders: [
          {
            id: 11,
            relPath: "2018/Skiing",
            itemCount: 12,
            dateMs: during(2018),
          },
        ],
      },
    ],
  });
  expect(screen.getByText("12 items")).toBeInTheDocument();
  fireEvent.mouseDown(tile(2));

  core.library = bigLibrary;
  await emit("library-changed");

  expect(await screen.findByText("50,000 items")).toBeInTheDocument();
  expect(screen.getByText("1 selected")).toBeInTheDocument();
});

test("a date being read does not slide the photos out from under the pointer", async () => {
  const { core, grid } = await openApp();
  expect(grid.scrollTop).toBe(0);
  const first = tile(1).getAttribute("aria-label");
  const asked = callsTo(core, "get_continuous_items").length;
  // Two photos in the middle of the first folder trade places. The photos
  // at the top of the window do not.
  const items = core.items();
  const earlier = items.find(
    (item) => item.folderId === 12 && item.name === "IMG_0101.jpg",
  )!;
  const later = items.find(
    (item) => item.folderId === 12 && item.name === "IMG_0102.jpg",
  )!;
  const date = earlier.dateMs;
  earlier.dateMs = later.dateMs;
  later.dateMs = date;

  await act(() => emit("details-progress", { done: 50_000, total: 50_000 }));
  await waitFor(() =>
    expect(callsTo(core, "get_continuous_items").length).toBeGreaterThan(asked),
  );

  expect(grid.scrollTop).toBe(0);
  expect(tile(1)).toHaveAttribute("aria-label", first);
});

test("when the folder at the top is removed from the library, All photos takes its place", async () => {
  const { core } = await openApp();
  fireEvent.click(screen.getByRole("button", { name: /^Skiing/ }));
  await waitFor(() =>
    expect(screen.getByRole("heading", { name: "Skiing" })).toBeInTheDocument(),
  );
  await waitForNames();
  fireEvent.mouseDown(screen.getByRole("option", { name: "IMG_0001.jpg" }));

  core.library = {
    totalItems: 49_988,
    libraryFolders: [
      {
        ...bigLibrary.libraryFolders[0],
        itemCount: 49_988,
        folders: [
          {
            id: 12,
            relPath: "2019/Lisbon",
            itemCount: 49_988,
            dateMs: during(2019),
          },
        ],
      },
    ],
  };
  await emit("library-changed");

  expect(await screen.findByText("49,988 items")).toBeInTheDocument();
  expect(screen.getByRole("button", { name: /^All photos/ })).toHaveAttribute(
    "aria-current",
    "true",
  );
});

test("a folder with nothing in it yet says so instead of showing an empty grid", async () => {
  fakeCore({
    totalItems: 0,
    libraryFolders: [
      {
        ...bigLibrary.libraryFolders[0],
        itemCount: 0,
        scan: { state: "scanning", filesFound: 0 },
        folders: [],
      },
    ],
  });

  render(<App />);

  expect(
    await screen.findByRole("heading", { name: "Scanning…" }),
  ).toBeInTheDocument();
  expect(screen.queryByRole("listbox")).toBeNull();
});

// Thumbnails (milestone 3).

/** The 12-item folder: items 1 to 12, of which number 10 is a video. */
async function openSkiing(prepare?: (core: FakeCore) => void) {
  const core = fakeCore(bigLibrary);
  prepare?.(core);
  render(<App />);
  fireEvent.click(
    await screen.findByRole("button", { name: /^Skiing/ }),
  );
  await waitFor(() =>
    expect(screen.getByRole("heading", { name: "Skiing" })).toBeInTheDocument(),
  );
  await waitForNames();
  return core;
}

const imageOf = (tile: HTMLElement) => tile.querySelector("img");
const thumbnailRequests = (core: FakeCore) =>
  callsTo(core, "request_thumbnails").map(
    ([, args]) =>
      args as { visible: number[]; nearby: number[]; folderId: number | null },
  );

test("a photo's tile loads its thumbnail from the core, and a video's does not", async () => {
  await openSkiing();

  const photo = await screen.findByRole("option", { name: "IMG_0009.jpg" });
  await waitFor(() =>
    expect(imageOf(photo)).toHaveAttribute("src", "thumb://localhost/9?v=1"),
  );
  // Nothing about the tile says "picture of…": the name is its label, not a caption.
  expect(imageOf(photo)).toHaveAttribute("alt", "");
  // The neutral square stays until the picture has really loaded.
  expect(photo.querySelector(".tile-picture")).not.toHaveClass("has-image");
  fireEvent.load(imageOf(photo)!);
  expect(photo.querySelector(".tile-picture")).toHaveClass("has-image");

  expect(
    imageOf(screen.getByRole("option", { name: "MOV_0010.mp4, video" })),
  ).toBeNull();
});

/** Tells a tile's picture its real size, then says that picture has loaded. */
function loadPicture(tile: HTMLElement, width: number, height: number) {
  const image = imageOf(tile) as HTMLImageElement;
  Object.defineProperty(image, "naturalWidth", {
    configurable: true,
    get: () => width,
  });
  Object.defineProperty(image, "naturalHeight", {
    configurable: true,
    get: () => height,
  });
  fireEvent.load(image);
  return image;
}

test("a loaded thumbnail is drawn at the photo's shape, so no white square is left around it", async () => {
  await openSkiing((core) => {
    core.thumbStateOf = () => "ready";
  });

  const wide = screen.getByRole("option", { name: "IMG_0009.jpg" });
  await waitFor(() =>
    expect(imageOf(wide)).toHaveAttribute("src", "thumb://localhost/9?v=1"),
  );
  // 160-pixel tiles. The picture sits in a square of 154, which is the tile
  // less the frame. Twice as wide as tall fills that square across and half
  // of it down, and the marks sit on that rectangle.
  const image = loadPicture(wide, 400, 200);
  expect(wide.querySelector(".tile-picture")).toHaveClass("has-image");
  expect(image).toHaveClass("fitted");
  expect(image).toHaveStyle({
    left: "0px",
    top: "39px",
    width: "154px",
    height: "77px",
  });
  expect(wide.querySelector(".tile-on-photo")).toHaveStyle({
    left: "0px",
    top: "39px",
    width: "154px",
    height: "77px",
  });

  const video = screen.getByRole("option", { name: "MOV_0010.mp4, video" });
  await waitFor(() => expect(imageOf(video)).not.toBeNull());
  loadPicture(video, 200, 400);
  const onPhoto = video.querySelector(".tile-on-photo");
  expect(onPhoto).toHaveStyle({
    left: "39px",
    top: "0px",
    width: "77px",
    height: "154px",
  });
  expect(onPhoto?.querySelector(".tile-video")).not.toBeNull();
});

test("the core is told which tiles are on screen, which are near, and the open folder", async () => {
  const { core, grid } = await openApp();

  await waitFor(() => expect(thumbnailRequests(core)).toHaveLength(1));
  // 4 rows of 4 are on screen. Four more rows below are near.
  const [first] = thumbnailRequests(core);
  expect(first.visible).toHaveLength(16);
  expect(first.nearby).toHaveLength(16);
  expect(first.folderId).toBeNull();
  expect(new Set([...first.visible, ...first.nearby]).size).toBe(32);

  // Row 1,000 of the first folder exactly at the top, under its heading.
  scrollTo(grid, 36 + 168 * 1000);
  await waitFor(() =>
    expect(thumbnailRequests(core).length).toBeGreaterThan(1),
  );
  const latest = thumbnailRequests(core).at(-1)!;
  expect(latest.visible).toHaveLength(16);
  // Rows above as well as below, and none of the tiles from the top.
  expect(latest.nearby).toHaveLength(32);
  expect(latest.visible.some((id) => first.visible.includes(id))).toBe(false);

  fireEvent.click(screen.getByRole("button", { name: /^Skiing/ }));
  await waitFor(() =>
    expect(thumbnailRequests(core).at(-1)!.folderId).toBe(11),
  );
});

test("a tile that scrolls out of the grid lets go of its picture", async () => {
  const { grid } = await openApp();
  await waitFor(() =>
    expect(grid.querySelector("img")).toHaveAttribute(
      "src",
      expect.stringContaining("thumb://"),
    ),
  );
  const image = grid.querySelector("img")!;

  scrollTo(grid, 36 + 168 * 1000);

  // The old tile is gone from the window, and no longer holds a picture
  // for the web engine to keep in memory.
  await waitFor(() => expect(image.isConnected).toBe(false));
  expect(image).not.toHaveAttribute("src");
});

test("a thumbnail still being made appears when the core says it is ready", async () => {
  const core = await openSkiing((core) => {
    core.thumbStateOf = () => "pending";
  });
  const photo = screen.getByRole("option", { name: "IMG_0003.jpg" });
  await waitFor(() => expect(photo).toHaveAttribute("data-thumb", "pending"));
  expect(imageOf(photo)).toBeNull();

  await emit("thumbnails-changed", [
    { id: 3, state: "ready", version: 77, seq: core.newsSeq() },
  ]);

  await waitFor(() =>
    expect(imageOf(photo)).toHaveAttribute("src", "thumb://localhost/3?v=77"),
  );
  // Its neighbours are still waiting.
  expect(
    imageOf(screen.getByRole("option", { name: "IMG_0004.jpg" })),
  ).toBeNull();
});

// The core's answer and its news travel separately. A damaged file fails
// so quickly that the news often wins the race.
test("news that overtakes the answer it follows is not undone by that answer", async () => {
  const core = await openSkiing((core) => {
    core.thumbStateOf = () => "pending";
  });
  // The folder above ends with the same names once the order is reversed,
  // so the item number, not the name, tells the two tiles apart.
  const damaged = () => document.getElementById("tile-3") as HTMLElement;
  const fine = () => document.getElementById("tile-4") as HTMLElement;
  await waitFor(() => expect(damaged()).toHaveAttribute("data-thumb", "pending"));

  // A new order makes the grid ask again. This answer is held back.
  let answer = () => {};
  core.delayThumbnailAnswer = new Promise((resolve) => {
    answer = resolve;
  });
  const asked = thumbnailRequests(core).length;
  fireEvent.change(screen.getByRole("combobox", { name: "Sort" }), {
    target: { value: "name-z-a" },
  });
  await waitFor(() => expect(thumbnailRequests(core)).toHaveLength(asked + 1));

  // The answer says both are still waiting, but is on its way when the
  // news of both, which is newer, arrives.
  await emit("thumbnails-changed", [
    { id: 3, state: "failed", version: 0, seq: core.newsSeq() },
    { id: 4, state: "ready", version: 77, seq: core.newsSeq() },
  ]);
  await waitFor(() => expect(damaged()).toHaveAttribute("data-thumb", "failed"));
  await act(async () => answer());
  await new Promise((resolve) => setTimeout(resolve, 20));

  expect(damaged()).toHaveAttribute("data-thumb", "failed");
  expect(imageOf(fine())).toHaveAttribute("src", "thumb://localhost/4?v=77");
  // The core was not asked again: it has said its last word.
  expect(thumbnailRequests(core)).toHaveLength(asked + 1);
});

test("an online-only file shows a cloud, says why, and is asked about again later", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  try {
    const core = await openSkiing((core) => {
      core.thumbStateOf = (item) => (item.id === 5 ? "cloud" : "ready");
    });
    const cloud = await screen.findByRole("option", {
      name: "IMG_0005.jpg, online only",
    });
    expect(imageOf(cloud)).toBeNull();
    expect(cloud.querySelector("svg")).not.toBeNull();
    expect(cloud.querySelector(".tile-picture")).toHaveAttribute(
      "title",
      expect.stringContaining("does not download"),
    );

    // The file arrives on this computer. Nothing was scrolled or clicked.
    core.thumbStateOf = () => "ready";
    const before = thumbnailRequests(core).length;
    await vi.advanceTimersByTimeAsync(5_000);

    await waitFor(() =>
      expect(thumbnailRequests(core).length).toBeGreaterThan(before),
    );
    const now = await screen.findByRole("option", { name: "IMG_0005.jpg" });
    await waitFor(() => expect(imageOf(now)).not.toBeNull());
  } finally {
    vi.useRealTimers();
  }
});

test("coming back to the window asks about the tiles on screen again, which is when a file may have gone online only", async () => {
  const core = await openSkiing();
  const before = await screen.findByRole("option", { name: "IMG_0005.jpg" });
  await waitFor(() => expect(imageOf(before)).not.toBeNull());
  const asked = thumbnailRequests(core).length;

  // Space was freed up in Explorer meanwhile.
  core.thumbStateOf = (item) => (item.id === 5 ? "readyCloud" : "ready");
  act(() => {
    window.dispatchEvent(new Event("focus"));
  });

  await waitFor(() =>
    expect(thumbnailRequests(core).length).toBeGreaterThan(asked),
  );
  const online = await screen.findByRole("option", {
    name: "IMG_0005.jpg, online only",
  });
  expect(online.querySelector(".tile-online")).not.toBeNull();
});

test("a photo that went online only keeps its thumbnail and gains a small cloud, which goes when the file is back", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  try {
    const core = await openSkiing();
    const before = await screen.findByRole("option", { name: "IMG_0005.jpg" });
    await waitFor(() => expect(imageOf(before)).not.toBeNull());
    expect(before.querySelector(".tile-online")).toBeNull();

    // OneDrive or iCloud frees up space; the core notices from the file's
    // marks and says so.
    core.thumbStateOf = (item) => (item.id === 5 ? "readyCloud" : "ready");
    await emit("thumbnails-changed", [
      { id: 5, state: "readyCloud", version: 1, seq: core.newsSeq() },
    ]);

    const online = await screen.findByRole("option", {
      name: "IMG_0005.jpg, online only",
    });
    // The same thumbnail is still showing, with the cloud in a corner.
    expect(imageOf(online)).toHaveAttribute("src", "thumb://localhost/5?v=1");
    expect(online.querySelector(".tile-online")).not.toBeNull();
    expect(online.querySelector(".tile-picture")).toHaveAttribute(
      "title",
      expect.stringContaining("online only now"),
    );
    // No other tile has one.
    expect(document.querySelectorAll(".tile-online")).toHaveLength(1);

    // The file comes back to this computer. Nothing was scrolled or
    // clicked: the core is asked again by itself.
    core.thumbStateOf = () => "ready";
    const asked = thumbnailRequests(core).length;
    await vi.advanceTimersByTimeAsync(5_000);
    await waitFor(() =>
      expect(thumbnailRequests(core).length).toBeGreaterThan(asked),
    );
    await waitFor(() =>
      expect(document.querySelectorAll(".tile-online")).toHaveLength(0),
    );
    expect(
      imageOf(screen.getByRole("option", { name: "IMG_0005.jpg" })),
    ).toHaveAttribute("src", "thumb://localhost/5?v=1");
  } finally {
    vi.useRealTimers();
  }
});

test("a file that cannot be read as a picture is marked, and so is a thumbnail that fails to load", async () => {
  await openSkiing((core) => {
    core.thumbStateOf = (item) => (item.id === 2 ? "failed" : "ready");
  });

  const damaged = await screen.findByRole("option", {
    name: "IMG_0002.jpg, could not be read",
  });
  expect(imageOf(damaged)).toBeNull();
  expect(damaged.querySelector("svg")).not.toBeNull();

  const other = screen.getByRole("option", { name: "IMG_0004.jpg" });
  await waitFor(() => expect(imageOf(other)).not.toBeNull());
  fireEvent.error(imageOf(other)!);
  expect(
    screen.getByRole("option", { name: "IMG_0004.jpg, could not be read" }),
  ).toBe(other);
  expect(imageOf(other)).toBeNull();
});

test("a picture too large to open on this computer is marked and says why", async () => {
  await openSkiing((core) => {
    core.thumbStateOf = (item) => (item.id === 3 ? "tooLarge" : "ready");
  });

  const giant = await screen.findByRole("option", {
    name: "IMG_0003.jpg, too large for the memory limit",
  });
  expect(imageOf(giant)).toBeNull();
  expect(giant.querySelector("svg")).not.toBeNull();
  expect(giant.querySelector(".tile-picture")).toHaveAttribute(
    "title",
    expect.stringContaining("too large for the memory limit"),
  );
});

const playingTiles = () =>
  tiles().filter((tile) => tile.querySelector(".tile-animation") !== null);
const positionsPlaying = () =>
  playingTiles().map((tile) => Number(tile.getAttribute("aria-posinset")));
/** The opening a tile's moving picture shows through, and the film behind it. */
const movingPictureOf = (tile: HTMLElement) =>
  tile.querySelector<HTMLElement>(".tile-animation");
const filmOf = (tile: HTMLElement) =>
  tile.querySelector<HTMLImageElement>(".tile-film");
/** Lets this much time pass, and the window catch up with it. */
const pass = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
/** Where a film lies behind its opening: left and top, in pixels. */
const placeOf = (film: HTMLElement) => [
  parseFloat(film.style.left),
  parseFloat(film.style.top),
];

test("a moving picture plays in its tile once it has been on screen a moment, over its still thumbnail", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  try {
    const core = await openSkiing((core) => {
      core.animatedOf = (item) => item.id === 4;
    });
    const gif = await screen.findByRole("option", { name: "IMG_0004.jpg" });
    await waitFor(() =>
      expect(imageOf(gif)).toHaveAttribute("src", "thumb://localhost/4?v=1"),
    );
    // It starts as a still thumbnail like any other, and a moment later
    // (see animations.test.ts) the core is asked for its film.
    expect(callsTo(core, "get_animation")).toHaveLength(0);
    await pass(WAIT_BEFORE_PLAYING_MS + 50);
    // It is told which tiles are playing: this one.
    expect(callsTo(core, "get_animation")).toEqual([
      ["get_animation", { id: 4, playing: [4] }],
    ]);
    const film = filmOf(gif)!;
    expect(film).toHaveAttribute("src", "anim://localhost/4?v=1");
    // The still thumbnail stays underneath, and is what shows until the
    // film has loaded.
    expect(imageOf(gif)).toHaveAttribute("src", "thumb://localhost/4?v=1");
    const moving = movingPictureOf(gif)!;
    expect(moving).not.toHaveClass("playing");
    // The film is an ordinary picture on the page, not drawn on a canvas.
    expect(gif.querySelector("canvas")).toBeNull();

    fireEvent.load(film);

    // The pictures are twice as wide as tall. The opening lies exactly
    // over the thumbnail: across the middle of the 154 pixel square.
    expect(moving).toHaveClass("playing");
    // The film is held on to for as long as the tile plays.
    expect(film).toHaveAttribute("src", "anim://localhost/4?v=1");
    expect(moving).toHaveStyle({
      left: "0px",
      top: "39px",
      width: "154px",
      height: "77px",
    });
    // The film holds four pictures of 400 by 200, two in a row, each
    // with a margin of 4 pixels around it. Shown at 154 by 77 the margin
    // is 2 pixels, so each picture takes 158 by 81 of the film.
    expect(film).toHaveStyle({ width: "316px", height: "162px" });
    // Each picture shows in turn for a tenth of a second, and then the
    // first again.
    const places = [placeOf(film)];
    for (let turn = 0; turn < 4; turn++) {
      await pass(100);
      places.push(placeOf(film));
    }
    expect(places).toEqual([
      [-2, -2],
      [-160, -2],
      [-2, -83],
      [-160, -83],
      [-2, -2],
    ]);

    // No other tile plays anything.
    expect(playingTiles()).toEqual([gif]);
  } finally {
    vi.useRealTimers();
  }
});

test("a moving picture the core has no film for keeps its still thumbnail", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  try {
    const core = await openSkiing((core) => {
      core.animatedOf = (item) => item.id === 4;
      // The file has changed since, or gone online only.
      core.animationOf = () => null;
    });
    const gif = await screen.findByRole("option", { name: "IMG_0004.jpg" });
    await waitFor(() => expect(imageOf(gif)).not.toBeNull());
    fireEvent.load(imageOf(gif)!);
    await pass(WAIT_BEFORE_PLAYING_MS + 50);
    expect(callsTo(core, "get_animation")).toHaveLength(1);

    expect(movingPictureOf(gif)).toBeNull();
    expect(filmOf(gif)).toBeNull();
    expect(gif.querySelector(".tile-picture")).toHaveClass("has-image");
    expect(gif).toHaveAttribute("data-thumb", "ready");
    expect(gif).toHaveAttribute("aria-label", "IMG_0004.jpg");
  } finally {
    vi.useRealTimers();
  }
});

test("a tile that stops playing lets go of its film", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  try {
    const core = fakeCore(bigLibrary);
    core.animatedOf = () => true;
    render(<App />);
    const grid = await screen.findByRole("listbox");
    await waitForNames();
    await waitFor(() => expect(imageOf(tile(1))).not.toBeNull());
    await pass(WAIT_BEFORE_PLAYING_MS + 50);
    const film = filmOf(tile(1))!;
    expect(film).toHaveAttribute("src", expect.stringContaining("anim://"));

    scrollTo(grid, 36 + 168 * 1000);

    await waitFor(() => expect(film.isConnected).toBe(false));
    expect(film).not.toHaveAttribute("src");
  } finally {
    vi.useRealTimers();
  }
});

test("only so many moving pictures play at once, and one that scrolls away gives its place to one that was waiting", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  try {
    const core = fakeCore(bigLibrary);
    core.animatedOf = () => true;
    render(<App />);
    const grid = await screen.findByRole("listbox");
    await waitForNames();
    await waitFor(() => expect(imageOf(tile(16))).not.toBeNull());
    await pass(WAIT_BEFORE_PLAYING_MS + 50);

    // 16 tiles are on screen and 12 more are ready below. Twelve play.
    expect(MOST_PLAYING).toBe(12);
    expect(positionsPlaying()).toEqual([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);

    // One row down: the top row leaves, and a new row comes in.
    scrollTo(grid, 36 + 168);
    await waitFor(() => expect(imageOf(tile(20))).not.toBeNull());
    await pass(WAIT_BEFORE_PLAYING_MS + 50);

    // The row that was waiting plays now; the new row waits in its turn.
    expect(positionsPlaying()).toEqual([
      5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16,
    ]);

    // Far away, where nothing was playing: the places are all free again.
    scrollTo(grid, 36 + 168 * 1000);
    await waitFor(() => expect(imageOf(tile(4_001))).not.toBeNull());
    expect(playingTiles()).toHaveLength(0);
    await pass(WAIT_BEFORE_PLAYING_MS + 50);
    expect(positionsPlaying()).toEqual([
      4_001, 4_002, 4_003, 4_004, 4_005, 4_006, 4_007, 4_008, 4_009, 4_010,
      4_011, 4_012,
    ]);
  } finally {
    vi.useRealTimers();
  }
});

test("a moving picture in the rows kept ready off screen does not play until it scrolls in", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  try {
    const moving = new Set<number>();
    const core = fakeCore(bigLibrary);
    core.animatedOf = (item) => moving.has(item.id);
    render(<App />);
    const grid = await screen.findByRole("listbox");
    await waitForNames();
    // The row just below the window holds four moving pictures.
    const below = [17, 18, 19, 20].map((position) =>
      Number(tile(position).id.replace("tile-", "")),
    );
    for (const id of below) moving.add(id);
    await emit(
      "thumbnails-changed",
      below.map((id) => ({
        id,
        state: "ready",
        version: 1,
        animated: true,
        seq: core.newsSeq(),
      })),
    );
    await waitFor(() => expect(imageOf(tile(17))).not.toBeNull());

    await pass(WAIT_BEFORE_PLAYING_MS * 3);
    expect(playingTiles()).toHaveLength(0);

    scrollTo(grid, 36 + 168);
    await pass(WAIT_BEFORE_PLAYING_MS + 50);
    expect(positionsPlaying()).toEqual([17, 18, 19, 20]);

    // And stops when it scrolls out again.
    scrollTo(grid, 0);
    await waitFor(() => expect(playingTiles()).toHaveLength(0));
  } finally {
    vi.useRealTimers();
  }
});

test("a moving picture that goes online only stops playing and keeps its still thumbnail", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  try {
    const core = await openSkiing((core) => {
      core.animatedOf = (item) => item.id === 4;
    });
    const gif = await screen.findByRole("option", { name: "IMG_0004.jpg" });
    await waitFor(() => expect(imageOf(gif)).not.toBeNull());
    await pass(WAIT_BEFORE_PLAYING_MS + 50);
    expect(filmOf(gif)).not.toBeNull();

    core.thumbStateOf = (item) => (item.id === 4 ? "readyCloud" : "ready");
    await emit("thumbnails-changed", [
      {
        id: 4,
        state: "readyCloud",
        version: 1,
        animated: false,
        seq: core.newsSeq(),
      },
    ]);

    const online = await screen.findByRole("option", {
      name: "IMG_0004.jpg, online only",
    });
    // Nothing asks the core for the file any more.
    expect(filmOf(online)).toBeNull();
    expect(movingPictureOf(online)).toBeNull();
    expect(imageOf(online)).toHaveAttribute("src", "thumb://localhost/4?v=1");
  } finally {
    vi.useRealTimers();
  }
});

test("progress while the backlog runs does not redraw the grid", async () => {
  await openSkiing();
  const frozen = Date.now();
  const now = vi.spyOn(Date, "now").mockReturnValue(frozen);
  try {
    await emit("details-progress", { done: 100, total: 50_000 });
    expect(
      await screen.findByText("Reading details 100 of 50,000"),
    ).toBeInTheDocument();
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 50));
    });
    const drawn = gridRenderCount();

    for (let step = 1; step <= 20; step += 1) {
      await emit("thumbnail-progress", { done: step * 100, total: 50_000 });
      await emit("details-progress", { done: 100 + step, total: 50_000 });
    }

    expect(
      await screen.findByText("Making thumbnails 2,000 of 50,000"),
    ).toBeInTheDocument();
    expect(screen.getByText("Reading details 120 of 50,000")).toBeInTheDocument();
    // Twenty reports must not redraw the grid once each. A few extra draws
    // can be the date-order refresh from the first report landing late.
    expect(gridRenderCount() - drawn).toBeLessThan(5);
  } finally {
    now.mockRestore();
  }
});

test("the status bar says how far the thumbnails have got, and stops when they are done", async () => {
  await openSkiing();

  await emit("thumbnail-progress", { done: 1200, total: 50000 });
  expect(
    await screen.findByText("Making thumbnails 1,200 of 50,000"),
  ).toBeInTheDocument();

  await emit("thumbnail-progress", { done: 50000, total: 50000 });
  await waitFor(() =>
    expect(screen.queryByText(/Making thumbnails/)).toBeNull(),
  );
});

test("the status bar says about how long the thumbnails will still take, once that can be told", async () => {
  await openSkiing();
  const clock = vi.spyOn(performance, "now");

  clock.mockReturnValue(1_000);
  await emit("thumbnail-progress", { done: 0, total: 60000 });
  clock.mockReturnValue(3_000);
  await emit("thumbnail-progress", { done: 200, total: 60000 });
  // Two seconds in, any figure would be a guess.
  expect(
    await screen.findByText("Making thumbnails 200 of 60,000"),
  ).toBeInTheDocument();

  // 100 a second for ten seconds: the rest takes about ten minutes.
  clock.mockReturnValue(11_000);
  await emit("thumbnail-progress", { done: 1000, total: 60000 });
  expect(
    await screen.findByText(
      "Making thumbnails 1,000 of 60,000, about 10 minutes left",
    ),
  ).toBeInTheDocument();
  clock.mockRestore();
});

// Video thumbnails (milestone 6).

const videoTile = () => screen.getByRole("option", { name: /^MOV_0010\.mp4/ });

test("a video's tile shows its thumbnail and how long it lasts", async () => {
  await openSkiing((core) => {
    core.thumbStateOf = () => "ready";
    core.lengthOf = () => 42_000;
  });

  const video = await screen.findByRole("option", {
    name: "MOV_0010.mp4, video, 0:42",
  });
  await waitFor(() =>
    expect(imageOf(video)).toHaveAttribute("src", "thumb://localhost/10?v=1"),
  );
  expect(video.querySelector(".tile-video")).toHaveTextContent("0:42");
  // Photos carry no badge.
  expect(
    screen.getByRole("option", { name: "IMG_0009.jpg" }).querySelector(
      ".tile-video",
    ),
  ).toBeNull();
});

test("a long video's badge counts hours", async () => {
  await openSkiing((core) => {
    core.lengthOf = () => 3_723_000;
  });

  expect(
    await screen.findByRole("option", { name: "MOV_0010.mp4, video, 1:02:03" }),
  ).toBeInTheDocument();
});

// A video's length is read from the file some time after its tile is
// first shown. The tile must not wait for a scroll to show it.
test("a video's length appears on its tile once the core has found it", async () => {
  const core = await openSkiing();
  expect(videoTile().querySelector(".tile-video")).toHaveTextContent("");
  const asked = () =>
    callsTo(core, "get_item_details").flatMap(
      ([, args]) => (args as { ids: number[] }).ids,
    );
  const before = asked().length;

  // Found while reading the files' details…
  core.lengthOf = () => 42_000;
  await emit("details-progress", { done: 12, total: 12 });
  expect(
    await screen.findByRole("option", { name: "MOV_0010.mp4, video, 0:42" }),
  ).toBeInTheDocument();
  // The photos of this folder are not asked about again. The video is.
  // Videos of the folder above, still in the window, are asked too.
  const again = asked().slice(before);
  expect(again).toContain(10);
  expect(again).not.toContain(9);

  // Now that it is known, later news does not ask again.
  await emit("details-progress", { done: 12, total: 12 });
  await emit("thumbnails-changed", [
    { id: 10, state: "ready", version: 5, seq: core.newsSeq() },
  ]);
  await waitFor(() => expect(imageOf(videoTile())).not.toBeNull());
  expect(asked().slice(before)).toEqual(again);
});

test("a length found while the thumbnail was made appears with the thumbnail", async () => {
  const core = await openSkiing((core) => {
    core.thumbStateOf = () => "pending";
  });
  await waitFor(() =>
    expect(videoTile()).toHaveAttribute("data-thumb", "pending"),
  );

  core.lengthOf = () => 7_000;
  await emit("thumbnails-changed", [
    { id: 10, state: "ready", version: 5, seq: core.newsSeq() },
  ]);

  const video = await screen.findByRole("option", {
    name: "MOV_0010.mp4, video, 0:07",
  });
  await waitFor(() =>
    expect(imageOf(video)).toHaveAttribute("src", "thumb://localhost/10?v=5"),
  );
});

test("a video that no picture could be had from shows a strip of film and says it may still play", async () => {
  await openSkiing((core) => {
    core.thumbStateOf = (item) => (item.kind === "video" ? "failed" : "ready");
    core.lengthOf = () => 42_000;
  });

  const video = await screen.findByRole("option", {
    name: "MOV_0010.mp4, video, 0:42, could not be read",
  });
  expect(imageOf(video)).toBeNull();
  expect(video.querySelector("svg.tile-mark")).not.toBeNull();
  expect(video.querySelector(".tile-picture")).toHaveAttribute(
    "title",
    expect.stringContaining("double-click"),
  );
  // The badge stays, so it is still plainly a video.
  expect(video.querySelector(".tile-video")).toHaveTextContent("0:42");
});

test("double-clicking a photo opens it in the window, and a video still opens in the player", async () => {
  const core = await openSkiing();

  fireEvent.doubleClick(screen.getByRole("option", { name: "IMG_0009.jpg" }));
  expect(await screen.findByRole("dialog", { name: "IMG_0009.jpg" })).toBeInTheDocument();
  expect(callsTo(core, "open_original")).toHaveLength(0);
  fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

  fireEvent.doubleClick(videoTile().querySelector(".tile-picture")!);
  await waitFor(() => expect(callsTo(core, "open_original")).toHaveLength(1));
  expect(callsTo(core, "open_original")[0][1]).toEqual({ id: 10 });
  expect(screen.queryByText(/could not be opened/)).toBeNull();
});

test("double-clicking between the tiles opens nothing", async () => {
  const core = await openSkiing();

  fireEvent.doubleClick(screen.getByRole("listbox"));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(callsTo(core, "open_original")).toHaveLength(0);

  fireEvent.doubleClick(screen.getByRole("option", { name: "IMG_0009.jpg" }));
  expect(await screen.findByRole("dialog", { name: "IMG_0009.jpg" })).toBeInTheDocument();
  expect(callsTo(core, "open_original")).toHaveLength(0);
});

test("a photo that is online only opens in the window, and a video still opens in the player", async () => {
  const core = await openSkiing((core) => {
    core.thumbStateOf = (item) => (item.kind === "video" ? "failed" : "cloud");
  });

  fireEvent.doubleClick(await screen.findByRole("option", { name: /^IMG_0009\.jpg/ }));
  expect(await screen.findByRole("dialog", { name: /^IMG_0009\.jpg/ })).toBeInTheDocument();
  fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });

  fireEvent.doubleClick(await screen.findByRole("option", { name: /^MOV_0010\.mp4/ }));

  await waitFor(() => expect(callsTo(core, "open_original")).toHaveLength(1));
  expect(callsTo(core, "open_original")[0][1]).toEqual({ id: 10 });
});

test("a video that cannot be opened says why", async () => {
  await openSkiing((core) => {
    core.openOriginalProblem = "C:\\Pictures\\MOV_0010.mp4 is no longer there.";
  });

  fireEvent.doubleClick(videoTile());

  expect(
    await screen.findByText(
      "The video could not be opened. C:\\Pictures\\MOV_0010.mp4 is no longer there.",
    ),
  ).toBeInTheDocument();
});

test("Enter or Space opens the selected photo fitted to the window, and Esc returns", async () => {
  await openSkiing();
  const grid = screen.getByRole("listbox");

  fireEvent.mouseDown(screen.getByRole("option", { name: "IMG_0009.jpg" }));
  fireEvent.keyDown(grid, { key: "Enter" });

  const dialog = await screen.findByRole("dialog", { name: "IMG_0009.jpg" });
  expect(dialog.querySelector(".viewer-photo")).toHaveAttribute(
    "src",
    expect.stringContaining("view://localhost/9-"),
  );
  expect(dialog).toHaveTextContent("49997 of 50000");

  fireEvent.keyDown(dialog, { key: "ArrowRight" });
  expect(screen.getByRole("dialog", { name: "IMG_0011.jpg" })).toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: "Previous" }));
  expect(screen.getByRole("dialog", { name: "IMG_0009.jpg" })).toBeInTheDocument();

  fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.getByRole("option", { name: "IMG_0009.jpg" })).toHaveAttribute(
    "aria-selected",
    "true",
  );

  fireEvent.keyDown(grid, { key: " " });
  expect(await screen.findByRole("dialog", { name: "IMG_0009.jpg" })).toBeInTheDocument();
});

test("a video in the full-window view shows its thumbnail and opens in the default player", async () => {
  const core = await openSkiing();
  const grid = screen.getByRole("listbox");

  fireEvent.mouseDown(screen.getByRole("option", { name: "MOV_0010.mp4, video" }));
  fireEvent.keyDown(grid, { key: "Enter" });

  const dialog = await screen.findByRole("dialog", { name: "MOV_0010.mp4" });
  expect(dialog.querySelector(".viewer-photo")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Open in default player" }));
  await waitFor(() => expect(callsTo(core, "open_original")).toHaveLength(1));
  expect(callsTo(core, "open_original")[0][1]).toEqual({ id: 10 });
});

test("an online-only photo is shown full-window without being opened", async () => {
  await openSkiing((core) => {
    core.thumbStateOf = () => "cloud";
  });
  const grid = screen.getByRole("listbox");

  fireEvent.mouseDown(await screen.findByRole("option", { name: /^IMG_0009\.jpg/ }));
  fireEvent.keyDown(grid, { key: "Enter" });

  const dialog = await screen.findByRole("dialog");
  expect(dialog.querySelector(".viewer-photo")).toBeNull();
  expect(dialog).toHaveTextContent("online only");
  expect(dialog.querySelector("[src*='view:']")).toBeNull();
});

// The full-window view's right-click menu. The same rows as a tile, for the
// photo on screen. Arrow keys keep moving between photos.

const pictureOf = (dialog: HTMLElement) => {
  const picture = dialog.querySelector(".viewer-picture");
  if (!picture) throw new Error("the full view has no picture");
  return picture;
};

test("right-clicking the photo in the full view offers the tile menu for that photo", async () => {
  const core = await openSkiing();
  fireEvent.mouseDown(screen.getByRole("option", { name: "IMG_0009.jpg" }));
  fireEvent.keyDown(screen.getByRole("listbox"), { key: "Enter" });
  const dialog = await screen.findByRole("dialog", { name: "IMG_0009.jpg" });

  expect(
    fireEvent.contextMenu(pictureOf(dialog).querySelector(".viewer-photo")!, {
      button: 2,
      clientX: 400,
      clientY: 280,
    }),
  ).toBe(false);

  const menu = screen.getByRole("menu");
  expect(
    within(menu)
      .getAllByRole("menuitem")
      .map((item) => item.textContent),
  ).toEqual([
    "Open",
    "Open with…",
    "Rename…",
    "Batch rename…",
    "Move to new folder…",
    "Split folder here",
    "Save image as…",
    "Show in folder",
    "Copy full path",
    "Copy",
    "Delete",
    "Rotate right",
    "Rotate left",
    "Export…",
    "Star",
    "Undo",
  ]);
  expect(menuItem("Batch rename…")).toHaveAttribute("aria-disabled", "true");
  expect(menuItem("Save image as…")).toHaveAttribute("aria-disabled", "false");
  expect(menu).toHaveFocus();
  // The photo stays up.
  expect(screen.getByRole("dialog", { name: "IMG_0009.jpg" })).toBeInTheDocument();

  fireEvent.click(menuItem("Open with…"));
  await waitFor(() => expect(callsTo(core, "open_with")).toHaveLength(1));
  expect(callsTo(core, "open_with")[0][1]).toEqual({ id: 9 });
  expect(screen.queryByRole("menu")).toBeNull();
  expect(screen.getByRole("dialog", { name: "IMG_0009.jpg" })).toBeInTheDocument();
});

test("the full view's menu saves a copy, copies the path, and shows the file in its folder", async () => {
  const core = await openSkiing();
  const writeText = vi.fn().mockResolvedValue(undefined);
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { writeText },
  });
  fireEvent.mouseDown(screen.getByRole("option", { name: "IMG_0009.jpg" }));
  fireEvent.keyDown(screen.getByRole("listbox"), { key: "Enter" });
  const dialog = await screen.findByRole("dialog", { name: "IMG_0009.jpg" });

  fireEvent.contextMenu(pictureOf(dialog), { button: 2, clientX: 400, clientY: 280 });
  fireEvent.click(menuItem("Save image as…"));
  expect(
    await screen.findByText("Saved a copy of IMG_0009.jpg in /home/me/Desktop"),
  ).toBeInTheDocument();
  expect(callsTo(core, "save_copy").map(([, args]) => args)).toEqual([{ id: 9 }]);
  expect(screen.getByRole("dialog", { name: "IMG_0009.jpg" })).toBeInTheDocument();

  fireEvent.contextMenu(pictureOf(dialog), { button: 2, clientX: 400, clientY: 280 });
  fireEvent.click(menuItem("Copy full path"));
  await waitFor(() =>
    expect(writeText).toHaveBeenCalledWith("C:\\Pictures\\Skiing\\IMG_0009.jpg"),
  );
  expect(await screen.findByText("Copied the path.")).toBeInTheDocument();

  fireEvent.contextMenu(pictureOf(dialog), { button: 2, clientX: 400, clientY: 280 });
  fireEvent.click(menuItem("Show in folder"));
  await waitFor(() =>
    expect(callsTo(core, "show_in_folder").map(([, args]) => args)).toEqual([{ id: 9 }]),
  );
});

test("a video in the full view says Save video as, and the menu is for that video", async () => {
  const core = await openSkiing();
  fireEvent.mouseDown(screen.getByRole("option", { name: "MOV_0010.mp4, video" }));
  fireEvent.keyDown(screen.getByRole("listbox"), { key: "Enter" });
  const dialog = await screen.findByRole("dialog", { name: "MOV_0010.mp4" });

  fireEvent.contextMenu(pictureOf(dialog), { button: 2, clientX: 420, clientY: 300 });

  expect(menuItem("Save video as…")).toBeInTheDocument();
  expect(screen.queryByRole("menuitem", { name: "Save image as…" })).toBeNull();
  fireEvent.click(menuItem("Show in folder"));
  await waitFor(() =>
    expect(callsTo(core, "show_in_folder").map(([, args]) => args)).toEqual([{ id: 10 }]),
  );
});

test("arrow keys still move between photos, and Escape closes the menu before the view", async () => {
  await openSkiing();
  fireEvent.mouseDown(screen.getByRole("option", { name: "IMG_0009.jpg" }));
  fireEvent.keyDown(screen.getByRole("listbox"), { key: "Enter" });
  const dialog = await screen.findByRole("dialog", { name: "IMG_0009.jpg" });

  fireEvent.contextMenu(pictureOf(dialog), { button: 2, clientX: 400, clientY: 280 });
  // The menu has the arrow keys. The photo does not change.
  fireEvent.keyDown(dialog, { key: "ArrowRight" });
  fireEvent.keyDown(screen.getByRole("menu"), { key: "ArrowDown" });
  expect(screen.getByRole("dialog", { name: "IMG_0009.jpg" })).toBeInTheDocument();

  fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
  expect(screen.queryByRole("menu")).toBeNull();
  expect(screen.getByRole("dialog", { name: "IMG_0009.jpg" })).toBeInTheDocument();
  expect(dialog).toHaveFocus();

  fireEvent.keyDown(dialog, { key: "ArrowRight" });
  const next = screen.getByRole("dialog", { name: "IMG_0011.jpg" });
  fireEvent.keyDown(next, { key: "ArrowLeft" });
  expect(screen.getByRole("dialog", { name: "IMG_0009.jpg" })).toBeInTheDocument();

  fireEvent.contextMenu(pictureOf(screen.getByRole("dialog")), { button: 2, clientX: 400, clientY: 280 });
  fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
  fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("right-clicking the full view's bar or filmstrip opens no menu", async () => {
  await openSkiing();
  fireEvent.mouseDown(screen.getByRole("option", { name: "IMG_0009.jpg" }));
  fireEvent.keyDown(screen.getByRole("listbox"), { key: "Enter" });
  const dialog = await screen.findByRole("dialog", { name: "IMG_0009.jpg" });

  fireEvent.contextMenu(screen.getByRole("button", { name: "Back" }), { button: 2 });
  fireEvent.contextMenu(screen.getByRole("button", { name: "Previous" }), { button: 2 });
  fireEvent.contextMenu(screen.getByRole("button", { name: "Next" }), { button: 2 });
  fireEvent.contextMenu(dialog.querySelector(".filmstrip")!, { button: 2, clientX: 200, clientY: 560 });
  expect(screen.queryByRole("menu")).toBeNull();

  // The keyboard's menu key still opens it for the photo on screen.
  fireEvent.contextMenu(dialog, { button: 0 });
  expect(menuItem("Save image as…")).toBeInTheDocument();
  expect(screen.getByRole("dialog", { name: "IMG_0009.jpg" })).toBeInTheDocument();
});

test("the full view's menu is for the photo on screen, not the rest of a grid selection", async () => {
  await openSkiing();
  fireEvent.mouseDown(videoTile());
  fireEvent.mouseDown(photoTile(), { ctrlKey: true });
  fireEvent.keyDown(screen.getByRole("listbox"), { key: "Enter" });
  const dialog = await screen.findByRole("dialog", { name: "IMG_0009.jpg" });

  fireEvent.contextMenu(pictureOf(dialog), { button: 2, clientX: 400, clientY: 280 });

  expect(menuItem("Save image as…")).toHaveAttribute("aria-disabled", "false");
  expect(menuItem("Open")).toHaveAttribute("aria-disabled", "false");
  expect(screen.queryByRole("menuitem", { name: "Save the selected as…" })).toBeNull();
  expect(screen.getByRole("menu")).not.toHaveTextContent("one item at a time");
});

test("an online-only photo's full view still has the menu, and does not open the file to build it", async () => {
  const core = await openSkiing((core) => {
    core.thumbStateOf = () => "cloud";
  });
  fireEvent.mouseDown(await screen.findByRole("option", { name: /^IMG_0009\.jpg/ }));
  fireEvent.keyDown(screen.getByRole("listbox"), { key: "Enter" });
  const dialog = await screen.findByRole("dialog");

  fireEvent.contextMenu(pictureOf(dialog), { button: 2, clientX: 400, clientY: 280 });
  expect(menuItem("Save image as…")).toBeInTheDocument();
  expect(callsTo(core, "open_with")).toHaveLength(0);
  fireEvent.click(menuItem("Open with…"));
  await waitFor(() => expect(callsTo(core, "open_with")).toHaveLength(1));
  expect(callsTo(core, "open_with")[0][1]).toEqual({ id: 9 });
  expect(dialog.querySelector("[src*='view:']")).toBeNull();
});

test("Open says why a photo could not be opened", async () => {
  await openSkiing((core) => {
    core.openOriginalProblem = "C:\\Pictures\\IMG_0009.jpg is no longer there.";
  });

  fireEvent.contextMenu(drawnPicture(screen.getByRole("option", { name: "IMG_0009.jpg" })), {
    button: 2,
    clientX: 300,
    clientY: 200,
  });
  fireEvent.click(screen.getByRole("menuitem", { name: "Open" }));

  expect(
    await screen.findByText("C:\\Pictures\\IMG_0009.jpg is no longer there."),
  ).toBeInTheDocument();
});

// The right-click menu.

const photoTile = () => screen.getByRole("option", { name: "IMG_0009.jpg" });
const menuItem = (name: string | RegExp) => screen.getByRole("menuitem", { name });
/**
 * The drawn thumbnail, or the grey square when no picture has been drawn
 * yet. The cell around that picture is empty space.
 */
function drawnPicture(tile: HTMLElement): HTMLElement {
  return (
    tile.querySelector<HTMLElement>(
      ".tile-image, .tile-film, .tile-star, .tile-video, .tile-online, .tile-mark",
    ) ??
    tile.querySelector<HTMLElement>(".tile-picture") ??
    tile
  );
}
const rightClick = (tile: HTMLElement) =>
  fireEvent.contextMenu(drawnPicture(tile), { button: 2, clientX: 300, clientY: 200 });

test("right-clicking a photo selects it and offers to save a copy or show it in its folder", async () => {
  await openSkiing();

  // Lightfolder's menu takes the place of the web engine's own.
  expect(rightClick(photoTile())).toBe(false);

  const menu = screen.getByRole("menu");
  expect(
    within(menu)
      .getAllByRole("menuitem")
      .map((item) => item.textContent),
  ).toEqual([
    "Open",
    "Open with…",
    "Rename…",
    "Batch rename…",
    "Move to new folder…",
    "Split folder here",
    "Save image as…",
    "Show in folder",
    "Copy full path",
    "Copy",
    "Delete",
    "Rotate right",
    "Rotate left",
    "Export…",
    "Star",
    "Undo",
  ]);
  expect(selectedNames()).toEqual(["IMG_0009.jpg"]);
  expect(menu).toHaveFocus();
  expect(within(menu).queryByRole("menuitemradio")).toBeNull();
});

test("a starred photo shows a star, and Star and Unstar in the menu change it", async () => {
  const core = await openSkiing((prepared) => {
    const photo = prepared.items().find((item) => item.name === "IMG_0009.jpg");
    if (photo) photo.starred = true;
  });

  const starred = screen.getByRole("option", { name: "IMG_0009.jpg, starred" });
  expect(starred.querySelector(".tile-star")).not.toBeNull();

  rightClick(starred);
  fireEvent.click(menuItem("Unstar"));

  await waitFor(() =>
    expect(screen.getByRole("option", { name: "IMG_0009.jpg" })).toBeInTheDocument(),
  );
  expect(screen.getByRole("option", { name: "IMG_0009.jpg" }).querySelector(".tile-star")).toBeNull();
  expect(callsTo(core, "set_starred").at(-1)?.[1]).toEqual({
    ids: [Number(starred.id.replace("tile-", ""))],
    starred: false,
  });

  rightClick(screen.getByRole("option", { name: "IMG_0009.jpg" }));
  fireEvent.click(menuItem("Star"));
  expect(screen.getByRole("option", { name: "IMG_0009.jpg, starred" }).querySelector(".tile-star")).not.toBeNull();
  expect(callsTo(core, "set_starred").at(-1)?.[1]).toMatchObject({ starred: true });
});

test("Star on several selected photos stars each of them", async () => {
  const core = await openSkiing();
  const [first, second] = tiles();
  fireEvent.mouseDown(first);
  fireEvent.mouseDown(second, { metaKey: true });

  rightClick(second);
  expect(menuItem("Star")).toBeInTheDocument();
  fireEvent.click(menuItem("Star"));

  const starred = callsTo(core, "set_starred").at(-1)?.[1] as {
    ids: number[];
    starred: boolean;
  };
  expect(starred.starred).toBe(true);
  expect(starred.ids).toHaveLength(2);
  expect(first).toHaveAttribute("aria-label", expect.stringContaining(", starred"));
  expect(second).toHaveAttribute("aria-label", expect.stringContaining(", starred"));
  expect(first.querySelector(".tile-star")).not.toBeNull();
  expect(second.querySelector(".tile-star")).not.toBeNull();

  rightClick(second);
  expect(menuItem("Unstar")).toBeInTheDocument();
});

test("a star the core refuses does not stay on the photo", async () => {
  await openSkiing((prepared) => {
    prepared.starProblem = "The index could not be written.";
  });

  rightClick(photoTile());
  fireEvent.click(menuItem("Star"));

  expect(await screen.findByText("The index could not be written.")).toBeInTheDocument();
  expect(photoTile().querySelector(".tile-star")).toBeNull();
});

test("the full-window view shows a star, and its menu and Star button use the same star", async () => {
  const core = await openSkiing();
  const photo = photoTile();
  fireEvent.doubleClick(photo);

  const dialog = await screen.findByRole("dialog");
  expect(dialog.querySelector(".viewer-star")).toBeNull();
  const name = dialog.getAttribute("aria-label") ?? "";
  expect(name).not.toContain("starred");

  fireEvent.click(within(dialog).getByRole("button", { name: "Star" }));
  expect(dialog.querySelector(".viewer-star")).not.toBeNull();
  expect(dialog).toHaveAttribute("aria-label", `${name}, starred`);
  expect(within(dialog).getByRole("button", { name: "Starred" })).toHaveAttribute(
    "aria-pressed",
    "true",
  );

  expect(
    fireEvent.contextMenu(dialog.querySelector(".viewer-picture")!, {
      button: 2,
      clientX: 400,
      clientY: 300,
    }),
  ).toBe(false);
  const menu = screen.getByRole("menu");
  expect(within(menu).getByRole("menuitem", { name: "Unstar" })).toBeInTheDocument();
  expect(within(menu).getByRole("menuitem", { name: "Open" })).toBeInTheDocument();
  fireEvent.click(within(menu).getByRole("menuitem", { name: "Unstar" }));

  expect(screen.queryByRole("menu")).toBeNull();
  expect(dialog.querySelector(".viewer-star")).toBeNull();
  expect(dialog).toHaveAttribute("aria-label", name);
  expect(callsTo(core, "set_starred")).toHaveLength(2);

  fireEvent.keyDown(dialog, { key: "s" });
  expect(dialog.querySelector(".viewer-star")).not.toBeNull();
  fireEvent.keyDown(dialog, { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(photo.querySelector(".tile-star")).not.toBeNull();
  expect(photo).toHaveAttribute("aria-label", "IMG_0009.jpg, starred");
});

test("a starred photo's thumbnail along the bottom of the full view carries the star", async () => {
  await openApp();
  fireEvent.doubleClick(tile(1));

  const dialog = await screen.findByRole("dialog");
  fireEvent.keyDown(dialog, { key: "s" });

  const cell = dialog.querySelector(".strip-cell.current");
  expect(cell).not.toBeNull();
  expect(cell).toHaveAttribute("aria-label", expect.stringContaining(", starred"));
  expect(cell?.querySelector(".strip-star")).not.toBeNull();

  // The filmstrip is not the photo, so a right-click there opens no menu.
  fireEvent.contextMenu(cell!, { button: 2, clientX: 40, clientY: 560 });
  expect(screen.queryByRole("menu")).toBeNull();
  expect(cell?.querySelector(".strip-star")).not.toBeNull();
});

test("Open with asks the system, and Copy full path copies its path", async () => {
  const core = await openSkiing();
  const writeText = vi.fn().mockResolvedValue(undefined);
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { writeText },
  });

  rightClick(photoTile());
  expect(callsTo(core, "open_with")).toHaveLength(0);
  fireEvent.click(menuItem("Open with…"));
  await waitFor(() => expect(callsTo(core, "open_with")).toHaveLength(1));
  expect(callsTo(core, "open_with")[0][1]).toEqual({ id: 9 });
  expect(screen.queryByRole("menu", { name: "Open with" })).toBeNull();

  rightClick(photoTile());
  fireEvent.click(menuItem("Copy full path"));
  await waitFor(() =>
    expect(writeText).toHaveBeenCalledWith("C:\\Pictures\\Skiing\\IMG_0009.jpg"),
  );
  expect(await screen.findByText("Copied the path.")).toBeInTheDocument();
  expect(callsTo(core, "item_path")[0][1]).toEqual({ id: 9 });
});

test("moving to a new folder shows what will happen, and waits for a yes", async () => {
  await openSkiing();
  rightClick(photoTile());
  fireEvent.click(menuItem("Move to new folder…"));

  const dialog = await screen.findByRole("dialog", { name: "Move files?" });
  expect(
    await within(dialog).findByText(/Move 1 file from Skiing into a new folder named Skiing 2/),
  ).toBeInTheDocument();
  expect(dialog).toHaveTextContent("Nothing is changed until you choose Move.");
  fireEvent.click(screen.getByRole("button", { name: "Move" }));

  expect(await screen.findByText("Moved 1 file to Skiing 2.")).toBeInTheDocument();
  expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
});

test("a moved photo leaves the folder at once, without scrolling", async () => {
  const core = await openSkiing();
  const grid = screen.getByRole("listbox");
  const scrollTop = grid.scrollTop;
  expect(screen.getByRole("heading", { name: "Skiing" })).toHaveTextContent("12");

  rightClick(photoTile());
  fireEvent.click(menuItem("Move to new folder…"));
  const move = await screen.findByRole("button", { name: "Move" });
  await waitFor(() => expect(move).toBeEnabled());
  const asked = callsTo(core, "get_continuous_items").length;
  fireEvent.click(move);

  expect(await screen.findByText("Moved 1 file to Skiing 2.")).toBeInTheDocument();
  // The stand-in core has not moved the file, and the window was not scrolled.
  expect(screen.queryByRole("option", { name: "IMG_0009.jpg" })).not.toBeInTheDocument();
  expect(screen.getByRole("heading", { name: "Skiing" })).toHaveTextContent("11");
  // The left-hand list follows the library snapshot, which has not moved the file yet.
  expect(screen.getByRole("button", { name: /^Skiing/ })).toHaveTextContent("12");
  expect(grid.scrollTop).toBe(scrollTop);
  expect(screen.getByText("49,999 items")).toBeInTheDocument();
  expect(callsTo(core, "get_continuous_items")).toHaveLength(asked);

  // A list asked for after the move is the truth. This one still has the file in Skiing.
  await act(() => emit("library-changed"));
  expect(await screen.findByRole("option", { name: "IMG_0009.jpg" })).toBeInTheDocument();
  expect(screen.getByRole("heading", { name: "Skiing" })).toHaveTextContent("12");

  // Once the core lists it in the new folder, that is where it shows.
  // Folders are shared with later tests, so put them back afterwards.
  const pictures = core.library.libraryFolders[0];
  const originalFolders = pictures.folders;
  const skiing = originalFolders.find((folder) => folder.id === 11);
  expect(skiing).toBeDefined();
  const originalCount = skiing!.itemCount;
  const moved = core.items().find((item) => item.id === 9);
  expect(moved?.folderId).toBe(11);
  try {
    moved!.folderId = 99;
    skiing!.itemCount = 11;
    pictures.folders = [
      ...originalFolders,
      {
        id: 99,
        relPath: "2018/Skiing 2",
        itemCount: 1,
        dateMs: Date.UTC(2020, 0, 1),
      },
    ];
    await act(() => emit("library-changed"));
    scrollTo(grid, 0);
    expect(await screen.findByRole("heading", { name: "Skiing 2" })).toBeInTheDocument();
    // Item 9 is the file that left. Lisbon also has a photo of this name.
    const shown = document.getElementById("tile-9");
    expect(shown).toHaveAttribute("aria-posinset", "1");
    expect(shown).toHaveAttribute("aria-label", "IMG_0009.jpg");
    expect(screen.getByText("50,000 items")).toBeInTheDocument();

    fireEvent.click(screen.getByTitle("/Users/me/Pictures/2018/Skiing").closest("button")!);
    await waitFor(() =>
      expect(screen.getByRole("heading", { name: "Skiing" })).toHaveTextContent("11"),
    );
    expect(document.getElementById("tile-9")).toBeNull();
  } finally {
    skiing!.itemCount = originalCount;
    pictures.folders = originalFolders;
  }
});

test("several selected photos leave together, and a skipped move leaves them put", async () => {
  const core = await openSkiing();
  fireEvent.mouseDown(photoTile());
  fireEvent.mouseDown(videoTile(), { ctrlKey: true });
  rightClick(photoTile());
  fireEvent.click(menuItem("Move to new folder…"));
  const move = await screen.findByRole("button", { name: "Move" });
  await waitFor(() => expect(move).toBeEnabled());
  fireEvent.click(move);

  expect(await screen.findByText("Moved 1 file to Skiing 2.")).toBeInTheDocument();
  expect(screen.queryByRole("option", { name: "IMG_0009.jpg" })).not.toBeInTheDocument();
  expect(screen.queryByRole("option", { name: /^MOV_0010\.mp4/ })).not.toBeInTheDocument();
  expect(screen.getByRole("heading", { name: "Skiing" })).toHaveTextContent("10");

  core.undoMoveResult = { moved: 2, skipped: 0, sentence: "Put 2 files back." };
  fireEvent.keyDown(screen.getByRole("listbox"), { key: "z", ctrlKey: true });
  expect(await screen.findByText("Put 2 files back.")).toBeInTheDocument();
  expect(screen.getByRole("option", { name: "IMG_0009.jpg" })).toBeInTheDocument();
  expect(screen.getByRole("option", { name: /^MOV_0010\.mp4/ })).toBeInTheDocument();
  expect(screen.getByRole("heading", { name: "Skiing" })).toHaveTextContent("12");

  core.moveResult = {
    moved: 0,
    skipped: 1,
    sentence: "Moved 0 files to Skiing 2. 1 left as they were.",
  };
  rightClick(photoTile());
  fireEvent.click(menuItem("Move to new folder…"));
  const skipped = await screen.findByRole("button", { name: "Move" });
  await waitFor(() => expect(skipped).toBeEnabled());
  fireEvent.click(skipped);
  expect(await screen.findByText(/left as they were/)).toBeInTheDocument();
  expect(screen.getByRole("option", { name: "IMG_0009.jpg" })).toBeInTheDocument();
});

test("Delete asks before anything goes to the bin", async () => {
  await openSkiing();
  fireEvent.mouseDown(photoTile());
  fireEvent.keyDown(screen.getByRole("listbox"), { key: "Delete" });

  const dialog = await screen.findByRole("dialog", { name: "Delete?" });
  expect(await within(dialog).findByText(/Recycle Bin or Trash/)).toBeInTheDocument();
  expect(dialog).toHaveTextContent("when you confirm");
  expect(dialog).toHaveTextContent("Undo will not bring it back.");
  expect(dialog).not.toHaveTextContent("restore it");
  expect(dialog).not.toHaveTextContent("Nothing is deleted until");
  fireEvent.click(within(dialog).getByRole("button", { name: "Delete" }));
  expect(
    await screen.findByText("Deleted 1 file. It is in the Recycle Bin or Trash."),
  ).toBeInTheDocument();
});

test("a deleted photo leaves the grid before the library is listed again", async () => {
  const core = await openSkiing();
  const asked = callsTo(core, "get_continuous_items").length;
  fireEvent.mouseDown(photoTile());
  fireEvent.keyDown(screen.getByRole("listbox"), { key: "Delete" });
  const dialog = await screen.findByRole("dialog", { name: "Delete?" });
  fireEvent.click(within(dialog).getByRole("button", { name: "Delete" }));

  await waitFor(() =>
    expect(screen.queryByRole("option", { name: "IMG_0009.jpg" })).toBeNull(),
  );
  expect(screen.getByText("49,999 items")).toBeInTheDocument();
  expect(screen.queryByText("1 selected")).toBeNull();
  // The full list was not asked for again. The thumbnail is already gone.
  expect(callsTo(core, "get_continuous_items")).toHaveLength(asked);
});

test("a delete that leaves a file as it was keeps that thumbnail", async () => {
  const core = await openSkiing();
  const photo = core
    .items()
    .find((item) => item.folderId === 11 && item.name === "IMG_0009.jpg");
  core.deleteRemoved = [photo!.id];
  fireEvent.mouseDown(photoTile());
  fireEvent.mouseDown(videoTile(), { ctrlKey: true });
  fireEvent.keyDown(screen.getByRole("listbox"), { key: "Delete" });
  const dialog = await screen.findByRole("dialog", { name: "Delete?" });
  fireEvent.click(within(dialog).getByRole("button", { name: "Delete" }));

  await waitFor(() =>
    expect(screen.queryByRole("option", { name: "IMG_0009.jpg" })).toBeNull(),
  );
  expect(screen.getByRole("option", { name: /^MOV_0010\.mp4/ })).toBeInTheDocument();
  expect(screen.getByText("49,999 items")).toBeInTheDocument();
});

test("a file put back from the bin shows again when a later list arrives", async () => {
  await openSkiing();
  fireEvent.mouseDown(photoTile());
  fireEvent.keyDown(screen.getByRole("listbox"), { key: "Delete" });
  const dialog = await screen.findByRole("dialog", { name: "Delete?" });
  fireEvent.click(within(dialog).getByRole("button", { name: "Delete" }));
  await waitFor(() =>
    expect(screen.queryByRole("option", { name: "IMG_0009.jpg" })).toBeNull(),
  );

  // The stand-in still lists the file, as the index would after a restore.
  await emit("library-changed");
  expect(
    await screen.findByRole("option", { name: "IMG_0009.jpg" }),
  ).toBeInTheDocument();
  expect(screen.getByText("50,000 items")).toBeInTheDocument();
});

test("batch rename shows the old and new names and waits for a yes", async () => {
  const core = await openSkiing();
  fireEvent.mouseDown(photoTile());
  fireEvent.mouseDown(videoTile(), { ctrlKey: true });
  rightClick(photoTile());
  fireEvent.click(menuItem("Batch rename…"));

  const dialog = await screen.findByRole("dialog", { name: "Rename these files?" });
  expect(await within(dialog).findByText("Rename 2 files.")).toBeInTheDocument();
  expect(dialog).toHaveTextContent("Lisbon_2019-03-12_001.jpg");
  expect(dialog).toHaveTextContent("Nothing is changed until you choose Rename.");
  fireEvent.click(within(dialog).getByRole("button", { name: "Rename" }));
  expect(await screen.findByText("Renamed 2 files.")).toBeInTheDocument();
  expect(callsTo(core, "commit_batch_rename")).toHaveLength(1);
});

test("export asks before smaller copies are written", async () => {
  const core = await openSkiing();
  fireEvent.mouseDown(photoTile());
  rightClick(photoTile());
  fireEvent.click(menuItem("Export…"));

  const dialog = await screen.findByRole("dialog", { name: "Export copies?" });
  expect(dialog).toHaveTextContent("The originals are not changed.");
  fireEvent.click(within(dialog).getByRole("button", { name: "Export" }));
  expect(await screen.findByText("Exported 1 photo.")).toBeInTheDocument();
  expect(callsTo(core, "export_photos")).toHaveLength(1);
});

test("a Live Photo export lets you choose the frame", async () => {
  const core = await openSkiing((fake) => {
    fake.livePhotos = [
      {
        id: 10,
        name: "IMG_7330.MOV",
        durationMs: 3_000,
        maxMs: 3_000,
        offline: false,
        paired: true,
      },
    ];
  });
  fireEvent.mouseDown(photoTile());
  rightClick(photoTile());
  fireEvent.click(menuItem("Export…"));

  const dialog = await screen.findByRole("dialog", { name: "Export copies?" });
  const slider = await within(dialog).findByRole("slider", { name: "Frame of IMG_7330.MOV" });
  expect(within(dialog).getByText("Opening frame")).toBeInTheDocument();
  expect(dialog).toHaveTextContent("When its still photo is selected as well");
  fireEvent.change(slider, { target: { value: "1500" } });
  expect(within(dialog).getByText("1.5 seconds in")).toBeInTheDocument();
  await waitFor(() => {
    const frames = callsTo(core, "live_photo_frame");
    expect(frames.some(([, args]) => (args as { atMs: number }).atMs === 1500)).toBe(true);
  });
  fireEvent.click(within(dialog).getByRole("button", { name: "Export" }));
  expect(await screen.findByText("Exported 1 photo.")).toBeInTheDocument();
  expect(callsTo(core, "export_photos")[0][1]).toMatchObject({
    frames: [{ id: 10, atMs: 1500 }],
  });
});

test("an online-only Live Photo is not opened to choose a frame", async () => {
  const core = await openSkiing((fake) => {
    fake.livePhotos = [
      {
        id: 10,
        name: "IMG_7330.MOV",
        durationMs: 3_000,
        maxMs: 3_000,
        offline: true,
        paired: true,
      },
    ];
  });
  fireEvent.mouseDown(photoTile());
  rightClick(photoTile());
  fireEvent.click(menuItem("Export…"));

  const dialog = await screen.findByRole("dialog", { name: "Export copies?" });
  expect(await within(dialog).findByText(/IMG_7330.MOV is online only/)).toBeInTheDocument();
  expect(dialog).toHaveTextContent("will not be downloaded");
  expect(within(dialog).queryByRole("slider")).not.toBeInTheDocument();
  await new Promise((resolve) => setTimeout(resolve, 250));
  expect(callsTo(core, "live_photo_frame")).toHaveLength(0);
  fireEvent.click(within(dialog).getByRole("button", { name: "Export" }));
  expect(await screen.findByText("Exported 1 photo.")).toBeInTheDocument();
  expect(callsTo(core, "export_photos")[0][1]).toMatchObject({ frames: [] });
});

test("rotate asks before a photo is turned", async () => {
  const core = await openSkiing();
  fireEvent.mouseDown(photoTile());
  rightClick(photoTile());
  fireEvent.click(menuItem("Rotate right"));

  const dialog = await screen.findByRole("dialog", { name: "Turn right?" });
  expect(dialog).toHaveTextContent("Nothing is changed until you choose Turn.");
  fireEvent.click(within(dialog).getByRole("button", { name: "Turn" }));
  expect(await screen.findByText("Turned 1 photo.")).toBeInTheDocument();
  expect(callsTo(core, "commit_rotate")).toHaveLength(1);
});

test("F2 asks before renaming and the ending is not edited", async () => {
  await openSkiing();
  fireEvent.mouseDown(photoTile());
  fireEvent.keyDown(screen.getByRole("listbox"), { key: "F2" });

  const dialog = await screen.findByRole("dialog", { name: "Rename?" });
  expect(screen.queryByRole("dialog", { name: "Rename folder?" })).toBeNull();
  expect(await within(dialog).findByText(/Rename IMG_0009.jpg to trip.jpg/)).toBeInTheDocument();
  expect(dialog).toHaveTextContent("Nothing is changed until you choose Rename.");
  const field = within(dialog).getByLabelText("New file name");
  expect(field).toHaveValue("IMG_0009");
  expect(dialog).toHaveTextContent(".jpg");
  fireEvent.click(screen.getByRole("button", { name: "Rename" }));
  expect(await screen.findByText("Renamed IMG_0009.jpg to trip.jpg.")).toBeInTheDocument();
});

test("a video's menu says video", async () => {
  await openSkiing();

  rightClick(videoTile());

  expect(menuItem("Save video as…")).toBeInTheDocument();
});

test("right-clicking empty space offers the Sort box's orders", async () => {
  const { core, grid } = await openApp();
  fireEvent.mouseDown(tile(3));

  const space = grid.querySelector(".grid-space");
  expect(space).not.toBeNull();
  // The web engine's own menu does not open.
  expect(
    fireEvent.contextMenu(space!, { button: 2, clientX: 12, clientY: 400 }),
  ).toBe(false);

  const menu = screen.getByRole("menu", { name: "Sort" });
  const box = screen.getByRole("combobox", { name: "Sort" });
  const orders = within(box)
    .getAllByRole("option")
    .map((option) => option.textContent);
  expect(
    within(menu)
      .getAllByRole("menuitemradio")
      .map((item) => item.textContent?.replace(/^✓/, "")),
  ).toEqual(orders);
  const current = within(box).getByRole("option", { selected: true });
  expect(
    within(menu).getByRole("menuitemradio", { name: current.textContent ?? "" }),
  ).toHaveAttribute("aria-checked", "true");
  expect(
    within(menu)
      .getAllByRole("menuitemradio")
      .filter((item) => item.getAttribute("aria-checked") === "true"),
  ).toHaveLength(1);
  // A background click is not a tile, and it does not offer a new folder.
  expect(within(menu).queryByRole("menuitem")).toBeNull();
  expect(menu).not.toHaveTextContent(/folder/i);
  expect(selectedNames()).toEqual(["IMG_0003.jpg"]);

  fireEvent.click(within(menu).getByRole("menuitemradio", { name: "Name, Z to A" }));

  expect(screen.queryByRole("menu")).toBeNull();
  expect(box).toHaveValue("name-z-a");
  expect(grid).toHaveFocus();
  // A sort keeps the selection, and the window stays on that photo, so the
  // first photo of the new order is above the window until we scroll up.
  await waitFor(() => expect(selectedNames()).toEqual(["IMG_0003.jpg"]));
  expect(callsTo(core, "get_continuous_items").at(-1)?.[1]).toMatchObject({
    sort: { by: "name", descending: true },
  });
  scrollTo(grid, 0);
  await waitFor(() =>
    expect(tile(1)).toHaveAttribute("aria-label", "MOV_49980.mp4, video"),
  );
  expect(tileNames().slice(0, 3)).toEqual([
    "MOV_49980.mp4, video",
    "MOV_49970.mp4, video",
    "MOV_49960.mp4, video",
  ]);
  await waitFor(() => {
    const saved = callsTo(core, "remember_setting").find(
      ([, args]) => (args as { name: string }).name === "sort",
    );
    expect(saved?.[1]).toEqual({ name: "sort", value: '"name-z-a"' });
  });
});

test("right-clicking a folder heading offers the sort, not the tile menu", async () => {
  await openApp();

  fireEvent.contextMenu(screen.getByRole("heading", { name: "Lisbon" }), {
    button: 2,
    clientX: 40,
    clientY: 20,
  });

  expect(screen.getByRole("menu", { name: "Sort" })).toBeInTheDocument();
  expect(screen.queryByRole("menuitem", { name: "Open" })).toBeNull();
  expect(screen.queryByRole("menuitem", { name: /folder/i })).toBeNull();
});

test("right-clicking the white around a fitted photo offers the sort", async () => {
  await openSkiing((core) => {
    core.thumbStateOf = () => "ready";
    const photo = core.items().find((item) => item.name === "IMG_0009.jpg");
    if (photo) photo.starred = true;
  });

  const photo = screen.getByRole("option", { name: "IMG_0009.jpg, starred" });
  fireEvent.mouseDown(photo);
  await waitFor(() =>
    expect(imageOf(photo)).toHaveAttribute("src", expect.stringContaining("thumb://")),
  );
  // Twice as wide as it is tall, so the square has white above and below.
  loadPicture(photo, 400, 200);
  expect(selectedNames()).toEqual(["IMG_0009.jpg, starred"]);

  const square = photo.querySelector(".tile-picture");
  expect(square).not.toBeNull();
  // The white inside the square is not the photo.
  expect(
    fireEvent.contextMenu(square!, { button: 2, clientX: 40, clientY: 30 }),
  ).toBe(false);
  expect(screen.getByRole("menu", { name: "Sort" })).toBeInTheDocument();
  expect(screen.queryByRole("menuitem", { name: "Open" })).toBeNull();
  expect(selectedNames()).toEqual(["IMG_0009.jpg, starred"]);
  fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });

  // The rest of the cell, outside the square, is the same empty space.
  expect(fireEvent.contextMenu(photo, { button: 2, clientX: 8, clientY: 8 })).toBe(false);
  expect(screen.getByRole("menu", { name: "Sort" })).toBeInTheDocument();
  expect(screen.queryByRole("menuitem", { name: "Open" })).toBeNull();
  fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });

  // The drawn thumbnail, and the star that sits on it, still open the photo's menu.
  fireEvent.contextMenu(imageOf(photo)!, { button: 2, clientX: 90, clientY: 80 });
  expect(screen.getByRole("menuitem", { name: "Open" })).toBeInTheDocument();
  expect(screen.queryByRole("menu", { name: "Sort" })).toBeNull();
  fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });

  const star = photo.querySelector(".tile-star");
  expect(star).not.toBeNull();
  fireEvent.contextMenu(star!, { button: 2, clientX: 50, clientY: 70 });
  expect(screen.getByRole("menuitem", { name: "Unstar" })).toBeInTheDocument();
  expect(screen.queryByRole("menu", { name: "Sort" })).toBeNull();
});

test("a grey square that has no picture yet still opens the photo's menu", async () => {
  await openSkiing((core) => {
    core.thumbStateOf = () => "pending";
  });

  const photo = screen.getByRole("option", { name: "IMG_0009.jpg" });
  const square = photo.querySelector(".tile-picture");
  expect(square).not.toBeNull();
  expect(photo.querySelector(".tile-image")).toBeNull();

  fireEvent.contextMenu(square!, { button: 2, clientX: 40, clientY: 40 });

  expect(screen.getByRole("menuitem", { name: "Open" })).toBeInTheDocument();
  expect(screen.queryByRole("menu", { name: "Sort" })).toBeNull();
  expect(selectedNames()).toEqual(["IMG_0009.jpg"]);
});

test("choosing the sort that is already in use leaves the order as it is", async () => {
  const { core } = await openApp();
  const before = callsTo(core, "get_continuous_items").length;

  fireEvent.contextMenu(screen.getByRole("listbox").querySelector(".grid-space")!, {
    button: 2,
    clientX: 12,
    clientY: 400,
  });
  fireEvent.click(
    screen.getByRole("menuitemradio", { name: "Date taken, oldest first" }),
  );

  expect(screen.queryByRole("menu")).toBeNull();
  expect(screen.getByRole("combobox", { name: "Sort" })).toHaveValue("date-oldest");
  expect(callsTo(core, "get_continuous_items")).toHaveLength(before);
});

test("a right-click on the scroll bar opens no menu", async () => {
  const { grid } = await openApp();

  expect(
    fireEvent.contextMenu(grid, { button: 2, clientX: 800, clientY: 100 }),
  ).toBe(true);

  expect(screen.queryByRole("menu")).toBeNull();
});

test("saving a copy asks the core for that item and says where the copy went", async () => {
  const core = await openSkiing();

  rightClick(photoTile());
  fireEvent.click(menuItem("Save image as…"));

  expect(screen.queryByRole("menu")).toBeNull();
  expect(
    await screen.findByText("Saved a copy of IMG_0009.jpg in /home/me/Desktop"),
  ).toBeInTheDocument();
  expect(callsTo(core, "save_copy").map(([, args]) => args)).toEqual([{ id: 9 }]);
  // The keyboard is back in the grid.
  expect(screen.getByRole("listbox")).toHaveFocus();
});

test("a copy saved under another name says both names", async () => {
  await openSkiing((core) => {
    core.saveCopyOutcome = () => ({
      outcome: "saved",
      name: "skiing.jpg",
      folder: "D:\\Backup",
    });
  });

  rightClick(photoTile());
  fireEvent.click(menuItem("Save image as…"));

  expect(
    await screen.findByText(
      "Saved a copy of IMG_0009.jpg as skiing.jpg in D:\\Backup",
    ),
  ).toBeInTheDocument();
});

test("closing the save dialog without choosing says nothing", async () => {
  const core = await openSkiing((core) => {
    core.saveCopyOutcome = () => ({ outcome: "cancelled" });
  });

  rightClick(photoTile());
  fireEvent.click(menuItem("Save image as…"));

  await waitFor(() => expect(callsTo(core, "save_copy")).toHaveLength(1));
  expect(screen.queryByText(/Saved/)).toBeNull();
});

test("a copy that could not be saved says why, in the core's words", async () => {
  const why =
    "IMG_0009.jpg is online only: OneDrive or iCloud keeps it, and it is not on this computer. Lightfolder never downloads a file by itself, so no copy was saved. It can be saved once it is on this computer.";
  await openSkiing((core) => {
    core.saveCopyOutcome = () => why;
  });

  rightClick(photoTile());
  fireEvent.click(menuItem("Save image as…"));

  expect(await screen.findByText(why)).toBeInTheDocument();
});

test("the window says how far a copy has got", async () => {
  await openSkiing();

  await act(() =>
    emit("save-progress", {
      name: "MOV_0010.mp4",
      index: 1,
      count: 1,
      done: 10,
      total: 100,
    }),
  );

  expect(await screen.findByText("Saving 1 of 1: MOV_0010.mp4")).toBeInTheDocument();
  expect(screen.getByRole("progressbar")).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "Cancel" })).toBeInTheDocument();
});

test("showing an item in its folder asks the core for that item", async () => {
  const core = await openSkiing();

  rightClick(videoTile());
  fireEvent.click(menuItem("Show in folder"));

  await waitFor(() =>
    expect(callsTo(core, "show_in_folder").map(([, args]) => args)).toEqual([
      { id: 10 },
    ]),
  );
});

test("an item that cannot be shown in its folder says why", async () => {
  await openSkiing((core) => {
    core.showInFolderProblem = "C:\\Pictures\\IMG_0009.jpg is no longer there.";
  });

  rightClick(photoTile());
  fireEvent.click(menuItem("Show in folder"));

  expect(
    await screen.findByText("C:\\Pictures\\IMG_0009.jpg is no longer there."),
  ).toBeInTheDocument();
});

test("with several items selected the menu keeps the selection and its items are greyed out", async () => {
  const core = await openSkiing();
  fireEvent.mouseDown(photoTile());
  fireEvent.mouseDown(videoTile(), { ctrlKey: true });

  rightClick(photoTile());

  expect(selectedNames()).toHaveLength(2);
  expect(menuItem("Save the selected as…")).toHaveAttribute("aria-disabled", "false");
  expect(menuItem("Show in folder")).toHaveAttribute("aria-disabled", "true");
  expect(menuItem("Copy full path")).toHaveAttribute("aria-disabled", "true");
  expect(menuItem(/^Copy$/)).toHaveAttribute("aria-disabled", "false");
  expect(menuItem("Open")).toHaveAttribute("aria-disabled", "true");
  expect(menuItem("Rename…")).toHaveAttribute("aria-disabled", "true");
  expect(menuItem("Batch rename…")).toHaveAttribute("aria-disabled", "false");
  expect(screen.getByRole("menu")).toHaveTextContent(
    "Open, rename, and show in folder work on one item at a time",
  );
  fireEvent.click(menuItem("Show in folder"));
  fireEvent.click(menuItem("Copy full path"));
  expect(callsTo(core, "show_in_folder")).toHaveLength(0);
  expect(callsTo(core, "item_path")).toHaveLength(0);

  fireEvent.click(menuItem(/^Copy$/));
  await waitFor(() => expect(callsTo(core, "copy_item")).toHaveLength(1));
  expect(callsTo(core, "copy_item")[0][1]).toEqual({ ids: [9, 10] });
  expect(await screen.findByText("Copied 2 files.")).toBeInTheDocument();

  rightClick(photoTile());
  fireEvent.click(menuItem("Save the selected as…"));
  await waitFor(() => expect(callsTo(core, "save_selected")).toHaveLength(1));
  const saved = callsTo(core, "save_selected")[0][1] as { ids: number[] };
  expect(saved.ids).toEqual([9, 10]);
  expect(await screen.findByText(/Saved 2 in/)).toBeInTheDocument();
});

test("Copy puts the photo on the clipboard, and says so", async () => {
  const core = await openSkiing();

  rightClick(photoTile());
  fireEvent.click(menuItem(/^Copy$/));

  await waitFor(() => expect(callsTo(core, "copy_item")).toHaveLength(1));
  expect(callsTo(core, "copy_item")[0][1]).toEqual({ ids: [9] });
  expect(await screen.findByText("Copied the file.")).toBeInTheDocument();
  expect(callsTo(core, "item_path")).toHaveLength(0);
});

test("Copy says why a photo could not be copied", async () => {
  await openSkiing((core) => {
    core.copyProblem =
      "IMG_0009.jpg is online only: OneDrive or iCloud keeps it, and it is not on this computer. Lightfolder never downloads a file by itself, so it was not copied.";
  });

  rightClick(photoTile());
  fireEvent.click(menuItem(/^Copy$/));

  expect(
    await screen.findByText(/online only: OneDrive or iCloud keeps it/),
  ).toBeInTheDocument();
});

test("right-clicking the full-window photo copies it, and a right-click elsewhere does not", async () => {
  const core = await openSkiing();
  fireEvent.mouseDown(photoTile());
  fireEvent.keyDown(screen.getByRole("listbox"), { key: "Enter" });
  const dialog = await screen.findByRole("dialog", { name: "IMG_0009.jpg" });

  fireEvent.contextMenu(screen.getByRole("button", { name: "Back" }), { button: 2 });
  expect(screen.queryByRole("menu")).toBeNull();
  fireEvent.contextMenu(dialog.querySelector(".filmstrip") as Element, { button: 2 });
  expect(screen.queryByRole("menu")).toBeNull();

  const picture = dialog.querySelector(".viewer-picture") as Element;
  expect(fireEvent.contextMenu(picture, { button: 2, clientX: 240, clientY: 180 })).toBe(false);
  fireEvent.click(within(dialog).getByRole("menuitem", { name: /^Copy$/ }));

  await waitFor(() => expect(callsTo(core, "copy_item")).toHaveLength(1));
  expect(callsTo(core, "copy_item")[0][1]).toEqual({ ids: [9] });
  expect(await within(dialog).findByText("Copied the file.")).toBeInTheDocument();

  fireEvent.contextMenu(picture, { button: 2, clientX: 240, clientY: 180 });
  fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
  expect(screen.queryByRole("menu")).toBeNull();
  expect(screen.getByRole("dialog", { name: "IMG_0009.jpg" })).toBeInTheDocument();

  fireEvent.contextMenu(dialog, { button: 0 });
  expect(within(dialog).getByRole("menuitem", { name: /^Copy$/ })).toBeInTheDocument();
});

test("right-clicking a tile outside the selection selects that tile alone", async () => {
  await openSkiing();
  fireEvent.mouseDown(photoTile());
  fireEvent.mouseDown(videoTile(), { ctrlKey: true });

  rightClick(screen.getByRole("option", { name: "IMG_0003.jpg" }));

  expect(selectedNames()).toEqual(["IMG_0003.jpg"]);
  expect(menuItem("Save image as…")).toHaveAttribute("aria-disabled", "false");
});

test("the menu works from the keyboard and closes on Escape", async () => {
  const core = await openSkiing();
  rightClick(photoTile());
  const menu = screen.getByRole("menu");

  // Down the menu to Show in folder: open, open with, rename, batch rename, move, split, save, then show.
  for (let step = 0; step < 8; step += 1) {
    fireEvent.keyDown(menu, { key: "ArrowDown" });
  }
  fireEvent.keyDown(menu, { key: "Enter" });

  await waitFor(() => expect(callsTo(core, "show_in_folder")).toHaveLength(1));
  expect(screen.queryByRole("menu")).toBeNull();

  rightClick(photoTile());
  fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
  expect(screen.queryByRole("menu")).toBeNull();
  // Escape closed the menu and did not also clear the selection.
  expect(selectedNames()).toEqual(["IMG_0009.jpg"]);
});

test("Home and End go to the menu's first and last item wherever the pointer left the highlight", async () => {
  const core = await openSkiing();
  rightClick(photoTile());
  const menu = screen.getByRole("menu");

  // The pointer came to rest on the first item, which highlights it.
  fireEvent.mouseEnter(menuItem("Save image as…"));
  fireEvent.keyDown(menu, { key: "End" });
  fireEvent.keyDown(menu, { key: "Enter" });
  await waitFor(() => expect(callsTo(core, "undo_move")).toHaveLength(1));
  expect(callsTo(core, "save_copy")).toHaveLength(0);

  rightClick(photoTile());
  fireEvent.mouseEnter(menuItem(/^Show in/));
  fireEvent.keyDown(screen.getByRole("menu"), { key: "Home" });
  fireEvent.keyDown(screen.getByRole("menu"), { key: "Enter" });
  await waitFor(() => expect(callsTo(core, "open_original")).toHaveLength(1));
  expect(callsTo(core, "save_copy")).toHaveLength(0);
  expect(callsTo(core, "undo_move")).toHaveLength(1);
});

test("the keyboard's menu key opens the menu for the item the keyboard is on", async () => {
  await openSkiing();
  fireEvent.mouseDown(photoTile());

  // The web engine sends this to the grid itself, not to a tile.
  fireEvent.contextMenu(screen.getByRole("listbox"), { button: 0 });

  expect(menuItem("Save image as…")).toBeInTheDocument();
  expect(selectedNames()).toEqual(["IMG_0009.jpg"]);
  expect(screen.queryByRole("menuitemradio")).toBeNull();
});

test("a click elsewhere closes the menu", async () => {
  await openSkiing();
  rightClick(photoTile());

  fireEvent.mouseDown(screen.getByRole("option", { name: "IMG_0003.jpg" }));

  expect(screen.queryByRole("menu")).toBeNull();
  expect(selectedNames()).toEqual(["IMG_0003.jpg"]);
});

test("choosing from the menu keeps the item selected", async () => {
  await openSkiing();
  rightClick(photoTile());

  // A press in the menu is not a press on the grid behind it.
  fireEvent.mouseDown(menuItem("Save image as…"));
  fireEvent.click(menuItem("Save image as…"));

  await screen.findByText(/^Saved a copy/);
  expect(selectedNames()).toEqual(["IMG_0009.jpg"]);
});

test("a message can be closed", async () => {
  await openSkiing();
  rightClick(photoTile());
  fireEvent.click(menuItem("Save image as…"));
  await screen.findByText(/^Saved a copy/);

  fireEvent.click(screen.getByRole("button", { name: "Close this message" }));

  expect(screen.queryByText(/^Saved a copy/)).toBeNull();
});

/** Two folders, Lisbon newer than Skiing, two photos in each. */
const twoFolders: Library = {
  totalItems: 4,
  libraryFolders: [
    {
      id: 1,
      path: "/Users/me/Pictures",
      name: "Pictures",
      itemCount: 4,
      scan: { state: "done" },
      folders: [
        { id: 11, relPath: "Skiing", itemCount: 2, dateMs: during(2018) },
        { id: 12, relPath: "Lisbon", itemCount: 2, dateMs: during(2019) },
      ],
    },
  ],
};

function dragTransfer(): DataTransfer {
  const stored = new Map<string, string>();
  return {
    setData(type: string, value: string) {
      stored.set(type, value);
    },
    getData(type: string) {
      return stored.get(type) ?? "";
    },
    get types() {
      return [...stored.keys()];
    },
    effectAllowed: "uninitialized",
    dropEffect: "none",
    setDragImage() {},
    clearData() {
      stored.clear();
    },
    files: [] as unknown as FileList,
    items: [] as unknown as DataTransferItemList,
  } as DataTransfer;
}

function dragEvent(type: string, data: DataTransfer) {
  const event = new Event(type, { bubbles: true, cancelable: true });
  Object.defineProperty(event, "dataTransfer", { value: data });
  return event;
}

const folderButton = (name: RegExp) =>
  within(screen.getByRole("navigation", { name: "Folders" })).getByRole("button", { name });

test("a click on one of a group selects just that photo", async () => {
  await openApp(twoFolders);

  fireEvent.mouseDown(tile(1));
  fireEvent.mouseDown(tile(2), { ctrlKey: true });
  expect(screen.getByText("2 selected")).toBeInTheDocument();

  // The press keeps the group, so a drag can still take both.
  fireEvent.mouseDown(tile(1));
  expect(screen.getByText("2 selected")).toBeInTheDocument();

  act(() => {
    window.dispatchEvent(new MouseEvent("mouseup"));
  });
  expect(selectedNames()).toEqual(["IMG_0001.jpg"]);
});

test("dragging one photo onto another folder asks before it moves", async () => {
  const restore = turnOffBrowserLeftovers();
  try {
    const { core } = await openApp(twoFolders);
    const data = dragTransfer();
    const start = dragEvent("dragstart", data);
    fireEvent(tile(1), start);

    // The installed app turns browser drags off. This one is the move.
    expect(start.defaultPrevented).toBe(false);
    expect(data.getData("application/x-lightfolder-items")).toBe("3");

    const home = folderButton(/^Lisbon/);
    fireEvent(home.parentElement!, dragEvent("dragover", data));
    expect(home.parentElement).not.toHaveClass("drop-target");
    fireEvent(home.parentElement!, dragEvent("drop", data));
    expect(screen.queryByRole("dialog")).toBeNull();
    endDrag();

    const again = dragTransfer();
    fireEvent(tile(1), dragEvent("dragstart", again));
    const skiing = folderButton(/^Skiing/);
    fireEvent(skiing.parentElement!, dragEvent("dragover", again));
    expect(skiing.parentElement).toHaveClass("drop-target");
    fireEvent(skiing.parentElement!, dragEvent("drop", again));

    expect(await screen.findByRole("dialog", { name: "Move files?" })).toBeInTheDocument();
    expect(callsTo(core, "preview_move").at(-1)).toEqual([
      "preview_move",
      { ask: { kind: "intoFolder", ids: [3], folderId: 11 } },
    ]);
    expect(callsTo(core, "commit_move")).toEqual([]);
  } finally {
    endDrag();
    restore();
  }
});

test("dragging a group moves every selected photo, and nothing moves until Move", async () => {
  const restore = turnOffBrowserLeftovers();
  try {
    const { core } = await openApp(twoFolders);
    fireEvent.mouseDown(tile(1));
    fireEvent.mouseDown(tile(2), { ctrlKey: true });

    const data = dragTransfer();
    fireEvent(tile(1), dragEvent("dragstart", data));
    expect(data.getData("text/plain")).toBe("items:3,4");
    expect(screen.getByText("2 selected")).toBeInTheDocument();

    const skiing = folderButton(/^Skiing/);
    fireEvent(skiing.parentElement!, dragEvent("dragover", data));
    fireEvent(skiing.parentElement!, dragEvent("drop", data));

    const dialog = await screen.findByRole("dialog", { name: "Move files?" });
    expect(callsTo(core, "preview_move").at(-1)).toEqual([
      "preview_move",
      { ask: { kind: "intoFolder", ids: [3, 4], folderId: 11 } },
    ]);
    await waitFor(() =>
      expect(within(dialog).getByRole("button", { name: "Move" })).toBeEnabled(),
    );
    expect(callsTo(core, "commit_move")).toEqual([]);
  } finally {
    endDrag();
    restore();
  }
});

