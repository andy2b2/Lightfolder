# Lightfolder

Lightfolder is a lightweight desktop app for Windows and Mac that shows the photos and videos in the folders you pick as fast-scrolling thumbnails, and lets you organise them. It is a replacement for Picasa.

**Where it is today:** early. You can add a folder, and Lightfolder finds every photo and video inside it. It shows them as a grid of thumbnails that you can scroll, sort by name, resize, and select from, however many there are. Thumbnails are made for the common photo formats (JPEG, PNG, GIF, BMP, TIFF, WebP), the ones on screen first, and are kept so they are only made once. Videos, iPhone HEIC photos and camera RAW files are listed but still show a plain grey square; their thumbnails come in later steps. Installers for Windows and Mac are built automatically every time the code changes.

**Your files are safe.** This version only reads your files. It never changes, moves, or deletes anything in your folders, and it keeps its own notes outside them (see [Where Lightfolder keeps its notes](#where-lightfolder-keeps-its-notes)).

**Files kept online (OneDrive, iCloud) are never downloaded.** If a photo is listed in a folder but its contents are only in the cloud, Lightfolder shows a cloud on its tile and leaves it alone. Its thumbnail appears by itself once the file is on your computer, for instance after you open it or choose "Always keep on this device".

## Try it

You do not need to install any developer tools to try the app. GitHub builds the installers for you.

### 1. Download the installer

Open the [download page](https://github.com/andy2b2/Lightfolder/releases/tag/latest-build) and, under **Assets**, click the file for your computer. Or use these direct links:

| Your computer | File to download |
|---|---|
| Windows 10 or 11 | [`Lightfolder-Windows-setup.exe`](https://github.com/andy2b2/Lightfolder/releases/download/latest-build/Lightfolder-Windows-setup.exe) |
| Mac (macOS 12 or later, Apple Silicon or Intel) | [`Lightfolder-Mac.dmg`](https://github.com/andy2b2/Lightfolder/releases/download/latest-build/Lightfolder-Mac.dmg) |

You do not need a GitHub account, and the links never change. The page always holds the newest build: every time the code on `main` changes and passes its checks, the two files are replaced. GitHub marks the page "Pre-release" because Lightfolder is a work in progress, not a finished version. The text on the page says which change the files were built from, and when.

<details>
<summary>Installers from one particular build</summary>

Every build also keeps its own copy of the installers, which is useful for trying a change before it reaches `main`.

1. Sign in to GitHub. Downloads from build pages only work when you are signed in; without that, GitHub answers "Not Found".
2. Open the [Build page](https://github.com/andy2b2/Lightfolder/actions/workflows/build.yml) (the **Actions** tab, then **Build** on the left) and click a run with a green tick.
3. Scroll to the bottom of the page, to the section named **Artifacts**. "Artifact" is GitHub's word for a file a build produced. The installers there are named with the version number: `Lightfolder_0.1.0_x64-setup.exe` and `Lightfolder_0.1.0_universal.dmg`. The `.png` files next to them are screenshots the build took of the app running, as proof that it opened and that the grid draws.

GitHub deletes these files 90 days after the build.

</details>

### 2. Install and open it

The installers are "unsigned". Signing is a paid yearly certificate from Microsoft and Apple that tells the system who made an app. Without it, both systems show a warning the first time. The warning is expected, and the steps below get past it.

**Windows**

1. Double-click `Lightfolder-Windows-setup.exe`.
2. A blue box says "Windows protected your PC". Click **More info**, then **Run anyway**.
3. Follow the installer. It installs for your user account only and does not ask for an administrator password.
4. Open **Lightfolder** from the Start menu.

To remove it: Settings, then Apps, then Installed apps, then Lightfolder, then Uninstall.

**Mac**

1. Double-click `Lightfolder-Mac.dmg`. A window opens showing Lightfolder and your Applications folder.
2. Drag **Lightfolder** onto **Applications**.
3. Open Lightfolder from Applications. macOS blocks it the first time and says it could not verify the app. Click **Done**.
4. Open **System Settings**, then **Privacy & Security**. Scroll down to the message about Lightfolder and click **Open Anyway**, then confirm.

You only do steps 3 and 4 once. To remove the app, drag it from Applications to the Trash.

### What you should see

A window titled "Lightfolder" with an **Add folder** button at the top left and "No folders yet" in the middle.

1. Click **Add folder** and pick a folder that holds photos or videos. Its subfolders are included.
2. The list on the left fills with every folder that holds photos or videos, each with a count. The bottom-left corner shows the total. A folder of 50,000 files takes well under a second on a normal disk.
3. The main area fills with a grid of tiles, one for each photo and video, with the file's name under each. Each photo's thumbnail appears within a moment, the ones on screen first. **All photos** at the top of the list shows everything; click a folder to see only what is in it.
4. While thumbnails for the rest of the library are being made, the bottom of the window says how far it has got, for example "Making thumbnails 8,120 of 51,204". You can scroll anywhere meanwhile; whatever is on screen jumps the queue. The next time you open Lightfolder the thumbnails are there at once.
5. To take a folder out of the list, click the **×** next to its name and confirm. This only makes Lightfolder forget the folder. Nothing on your disk is deleted or changed, and you can add the folder again at any time.

What a tile can show:

| The tile shows | It means |
|---|---|
| A picture | The photo's thumbnail. The whole photo is shown, fitted inside the square, and turned the right way up if the camera was held on its side. |
| A grey square | The thumbnail is on its way, or the file is of a kind that has no thumbnails yet (HEIC and camera RAW). |
| A grey square with a small triangle | A video. Video thumbnails come in a later step. |
| A cloud | The file's contents are online only (OneDrive, iCloud). Lightfolder does not download it. |
| A crossed-out frame | The file could not be read as a picture: it is damaged, or it is not really a picture. |

Things to try in the grid:

| To do this | Do this |
|---|---|
| Scroll | Use the mouse wheel, the touchpad, or the scroll bar. |
| Change the order | Pick **Name, A to Z** or **Name, Z to A** in the **Sort** box. Numbers in names are ordered the way a file manager orders them: `IMG_9` comes before `IMG_10`. |
| Make the tiles bigger or smaller | Drag the **Size** slider at the top right. |
| Select one tile | Click it. |
| Select several | Hold Ctrl (Command on a Mac) and click each one. Click one again to take it out. |
| Select a run of tiles | Click the first, then hold Shift and click the last. |
| Select everything in view | Press Ctrl+A (Command+A on a Mac). |
| Select nothing | Press Escape, or click the empty space between tiles. |
| Move with the keyboard | Use the arrow keys, Page Up, Page Down, Home, and End. Hold Shift to select as you go. |

The bottom-left corner shows how many items the view holds and how many are selected. Selecting does nothing else yet; it is there for the steps that come later (move, copy, delete).

Other things this version does:

- It remembers the list between runs, and it remembers the window's size and position.
- Only one copy runs at a time. Opening Lightfolder while it is already open brings the open window to the front.
- If you close it in the middle of a scan, it finishes the scan the next time it opens.

What counts as a photo or video is decided by the end of the file's name (`.jpg`, `.heic`, `.png`, `.mp4`, `.mov`, camera raw files, and so on). Hidden folders and files, and shortcuts that point at other folders, are skipped.

A thumbnail is at most 320 pixels on its longer side. If a photo is changed or replaced, its thumbnail is made again. A very large picture that is not a JPEG (roughly 80 megapixels and up, such as a huge scan saved as TIFF) gets no thumbnail in this version, because opening it would take too much memory.

On a Mac running macOS 12 or 13, iCloud photos that are online only do not appear in the list at all, because those versions of macOS keep them as hidden stand-in files. They appear once downloaded. On macOS 14 and later they should be listed with a cloud; that has not yet been tried on a real iCloud folder.

### Where Lightfolder keeps its notes

Lightfolder writes two files of its own, and never writes anything inside your photo folders:

- **The index** (`index.db`) is its list of your folders and files.
- **The thumbnail cache** (`thumbs.db`) holds the thumbnails. It grows by roughly 10 MB for every 1,000 camera photos, so about 2 GB for a library of 200,000.

| System | The index | The thumbnail cache |
|---|---|---|
| Windows | `%LOCALAPPDATA%\com.lightfolder.desktop\index.db` | `%LOCALAPPDATA%\com.lightfolder.desktop\thumbs.db` |
| Mac | `~/Library/Application Support/com.lightfolder.desktop/index.db` | `~/Library/Caches/com.lightfolder.desktop/thumbs.db` |

Deleting `thumbs.db` while the app is closed only means the thumbnails are made again. Deleting the index as well makes Lightfolder forget everything and start fresh. Your photos are not affected either way.

## How the app is put together

Lightfolder is built with [Tauri](https://tauri.app), a toolkit for making normal installed apps. A Tauri app has two halves:

- **The UI** is the window you see. It is written in TypeScript with React, the same tools used to build websites. It lives in `src/`.
- **The core** does the real work (today: scanning folders, keeping the index, and making thumbnails; later: moving files). It is written in Rust, a fast language that produces a normal program. It lives in `src-tauri/`.

The UI never touches your disk. It can only ask the core to do the things on one short list, which is kept in `src/core.ts` (the UI's side) and `src-tauri/src/commands.rs` (the core's side). Today the list has seven entries: "what is your name and version?", "what is in the library?", "let the user pick a folder and add it", "forget this folder", "which items are in this view, in this order?", "what are the names of these items?", and "these tiles are on screen; what should each show?". The core also tells the UI whenever the library changes, when a thumbnail for a tile on screen is ready, and how far the thumbnail work has got.

The index is a [SQLite](https://www.sqlite.org) database, a widely used format that stores tables in a single file.

The grid stays fast with any number of items because it never builds more than the tiles you can see, plus a few rows above and below. For a view of 50,000 items the core hands over 50,000 plain numbers in order, and the UI asks for names only for the few dozen tiles on screen.

Thumbnails work the same way. The UI tells the core which tiles are on screen and which are just off it. The core makes those first, then the rest of the open folder, then every other folder, newest first, using all of the computer's processors but one. Each finished thumbnail is saved in the cache, and the window loads it from an internal address (`thumb://`) that only the core answers. A camera JPEG is never opened at full size: the format lets it be read at an eighth of its size, which is many times quicker.

Every time the core opens a photo it goes through one small piece of code (`disk.rs`) that first checks whether the file's contents are on this computer, and refuses if they are not. That is what keeps online-only files from being downloaded.

| Path | What it is |
|---|---|
| `src/` | The UI. `App.tsx` is the window's contents, `FolderList.tsx` is the list on the left, and `Grid.tsx` is the grid. `gridLayout.ts` works out where each tile goes, `selection.ts` keeps track of what is selected, and `useThumbnails.ts` asks the core for the thumbnails of the tiles on screen. Files ending in `.test.ts` or `.test.tsx` are the tests. |
| `src-tauri/src/` | The part of the core that talks to the window. `commands.rs` holds what the UI may ask for, with its tests. |
| `src-tauri/core/` | The part of the core that does the work, kept separate so it can be tested and timed without opening a window. `listing.rs` reads one folder, `scanner.rs` walks a whole folder tree, `index.rs` is the index file, `library.rs` ties them together, and `views.rs` answers "which items, in what order?". `disk.rs` is the only place a photo is opened, and where online-only files are turned away. |
| `src-tauri/core/src/thumbs/` | Thumbnails. `picture.rs` turns one photo into a thumbnail, `quick_jpeg.rs` is the fast way of reading camera JPEGs, `cache.rs` is the cache file, and `mod.rs` is the queue that decides what to make next. |
| `src-tauri/core/assets/` | Small pictures used by the tests and the test-library maker. |
| `src-tauri/core/src/bin/` | Four small helper programs: one makes a large test library, one times a scan, one times the core's answers for the grid, and one times thumbnails. See [Measuring speed](#measuring-speed). |
| `src-tauri/tauri.conf.json` | App settings: name, window size, and how the installers are built. |
| `src-tauri/icons/` | A placeholder app icon. `source.svg` is the drawing the other files were made from. |
| `.github/workflows/build.yml` | The instructions GitHub follows to check the code and build the installers. |
| `.github/workflows/publish.yml` | The instructions GitHub follows to put the newest installers on the download page. |
| `scripts/ci/` | Small scripts the automatic build uses to install the app and check that it opens. |
| `scripts/measure-grid.mjs` | Opens the real app, scrolls and sorts the grid, and reports how smooth and quick it was. See [Measuring speed](#measuring-speed). |
| `package.json`, `package-lock.json` | The UI's list of libraries, and the exact versions in use. |
| `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock` | The same two lists for the core. |
| `rust-toolchain.toml` | The exact Rust version to build with. |

## The automatic builds

GitHub Actions is GitHub's build service: computers that run a list of instructions whenever the code changes. Lightfolder's instructions run for every pull request (a proposed change) and every change to `main`. They do three jobs:

| Job | Runs on | What it does |
|---|---|---|
| Checks (code style and tests) | Linux | Checks the code's style and runs the tests for the UI and the core. |
| Windows installer | Windows | Runs the core's tests, measures the core's speed (scanning, the grid's answers, and thumbnails, at 50,000 and 200,000 files), builds the `.exe` installer, installs it, and opens the app. Fails unless a Lightfolder window appears and a second copy refuses to open. Then it marks some photos of a 50,000-item library as online only, opens the installed app on it, takes a screenshot of the grid, pages down 2,000 times, and reports how much memory the app is using along the way. |
| Mac installer | Mac | The same, building the `.dmg` for both Apple Silicon and Intel Macs. (A Mac offers no way to mark a file as online only for a test, so that part is Windows only.) |

A green tick next to a run means all three passed. The speeds and memory each system measured are printed on the run's Summary page, above the downloads. Lightfolder itself is not offered for Linux; the first job uses Linux only because it is the quickest machine for checks.

When a build of `main` passes, a second, short set of instructions (`.github/workflows/publish.yml`, named "Publish the latest build") copies its two installers to the [download page](https://github.com/andy2b2/Lightfolder/releases/tag/latest-build), replacing the previous ones, and then checks that both download without signing in. Builds of pull requests are never published there.

## Working on the code

You only need this section to change the app or build it on your own computer.

### One-time setup

1. Install [Node.js](https://nodejs.org) version 22 or newer. It runs the tools that build the UI.
2. Install [Rust](https://rustup.rs). The right Rust version is picked up automatically from `rust-toolchain.toml`.
3. Install the system tools Tauri needs:
   - **Windows:** Microsoft C++ Build Tools, with "Desktop development with C++" ticked.
   - **Mac:** run `xcode-select --install` in Terminal.

   Tauri's [prerequisites page](https://tauri.app/start/prerequisites/) has the details.
4. In the project folder, run `npm install` to download the UI's libraries.

### Everyday commands

Run these in the project folder.

| Command | What it does |
|---|---|
| `npm run tauri dev` | Opens the app straight from the code. Changes to the UI show up as you save. The first run takes a few minutes while Rust builds. |
| `npm run check` | Runs every check the automatic build runs: code style and tests for the UI and the core. |
| `npm run tauri build` | Builds the installer for the system you are on. On Windows it lands in `src-tauri/target/release/bundle/nsis/`. |
| `npm run generate-library -- <new folder>` | Makes a test library of 50,000 small photos and videos. See below. |
| `npm run scan-benchmark -- <folder>` | Times a first scan of a folder. See below. |
| `npm run view-benchmark -- <folder>` | Times the core's answers for the grid. See below. |
| `npm run thumbnail-benchmark -- camera` | Times making thumbnails of camera-size photos. See below. |
| `npm run measure-grid -- <program>` | Measures scrolling and sorting in the real app. See below. |

On a Mac, build the same two-in-one installer the automatic build makes with:

```
rustup target add aarch64-apple-darwin x86_64-apple-darwin
npm run tauri build -- --target universal-apple-darwin
```

It lands in `src-tauri/target/universal-apple-darwin/release/bundle/dmg/`.

The version number is set in two places that should stay the same: `version` in `src-tauri/Cargo.toml` (what the app and installers show) and `version` in `package.json`.

### Measuring speed

**Scanning.** The plan sets a target: the first scan of a 50,000-file library finishes in under 10 seconds. Two commands check it on any computer.

```
npm run generate-library -- C:\Temp\test-library
npm run scan-benchmark -- C:\Temp\test-library --expect 50000
```

The first command creates a new folder holding 50,000 small photos and videos (about 350 MB on disk) spread over 250 folders, plus a few files that must not be counted. The JPEG, PNG, TIFF and WebP files are real pictures, about a hundred different simple landscapes the size of a thumbnail, so the grid has something to show; one JPEG in 400 is damaged on purpose. It refuses to write into a folder that already has anything in it. Add `--files 200000` for a library of the size every speed target must hold at (about 1.4 GB).

The second command scans that folder three times, each time into a fresh throwaway index, and prints how long each scan took. It ends with `PASS` or `FAIL` against the 10-second target and checks that exactly the expected number of files was found. It never touches the index the real app uses.

**The core's answers for the grid.** The plan's target is that a view of 50,000 items appears in under 0.2 seconds.

```
npm run view-benchmark -- C:\Temp\test-library --expect 50000
```

This scans the folder into a throwaway index, then asks the core the questions the grid asks (everything by name, the same reversed, one folder, and the names for one screen of tiles) five times each. It prints the slowest answer to each and ends with `PASS` or `FAIL`.

**Thumbnails.** The plan's targets: at least 100 photo thumbnails a second in the background, a screenful that has not been made yet within 1 second, and a screenful made earlier within 0.1 second.

```
npm run thumbnail-benchmark -- camera
npm run thumbnail-benchmark -- camera --megapixels 24 --photos 300
npm run thumbnail-benchmark -- library C:\Temp\test-library
```

The pictures in the test library are far smaller than real photos, so `camera` makes its own: 600 photos of 12 megapixels with the fine detail and grain of a real camera picture, in a scratch folder that it deletes afterwards. It times a screenful of 60, then the same screenful again, then the rest in the background, and prints the size of the cache and the most memory used. `library` makes every thumbnail for an existing folder, such as the test library, while asking for screenfuls all through it as scrolling does. That measures the queue and the cache at full size: 50,000 or 200,000 files.

How fast thumbnails are made depends mostly on how many processors the computer has. On the 4-processor machine this was developed on, 12-megapixel photos were made at about 140 a second and 24-megapixel ones at about 80.

**The grid in the real app.** The plan's target is smooth scrolling, 60 frames per second, through 50,000 tiles.

```
cargo install tauri-driver --locked
npm run tauri build -- --no-bundle
npm run measure-grid -- src-tauri/target/release/lightfolder --expect 50000
```

Add the test library to Lightfolder first, in the app, so there is something to show. The command then opens the app by itself, jumps around the view timing how soon thumbnails appear, waits for the whole library's thumbnails, scrolls the grid at three speeds while timing every frame, changes the sort order, opens a folder, and selects everything, and prints how long each took. Close Lightfolder before running it, because only one copy can be open.

So far this only works on Linux, where it also needs the `webkit2gtk-driver` package. Apple offers no such tool for apps on a Mac. On Windows the tool exists (Microsoft's Edge WebDriver), but it could not reach the app's window when tried on GitHub's build machines, so the automatic build does not measure the grid on Windows; it only takes a screenshot of it.

It scrolls by moving the view from inside the window, 60 times a second. That measures whether the grid can keep up, but it is not the same as a person turning a mouse wheel, so try that by hand too.

Delete the test folder when you are done.
