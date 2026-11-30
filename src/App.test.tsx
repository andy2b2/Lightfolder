import { emit } from "@tauri-apps/api/event";
import { mockIPC } from "@tauri-apps/api/mocks";
import {
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { expect, test } from "vitest";
import App from "./App";
import type { AddFolderResult, Library } from "./core";

const emptyLibrary: Library = { libraryFolders: [], totalItems: 0 };

const scannedLibrary: Library = {
  totalItems: 51204,
  libraryFolders: [
    {
      id: 1,
      path: "C:\\Users\\me\\Pictures",
      name: "Pictures",
      itemCount: 51204,
      scan: { state: "done" },
      folders: [
        { id: 10, relPath: "", itemCount: 4 },
        { id: 11, relPath: "2018/Skiing", itemCount: 205 },
        { id: 12, relPath: "2019/Lisbon", itemCount: 50995 },
      ],
    },
  ],
};

interface FakeCore {
  library: Library;
  addFolderResult: AddFolderResult;
  /** Every call the UI made, as [command, arguments]. */
  calls: [string, unknown][];
}

/** Stands in for the Rust core. Tests change `library` to act out what the core would do. */
function fakeCore(library: Library): FakeCore {
  const core: FakeCore = {
    library,
    addFolderResult: { outcome: "cancelled" },
    calls: [],
  };
  mockIPC(
    (command, args) => {
      core.calls.push([command, args]);
      switch (command) {
        case "app_info":
          return { name: "Lightfolder", version: "9.8.7" };
        case "get_library":
          return core.library;
        case "add_folder":
          return core.addFolderResult;
        case "remove_library_folder":
          return null;
        default:
          throw new Error(`the UI called an unknown command: ${command}`);
      }
    },
    { shouldMockEvents: true },
  );
  return core;
}

function callsTo(core: FakeCore, command: string) {
  return core.calls.filter(([name]) => name === command);
}

test("an empty library says how to begin, and shows the version from the core", async () => {
  fakeCore(emptyLibrary);

  render(<App />);

  expect(
    await screen.findByRole("heading", { name: "No folders yet" }),
  ).toBeInTheDocument();
  expect(await screen.findByText("Version 9.8.7")).toBeInTheDocument();
  expect(screen.getByText("0 items")).toBeInTheDocument();
});

test("lists each folder that has photos or videos, with its count", async () => {
  fakeCore(scannedLibrary);

  render(<App />);

  const folders = await screen.findByRole("navigation", { name: "Folders" });
  const rows = within(folders)
    .getAllByRole("listitem")
    .map((row) => row.textContent);
  expect(rows).toEqual(["Pictures4", "2018 / Skiing205", "2019 / Lisbon50,995"]);
  expect(
    within(folders).getByTitle("C:\\Users\\me\\Pictures"),
  ).toHaveTextContent("Pictures");
  expect(screen.getByText("51,204 items")).toBeInTheDocument();
  expect(
    screen.getByRole("heading", { name: "51,204 photos and videos" }),
  ).toBeInTheDocument();
});

test("“Add folder” asks the core to add one, and the list follows the scan", async () => {
  const core = fakeCore(emptyLibrary);
  core.addFolderResult = { outcome: "added", libraryFolderId: 1 };
  render(<App />);
  await screen.findByRole("heading", { name: "No folders yet" });

  fireEvent.click(screen.getByRole("button", { name: "Add folder" }));
  await waitFor(() => expect(callsTo(core, "add_folder")).toHaveLength(1));

  // The core reports progress by saying "the library changed".
  core.library = {
    totalItems: 2000,
    libraryFolders: [
      {
        ...scannedLibrary.libraryFolders[0],
        itemCount: 2000,
        scan: { state: "scanning", filesFound: 2000 },
        folders: [{ id: 12, relPath: "2019/Lisbon", itemCount: 2000 }],
      },
    ],
  };
  await emit("library-changed");
  expect(
    (await screen.findAllByText("Scanning… 2,000 files found")).length,
  ).toBeGreaterThan(0);
  expect(screen.getByText("2,000 items")).toBeInTheDocument();

  core.library = scannedLibrary;
  await emit("library-changed");
  expect(await screen.findByText("51,204 items")).toBeInTheDocument();
  expect(screen.queryByText(/Scanning/)).not.toBeInTheDocument();
});

test("says so when the chosen folder is already in the library", async () => {
  const core = fakeCore(scannedLibrary);
  core.addFolderResult = { outcome: "alreadyInLibrary", libraryFolderId: 1 };
  render(<App />);
  await screen.findByText("51,204 items");

  fireEvent.click(screen.getByRole("button", { name: "Add folder" }));

  expect(
    await screen.findByText("That folder is already in your library."),
  ).toBeInTheDocument();
});

test("removing a folder asks first, says the files stay, and can be cancelled", async () => {
  const core = fakeCore(scannedLibrary);
  render(<App />);
  await screen.findByText("51,204 items");

  fireEvent.click(
    screen.getByRole("button", { name: "Remove Pictures from library" }),
  );
  const dialog = screen.getByRole("dialog", {
    name: "Remove “Pictures” from Lightfolder?",
  });
  expect(dialog).toHaveTextContent("Nothing on your disk is deleted or changed.");
  expect(dialog).toHaveTextContent("51,204 photos and videos");
  expect(dialog).toHaveTextContent("C:\\Users\\me\\Pictures");

  fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));

  expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  expect(callsTo(core, "remove_library_folder")).toHaveLength(0);
});

test("confirming removes that folder from the library", async () => {
  const core = fakeCore(scannedLibrary);
  render(<App />);
  await screen.findByText("51,204 items");

  fireEvent.click(
    screen.getByRole("button", { name: "Remove Pictures from library" }),
  );
  fireEvent.click(screen.getByRole("button", { name: "Remove from library" }));

  await waitFor(() =>
    expect(callsTo(core, "remove_library_folder")).toEqual([
      ["remove_library_folder", { libraryFolderId: 1 }],
    ]),
  );
  expect(screen.queryByRole("dialog")).not.toBeInTheDocument();

  core.library = emptyLibrary;
  await emit("library-changed");
  expect(
    await screen.findByRole("heading", { name: "No folders yet" }),
  ).toBeInTheDocument();
});

test("a folder that could not be read says why", async () => {
  fakeCore({
    totalItems: 0,
    libraryFolders: [
      {
        id: 3,
        path: "E:\\Photos",
        name: "Photos",
        itemCount: 0,
        scan: { state: "failed", message: "The device is not ready." },
        folders: [],
      },
    ],
  });

  render(<App />);

  expect(await screen.findByRole("alert")).toHaveTextContent(
    "This folder could not be read. The device is not ready.",
  );
});

test("explains when the index cannot be opened", async () => {
  mockIPC((command) => {
    if (command === "get_library") throw new Error("the index is damaged");
    return { name: "Lightfolder", version: "9.8.7" };
  });

  render(<App />);

  const alert = await screen.findByRole("alert");
  expect(alert).toHaveTextContent("Lightfolder could not open its index");
  expect(alert).toHaveTextContent("the index is damaged");
  expect(screen.getByRole("button", { name: "Add folder" })).toBeDisabled();
});
