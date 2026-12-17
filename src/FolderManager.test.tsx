import { mockIPC } from "@tauri-apps/api/mocks";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, test } from "vitest";
import App from "./App";
import type { Library, LibraryFolder } from "./core";
import { callsTo, fakeCore } from "./testing/fakeCore";

const during = (year: number) => Date.UTC(year, 2, 12, 14);

function source(
  id: number,
  name: string,
  path: string,
  extra: Partial<LibraryFolder> = {},
): LibraryFolder {
  return {
    id,
    path,
    name,
    itemCount: 10,
    scan: { state: "done" },
    folders: [{ id: id * 10, relPath: "", itemCount: 10, dateMs: during(2019) }],
    ...extra,
  };
}

const library: Library = {
  totalItems: 40,
  libraryFolders: [
    source(1, "Pictures", "C:\\Users\\me\\Pictures", {
      itemCount: 20,
      watch: true,
      pace: "live",
      scan: { state: "scanning", filesFound: 12 },
      folders: [
        { id: 10, relPath: "Lisbon", itemCount: 20, dateMs: during(2019) },
      ],
    }),
    source(2, "Scans", "D:\\Scans", {
      watch: false,
      marksInIndexOnly: true,
    }),
    source(3, "photos", "\\\\nas\\photos", {
      watch: true,
      pace: "timed",
    }),
    source(4, "Camera", "E:\\Camera", {
      itemCount: 0,
      watch: true,
      offline: true,
      folders: [],
    }),
    source(5, "Broken", "F:\\Broken", {
      itemCount: 0,
      watch: false,
      scan: { state: "failed", message: "The device is not ready." },
      folders: [],
    }),
  ],
};

function openManager() {
  fireEvent.click(screen.getByRole("button", { name: "Folder manager" }));
  return screen.getByRole("dialog", { name: "Folder manager" });
}

function selectedFolder(manager: HTMLElement) {
  return within(manager).getByRole("region", { name: "For the current folder" });
}

test("lists every added folder and says which are watched and which were added once", async () => {
  fakeCore(library);
  render(<App />);
  await screen.findByText("40 items");

  const manager = openManager();
  expect(manager).toHaveTextContent("3 watched · 2 added once");
  expect(manager).toHaveTextContent(
    "Choose Scan once or Watch always for the selected folder.",
  );
  expect(manager).toHaveTextContent(
    "Clear a box to leave a folder out. Nothing on disk is deleted.",
  );

  const pictures = within(manager).getByRole("listitem", {
    name: "Pictures, Watching live",
  });
  expect(pictures).toHaveTextContent("20");
  expect(pictures).toHaveTextContent("Scanning…");
  expect(pictures).toHaveAttribute("aria-current", "true");

  const picturesPanel = selectedFolder(manager);
  expect(picturesPanel).toHaveTextContent("C:\\Users\\me\\Pictures");
  expect(picturesPanel).toHaveTextContent("Scanning… 12 files found");
  expect(picturesPanel).toHaveTextContent("Watching live");
  expect(within(picturesPanel).getByRole("radio", { name: "Watch always" })).toBeChecked();
  expect(within(picturesPanel).getByRole("radio", { name: "Scan once" })).not.toBeChecked();

  const scans = within(manager).getByRole("listitem", {
    name: "Scans, Added once",
  });
  fireEvent.click(scans);
  const scansPanel = selectedFolder(manager);
  expect(scansPanel).toHaveTextContent("D:\\Scans");
  expect(scansPanel).toHaveTextContent("Added once");
  expect(scansPanel).toHaveTextContent(
    "Stars and hidden marks stay in the index only.",
  );
  expect(within(scansPanel).getByRole("radio", { name: "Scan once" })).toBeChecked();

  const photos = within(manager).getByRole("listitem", {
    name: "photos, Checking every 15 minutes",
  });
  expect(photos).toHaveTextContent("15 min");
  fireEvent.click(photos);
  expect(selectedFolder(manager)).toHaveTextContent("Checking every 15 minutes");
  expect(
    within(selectedFolder(manager)).getByRole("radio", { name: "Watch always" }),
  ).toBeChecked();

  fireEvent.click(within(manager).getByRole("listitem", { name: "Camera, Offline" }));
  const cameraPanel = selectedFolder(manager);
  expect(cameraPanel).toHaveTextContent("Offline");
  expect(cameraPanel).toHaveTextContent(
    "This folder could not be listed, so nothing was removed.",
  );
  expect(within(cameraPanel).getByRole("radio", { name: "Watch always" })).toBeChecked();

  fireEvent.click(
    within(manager).getByRole("listitem", { name: "Broken, Added once" }),
  );
  expect(selectedFolder(manager)).toHaveTextContent(
    "This folder could not be read. The device is not ready.",
  );

  // Watch, rescan, remove, and status stay in this window.
  const sidebar = screen.getByRole("navigation", { name: "Folders" });
  expect(within(sidebar).queryByRole("button", { name: "Rescan now" })).toBeNull();
  expect(within(sidebar).queryByRole("radio", { name: "Watch always" })).toBeNull();
  expect(within(sidebar).queryByRole("radio", { name: "Scan once" })).toBeNull();
  expect(within(sidebar).queryByRole("button", { name: /Remove .+ from library/ })).toBeNull();
  expect(within(sidebar).queryByText(/Watching live/)).toBeNull();
});

test("watch, rescan, remove, and add are done from the manager", async () => {
  const core = fakeCore(library);
  render(<App />);
  await screen.findByText("40 items");
  const manager = openManager();

  const picturesPanel = selectedFolder(manager);
  fireEvent.click(within(picturesPanel).getByRole("radio", { name: "Watch always" }));
  fireEvent.click(within(picturesPanel).getByRole("radio", { name: "Scan once" }));
  fireEvent.click(within(picturesPanel).getByRole("button", { name: "Rescan now" }));

  fireEvent.click(
    within(manager).getByRole("listitem", { name: "Scans, Added once" }),
  );
  const scansPanel = selectedFolder(manager);
  fireEvent.click(within(scansPanel).getByRole("radio", { name: "Scan once" }));
  fireEvent.click(within(scansPanel).getByRole("radio", { name: "Watch always" }));

  await waitFor(() => {
    expect(callsTo(core, "set_library_folder_watch")).toEqual([
      ["set_library_folder_watch", { libraryFolderId: 1, watch: false }],
      ["set_library_folder_watch", { libraryFolderId: 2, watch: true }],
    ]);
    expect(callsTo(core, "rescan_library_folder")).toEqual([
      ["rescan_library_folder", { libraryFolderId: 1 }],
    ]);
  });

  fireEvent.click(
    within(scansPanel).getByRole("button", { name: "Remove Scans from library" }),
  );
  const confirm = screen.getByRole("dialog", {
    name: "Remove “Scans” from Lightfolder?",
  });
  expect(confirm).toHaveTextContent("Nothing on your disk is deleted or changed.");
  // The manager stays open underneath the question.
  expect(screen.getByRole("dialog", { name: "Folder manager" })).toBeInTheDocument();

  fireEvent.click(within(confirm).getByRole("button", { name: "Cancel" }));
  expect(
    screen.getByRole("dialog", { name: "Folder manager" }),
  ).toBeInTheDocument();
  expect(callsTo(core, "remove_library_folder")).toHaveLength(0);

  fireEvent.click(
    within(scansPanel).getByRole("button", { name: "Remove Scans from library" }),
  );
  fireEvent.click(screen.getByRole("button", { name: "Remove from library" }));
  await waitFor(() =>
    expect(callsTo(core, "remove_library_folder")).toEqual([
      ["remove_library_folder", { libraryFolderId: 2 }],
    ]),
  );

  fireEvent.click(
    within(screen.getByRole("dialog", { name: "Folder manager" })).getByRole(
      "button",
      { name: "Add folder" },
    ),
  );
  await waitFor(() => expect(callsTo(core, "add_folder")).toHaveLength(1));
});

test("an empty library says none are added, and Escape closes the manager", async () => {
  fakeCore({ libraryFolders: [], totalItems: 0 });
  render(<App />);
  await screen.findByRole("heading", { name: "No folders yet" });

  const manager = openManager();
  expect(manager).toHaveTextContent("No folders added yet.");
  expect(within(manager).queryByRole("list")).not.toBeInTheDocument();

  fireEvent.keyDown(window, { key: "Escape" });
  expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
});

test("a folder already in the library is said so inside the manager", async () => {
  const core = fakeCore(library);
  core.addFolderResult = { outcome: "alreadyInLibrary", libraryFolderId: 1 };
  render(<App />);
  await screen.findByText("40 items");
  const manager = openManager();

  fireEvent.click(within(manager).getByRole("button", { name: "Add folder" }));

  expect(
    await within(manager).findByText("That folder is already in your library."),
  ).toBeInTheDocument();
});

test("Escape leaves the manager open while a removal is being confirmed", async () => {
  fakeCore(library);
  render(<App />);
  await screen.findByText("40 items");
  const manager = openManager();
  fireEvent.click(
    within(manager).getByRole("button", { name: "Remove Pictures from library" }),
  );
  expect(
    screen.getByRole("dialog", { name: "Remove “Pictures” from Lightfolder?" }),
  ).toBeInTheDocument();

  fireEvent.keyDown(window, { key: "Escape" });

  expect(screen.queryByRole("dialog", { name: /Remove “Pictures”/ })).not.toBeInTheDocument();
  expect(screen.getByRole("dialog", { name: "Folder manager" })).toBeInTheDocument();
});

test("a child folder starts included, and clearing its box leaves it out", async () => {
  const core = fakeCore(library);
  core.childFolders["1:"] = [
    { name: "Lisbon", relPath: "Lisbon" },
    { name: "Private", relPath: "Private" },
  ];
  core.childFolders["1:Lisbon"] = [{ name: "Day 2", relPath: "Lisbon/Day 2" }];
  render(<App />);
  await screen.findByText("40 items");
  const manager = openManager();

  const tree = await within(manager).findByRole("tree", {
    name: "Folders inside Pictures",
  });
  const lisbon = within(tree).getByRole("checkbox", { name: "Lisbon" });
  expect(lisbon).toBeChecked();
  expect(within(tree).getByRole("checkbox", { name: "Private" })).toBeChecked();

  fireEvent.click(
    within(tree).getByRole("button", { name: "Show the folders inside Lisbon" }),
  );
  expect(await within(tree).findByRole("checkbox", { name: "Day 2" })).toBeChecked();

  fireEvent.click(within(tree).getByRole("checkbox", { name: "Private" }));
  await waitFor(() =>
    expect(callsTo(core, "set_folder_included")).toEqual([
      [
        "set_folder_included",
        { libraryFolderId: 1, relPath: "Private", included: false },
      ],
    ]),
  );
  expect(within(tree).getByRole("checkbox", { name: "Private" })).not.toBeChecked();
  expect(within(tree).getByRole("checkbox", { name: "Lisbon" })).toBeChecked();
  expect(within(tree).getByRole("checkbox", { name: "Day 2" })).toBeChecked();
});

test("clicking a folder name selects it, and the include box is only the box", async () => {
  const core = fakeCore(library);
  core.childFolders["1:"] = [
    { name: "Lisbon", relPath: "Lisbon" },
    { name: "Private", relPath: "Private" },
  ];
  core.childFolders["2:"] = [{ name: "Old", relPath: "Old" }];
  render(<App />);
  await screen.findByText("40 items");
  const manager = openManager();

  const pictures = within(manager).getByRole("listitem", {
    name: "Pictures, Watching live",
  });
  const picturesTree = await within(pictures).findByRole("tree", {
    name: "Folders inside Pictures",
  });
  fireEvent.click(within(picturesTree).getByText("Lisbon"));

  expect(callsTo(core, "set_folder_included")).toEqual([]);
  expect(pictures).not.toHaveAttribute("aria-current");
  const lisbon = within(picturesTree).getByText("Lisbon").closest("[role=treeitem]");
  expect(lisbon).toHaveAttribute("aria-current", "true");

  const panel = selectedFolder(manager);
  expect(panel).toHaveTextContent("Lisbon");
  expect(panel).toHaveTextContent("C:\\Users\\me\\Pictures\\Lisbon");
  expect(panel).toHaveTextContent("Scan once, Watch always, and Remove are for Pictures.");
  expect(panel).toHaveTextContent("Pictures: Watching live");
  expect(within(panel).getByRole("radio", { name: "Watch always" })).toBeChecked();
  expect(
    within(panel).getByRole("button", { name: "Remove Pictures from library" }),
  ).toBeInTheDocument();

  fireEvent.click(within(picturesTree).getByRole("checkbox", { name: "Private" }));
  await waitFor(() =>
    expect(callsTo(core, "set_folder_included")).toEqual([
      [
        "set_folder_included",
        { libraryFolderId: 1, relPath: "Private", included: false },
      ],
    ]),
  );
  expect(selectedFolder(manager)).toHaveTextContent("C:\\Users\\me\\Pictures\\Lisbon");
  expect(within(picturesTree).getByRole("checkbox", { name: "Lisbon" })).toBeChecked();
  expect(within(picturesTree).getByRole("checkbox", { name: "Private" })).not.toBeChecked();

  const scans = within(manager).getByRole("listitem", { name: "Scans, Added once" });
  const scansTree = await within(scans).findByRole("tree", {
    name: "Folders inside Scans",
  });
  fireEvent.click(within(scansTree).getByText("Old"));
  const scansPanel = selectedFolder(manager);
  expect(scansPanel).toHaveTextContent("D:\\Scans\\Old");
  expect(scansPanel).toHaveTextContent("Scan once, Watch always, and Remove are for Scans.");
  expect(within(scansPanel).getByRole("radio", { name: "Scan once" })).toBeChecked();
  expect(callsTo(core, "set_folder_included")).toHaveLength(1);

  expect(within(scans).queryByRole("checkbox", { name: "Scans" })).toBeNull();
  fireEvent.click(within(scans).getByText("Scans"));
  expect(scans).toHaveAttribute("aria-current", "true");
  expect(selectedFolder(manager)).toHaveTextContent("D:\\Scans");
  expect(selectedFolder(manager)).not.toHaveTextContent("are for Scans.");
  expect(selectedFolder(manager)).toHaveTextContent("Added once");
});

test("a folder that still has something left out inside is mixed", async () => {
  const core = fakeCore(library);
  core.childFolders["1:"] = [{ name: "Lisbon", relPath: "Lisbon" }];
  core.excluded[1] = ["Lisbon/Private"];
  render(<App />);
  await screen.findByText("40 items");
  const manager = openManager();
  const tree = await within(manager).findByRole("tree", {
    name: "Folders inside Pictures",
  });
  await waitFor(() =>
    expect(within(tree).getByRole("checkbox", { name: "Lisbon" })).toBePartiallyChecked(),
  );
});

test("right-clicking a folder in the manager renames it, and Escape leaves the manager open", async () => {
  const core = fakeCore(library);
  core.childFolders["1:"] = [{ name: "Lisbon", relPath: "Lisbon" }];
  render(<App />);
  await screen.findByText("40 items");
  const manager = openManager();
  const pictures = within(manager).getByRole("listitem", {
    name: "Pictures, Watching live",
  });
  fireEvent.contextMenu(pictures, { clientX: 24, clientY: 40 });
  const menu = screen.getByRole("menu", { name: "For this folder" });
  expect(within(menu).getAllByRole("menuitem").map((item) => item.textContent)).toEqual([
    "Rename",
  ]);
  fireEvent.click(within(menu).getByRole("menuitem", { name: "Rename" }));
  await screen.findByRole("dialog", { name: "Rename folder?" });
  fireEvent.keyDown(window, { key: "Escape" });
  await waitFor(() =>
    expect(screen.queryByRole("dialog", { name: "Rename folder?" })).toBeNull(),
  );
  expect(screen.getByRole("dialog", { name: "Folder manager" })).toBeInTheDocument();
  expect(callsTo(core, "commit_rename_folder")).toHaveLength(0);

  const tree = await within(manager).findByRole("tree", {
    name: "Folders inside Pictures",
  });
  fireEvent.contextMenu(within(tree).getByText("Lisbon"), { clientX: 30, clientY: 80 });
  fireEvent.click(screen.getByRole("menuitem", { name: "Rename" }));
  const child = await screen.findByRole("dialog", { name: "Rename folder?" });
  fireEvent.change(within(child).getByRole("textbox", { name: "New folder name" }), {
    target: { value: "Porto" },
  });
  await waitFor(() => expect(within(child).getByRole("button", { name: "Rename" })).toBeEnabled());
  fireEvent.click(within(child).getByRole("button", { name: "Rename" }));
  await waitFor(() => expect(callsTo(core, "commit_rename_folder")).toHaveLength(1));
  expect(callsTo(core, "commit_rename_folder")[0][1]).toEqual({
    libraryFolderId: 1,
    relPath: "Lisbon",
    name: "Porto",
  });
  expect(screen.getByRole("dialog", { name: "Folder manager" })).toBeInTheDocument();
});

test("F2 in the manager renames the added folder", async () => {
  const core = fakeCore(library);
  render(<App />);
  await screen.findByText("40 items");
  const manager = openManager();
  const pictures = within(manager).getByRole("listitem", {
    name: "Pictures, Watching live",
  });
  fireEvent.keyDown(pictures, { key: "F2" });
  const dialog = await screen.findByRole("dialog", { name: "Rename folder?" });
  fireEvent.change(within(dialog).getByRole("textbox", { name: "New folder name" }), {
    target: { value: "Photos" },
  });
  await waitFor(() => expect(within(dialog).getByRole("button", { name: "Rename" })).toBeEnabled());
  fireEvent.click(within(dialog).getByRole("button", { name: "Rename" }));
  await waitFor(() => expect(callsTo(core, "commit_rename_folder")).toHaveLength(1));
  expect(callsTo(core, "commit_rename_folder")[0][1]).toEqual({
    libraryFolderId: 1,
    relPath: "",
    name: "Photos",
  });
  expect(dialog).not.toBeInTheDocument();
});

test("the manager stays closed when the index cannot be opened", async () => {
  mockIPC((command) => {
    if (command === "get_library") throw new Error("the index is damaged");
    if (command === "get_settings") return {};
    return { name: "Lightfolder", version: "9.8.7" };
  });
  render(<App />);
  const button = await screen.findByRole("button", { name: "Folder manager" });
  expect(button).toBeDisabled();
});
