import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { expect, test } from "vitest";
import App from "./App";
import type { Folder, Library, Sort } from "./core";
import { NOTHING_REMEMBERED, readSettings } from "./settings";
import { callsTo, fakeCore, type FakeCore } from "./testing/fakeCore";

const folder = (id: number, relPath: string, itemCount: number): Folder => ({
  id,
  relPath,
  itemCount,
  dateMs: Date.UTC(2019, 6, 1, 12),
});

const library: Library = {
  totalItems: 16,
  libraryFolders: [
    {
      id: 1,
      path: "/Users/me/Pictures",
      name: "Pictures",
      itemCount: 16,
      scan: { state: "done" },
      folders: [
        folder(11, "Trips/2018 Skiing", 6),
        folder(12, "Trips/2019 Lisbon", 6),
        folder(13, "Trips/2019 Lisbon/Day 2", 4),
      ],
    },
  ],
};

/** Opens the window as it would open with these things remembered. */
async function openApp(remembered: Record<string, unknown> = {}) {
  const core = fakeCore(library);
  for (const [name, value] of Object.entries(remembered)) {
    core.settings[name] = JSON.stringify(value);
  }
  render(<App />);
  const list = await screen.findByRole("navigation", { name: "Folders" });
  await screen.findByRole("listbox", { name: "Photos and videos" });
  return { core, list };
}

const sortBox = () => screen.getByRole("combobox", { name: "Sort" });
const sizeSlider = () => screen.getByRole("slider", { name: "Thumbnail size" });
const propertiesButton = () =>
  screen.getByRole("button", { name: "Properties" });
const propertiesPanel = () =>
  screen.queryByRole("complementary", { name: "Properties" });
const listing = (list: HTMLElement, name: "By date" | "Tree") =>
  within(list).getByRole("button", { name });
const treeRows = (list: HTMLElement) =>
  within(list)
    .queryAllByRole("listitem")
    .map((row) => row.textContent ?? "");
const sortsAskedFor = (core: FakeCore) =>
  callsTo(core, "get_continuous_items").map(
    ([, args]) => (args as { sort: Sort }).sort,
  );
/** What the window has asked to be remembered under `name`. */
const remembered = (core: FakeCore, name: string): unknown =>
  name in core.settings ? JSON.parse(core.settings[name]) : undefined;

test("the first time, the window opens the usual way", async () => {
  const { core, list } = await openApp();

  expect(sortBox()).toHaveValue("date-oldest");
  expect(sizeSlider()).toHaveValue("160");
  expect(propertiesButton()).toHaveAttribute("aria-pressed", "true");
  expect(propertiesPanel()).toBeInTheDocument();
  expect(listing(list, "By date")).toHaveAttribute("aria-pressed", "true");
  // The folders are noted as they stand, so later changes can be bold.
  // The usual choices are not written until they are changed.
  await waitFor(() =>
    expect(remembered(core, "seenFolders")).toEqual({
      "11": "6:0",
      "12": "6:0",
      "13": "4:0",
    }),
  );
  expect(remembered(core, "sort")).toBeUndefined();
  expect(remembered(core, "tileSize")).toBeUndefined();
  expect(remembered(core, "propertiesShown")).toBeUndefined();
});

test("the window opens as it was left", async () => {
  const { core, list } = await openApp({
    tileSize: 240,
    sort: "name-z-a",
    folderList: "tree",
    closedFolders: ["1/Trips/2019 Lisbon"],
    propertiesShown: false,
  });

  expect(sortBox()).toHaveValue("name-z-a");
  expect(sizeSlider()).toHaveValue("240");
  expect(propertiesButton()).toHaveAttribute("aria-pressed", "false");
  expect(propertiesPanel()).toBeNull();
  expect(listing(list, "Tree")).toHaveAttribute("aria-pressed", "true");
  expect(treeRows(list)).toEqual(["▾Trips", "2018 Skiing6", "▸2019 Lisbon6"]);
  // The grid was asked for once, in the remembered order: it did not open
  // the usual way first and then change.
  expect(sortsAskedFor(core)).toEqual([{ by: "name", descending: true }]);
});

test("each change is remembered for next time", async () => {
  const { core, list } = await openApp();

  fireEvent.change(sortBox(), { target: { value: "size-largest" } });
  fireEvent.change(sizeSlider(), { target: { value: "208" } });
  fireEvent.click(propertiesButton());
  fireEvent.click(listing(list, "Tree"));
  fireEvent.click(
    within(list).getByRole("button", { name: "Folders inside 2019 Lisbon" }),
  );

  await waitFor(() => {
    expect(remembered(core, "sort")).toBe("size-largest");
    expect(remembered(core, "tileSize")).toBe(208);
    expect(remembered(core, "propertiesShown")).toBe(false);
    expect(remembered(core, "folderList")).toBe("tree");
    expect(remembered(core, "closedFolders")).toEqual(["1/Trips/2019 Lisbon"]);
  });

  // Opening the folder again is remembered too.
  fireEvent.click(
    within(list).getByRole("button", { name: "Folders inside 2019 Lisbon" }),
  );
  await waitFor(() => expect(remembered(core, "closedFolders")).toEqual([]));
});

test("dragging the size slider is written once, when it comes to rest", async () => {
  const { core } = await openApp();

  for (const size of [168, 176, 184, 192, 200]) {
    fireEvent.change(sizeSlider(), { target: { value: String(size) } });
  }

  await waitFor(() => expect(remembered(core, "tileSize")).toBe(200));
  const sizeWrites = callsTo(core, "remember_setting").filter(
    ([, args]) => (args as { name: string }).name === "tileSize",
  );
  expect(sizeWrites).toHaveLength(1);
});

test("a change made just before the window closes is not lost", async () => {
  const { core } = await openApp();

  fireEvent.change(sortBox(), { target: { value: "name-a-z" } });
  window.dispatchEvent(new Event("pagehide"));

  // Written at once, without waiting for the usual moment to pass.
  // The folder note was already waiting, and goes out in the same breath.
  expect(callsTo(core, "remember_setting")).toEqual([
    [
      "remember_setting",
      {
        name: "seenFolders",
        value: '{"11":"6:0","12":"6:0","13":"4:0"}',
      },
    ],
    ["remember_setting", { name: "sort", value: '"name-a-z"' }],
  ]);
});

test("closed folders of a library folder that has been removed are let go", async () => {
  const { core, list } = await openApp({
    folderList: "tree",
    closedFolders: ["7/Old trips", "1/Trips/2019 Lisbon"],
  });

  fireEvent.click(within(list).getByRole("button", { name: /Trips$/ }));

  await waitFor(() =>
    expect(remembered(core, "closedFolders")).toEqual([
      "1/Trips/2019 Lisbon",
      "1/Trips",
    ]),
  );
});

test("things remembered in a form this version does not know are passed over", async () => {
  const { list } = await openApp({
    tileSize: "huge",
    sort: "by-colour",
    folderList: "columns",
    closedFolders: "all of them",
    propertiesShown: "yes",
  });

  expect(sortBox()).toHaveValue("date-oldest");
  expect(sizeSlider()).toHaveValue("160");
  expect(propertiesPanel()).toBeInTheDocument();
  expect(listing(list, "By date")).toHaveAttribute("aria-pressed", "true");
});

test("a remembered size the slider cannot be set to becomes the nearest it can", async () => {
  await openApp({ tileSize: 5_000 });
  expect(sizeSlider()).toHaveValue("640");
});

test("if what was remembered cannot be fetched, the window opens the usual way", async () => {
  const core = fakeCore(library);
  core.settingsProblem = "The index could not be read.";
  render(<App />);

  await screen.findByRole("listbox", { name: "Photos and videos" });
  expect(sortBox()).toHaveValue("date-oldest");
  expect(sizeSlider()).toHaveValue("160");
});

test("background work starts gentle and the choice is remembered", async () => {
  const { core } = await openApp();
  fireEvent.click(screen.getByRole("button", { name: "Settings" }));
  const dialog = await screen.findByRole("dialog", { name: "Settings" });
  const processors = within(dialog).getByRole("slider", { name: "Processors" });
  const memory = within(dialog).getByRole("slider", { name: "Memory" });
  expect(processors).toHaveValue("2");
  expect(memory).toHaveValue("512");
  expect(dialog).toHaveTextContent("Thumbnails, scans, and details use these.");
  expect(dialog).toHaveTextContent("Photos and videos are not changed.");

  fireEvent.change(processors, { target: { value: "4" } });
  fireEvent.change(memory, { target: { value: "1024" } });
  expect(processors).toHaveValue("4");
  expect(memory).toHaveValue("1024");
  await waitFor(() => {
    expect(remembered(core, "workProcessors")).toBe(4);
    expect(remembered(core, "workMemoryMb")).toBe(1024);
  });

  fireEvent.click(within(dialog).getByRole("button", { name: "Close" }));
  expect(screen.queryByRole("dialog", { name: "Settings" })).toBeNull();
});

test("no limits is off until chosen, and the choice is what Settings opens on", async () => {
  const { core } = await openApp();
  fireEvent.click(screen.getByRole("button", { name: "Settings" }));
  const dialog = await screen.findByRole("dialog", { name: "Settings" });
  const box = within(dialog).getByRole("checkbox", { name: "No limits" });
  const processors = within(dialog).getByRole("slider", { name: "Processors" });
  expect(box).not.toBeChecked();
  expect(processors).toBeEnabled();
  expect(dialog).toHaveTextContent("Photos on screen still go first.");

  fireEvent.click(box);
  expect(box).toBeChecked();
  expect(processors).toBeDisabled();
  expect(dialog).toHaveTextContent(
    "Indexing and thumbnails use the whole computer.",
  );
  await waitFor(() => expect(remembered(core, "workUnlimited")).toBe(true));

  fireEvent.click(box);
  expect(box).not.toBeChecked();
  expect(processors).toBeEnabled();
  await waitFor(() => expect(remembered(core, "workUnlimited")).toBe(false));
});

test("every setting is still there after the window is opened again", async () => {
  const { core, list } = await openApp();

  fireEvent.change(sortBox(), { target: { value: "name-a-z" } });
  fireEvent.change(sizeSlider(), { target: { value: "240" } });
  fireEvent.click(propertiesButton());
  fireEvent.click(listing(list, "Tree"));
  fireEvent.click(
    within(list).getByRole("button", { name: "Folders inside 2019 Lisbon" }),
  );
  fireEvent.click(screen.getByRole("checkbox", { name: "Show hidden" }));
  fireEvent.click(screen.getByRole("button", { name: "Photos" }));
  fireEvent.click(screen.getByRole("button", { name: "Starred" }));
  fireEvent.click(screen.getByRole("button", { name: "Geotagged" }));
  fireEvent.click(screen.getByRole("button", { name: "Settings" }));
  const dialog = await screen.findByRole("dialog", { name: "Settings" });
  fireEvent.change(within(dialog).getByRole("slider", { name: "Processors" }), {
    target: { value: "4" },
  });
  fireEvent.change(within(dialog).getByRole("slider", { name: "Memory" }), {
    target: { value: "1024" },
  });
  fireEvent.click(within(dialog).getByRole("checkbox", { name: "No limits" }));

  await waitFor(() => {
    expect(remembered(core, "sort")).toBe("name-a-z");
    expect(remembered(core, "tileSize")).toBe(240);
    expect(remembered(core, "propertiesShown")).toBe(false);
    expect(remembered(core, "folderList")).toBe("tree");
    expect(remembered(core, "closedFolders")).toEqual(["1/Trips/2019 Lisbon"]);
    expect(remembered(core, "showHidden")).toBe(true);
    expect(remembered(core, "media")).toBe("photos");
    expect(remembered(core, "starredOnly")).toBe(true);
    expect(remembered(core, "geotaggedOnly")).toBe(true);
    expect(remembered(core, "workProcessors")).toBe(4);
    expect(remembered(core, "workMemoryMb")).toBe(1024);
    expect(remembered(core, "workUnlimited")).toBe(true);
    expect(remembered(core, "seenFolders")).toEqual({
      "11": "6:0",
      "12": "6:0",
      "13": "4:0",
    });
  });

  const saved = { ...core.settings };
  cleanup();
  const next = fakeCore(library);
  next.settings = saved;
  render(<App />);
  const nextList = await screen.findByRole("navigation", { name: "Folders" });
  // Starred and geotagged together match nothing in this library, which is
  // how those two choices show that they were kept.
  expect(await screen.findByRole("heading", { name: "Nothing matches" })).toBeInTheDocument();

  expect(sortBox()).toHaveValue("name-a-z");
  expect(sizeSlider()).toHaveValue("240");
  expect(propertiesButton()).toHaveAttribute("aria-pressed", "false");
  expect(propertiesPanel()).toBeNull();
  expect(listing(nextList, "Tree")).toHaveAttribute("aria-pressed", "true");
  expect(treeRows(nextList)).toEqual(["▾Trips", "2018 Skiing6", "▸2019 Lisbon6"]);
  expect(screen.getByRole("checkbox", { name: "Show hidden" })).toBeChecked();
  expect(screen.getByRole("button", { name: "Photos" })).toHaveAttribute(
    "aria-pressed",
    "true",
  );
  expect(screen.getByRole("button", { name: "Starred" })).toHaveAttribute(
    "aria-pressed",
    "true",
  );
  expect(screen.getByRole("button", { name: "Geotagged" })).toHaveAttribute(
    "aria-pressed",
    "true",
  );

  fireEvent.click(screen.getByRole("button", { name: "Settings" }));
  const again = await screen.findByRole("dialog", { name: "Settings" });
  expect(within(again).getByRole("slider", { name: "Processors" })).toHaveValue(
    "4",
  );
  expect(within(again).getByRole("slider", { name: "Memory" })).toHaveValue(
    "1024",
  );
  expect(within(again).getByRole("checkbox", { name: "No limits" })).toBeChecked();
  expect(within(again).getByRole("slider", { name: "Processors" })).toBeDisabled();
});

test("a remembered background allowance is what Settings opens on", async () => {
  await openApp({ workProcessors: 6, workMemoryMb: 768 });
  fireEvent.click(screen.getByRole("button", { name: "Settings" }));
  const dialog = await screen.findByRole("dialog", { name: "Settings" });
  expect(within(dialog).getByRole("slider", { name: "Processors" })).toHaveValue(
    "6",
  );
  expect(within(dialog).getByRole("slider", { name: "Memory" })).toHaveValue(
    "768",
  );
});

test("what the core kept is read leniently", () => {
  expect(readSettings({})).toEqual(NOTHING_REMEMBERED);
  expect(
    readSettings({
      tileSize: "200",
      sort: '"name-a-z"',
      folderList: '"tree"',
      closedFolders: '["1/a", 7, "1/b"]',
      propertiesShown: "false",
      somethingNewer: "1",
    }),
  ).toEqual({
    tileSize: 200,
    sort: "name-a-z",
    folderList: "tree",
    closedFolders: ["1/a", "1/b"],
    propertiesShown: false,
    showHidden: false,
    media: null,
    starredOnly: false,
    geotaggedOnly: false,
    seenFolders: null,
    workProcessors: null,
    workMemoryMb: null,
    workUnlimited: false,
  });
  // Text that is not what it should be.
  expect(
    readSettings({ tileSize: "{", sort: "7", propertiesShown: "null" }),
  ).toEqual(NOTHING_REMEMBERED);
});
