# Lightfolder

Lightfolder is a lightweight desktop app for Windows and Mac that shows the photos and videos in the folders you pick as fast-scrolling thumbnails, and lets you organise them. It is a replacement for Picasa.

**Where it is today:** early. You can add a folder, and Lightfolder finds every photo and video inside it and lists the folders with how many each one holds. You can also take a folder out of the list again. It does not show pictures yet; thumbnails come in a later step. Installers for Windows and Mac are built automatically every time the code changes.

**Your files are safe.** This version only reads the names, sizes, and dates of your files. It never changes, moves, or deletes anything in your folders, and it keeps its own notes outside them (see [Where Lightfolder keeps its notes](#where-lightfolder-keeps-its-notes)).

## Try it

You do not need to install any developer tools to try the app. GitHub builds the installers for you.

### 1. Download the installer

1. Sign in to GitHub. Downloads from build pages only work when you are signed in.
2. Open the [Build page](https://github.com/andy2b2/Lightfolder/actions/workflows/build.yml) (the **Actions** tab, then **Build** on the left).
3. Click the newest run in the list that has a green tick.
4. Scroll to the bottom of the page, to the section named **Artifacts**. "Artifact" is GitHub's word for a file a build produced.
5. Click the file for your computer:

   | Your computer | File to download |
   |---|---|
   | Windows 10 or 11 | `Lightfolder_0.1.0_x64-setup.exe` |
   | Mac (macOS 12 or later, Apple Silicon or Intel) | `Lightfolder_0.1.0_universal.dmg` |

   The two `.png` files next to them are screenshots the build took of the app running, as proof that it opened.

GitHub deletes these files 90 days after the build. If they are gone, open the run and choose **Re-run all jobs** to make fresh ones.

### 2. Install and open it

The installers are "unsigned". Signing is a paid yearly certificate from Microsoft and Apple that tells the system who made an app. Without it, both systems show a warning the first time. The warning is expected, and the steps below get past it.

**Windows**

1. Double-click `Lightfolder_0.1.0_x64-setup.exe`.
2. A blue box says "Windows protected your PC". Click **More info**, then **Run anyway**.
3. Follow the installer. It installs for your user account only and does not ask for an administrator password.
4. Open **Lightfolder** from the Start menu.

To remove it: Settings, then Apps, then Installed apps, then Lightfolder, then Uninstall.

**Mac**

1. Double-click `Lightfolder_0.1.0_universal.dmg`. A window opens showing Lightfolder and your Applications folder.
2. Drag **Lightfolder** onto **Applications**.
3. Open Lightfolder from Applications. macOS blocks it the first time and says it could not verify the app. Click **Done**.
4. Open **System Settings**, then **Privacy & Security**. Scroll down to the message about Lightfolder and click **Open Anyway**, then confirm.

You only do steps 3 and 4 once. To remove the app, drag it from Applications to the Trash.

### What you should see

A window titled "Lightfolder" with an **Add folder** button at the top left and "No folders yet" in the middle.

1. Click **Add folder** and pick a folder that holds photos or videos. Its subfolders are included.
2. The list on the left fills with every folder that holds photos or videos, each with a count. The bottom-left corner shows the total. A folder of 50,000 files takes well under a second on a normal disk.
3. To take a folder out of the list, click the **×** next to its name and confirm. This only makes Lightfolder forget the folder. Nothing on your disk is deleted or changed, and you can add the folder again at any time.

Other things this version does:

- It remembers the list between runs, and it remembers the window's size and position.
- Only one copy runs at a time. Opening Lightfolder while it is already open brings the open window to the front.
- If you close it in the middle of a scan, it finishes the scan the next time it opens.

What counts as a photo or video is decided by the end of the file's name (`.jpg`, `.heic`, `.png`, `.mp4`, `.mov`, camera raw files, and so on). Hidden folders and files, and shortcuts that point at other folders, are skipped.

### Where Lightfolder keeps its notes

Lightfolder writes its list of your folders and files to one file called the index. It never writes anything inside your photo folders.

| System | Where the index is |
|---|---|
| Windows | `%LOCALAPPDATA%\com.lightfolder.desktop\index.db` |
| Mac | `~/Library/Application Support/com.lightfolder.desktop/index.db` |

Deleting that folder while the app is closed makes Lightfolder forget everything and start fresh. Your photos are not affected.

## How the app is put together

Lightfolder is built with [Tauri](https://tauri.app), a toolkit for making normal installed apps. A Tauri app has two halves:

- **The UI** is the window you see. It is written in TypeScript with React, the same tools used to build websites. It lives in `src/`.
- **The core** does the real work (today: scanning folders and keeping the index; later: making thumbnails, moving files). It is written in Rust, a fast language that produces a normal program. It lives in `src-tauri/`.

The UI never touches your disk. It can only ask the core to do the things on one short list, which is kept in `src/core.ts` (the UI's side) and `src-tauri/src/commands.rs` (the core's side). Today the list has four entries: "what is your name and version?", "what is in the library?", "let the user pick a folder and add it", and "forget this folder". The core also tells the UI whenever the library changes, so the list on screen stays current during a scan.

The index is a [SQLite](https://www.sqlite.org) database, a widely used format that stores tables in a single file.

| Path | What it is |
|---|---|
| `src/` | The UI. `App.tsx` is the window's contents, `FolderList.tsx` is the list on the left, and `App.test.tsx` holds the tests. |
| `src-tauri/src/` | The part of the core that talks to the window. `commands.rs` holds what the UI may ask for, with its tests. |
| `src-tauri/core/` | The part of the core that does the work, kept separate so it can be tested and timed without opening a window. `listing.rs` reads one folder, `scanner.rs` walks a whole folder tree, `index.rs` is the index file, and `library.rs` ties them together. |
| `src-tauri/core/src/bin/` | Two small helper programs: one makes a large test library, the other times a scan. See [Measuring scan speed](#measuring-scan-speed). |
| `src-tauri/tauri.conf.json` | App settings: name, window size, and how the installers are built. |
| `src-tauri/icons/` | A placeholder app icon. `source.svg` is the drawing the other files were made from. |
| `.github/workflows/build.yml` | The instructions GitHub follows to check the code and build the installers. |
| `scripts/ci/` | Small scripts the automatic build uses to install the app and check that it opens. |
| `package.json`, `package-lock.json` | The UI's list of libraries, and the exact versions in use. |
| `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock` | The same two lists for the core. |
| `rust-toolchain.toml` | The exact Rust version to build with. |

## The automatic builds

GitHub Actions is GitHub's build service: computers that run a list of instructions whenever the code changes. Lightfolder's instructions run for every pull request (a proposed change) and every change to `main`. They do three jobs:

| Job | Runs on | What it does |
|---|---|---|
| Checks (code style and tests) | Linux | Checks the code's style and runs the tests for the UI and the core. |
| Windows installer | Windows | Runs the core's tests, measures scan speed, builds the `.exe` installer, installs it, and opens the app. Fails unless a Lightfolder window appears and a second copy refuses to open. |
| Mac installer | Mac | The same, building the `.dmg` for both Apple Silicon and Intel Macs. |

A green tick next to a run means all three passed. The scan speed each system measured is printed on the run's Summary page, above the downloads. Lightfolder itself is not offered for Linux; the first job uses Linux only because it is the quickest machine for checks.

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

On a Mac, build the same two-in-one installer the automatic build makes with:

```
rustup target add aarch64-apple-darwin x86_64-apple-darwin
npm run tauri build -- --target universal-apple-darwin
```

It lands in `src-tauri/target/universal-apple-darwin/release/bundle/dmg/`.

The version number is set in two places that should stay the same: `version` in `src-tauri/Cargo.toml` (what the app and installers show) and `version` in `package.json`.

### Measuring scan speed

The plan sets a target: the first scan of a 50,000-file library finishes in under 10 seconds. Two commands check it on any computer.

```
npm run generate-library -- C:\Temp\test-library
npm run scan-benchmark -- C:\Temp\test-library --expect 50000
```

The first command creates a new folder holding 50,000 tiny photos and videos (about 200 MB on disk) spread over 250 folders, plus a few files that must not be counted. It refuses to write into a folder that already has anything in it. Add `--files 200000` for a bigger library.

The second command scans that folder three times, each time into a fresh throwaway index, and prints how long each scan took. It ends with `PASS` or `FAIL` against the 10-second target and checks that exactly the expected number of files was found. It never touches the index the real app uses.

Delete the test folder when you are done.
