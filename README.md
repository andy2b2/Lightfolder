# Lightfolder

Lightfolder is a lightweight desktop app for Windows and Mac that shows the photos and videos in the folders you pick as fast-scrolling thumbnails, and lets you organise them. It is a replacement for Picasa.

**Where it is today:** the very first step. The app installs and opens an empty window, and installers for Windows and Mac are built automatically every time the code changes. There are no photo features yet.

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

A window titled "Lightfolder" with the app's name in the middle and "Version 0.1.0" in the bottom-left corner.

## How the app is put together

Lightfolder is built with [Tauri](https://tauri.app), a toolkit for making normal installed apps. A Tauri app has two halves:

- **The UI** is the window you see. It is written in TypeScript with React, the same tools used to build websites. It lives in `src/`.
- **The core** does the real work (later: scanning folders, making thumbnails, moving files). It is written in Rust, a fast language that produces a normal program. It lives in `src-tauri/`.

The UI never touches your disk. It can only ask the core to do the things on one short list, which is kept in `src/core.ts` (the UI's side) and `src-tauri/src/commands.rs` (the core's side). Today the list has one entry: "what is your name and version?"

| Path | What it is |
|---|---|
| `src/` | The UI. `App.tsx` is the window's contents; `App.test.tsx` holds its tests. |
| `src-tauri/src/` | The core. `commands.rs` holds what the UI may ask for, with its tests. |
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
| Windows installer | Windows | Runs the core's tests, builds the `.exe` installer, installs it, opens the app, and fails unless a Lightfolder window appears. |
| Mac installer | Mac | Runs the core's tests, builds the `.dmg` for both Apple Silicon and Intel Macs, opens the app from it, and fails unless a Lightfolder window appears. |

A green tick next to a run means all three passed. Lightfolder itself is not offered for Linux; the first job uses Linux only because it is the quickest machine for checks.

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

On a Mac, build the same two-in-one installer the automatic build makes with:

```
rustup target add aarch64-apple-darwin x86_64-apple-darwin
npm run tauri build -- --target universal-apple-darwin
```

It lands in `src-tauri/target/universal-apple-darwin/release/bundle/dmg/`.

The version number is set in two places that should stay the same: `version` in `src-tauri/Cargo.toml` (what the app and installers show) and `version` in `package.json`.
