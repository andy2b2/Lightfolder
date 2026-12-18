import { emit } from "@tauri-apps/api/event";
import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import App from "./App";
import type { Folder, Library } from "./core";
import { callsTo, fakeCore } from "./testing/fakeCore";

const folder = (
  id: number,
  relPath: string,
  itemCount: number,
  year: number | null,
): Folder => ({
  id,
  relPath,
  itemCount,
  dateMs: year === null ? null : Date.UTC(year, 6, 1, 12),
});

/** Two library folders, one of them on a drive of its own. */
const library: Library = {
  totalItems: 1_370,
  libraryFolders: [
    {
      id: 1,
      path: "/Users/me/Pictures",
      name: "Pictures",
      itemCount: 1_360,
      scan: { state: "done" },
      folders: [
        folder(10, "", 4, 2021),
        folder(11, "Trips/2018 Skiing", 205, 2018),
        folder(12, "Trips/2019 Lisbon", 1_100, 2019),
        folder(13, "Trips/2019 Lisbon/Day 2", 40, 2019),
        folder(14, "Family", 11, 2021),
      ],
    },
    {
      id: 2,
      path: "/Volumes/Old disk/Scans",
      name: "Scans",
      itemCount: 10,
      scan: { state: "done" },
      folders: [folder(20, "Grandparents", 10, 2018)],
    },
  ],
};

async function folderList() {
  return screen.findByRole("navigation", { name: "Folders" });
}

/** What each group of the list shows: its name, then its rows. */
function groups(list: HTMLElement): [string | null, string[]][] {
  return within(list)
    .getAllByRole("region")
    .map((group) => [
      group.getAttribute("aria-label"),
      within(group)
        .queryAllByRole("listitem")
        .map((row) => row.textContent ?? ""),
    ]);
}

function listing(list: HTMLElement, name: "By date" | "Tree") {
  return within(list).getByRole("button", { name });
}

test("to begin with, folders are listed by date: grouped by year, newest first", async () => {
  fakeCore(library);
  render(<App />);
  const list = await folderList();

  expect(listing(list, "By date")).toHaveAttribute("aria-pressed", "true");
  expect(listing(list, "Tree")).toHaveAttribute("aria-pressed", "false");
  expect(groups(list)).toEqual([
    // Folders of both library folders, by their own names.
    ["2021", ["Family11", "Pictures4"]],
    ["2019", ["2019 Lisbon1,100", "Day 240"]],
    ["2018", ["2018 Skiing205", "Grandparents10"]],
  ]);
  // Where a folder is on disk shows when the pointer rests on it.
  expect(
    within(list).getByTitle("/Users/me/Pictures/Trips/2019 Lisbon/Day 2"),
  ).toHaveTextContent("Day 2");
  expect(
    within(list).getByRole("button", { name: /^All photos/ }),
  ).toHaveTextContent("All photos1,370");
  expect(
    within(list).getByRole("button", { name: /^All photos/ }).querySelector(".album-glyph"),
  ).not.toBeNull();
  expect(
    within(list).getByRole("button", { name: /^Family/ }).querySelector(".folder-glyph"),
  ).not.toBeNull();
});

test("the list is folders only: no watch, rescan, remove, or scan status", async () => {
  fakeCore({
    ...library,
    libraryFolders: [
      { ...library.libraryFolders[0], pace: "live" },
      {
        ...library.libraryFolders[1],
        pace: "timed",
        scan: { state: "scanning", filesFound: 10 },
      },
    ],
  });
  render(<App />);
  const list = await folderList();

  expect(within(list).queryByRole("region", { name: "Library folders" })).toBeNull();
  expect(within(list).queryByRole("button", { name: "Watch always" })).toBeNull();
  expect(within(list).queryByRole("button", { name: "Scan once" })).toBeNull();
  expect(within(list).queryByRole("button", { name: "Rescan now" })).toBeNull();
  expect(within(list).queryByRole("button", { name: /Remove .+ from library/ })).toBeNull();
  expect(within(list).queryByText("Watching live.")).toBeNull();
  expect(within(list).queryByText("Checking every 15 minutes.")).toBeNull();
  expect(within(list).queryByText("Scanning… 10 files found")).toBeNull();
  expect(groups(list)[0][0]).toBe("2021");

  fireEvent.click(listing(list, "Tree"));

  expect(within(list).queryByRole("button", { name: /Remove .+ from library/ })).toBeNull();
  expect(within(list).queryByText("Watching live.")).toBeNull();
  expect(groups(list).map(([name]) => name)).toEqual(["Pictures", "Scans"]);
});

test("“Tree” lists folders inside one another, as they are on disk", async () => {
  fakeCore(library);
  render(<App />);
  const list = await folderList();

  fireEvent.click(listing(list, "Tree"));

  expect(listing(list, "Tree")).toHaveAttribute("aria-pressed", "true");
  expect(listing(list, "By date")).toHaveAttribute("aria-pressed", "false");
  // How deep each row is nested.
  expect(
    within(within(list).getByRole("region", { name: "Pictures" }))
      .getAllByRole("listitem")
      .map((row) => row.getAttribute("aria-level")),
  ).toEqual(["1", "1", "1", "2", "2", "3"]);
  expect(groups(list)).toEqual([
    [
      "Pictures",
      [
        // Photos directly in the library folder.
        "Pictures4",
        "Family11",
        // Holds folders, and no photos of its own: no count.
        "▾Trips",
        "2018 Skiing205",
        "▾2019 Lisbon1,100",
        "Day 240",
      ],
    ],
    ["Scans", ["Grandparents10"]],
  ]);
});

test("a folder of the tree can be closed and opened again, and stays as it was left", async () => {
  fakeCore(library);
  render(<App />);
  const list = await folderList();
  fireEvent.click(listing(list, "Tree"));
  const rows = () => groups(list)[0][1];

  // A folder with photos of its own has an arrow beside it for this.
  const lisbon = within(list).getByRole("button", {
    name: "Folders inside 2019 Lisbon",
  });
  expect(lisbon).toHaveAttribute("aria-expanded", "true");
  fireEvent.click(lisbon);

  expect(lisbon).toHaveAttribute("aria-expanded", "false");
  expect(rows()).toEqual([
    "Pictures4",
    "Family11",
    "▾Trips",
    "2018 Skiing205",
    "▸2019 Lisbon1,100",
  ]);

  // A folder that only holds other folders is clicked itself.
  const trips = within(list).getByRole("button", { name: /Trips$/ });
  fireEvent.click(trips);

  expect(trips).toHaveAttribute("aria-expanded", "false");
  expect(rows()).toEqual(["Pictures4", "Family11", "▸Trips"]);

  // Looking at the other listing and coming back changes nothing.
  fireEvent.click(listing(list, "By date"));
  fireEvent.click(listing(list, "Tree"));
  expect(rows()).toEqual(["Pictures4", "Family11", "▸Trips"]);

  fireEvent.click(within(list).getByRole("button", { name: /Trips$/ }));
  expect(rows()).toEqual([
    "Pictures4",
    "Family11",
    "▾Trips",
    "2018 Skiing205",
    "▸2019 Lisbon1,100",
  ]);
});

test("a folder opens from either listing, and stays marked in both", async () => {
  const core = fakeCore(library);
  render(<App />);
  const list = await folderList();
  await screen.findByText("1,370 items");
  const marked = () =>
    within(list)
      .getAllByRole("button", { current: true })
      .map((button) => button.textContent);
  expect(marked()).toEqual(["All photos1,370"]);

  fireEvent.click(within(list).getByRole("button", { name: /^Day 2/ }));

  await waitFor(() => expect(marked()).toEqual(["Day 240"]));
  // Clicking a folder scrolls to it. It does not hide the other folders.
  expect(screen.getByText("1,370 items")).toBeInTheDocument();

  fireEvent.click(listing(list, "Tree"));

  expect(marked()).toEqual(["Day 240"]);
  expect(screen.getByText("1,370 items")).toBeInTheDocument();

  fireEvent.click(within(list).getByRole("button", { name: /^Family/ }));

  await waitFor(() => expect(marked()).toEqual(["Family11"]));
  expect(screen.getByText("1,370 items")).toBeInTheDocument();
  // The continuous list is asked for once, not again for each folder.
  expect(callsTo(core, "get_continuous_items")).toHaveLength(1);

  fireEvent.click(listing(list, "By date"));
  expect(marked()).toEqual(["Family11"]);
});

test("folders move to their year as the core reads when their photos were taken", async () => {
  // Before any file has been read, a folder copied from an old computer
  // last year looks as new as the copying.
  const core = fakeCore({
    totalItems: 215,
    libraryFolders: [
      {
        ...library.libraryFolders[0],
        itemCount: 215,
        folders: [
          folder(11, "Trips/2018 Skiing", 205, 2025),
          folder(14, "Family", 10, 2025),
        ],
      },
    ],
  });
  render(<App />);
  const list = await folderList();
  await screen.findByText("215 items");
  expect(groups(list)).toEqual([
    ["2025", ["2018 Skiing205", "Family10"]],
  ]);
  const asked = callsTo(core, "get_library").length;

  core.library = {
    ...core.library,
    libraryFolders: [
      {
        ...core.library.libraryFolders[0],
        folders: [
          folder(11, "Trips/2018 Skiing", 205, 2018),
          folder(14, "Family", 10, 2025),
        ],
      },
    ],
  };
  // The library itself has not changed, so the core does not say it has.
  // The reading of details reaching its end is what brings the news.
  await act(() => emit("details-progress", { done: 215, total: 215 }));

  await waitFor(() =>
    expect(groups(list)).toEqual([
      ["2025", ["Family10"]],
      ["2018", ["2018 Skiing205"]],
    ]),
  );
  expect(callsTo(core, "get_library")).toHaveLength(asked + 1);
});

test("a view in name order is not fetched again just because folder dates were", async () => {
  const core = fakeCore(library);
  render(<App />);
  await folderList();
  await screen.findByText("1,370 items");
  fireEvent.change(screen.getByRole("combobox", { name: "Sort" }), {
    target: { value: "name-a-z" },
  });
  await waitFor(() => expect(callsTo(core, "get_continuous_items")).toHaveLength(2));
  const asked = callsTo(core, "get_library").length;

  await act(() => emit("details-progress", { done: 1370, total: 1370 }));
  await waitFor(() =>
    expect(callsTo(core, "get_library")).toHaveLength(asked + 1),
  );
  // Give a needless request the chance to be made.
  await act(() => new Promise((resolve) => setTimeout(resolve, 20)));

  expect(callsTo(core, "get_continuous_items")).toHaveLength(2);

  // News that the library changed does fetch it again.
  await act(() => emit("library-changed"));
  await waitFor(() => expect(callsTo(core, "get_continuous_items")).toHaveLength(3));
});

test("a folder with no date at all is listed last", async () => {
  fakeCore({
    totalItems: 15,
    libraryFolders: [
      {
        ...library.libraryFolders[0],
        itemCount: 15,
        folders: [folder(11, "Odd", 5, null), folder(14, "Family", 10, 2021)],
      },
    ],
  });
  render(<App />);
  const list = await folderList();

  expect(groups(list)).toEqual([
    ["2021", ["Family10"]],
    ["No date", ["Odd5"]],
  ]);
});

/** A library folder with this many folders, "Folder 0" being the newest. */
function manyFolders(count: number): Library {
  return {
    totalItems: count,
    libraryFolders: [
      {
        id: 1,
        path: "/Users/me/Pictures",
        name: "Pictures",
        itemCount: count,
        scan: { state: "done" },
        folders: Array.from({ length: count }, (_, index) => ({
          id: 100 + index,
          relPath: `Folder ${index}`,
          itemCount: 1,
          dateMs: Date.UTC(2020, 11, 31) - index * 60_000,
        })),
      },
    ],
  };
}

const ROW_HEIGHT = 27;
let style: HTMLStyleElement | null = null;

/**
 * Stands in for the layout the test browser does not do: the sidebar shows
 * `height` pixels and scrolls, and the rows of folders start `rowsStart`
 * pixels down inside it.
 */
function layOutSidebar(height: number, rowsStart: number) {
  style = document.createElement("style");
  style.textContent = ".sidebar { overflow-y: auto; }";
  document.head.append(style);
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(
    function (this: HTMLElement) {
      const sidebar = this.closest(".sidebar");
      const top = this === sidebar ? 0 : rowsStart - (sidebar?.scrollTop ?? 0);
      return new DOMRect(0, top, 280, this === sidebar ? height : 0);
    },
  );
}

afterEach(() => {
  style?.remove();
  style = null;
  vi.restoreAllMocks();
});

function rowNames(list: HTMLElement): string[] {
  return within(list)
    .queryAllByRole("listitem")
    .map((row) => row.textContent ?? "");
}

test("of a long list, only the folders in view and some either side are drawn", async () => {
  layOutSidebar(600, 100);
  fakeCore(manyFolders(3_000));
  render(<App />);
  const list = await folderList();
  const sidebar = list.closest<HTMLElement>(".sidebar")!;
  const rows = within(list).getByRole("region", { name: "2020" })
    .lastElementChild as HTMLElement;

  // 500 pixels of the rows are in view: 19 rows, and 20 to spare.
  expect(rowNames(list)).toHaveLength(40);
  expect(rowNames(list)[0]).toBe("Folder 01");
  // The list is as tall as all 3,000 rows, so the scroll bar is right.
  expect(rows).toHaveStyle({ height: `${3_000 * ROW_HEIGHT}px` });

  // Scroll down to row 1,000.
  sidebar.scrollTop = 100 + 1_000 * ROW_HEIGHT;
  fireEvent.scroll(sidebar);

  expect(rowNames(list)).toHaveLength(70);
  expect(rowNames(list)[0]).toBe("Folder 9801");
  expect(rowNames(list)[69]).toBe("Folder 10491");
  // The rows drawn sit where they would if every row above were drawn.
  expect(rows).toHaveStyle({ paddingTop: `${980 * ROW_HEIGHT}px` });

  // The tree is drawn the same way, and from where the list now is.
  fireEvent.click(listing(list, "Tree"));
  expect(rowNames(list)).toHaveLength(70);
  expect(rowNames(list)[0]).toBe("Folder 9801");
});

test("closing a folder of a long tree keeps the rows below it in step", async () => {
  layOutSidebar(600, 100);
  const library = manyFolders(400);
  const [pictures] = library.libraryFolders;
  // Folders 0 to 199 go inside "Early", the rest stay at the top level.
  pictures.folders = pictures.folders.map((folder, index) =>
    index < 200 ? { ...folder, relPath: `Early/${folder.relPath}` } : folder,
  );
  fakeCore(library);
  render(<App />);
  const list = await folderList();
  fireEvent.click(listing(list, "Tree"));

  expect(rowNames(list).slice(0, 3)).toEqual([
    "▾Early",
    "Folder 01",
    "Folder 11",
  ]);
  expect(rowNames(list)).toHaveLength(40);

  fireEvent.click(within(list).getByRole("button", { name: /Early/ }));

  expect(rowNames(list).slice(0, 3)).toEqual([
    "▸Early",
    "Folder 2001",
    "Folder 2011",
  ]);
  expect(rowNames(list)).toHaveLength(40);
});

test("a folder with a new or changed photo is bold until it is opened", async () => {
  const core = fakeCore(library);
  render(<App />);
  const list = await folderList();
  const skiing = () =>
    within(list).getByRole("button", { name: /^2018 Skiing/ });
  expect(skiing()).not.toHaveAttribute("data-changed");
  expect(skiing().querySelector(".folder-status")).toBeNull();

  core.library = {
    ...core.library,
    libraryFolders: core.library.libraryFolders.map((libraryFolder, index) =>
      index === 0
        ? {
            ...libraryFolder,
            folders: libraryFolder.folders.map((entry) =>
              entry.id === 11
                ? { ...entry, itemCount: entry.itemCount + 1 }
                : entry,
            ),
          }
        : libraryFolder,
    ),
  };
  await act(() => emit("library-changed"));

  await waitFor(() => expect(skiing()).toHaveAttribute("data-changed", "true"));
  expect(skiing().querySelector(".folder-status")).not.toBeNull();
  expect(
    within(list).getByRole("button", { name: /^2019 Lisbon/ }),
  ).not.toHaveAttribute("data-changed");

  fireEvent.click(skiing());
  await waitFor(() => expect(skiing()).not.toHaveAttribute("data-changed"));
  expect(skiing().querySelector(".folder-status")).toBeNull();
});

test("a watched folder says whether it is live or checked on a timer, in Folder manager", async () => {
  fakeCore({
    ...library,
    libraryFolders: [
      { ...library.libraryFolders[0], pace: "live" },
      { ...library.libraryFolders[1], pace: "timed" },
    ],
  });
  render(<App />);
  await folderList();
  fireEvent.click(screen.getByRole("button", { name: "Folder manager" }));
  const manager = screen.getByRole("dialog", { name: "Folder manager" });
  expect(within(manager).getByRole("listitem", { name: "Pictures, Watching live" })).toBeInTheDocument();
  expect(
    within(manager).getByRole("listitem", { name: "Scans, Checking every 15 minutes" }),
  ).toBeInTheDocument();
  expect(screen.getByRole("navigation", { name: "Folders" })).not.toHaveTextContent("Watching live");
});

test("a folder's right-click menu shows it in the file manager, hides it, or unhides it with no PIN", async () => {
  const core = fakeCore(library);
  render(<App />);
  const list = await folderList();
  const family = within(list).getByRole("button", { name: /^Family/ });
  expect(list.querySelector(".folder-hide")).toBeNull();
  expect(screen.queryByRole("button", { name: "Unhide" })).toBeNull();
  expect(screen.getByRole("checkbox", { name: "Show hidden" })).toBeInTheDocument();

  fireEvent.contextMenu(family, { button: 2, clientX: 40, clientY: 80 });
  const menu = screen.getByRole("menu", { name: "For this folder" });
  expect(within(menu).getByRole("menuitem", { name: /Show in/ })).toBeInTheDocument();
  expect(within(menu).getByRole("menuitem", { name: "Hide" })).toBeInTheDocument();
  expect(within(menu).queryByRole("menuitem", { name: "Unhide" })).toBeNull();
  fireEvent.click(within(menu).getByRole("menuitem", { name: /Show in/ }));
  await waitFor(() => expect(callsTo(core, "show_folder")).toHaveLength(1));
  expect(callsTo(core, "show_folder")[0][1]).toEqual({ folderId: 14 });

  fireEvent.contextMenu(family, { button: 2, clientX: 40, clientY: 80 });
  fireEvent.click(screen.getByRole("menuitem", { name: "Hide" }));
  await waitFor(() => expect(callsTo(core, "set_folder_hidden")).toHaveLength(1));
  expect(callsTo(core, "set_folder_hidden")[0][1]).toEqual({ folderId: 14, hidden: true });
  expect(screen.queryByRole("dialog")).toBeNull();

  fireEvent.click(screen.getByRole("checkbox", { name: "Show hidden" }));
  const hidden = {
    ...library,
    libraryFolders: library.libraryFolders.map((libraryFolder) => ({
      ...libraryFolder,
      folders: libraryFolder.folders.map((entry) =>
        entry.id === 14 ? { ...entry, hidden: true } : entry,
      ),
    })),
  };
  core.library = hidden;
  await act(() => emit("library-changed"));
  const hiddenFamily = await within(await folderList()).findByRole("button", { name: /^Family/ });
  fireEvent.contextMenu(hiddenFamily, { button: 2, clientX: 40, clientY: 80 });
  const hiddenMenu = screen.getByRole("menu", { name: "For this folder" });
  expect(within(hiddenMenu).queryByRole("menuitem", { name: "Hide" })).toBeNull();
  fireEvent.click(within(hiddenMenu).getByRole("menuitem", { name: "Unhide" }));
  await waitFor(() => expect(callsTo(core, "set_folder_hidden")).toHaveLength(2));
  expect(callsTo(core, "set_folder_hidden")[1][1]).toEqual({ folderId: 14, hidden: false });
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.queryByRole("button", { name: "Unhide" })).toBeNull();
  expect(
    callsTo(core, "remember_setting").some(
      ([, args]) => (args as { name: string }).name === "hidePin",
    ),
  ).toBe(false);
});

async function photoGrid() {
  const grid = await screen.findByRole("listbox", { name: "Photos and videos" });
  await waitFor(() =>
    expect(within(grid).getAllByRole("option").length).toBeGreaterThan(0),
  );
  return grid;
}

test("choosing a photo marks its folder and leaves All photos and the whole scroll", async () => {
  fakeCore(library);
  render(<App />);
  const list = await folderList();
  const grid = await photoGrid();

  fireEvent.mouseDown(within(grid).getAllByRole("option")[0]);

  // Family is the newest folder, so its photo is the first tile.
  expect(within(list).getByRole("button", { name: /^Family/ })).toHaveAttribute(
    "aria-current",
    "true",
  );
  expect(within(list).getByRole("button", { name: /^All photos/ })).toHaveAttribute(
    "aria-current",
    "true",
  );
  expect(screen.getByText("1,370 items")).toBeInTheDocument();
  expect(grid.scrollTop).toBe(0);

  fireEvent.click(listing(list, "Tree"));
  expect(within(list).getByRole("button", { name: /^Family/ })).toHaveAttribute(
    "aria-current",
    "true",
  );
  expect(within(list).getByRole("button", { name: /^All photos/ })).toHaveAttribute(
    "aria-current",
    "true",
  );
});

test("choosing a photo inside a closed branch opens that branch and marks the folder", async () => {
  fakeCore({
    totalItems: 2,
    libraryFolders: [
      {
        id: 1,
        path: "/Users/me/Pictures",
        name: "Pictures",
        itemCount: 2,
        scan: { state: "done" },
        folders: [folder(1, "Trips/Secret", 1, 2024), folder(2, "Family", 1, 2020)],
      },
    ],
  });
  render(<App />);
  const list = await folderList();
  fireEvent.click(listing(list, "Tree"));
  fireEvent.click(within(list).getByRole("button", { name: /Trips/ }));
  expect(within(list).queryByRole("button", { name: /^Secret/ })).toBeNull();

  const grid = await photoGrid();
  // Tree order puts Family first and Secret second. Closing Trips hides
  // Secret in the list only; its photo stays in the scroll.
  fireEvent.mouseDown(within(grid).getAllByRole("option")[1]);

  expect(within(list).getByRole("button", { name: /^Secret/ })).toHaveAttribute(
    "aria-current",
    "true",
  );
  expect(within(list).getByRole("button", { name: /Trips/ })).toHaveAttribute(
    "aria-expanded",
    "true",
  );
  expect(screen.getByText("2 items")).toBeInTheDocument();
  expect(grid.scrollTop).toBe(0);
});

test("moving to the next photo in the full view marks that photo's folder", async () => {
  fakeCore({
    totalItems: 2,
    libraryFolders: [
      {
        id: 1,
        path: "/Users/me/Pictures",
        name: "Pictures",
        itemCount: 2,
        scan: { state: "done" },
        folders: [folder(1, "Alpha", 1, 2021), folder(2, "Beta", 1, 2020)],
      },
    ],
  });
  render(<App />);
  const list = await folderList();
  const grid = await photoGrid();
  fireEvent.mouseDown(within(grid).getAllByRole("option")[0]);
  fireEvent.keyDown(grid, { key: "Enter" });

  const dialog = await screen.findByRole("dialog");
  fireEvent.keyDown(dialog, { key: "ArrowRight" });

  expect(within(list).getByRole("button", { name: /^Beta/ })).toHaveAttribute(
    "aria-current",
    "true",
  );
  expect(within(list).getByRole("button", { name: /^All photos/ })).toHaveAttribute(
    "aria-current",
    "true",
  );
  expect(screen.getByText("2 items")).toBeInTheDocument();
  expect(grid.scrollTop).toBe(0);
});

test("choosing a photo whose folder is out of view scrolls the list to it, by date and as a tree", async () => {
  layOutSidebar(600, 100);
  fakeCore(manyFolders(400));
  render(<App />);
  const list = await folderList();
  const sidebar = list.closest<HTMLElement>(".sidebar")!;
  const grid = await photoGrid();

  fireEvent.mouseDown(within(grid).getAllByRole("option")[0]);
  expect(sidebar.scrollTop).toBe(0);
  expect(within(list).getByRole("button", { name: /^Folder 01$/ })).toHaveAttribute(
    "aria-current",
    "true",
  );

  // The list was scrolled away from the folders on screen. Choosing one
  // brings it back, and does not move the grid.
  sidebar.scrollTop = 5_000;
  fireEvent.scroll(sidebar);
  fireEvent.mouseDown(within(grid).getAllByRole("option")[5]);
  expect(within(list).getByRole("button", { name: /^Folder 51$/ })).toHaveAttribute(
    "aria-current",
    "true",
  );
  expect(sidebar.scrollTop).toBeLessThan(500);
  expect(grid.scrollTop).toBe(0);
  expect(screen.getByText("400 items")).toBeInTheDocument();

  fireEvent.keyDown(grid, { key: "End" });
  const last = () => within(list).getByRole("button", { name: /^Folder 3991$/ });
  await waitFor(() => expect(last()).toHaveAttribute("aria-current", "true"));
  expect(sidebar.scrollTop).toBeGreaterThan(2_000);
  expect(within(list).getByRole("button", { name: /^All photos/ })).toHaveAttribute(
    "aria-current",
    "true",
  );

  sidebar.scrollTop = 0;
  fireEvent.scroll(sidebar);
  fireEvent.click(listing(list, "Tree"));
  await waitFor(() => expect(last()).toHaveAttribute("aria-current", "true"));
  expect(sidebar.scrollTop).toBeGreaterThan(2_000);
  expect(screen.getByText("400 items")).toBeInTheDocument();
});

test("deleting a folder from disk asks first and is not hide or remove from library", async () => {
  const core = fakeCore(library);
  render(<App />);
  const list = await folderList();
  const family = within(list).getByRole("button", { name: /^Family/ });

  fireEvent.contextMenu(family, { button: 2, clientX: 40, clientY: 80 });
  const menu = screen.getByRole("menu", { name: "For this folder" });
  expect(within(menu).getByRole("menuitem", { name: "Hide" })).toBeInTheDocument();
  expect(within(menu).queryByRole("menuitem", { name: "Remove from library" })).toBeNull();
  fireEvent.click(within(menu).getByRole("menuitem", { name: "Delete folder from disk" }));

  const dialog = await screen.findByRole("dialog", { name: "Delete folder from disk?" });
  await waitFor(() =>
    expect(within(dialog).getByRole("button", { name: "Delete folder from disk" })).toBeEnabled(),
  );
  expect(dialog).toHaveTextContent("Family");
  expect(dialog).toHaveTextContent("Recycle Bin or Trash");
  expect(dialog).toHaveTextContent("not Hide");
  expect(dialog).toHaveTextContent("not Remove from library");
  expect(dialog).toHaveTextContent("/Users/me/Pictures/Family");
  expect(callsTo(core, "preview_delete_folder")[0][1]).toEqual({ folderId: 14 });

  fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
  expect(callsTo(core, "commit_delete_folder")).toHaveLength(0);
  expect(screen.queryByRole("dialog")).toBeNull();

  fireEvent.contextMenu(family, { button: 2, clientX: 40, clientY: 80 });
  fireEvent.click(screen.getByRole("menuitem", { name: "Delete folder from disk" }));
  const again = await screen.findByRole("dialog", { name: "Delete folder from disk?" });
  await waitFor(() =>
    expect(within(again).getByRole("button", { name: "Delete folder from disk" })).toBeEnabled(),
  );
  fireEvent.click(within(again).getByRole("button", { name: "Delete folder from disk" }));
  await waitFor(() => expect(callsTo(core, "commit_delete_folder")).toHaveLength(1));
  expect(callsTo(core, "commit_delete_folder")[0][1]).toEqual({ folderId: 14 });
  expect(callsTo(core, "remove_library_folder")).toHaveLength(0);
  expect(callsTo(core, "set_folder_hidden")).toHaveLength(0);
  expect(await screen.findByText(/Deleted the folder "Family"/)).toBeInTheDocument();
});

test("a folder that is online only cannot be deleted from disk", async () => {
  const core = fakeCore(library);
  core.folderDeleteBlocked =
    '"Family" is online only, so nothing was deleted and nothing was downloaded.';
  render(<App />);
  const list = await folderList();
  fireEvent.contextMenu(within(list).getByRole("button", { name: /^Family/ }), {
    button: 2,
    clientX: 40,
    clientY: 80,
  });
  fireEvent.click(screen.getByRole("menuitem", { name: "Delete folder from disk" }));
  const dialog = await screen.findByRole("dialog", { name: "Delete folder from disk?" });
  await waitFor(() => expect(dialog).toHaveTextContent("nothing was downloaded"));
  expect(within(dialog).getByRole("button", { name: "Delete folder from disk" })).toBeDisabled();
  expect(callsTo(core, "commit_delete_folder")).toHaveLength(0);
});

test("a folder that only holds other folders can be deleted from disk", async () => {
  const core = fakeCore(library);
  render(<App />);
  const list = await folderList();
  fireEvent.click(listing(list, "Tree"));
  const trips = within(list).getByRole("button", { name: /Trips$/ });
  fireEvent.contextMenu(trips, { button: 2, clientX: 30, clientY: 90 });
  const menu = screen.getByRole("menu", { name: "For this folder" });
  expect(within(menu).queryByRole("menuitem", { name: "Hide" })).toBeNull();
  expect(within(menu).getByRole("menuitem", { name: /Show in/ })).toBeInTheDocument();
  fireEvent.click(within(menu).getByRole("menuitem", { name: "Delete folder from disk" }));
  const dialog = await screen.findByRole("dialog", { name: "Delete folder from disk?" });
  await waitFor(() =>
    expect(within(dialog).getByRole("button", { name: "Delete folder from disk" })).toBeEnabled(),
  );
  expect(callsTo(core, "preview_delete_folder")[0][1]).toEqual({
    libraryFolderId: 1,
    relPath: "Trips",
  });
  fireEvent.click(within(dialog).getByRole("button", { name: "Delete folder from disk" }));
  await waitFor(() => expect(callsTo(core, "commit_delete_folder")).toHaveLength(1));
  expect(callsTo(core, "commit_delete_folder")[0][1]).toEqual({
    libraryFolderId: 1,
    relPath: "Trips",
  });

  fireEvent.contextMenu(within(await folderList()).getByRole("button", { name: /Trips$/ }), {
    button: 2,
    clientX: 30,
    clientY: 90,
  });
  fireEvent.click(screen.getByRole("menuitem", { name: /Show in/ }));
  await waitFor(() => expect(callsTo(core, "show_folder")).toHaveLength(1));
  expect(callsTo(core, "show_folder")[0][1]).toEqual({
    libraryFolderId: 1,
    relPath: "Trips",
  });
});

test("renaming a folder asks first, refuses an empty name, and keeps the folder's marks", async () => {
  const core = fakeCore(library);
  render(<App />);
  const list = await folderList();
  const family = within(list).getByRole("button", { name: /^Family/ });

  fireEvent.contextMenu(family, { button: 2, clientX: 40, clientY: 80 });
  const menu = screen.getByRole("menu", { name: "For this folder" });
  expect(within(menu).getAllByRole("menuitem").map((item) => item.textContent)).toEqual([
    expect.stringMatching(/^Show in /),
    "Rename",
    "Hide",
    "Delete folder from disk",
  ]);
  fireEvent.click(within(menu).getByRole("menuitem", { name: "Rename" }));

  const dialog = await screen.findByRole("dialog", { name: "Rename folder?" });
  const field = within(dialog).getByRole("textbox", { name: "New folder name" });
  expect(field).toHaveValue("Family");
  fireEvent.change(field, { target: { value: "  " } });
  await waitFor(() => expect(dialog).toHaveTextContent("The name is empty."));
  expect(within(dialog).getByRole("button", { name: "Rename" })).toBeDisabled();
  expect(callsTo(core, "commit_rename_folder")).toHaveLength(0);

  fireEvent.change(field, { target: { value: "Kin" } });
  await waitFor(() => expect(dialog).toHaveTextContent('Rename "Family" to "Kin".'));
  expect(within(dialog).getByRole("button", { name: "Rename" })).toBeEnabled();
  fireEvent.click(within(dialog).getByRole("button", { name: "Rename" }));
  await waitFor(() => expect(callsTo(core, "commit_rename_folder")).toHaveLength(1));
  expect(callsTo(core, "commit_rename_folder")[0][1]).toEqual({ folderId: 14, name: "Kin" });
  expect(callsTo(core, "rescan_library_folder")).toHaveLength(0);
  expect(await screen.findByText('Renamed "Family" to "Kin".')).toBeInTheDocument();
});

test("F2 on a folder row opens rename, and Escape closes it without renaming", async () => {
  const core = fakeCore(library);
  render(<App />);
  const list = await folderList();
  fireEvent.keyDown(within(list).getByRole("button", { name: /^Family/ }), { key: "F2" });
  const dialog = await screen.findByRole("dialog", { name: "Rename folder?" });
  fireEvent.keyDown(window, { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(callsTo(core, "commit_rename_folder")).toHaveLength(0);
  expect(dialog).not.toBeInTheDocument();
});

test("F2 opens rename for the selected folder when the key lands on the grid", async () => {
  const core = fakeCore(library);
  render(<App />);
  const list = await folderList();
  const family = within(list).getByRole("button", { name: /^Family/ });
  fireEvent.click(family);
  expect(family).toHaveAttribute("aria-current", "true");

  const grid = await photoGrid();
  grid.focus();
  // The row is highlighted. The keyboard is on the grid, and no photo is
  // chosen. That press used to do nothing, on a Mac and on Windows.
  fireEvent.keyDown(grid, { key: "F2", code: "F2" });

  const dialog = await screen.findByRole("dialog", { name: "Rename folder?" });
  expect(within(dialog).getByRole("textbox", { name: "New folder name" })).toHaveValue(
    "Family",
  );
  expect(screen.queryByRole("dialog", { name: "Rename?" })).toBeNull();
  expect(callsTo(core, "commit_rename_folder")).toHaveLength(0);

  fireEvent.keyDown(window, { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  // A Mac can report the physical key and deliver it to the window, not the row.
  fireEvent.keyDown(document.body, { key: "Unidentified", code: "F2" });
  const again = await screen.findByRole("dialog", { name: "Rename folder?" });
  expect(within(again).getByRole("textbox", { name: "New folder name" })).toHaveValue(
    "Family",
  );
  expect(callsTo(core, "commit_rename_folder")).toHaveLength(0);
});

test("a folder that only holds other folders can be renamed, and a closed row follows it", async () => {
  const core = fakeCore(library);
  render(<App />);
  const list = await folderList();
  fireEvent.click(listing(list, "Tree"));
  const trips = within(list).getByRole("button", { name: /Trips$/ });
  fireEvent.click(trips);
  fireEvent.contextMenu(trips, { button: 2, clientX: 30, clientY: 90 });
  fireEvent.click(screen.getByRole("menuitem", { name: "Rename" }));
  const dialog = await screen.findByRole("dialog", { name: "Rename folder?" });
  expect(callsTo(core, "preview_rename_folder")[0][1]).toEqual({
    libraryFolderId: 1,
    relPath: "Trips",
    name: "Trips",
  });
  fireEvent.change(within(dialog).getByRole("textbox", { name: "New folder name" }), {
    target: { value: "Journeys" },
  });
  await waitFor(() =>
    expect(within(dialog).getByRole("button", { name: "Rename" })).toBeEnabled(),
  );
  fireEvent.click(within(dialog).getByRole("button", { name: "Rename" }));
  await waitFor(() => expect(callsTo(core, "commit_rename_folder")).toHaveLength(1));
  expect(callsTo(core, "commit_rename_folder")[0][1]).toEqual({
    libraryFolderId: 1,
    relPath: "Trips",
    name: "Journeys",
  });
  await waitFor(() => {
    const saved = callsTo(core, "remember_setting").filter(
      ([, args]) => (args as { name: string }).name === "closedFolders",
    );
    const last = saved.at(-1)?.[1] as { value: string };
    expect(JSON.parse(last.value)).toEqual(["1/Journeys"]);
  });
});

test("a folder that cannot be renamed says so and is left as it is", async () => {
  const core = fakeCore(library);
  core.folderRenameBlocked = '"Family" is online only, so nothing was renamed and nothing was downloaded.';
  render(<App />);
  const list = await folderList();
  fireEvent.contextMenu(within(list).getByRole("button", { name: /^Family/ }), {
    button: 2,
    clientX: 40,
    clientY: 80,
  });
  fireEvent.click(screen.getByRole("menuitem", { name: "Rename" }));
  const dialog = await screen.findByRole("dialog", { name: "Rename folder?" });
  await waitFor(() => expect(dialog).toHaveTextContent("nothing was downloaded"));
  expect(within(dialog).getByRole("button", { name: "Rename" })).toBeDisabled();
  expect(callsTo(core, "commit_rename_folder")).toHaveLength(0);
});
