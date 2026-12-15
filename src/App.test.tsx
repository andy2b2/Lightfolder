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
import buildScript from "../scripts/ffmpeg/build.sh?raw";
import { DAV1D_VERSION, FFMPEG_VERSION } from "./AboutDialog";
import App from "./App";
import type { Library } from "./core";
import { callsTo, fakeCore } from "./testing/fakeCore";

/** A date in the given year, for the folder list to group by. */
const during = (year: number) => Date.UTC(year, 2, 12, 14);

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
        {
          id: 10,
          relPath: "",
          itemCount: 4,
          dateMs: during(2020),
        },
        {
          id: 11,
          relPath: "2018/Skiing",
          itemCount: 205,
          dateMs: during(2018),
        },
        {
          id: 12,
          relPath: "2019/Lisbon",
          itemCount: 50995,
          dateMs: during(2019),
        },
      ],
    },
  ],
};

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
  // Newest first: see FolderList.test.tsx for the two ways of listing.
  expect(rows).toEqual(["Pictures4", "Lisbon50,995", "Skiing205"]);
  expect(
    within(folders).getByTitle("C:\\Users\\me\\Pictures\\2019\\Lisbon"),
  ).toHaveTextContent("Lisbon");
  expect(
    within(folders).getByRole("button", { name: /^All photos/ }),
  ).toHaveTextContent("All photos51,204");
  expect(screen.getByRole("button", { name: "Folder manager" }).querySelector("svg")).not.toBeNull();
  expect(screen.getByRole("button", { name: "Add folder" }).querySelector("svg")).not.toBeNull();
  expect(await screen.findByText("51,204 items")).toBeInTheDocument();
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
        folders: [
          {
            id: 12,
            relPath: "2019/Lisbon",
            itemCount: 2000,
            dateMs: during(2019),
          },
        ],
      },
    ],
  };
  await emit("library-changed");
  expect(
    (await screen.findAllByText("Scanning… 2,000 files found")).length,
  ).toBeGreaterThan(0);
  expect(await screen.findByText("2,000 items")).toBeInTheDocument();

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
  fireEvent.click(screen.getByRole("button", { name: "Folder manager" }));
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

  expect(screen.queryByRole("dialog", { name: /Remove/ })).not.toBeInTheDocument();
  expect(screen.getByRole("dialog", { name: "Folder manager" })).toBeInTheDocument();
  expect(callsTo(core, "remove_library_folder")).toHaveLength(0);
});

test("a library folder can be set to scan once, and checked again now", async () => {
  const core = fakeCore(scannedLibrary);
  render(<App />);
  await screen.findByText("51,204 items");
  fireEvent.click(screen.getByRole("button", { name: "Folder manager" }));

  const manager = screen.getByRole("dialog", { name: "Folder manager" });
  fireEvent.click(within(manager).getByRole("radio", { name: "Scan once" }));
  fireEvent.click(within(manager).getByRole("button", { name: "Rescan now" }));

  await waitFor(() => {
    expect(callsTo(core, "set_library_folder_watch")).toEqual([
      ["set_library_folder_watch", { libraryFolderId: 1, watch: false }],
    ]);
    expect(callsTo(core, "rescan_library_folder")).toEqual([
      ["rescan_library_folder", { libraryFolderId: 1 }],
    ]);
  });
});

test("confirming removes that folder from the library", async () => {
  const core = fakeCore(scannedLibrary);
  render(<App />);
  await screen.findByText("51,204 items");
  fireEvent.click(screen.getByRole("button", { name: "Folder manager" }));
  fireEvent.click(
    screen.getByRole("button", { name: "Remove Pictures from library" }),
  );
  fireEvent.click(screen.getByRole("button", { name: "Remove from library" }));

  await waitFor(() =>
    expect(callsTo(core, "remove_library_folder")).toEqual([
      ["remove_library_folder", { libraryFolderId: 1 }],
    ]),
  );
  expect(screen.queryByRole("dialog", { name: /Remove/ })).not.toBeInTheDocument();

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

  expect(
    await screen.findByRole("heading", { name: "No photos or videos here" }),
  ).toBeInTheDocument();
  expect(
    screen.getByRole("navigation", { name: "Folders" }).querySelector("[role='alert']"),
  ).toBeNull();

  fireEvent.click(screen.getByRole("button", { name: "Folder manager" }));
  const manager = screen.getByRole("dialog", { name: "Folder manager" });
  expect(within(manager).getByRole("alert")).toHaveTextContent(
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
  expect(screen.getByRole("button", { name: "Folder manager" })).toBeDisabled();
});

// FFmpeg's licence asks that the app says it is included, under which
// licence, and where its source is (v1 plan, sections 8 and 18).
test("the About box gives FFmpeg's licence notice and where its source is", async () => {
  const core = fakeCore(scannedLibrary);
  render(<App />);
  await screen.findByText("Version 9.8.7");
  expect(screen.queryByRole("dialog")).toBeNull();

  fireEvent.click(screen.getByRole("button", { name: "About" }));

  const about = screen.getByRole("dialog", { name: "About Lightfolder" });
  expect(about).toHaveTextContent("Version 9.8.7");
  expect(about).toHaveTextContent(`FFmpeg ${FFMPEG_VERSION}`);
  expect(about).toHaveTextContent(
    "GNU Lesser General Public License (LGPL), version 2.1 or later",
  );
  expect(about).toHaveTextContent("scripts/ffmpeg/build.sh");
  // The licence itself is in the app, not only linked to.
  expect(about).toHaveTextContent("GNU LESSER GENERAL PUBLIC LICENSE");
  expect(about).toHaveTextContent("END OF TERMS AND CONDITIONS");

  // dav1d, which is built into the helper, asks for its notice too.
  expect(about).toHaveTextContent(`dav1d ${DAV1D_VERSION}`);
  expect(about).toHaveTextContent("VideoLAN and dav1d authors");
  expect(about).toHaveTextContent(
    "Redistributions in binary form must reproduce the above copyright notice",
  );

  // The other building blocks, added for release polish. The wording of
  // each licence is in the app, not only named.
  expect(about.querySelector("img.about-mark")).not.toBeNull();
  expect(about).toHaveTextContent("The window is Tauri");
  expect(about).toHaveTextContent("The layout of the window is React");
  expect(about).toHaveTextContent("Tauri Apps Contributors");
  expect(about).toHaveTextContent("Meta Platforms, Inc. and affiliates.");
  expect(about).toHaveTextContent("Min Deng");
  expect(about).toHaveTextContent("MIT License");
  expect(about).toHaveTextContent("Apache License");
  expect(about).toHaveTextContent("Version 2.0, January 2004");
  expect(about).toHaveTextContent("CC0 1.0 Universal");
  expect(about).toHaveTextContent("May you do good and not evil");
  expect(about).toHaveTextContent("Jean-loup Gailly");

  // The source link opens in the web browser, through the core.
  fireEvent.click(
    within(about).getByRole("button", {
      name: `https://ffmpeg.org/releases/ffmpeg-${FFMPEG_VERSION}.tar.xz`,
    }),
  );
  await waitFor(() =>
    expect(callsTo(core, "open_web_page").map(([, args]) => args)).toEqual([
      { page: "ffmpegSource" },
    ]),
  );

  fireEvent.click(within(about).getByRole("button", { name: "Close" }));
  expect(screen.queryByRole("dialog")).toBeNull();
});

// The About box must name the FFmpeg and the dav1d that are really shipped.
test("the About box names the versions of FFmpeg and dav1d that the build script builds", () => {
  const version = /^VERSION=(.+)$/m.exec(buildScript)?.[1];
  expect(version).toBe(FFMPEG_VERSION);
  const dav1d = /^DAV1D_VERSION=(.+)$/m.exec(buildScript)?.[1];
  expect(dav1d).toBe(DAV1D_VERSION);
});

test("find duplicates lists a set and will not remove every copy", async () => {
  const core = fakeCore(scannedLibrary);
  render(<App />);
  await screen.findByTitle("C:\\Users\\me\\Pictures\\2019\\Lisbon");

  fireEvent.click(screen.getByRole("button", { name: "Find duplicates" }));
  expect(await screen.findByRole("heading", { name: "Duplicates" })).toBeInTheDocument();
  expect(screen.getByText("Found 1 set of identical files.")).toBeInTheDocument();
  const set = screen.getByRole("list", { name: "Set 2" });
  expect(within(set).getByText("Keep")).toBeInTheDocument();
  expect(within(set).getByText("Starred")).toBeInTheDocument();

  const remove = screen.getByRole("button", { name: "Move ticked to Recycle Bin or Trash" });
  expect(remove).toBeDisabled();

  fireEvent.click(screen.getByRole("checkbox", { name: "Remove a.jpg" }));
  fireEvent.click(screen.getByRole("checkbox", { name: "Remove b.jpg" }));
  expect(remove).toBeDisabled();
  expect(screen.getByText("One copy in each set has to stay.")).toBeInTheDocument();

  fireEvent.click(screen.getByRole("checkbox", { name: "Remove b.jpg" }));
  expect(remove).toBeEnabled();
  fireEvent.click(remove);
  expect(await screen.findByText("Moved 1 file to the Recycle Bin or Trash.")).toBeInTheDocument();
  expect(callsTo(core, "remove_duplicate_copies")).toEqual([
    ["remove_duplicate_copies", { sets: [[1, 2]], ticked: [1] }],
  ]);
});

test("new photos show one toast, and a second folder becomes Recents", async () => {
  const core = fakeCore(scannedLibrary);
  render(<App />);
  await screen.findByText("51,204 items");

  await emit("new-photos", {
    id: 4,
    name: "a.jpg",
    label: "Lisbon",
    folderKey: "1/2019/Lisbon",
    folderId: 12,
    count: 1,
  });
  const one = await screen.findByRole("status", { name: "New in Lisbon: a.jpg" });
  expect(within(one).getByText("a.jpg")).toBeInTheDocument();
  expect(within(one).getByText("Lisbon")).toBeInTheDocument();

  await emit("new-photos", {
    id: 5,
    name: "2026-08-14_11-44-45_IMG_1242.JPG",
    label: "Skiing",
    folderKey: "1/2018/Skiing",
    folderId: 11,
    count: 2,
  });
  const batch = await screen.findByRole("status", {
    name: "3 new in Recents. Latest: 2026-08-14_11-44-45_IMG_1242.JPG",
  });
  expect(within(batch).getByText("Recents")).toBeInTheDocument();
  expect(within(batch).getByText("3 new")).toBeInTheDocument();
  expect(within(batch).getByText("2026-08-14_11-44-45_IMG_1242.JPG")).toBeInTheDocument();
  expect(screen.queryByText("a.jpg")).not.toBeInTheDocument();
  expect(
    callsTo(core, "toast_thumbnail").some(([, args]) => (args as { id: number }).id === 5),
  ).toBe(true);

  fireEvent.click(screen.getByRole("button", { name: "Dismiss" }));
  expect(screen.queryByRole("status", { name: /Recents/ })).not.toBeInTheDocument();
});
