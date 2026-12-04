// Tests of the properties panel and of sorting by date and size, inside the
// whole app, against a stand-in core.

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
import App from "./App";
import type { ItemProperties, Library } from "./core";
import { formatDateTime } from "./format";
import {
  callsTo,
  fakeCore,
  FIRST_DATE_MS,
  type FakeCore,
} from "./testing/fakeCore";

/** A date in the given year, for the folder list to group by. */
const during = (year: number) => Date.UTC(year, 2, 12, 14);

const library: Library = {
  totalItems: 12,
  libraryFolders: [
    {
      id: 1,
      path: "/Users/me/Pictures",
      name: "Pictures",
      itemCount: 12,
      scan: { state: "done" },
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
};

async function openApp(prepare?: (core: FakeCore) => void) {
  const core = fakeCore(library);
  prepare?.(core);
  render(<App />);
  await screen.findByRole("option", { name: "IMG_0001.jpg" });
  return core;
}

const panel = () => screen.getByRole("complementary", { name: "Properties" });
const tiles = () =>
  within(screen.getByRole("listbox")).queryAllByRole("option");
const tileNames = () => tiles().map((tile) => tile.getAttribute("aria-label"));
const chooseSort = (value: string) =>
  fireEvent.change(screen.getByRole("combobox", { name: "Sort" }), {
    target: { value },
  });

/** What the panel shows next to a label, or `null` if the row is absent. */
function row(label: string): string | null {
  const term = within(panel()).queryByText(label, { selector: "dt" });
  return term?.nextElementSibling?.textContent ?? null;
}

/** Makes the stand-in core answer as usual, but with these changes. */
function propertiesWith(core: FakeCore, changes: Partial<ItemProperties>) {
  const usual = core.propertiesOf;
  core.propertiesOf = (item) => ({
    ...(usual(item) as ItemProperties),
    ...changes,
  });
}

/** What the core knows about a file whose contents it has not read. */
const NOTHING_FROM_INSIDE: Partial<ItemProperties> = {
  dateSource: "modified",
  width: null,
  height: null,
  camera: null,
  lens: null,
  exposureSeconds: null,
  fNumber: null,
  iso: null,
  focalLengthMm: null,
  latitude: null,
  longitude: null,
};

test("with nothing selected the panel says what it is for", async () => {
  const core = await openApp();

  expect(
    within(panel()).getByText("Select a photo or video to see its details."),
  ).toBeInTheDocument();
  expect(callsTo(core, "get_item_properties")).toHaveLength(0);
});

test("selecting a photo shows its camera, lens, exposure and date taken", async () => {
  const core = await openApp();

  fireEvent.mouseDown(screen.getByRole("option", { name: "IMG_0003.jpg" }));

  expect(await within(panel()).findByText("IMG_0003.jpg")).toBeInTheDocument();
  expect(row("Folder")).toBe("/Users/me/Pictures/2018/Skiing");
  expect(row("Size")).toBe("4.5 MB");
  expect(row("Dimensions")).toBe("4032 × 3024");
  expect(row("Date taken")).toBe(formatDateTime(FIRST_DATE_MS + 2 * 60_000));
  expect(row("Camera")).toBe("Canon EOS 5D Mark II");
  expect(row("Lens")).toBe("EF24-105mm f/4L IS USM");
  expect(row("Exposure")).toBe("1/250 s  ·  f/2.8  ·  ISO 100  ·  50 mm");
  expect(row("GPS")).toBe("38.7223° N, 9.1393° W");
  expect(row("Length")).toBeNull();
  expect(callsTo(core, "get_item_properties")).toEqual([
    ["get_item_properties", { id: 3 }],
  ]);
});

test("a video shows its length and recording date, and no camera rows", async () => {
  await openApp();

  fireEvent.mouseDown(screen.getByRole("option", { name: "MOV_0010.mp4, video" }));

  expect(await within(panel()).findByText("MOV_0010.mp4")).toBeInTheDocument();
  expect(row("Length")).toBe("0:42");
  expect(row("Dimensions")).toBe("1920 × 1080");
  expect(row("Date recorded")).not.toBeNull();
  expect(row("Date taken")).toBeNull();
  expect(row("Camera")).toBeNull();
  expect(row("Lens")).toBeNull();
  expect(row("Exposure")).toBeNull();
  expect(row("GPS")).toBeNull();
  // Saying "no camera details" about a video would be odd.
  expect(within(panel()).queryByText(/no camera details/)).toBeNull();
});

test("a photo that holds no details says so, and says which date it is sorted by", async () => {
  await openApp((core) => propertiesWith(core, NOTHING_FROM_INSIDE));

  fireEvent.mouseDown(screen.getByRole("option", { name: "IMG_0001.jpg" }));

  expect(await within(panel()).findByText("IMG_0001.jpg")).toBeInTheDocument();
  expect(row("Date modified")).toContain(formatDateTime(FIRST_DATE_MS));
  expect(row("Date modified")).toContain("The file holds no date taken");
  expect(row("Date taken")).toBeNull();
  expect(row("Dimensions")).toBeNull();
  expect(row("Camera")).toBeNull();
  expect(
    within(panel()).getByText("The file holds no camera details."),
  ).toBeInTheDocument();
});

test("only the settings the file holds are shown", async () => {
  await openApp((core) =>
    propertiesWith(core, {
      lens: null,
      exposureSeconds: 2.5,
      fNumber: null,
      focalLengthMm: null,
      iso: 3200,
      latitude: null,
    }),
  );

  fireEvent.mouseDown(screen.getByRole("option", { name: "IMG_0001.jpg" }));

  await waitFor(() => expect(row("Exposure")).toBe("2.5 s  ·  ISO 3200"));
  expect(row("Lens")).toBeNull();
  // Half a position is no position.
  expect(row("GPS")).toBeNull();
});

test("several selected items are counted, not described", async () => {
  const core = await openApp();

  fireEvent.mouseDown(screen.getByRole("option", { name: "IMG_0001.jpg" }));
  await within(panel()).findByText("IMG_0001.jpg");
  fireEvent.mouseDown(screen.getByRole("option", { name: "IMG_0004.jpg" }), {
    shiftKey: true,
  });

  expect(
    await within(panel()).findByText(/4 items selected/),
  ).toBeInTheDocument();
  expect(within(panel()).queryByText("IMG_0001.jpg")).toBeNull();
  expect(row("Camera")).toBeNull();
  // Nothing was asked about the other three.
  expect(callsTo(core, "get_item_properties")).toHaveLength(1);
});

test("moving to another item never shows the last one's details under its name", async () => {
  const core = await openApp();
  fireEvent.mouseDown(screen.getByRole("option", { name: "IMG_0001.jpg" }));
  await within(panel()).findByText("IMG_0001.jpg");

  // The core is slow to answer about the second item.
  let answer: (() => void) | undefined;
  const usual = core.propertiesOf;
  core.propertiesOf = (item) =>
    new Promise((resolve) => {
      answer = () => resolve(usual(item));
    });
  fireEvent.mouseDown(screen.getByRole("option", { name: "IMG_0002.jpg" }));

  await waitFor(() => expect(answer).toBeDefined());
  expect(within(panel()).queryByText("IMG_0001.jpg")).toBeNull();
  expect(row("Camera")).toBeNull();

  await act(async () => answer!());
  expect(await within(panel()).findByText("IMG_0002.jpg")).toBeInTheDocument();
  expect(row("Camera")).toBe("Canon EOS 5D Mark II");
});

test("an answer that arrives late for an item no longer selected is dropped", async () => {
  const core = await openApp();
  const answers = new Map<number, () => void>();
  const usual = core.propertiesOf;
  core.propertiesOf = (item) =>
    new Promise((resolve) => {
      answers.set(item.id, () =>
        resolve({
          ...(usual(item) as ItemProperties),
          camera: `Camera ${item.id}`,
        }),
      );
    });

  fireEvent.mouseDown(screen.getByRole("option", { name: "IMG_0001.jpg" }));
  await waitFor(() => expect(answers.has(1)).toBe(true));
  fireEvent.mouseDown(screen.getByRole("option", { name: "IMG_0002.jpg" }));
  await waitFor(() => expect(answers.has(2)).toBe(true));

  // The second answer comes first, then the first.
  await act(async () => answers.get(2)!());
  await waitFor(() => expect(row("Camera")).toBe("Camera 2"));
  await act(async () => answers.get(1)!());
  await new Promise((resolve) => setTimeout(resolve, 20));

  expect(row("Camera")).toBe("Camera 2");
  expect(within(panel()).getByText("IMG_0002.jpg")).toBeInTheDocument();
});

test("an online-only file says why nothing is shown, and is asked about again until it is on disk", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  try {
    let onDisk = false;
    const core = await openApp((core) => {
      const usual = core.propertiesOf;
      core.propertiesOf = (item) =>
        onDisk
          ? usual(item)
          : {
              ...(usual(item) as ItemProperties),
              ...NOTHING_FROM_INSIDE,
              details: "cloud",
            };
    });

    fireEvent.mouseDown(screen.getByRole("option", { name: "IMG_0005.jpg" }));

    const note = await within(panel()).findByRole("note");
    expect(note).toHaveTextContent("This file is online only.");
    expect(note).toHaveTextContent(
      "Lightfolder never downloads files by itself",
    );
    expect(row("Size")).not.toBeNull();
    expect(row("Date modified")).not.toBeNull();
    expect(row("Camera")).toBeNull();
    // That the date is the file's own is not a fault of the file.
    expect(within(panel()).queryByText(/holds no/)).toBeNull();
    expect(callsTo(core, "get_item_properties")).toHaveLength(1);

    // The owner opens the file elsewhere, which downloads it.
    onDisk = true;
    await act(() => vi.advanceTimersByTimeAsync(5_000));

    await waitFor(() => expect(row("Camera")).toBe("Canon EOS 5D Mark II"));
    expect(within(panel()).queryByRole("note")).toBeNull();
    const asked = callsTo(core, "get_item_properties").length;
    expect(asked).toBe(2);

    // Once read, it is not asked about again.
    await act(() => vi.advanceTimersByTimeAsync(20_000));
    expect(callsTo(core, "get_item_properties")).toHaveLength(asked);
  } finally {
    vi.useRealTimers();
  }
});

test("a file that could not be opened says so", async () => {
  await openApp((core) =>
    propertiesWith(core, { ...NOTHING_FROM_INSIDE, details: "unreadable" }),
  );

  fireEvent.mouseDown(screen.getByRole("option", { name: "IMG_0001.jpg" }));

  expect(await within(panel()).findByRole("note")).toHaveTextContent(
    "The file could not be opened just now",
  );
  expect(within(panel()).queryByText(/holds no/)).toBeNull();
});

test("the Properties button hides the panel and brings it back", async () => {
  await openApp();
  const button = screen.getByRole("button", { name: "Properties" });
  expect(button).toHaveAttribute("aria-pressed", "true");

  fireEvent.click(button);

  expect(
    screen.queryByRole("complementary", { name: "Properties" }),
  ).toBeNull();
  expect(button).toHaveAttribute("aria-pressed", "false");

  fireEvent.click(button);
  expect(panel()).toBeInTheDocument();
});

test("the app opens sorted by date taken, oldest first", async () => {
  const core = await openApp((core) => {
    // The last photo by name was the first one taken.
    core.items()[10].dateMs = FIRST_DATE_MS - 60_000;
  });

  expect(screen.getByRole("combobox", { name: "Sort" })).toHaveDisplayValue(
    "Date taken, oldest first",
  );
  expect(tileNames().slice(0, 3)).toEqual([
    "IMG_0011.jpg",
    "IMG_0001.jpg",
    "IMG_0002.jpg",
  ]);
  expect(callsTo(core, "get_continuous_items")[0]).toEqual([
    "get_continuous_items",
    { sort: { by: "date", descending: false }, showHidden: false, filter: { media: "all", starredOnly: false, geotaggedOnly: false } },
  ]);
});

test("the Sort box sorts by date, name and size, each way round", async () => {
  const core = await openApp((core) => {
    core.items()[10].dateMs = FIRST_DATE_MS - 60_000;
  });
  const lastSort = () =>
    (callsTo(core, "get_continuous_items").at(-1)![1] as { sort: unknown }).sort;
  const first = () => tileNames()[0];

  chooseSort("date-newest");
  // The video was recorded after every photo.
  await waitFor(() => expect(first()).toBe("MOV_0010.mp4, video"));
  expect(tileNames().at(-1)).toBe("IMG_0011.jpg");
  expect(lastSort()).toEqual({ by: "date", descending: true });

  chooseSort("name-a-z");
  await waitFor(() => expect(tileNames()[10]).toBe("IMG_0012.jpg"));
  expect(first()).toBe("IMG_0001.jpg");
  expect(lastSort()).toEqual({ by: "name", descending: false });

  const sizes = new Map(core.items().map((item) => [item.name, item.size]));
  const sizesShown = () =>
    tileNames().map((name) => sizes.get(name!.replace(", video", ""))!);

  chooseSort("size-smallest");
  await waitFor(() =>
    expect(lastSort()).toEqual({ by: "size", descending: false }),
  );
  await waitFor(() =>
    expect(sizesShown()).toEqual([...sizes.values()].sort((a, b) => a - b)),
  );

  chooseSort("size-largest");
  await waitFor(() =>
    expect(sizesShown()).toEqual([...sizes.values()].sort((a, b) => b - a)),
  );
  expect(lastSort()).toEqual({ by: "size", descending: true });
});

test("as files are read the status bar says how far it has got, and the date order is brought up to date", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  try {
    const core = await openApp();
    fireEvent.mouseDown(screen.getByRole("option", { name: "IMG_0012.jpg" }));
    await within(panel()).findByText("IMG_0012.jpg");
    const viewCalls = () => callsTo(core, "get_continuous_items").length;
    const propertyCalls = () => callsTo(core, "get_item_properties").length;
    expect(viewCalls()).toBe(1);
    expect(propertyCalls()).toBe(1);

    // Reading shows that the last photo by name was the first one taken.
    core.items()[11].dateMs = FIRST_DATE_MS - 60_000;
    await act(() => emit("details-progress", { done: 1200, total: 50000 }));

    expect(
      await screen.findByText("Reading details 1,200 of 50,000"),
    ).toBeInTheDocument();
    await waitFor(() => expect(tileNames()[0]).toBe("IMG_0012.jpg"));
    await waitFor(() =>
      expect(row("Date taken")).toBe(formatDateTime(FIRST_DATE_MS - 60_000)),
    );
    // It stays selected in its new place.
    expect(
      screen.getByRole("option", { name: "IMG_0012.jpg" }),
    ).toHaveAttribute("aria-selected", "true");
    expect(viewCalls()).toBe(2);
    expect(propertyCalls()).toBe(2);

    // News that follows closely moves the count but not the grid.
    await act(() => emit("details-progress", { done: 1300, total: 50000 }));
    await act(() => emit("details-progress", { done: 1400, total: 50000 }));
    expect(
      await screen.findByText("Reading details 1,400 of 50,000"),
    ).toBeInTheDocument();
    expect(viewCalls()).toBe(2);
    expect(propertyCalls()).toBe(2);

    // After a pause it does.
    await act(() => vi.advanceTimersByTimeAsync(2_100));
    await act(() => emit("details-progress", { done: 30000, total: 50000 }));
    await waitFor(() => expect(viewCalls()).toBe(3));

    // And always when the reading is finished.
    await act(() => emit("details-progress", { done: 50000, total: 50000 }));
    await waitFor(() =>
      expect(screen.queryByText(/Reading details/)).toBeNull(),
    );
    await waitFor(() => expect(viewCalls()).toBe(4));
  } finally {
    vi.useRealTimers();
  }
});

test("reading files does not fetch the list again when it is sorted by name", async () => {
  const core = await openApp();
  chooseSort("name-a-z");
  await waitFor(() => expect(callsTo(core, "get_continuous_items")).toHaveLength(2));

  await act(() => emit("details-progress", { done: 50000, total: 50000 }));
  // Give a wrongly made request time to show itself.
  await new Promise((resolve) => setTimeout(resolve, 50));

  expect(callsTo(core, "get_continuous_items")).toHaveLength(2);
});
