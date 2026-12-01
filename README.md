# Lightfolder

Lightfolder is a lightweight desktop app for Windows and Mac that shows the photos and videos in the folders you pick as fast-scrolling thumbnails, and lets you organise them. It is a replacement for Picasa.

**Where it is today:** early. You can add a folder, and Lightfolder finds every photo and video inside it. It shows them as a grid of thumbnails that you can scroll, sort by date taken, name or size, resize, and select from, however many there are. The folders are listed on the left, either by date (grouped by year, newest first, as Picasa did) or as a tree (nested as they are on disk). Select a photo and a panel on the right shows its date taken, camera, lens, and exposure settings. Thumbnails are made for the common photo formats (JPEG, PNG, GIF, BMP, TIFF, WebP) and for videos, the ones on screen first, and are kept so they are only made once. A video's tile shows how long it lasts, and double-clicking it opens it in your video player. Right-click a tile to save a copy of the original file somewhere else, or to show the file in Explorer or Finder. iPhone HEIC photos and camera RAW files are listed but still show a plain grey square; their thumbnails come in a later step. Installers for Windows and Mac are built automatically every time the code changes.

**Your files are safe.** This version only reads your files. It never changes, moves, or deletes anything in your folders, and it keeps its own notes outside them (see [Where Lightfolder keeps its notes](#where-lightfolder-keeps-its-notes)). The one file it ever writes for you is the copy you ask for with "Save image as", in the place you choose, and that never replaces a file that is already there (see [Right-clicking a tile](#right-clicking-a-tile)).

**Files kept online (OneDrive, iCloud) are never downloaded.** If a photo or video is listed in a folder but its contents are only in the cloud, Lightfolder shows a cloud on its tile and leaves it alone. Reading the date taken or the camera from such a file would download it too, so Lightfolder does not do that either: until the file is on your computer it is sorted by the date the file was last changed. Its thumbnail and details appear by themselves once the file is on your computer, for instance after you open it or choose "Always keep on this device". The one thing that does fetch such a file is your own double-click on a video: that hands the video to your video player, and playing it downloads it, as it would from the file manager. "Save image as" does not fetch it: for a file that is online only it says so and saves nothing.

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
2. The list on the left fills with every folder that holds photos or videos, each with a count. The bottom-left corner shows the total. A folder of 50,000 files takes well under a second on a normal disk. The two buttons above the list choose how it is laid out (see "The folder list" below).
3. The main area fills with a grid of tiles, one for each photo and video, with the file's name under each. Each thumbnail appears within a moment, the ones on screen first. Videos take a little longer than photos. **All photos** at the top of the list shows everything; click a folder to see only what is in it.
4. While thumbnails for the rest of the library are being made, the bottom of the window says how far it has got and about how long is left, for example "Making thumbnails 8,120 of 51,204, about 10 minutes left". You can scroll anywhere meanwhile; whatever is on screen jumps the queue. The next time you open Lightfolder the thumbnails are there at once.
5. At the same time Lightfolder reads the details stored inside each file: the date it was taken, the camera, and so on. The bottom of the window says "Reading details 8,120 of 51,204" while it does, with the time left if it goes on long enough to matter. Only the start of each file is read, so this is far quicker than making thumbnails. The grid is in date order, and until a file has been read it is placed by the date it was last changed, so some tiles may move to their proper place while the reading goes on.
6. Click a photo. The **Properties** panel on the right shows what is known about it (see below).
7. Double-click a video. It opens in whichever program your computer uses to play videos. Lightfolder does not play video itself.
8. To take a folder out of Lightfolder, click the **×** next to its name, on the line in bold that shows the folder you added, and confirm. This only makes Lightfolder forget the folder. Nothing on your disk is deleted or changed, and you can add the folder again at any time.

**The folder list.** Two buttons above it choose between two layouts. Lightfolder starts with **By date** and after that opens with the one you left it on.

| Button | What the list shows |
|---|---|
| **By date** | One list of every folder, whichever folder you added it with, under a heading for each year, newest first. This is how Picasa listed folders. Each row shows the folder's own name; rest the pointer on it to see where it is on disk. |
| **Tree** | Folders inside one another, as they are on disk, in name order. Click the small arrow beside a folder to close or open it. A folder that holds only other folders, and no photos of its own, has no count; clicking it closes or opens it. |

In both, the number beside a folder counts the photos and videos directly inside it, not those in folders inside it.

A folder's date is the date of its newest photo or video, and the same date puts the folders in order inside a year. A date in the future is passed over (a camera whose clock was set wrong): the folder then goes by its newest date that is not after today, with a day's allowance for time zones. Until Lightfolder has read the dates inside the files (step 5 above), a folder goes by when its files were last changed, so right after adding a folder some rows may move to another year while "Reading details" is showing.

What a tile can show:

| The tile shows | It means |
|---|---|
| A picture | The photo's thumbnail. The whole photo is shown, fitted inside the square, and turned the right way up if the camera was held on its side. |
| A picture with a small dark label in the corner, such as `▶ 0:42` | A video, and how long it lasts (minutes and seconds; hours too for a long one). The picture is taken a tenth of the way into the video, because many videos open on a black frame. The label shows only the triangle until the length is known. |
| A picture that moves | An animated GIF, WebP or PNG, playing while it is on screen (see [Moving pictures](#moving-pictures)). |
| A grey square | The thumbnail is on its way, or the file is of a kind that has no thumbnails yet (HEIC and camera RAW). |
| A cloud | The file's contents are online only (OneDrive, iCloud). Lightfolder does not download it. |
| A picture with a small cloud in its corner | The file went online only after Lightfolder had made its thumbnail. The thumbnail is kept, and the cloud says the photo itself is no longer on this computer. Lightfolder finds this out from the mark the system keeps on the file, without opening it. |
| A crossed-out frame | The file could not be read as a picture: it is damaged, or it is not really a picture. Rest the pointer on it to see which; a picture too large for this computer's memory says so (see below). |
| A strip of film | No picture could be had from the video: it is damaged, or of a kind Lightfolder's video helper does not open (see [Video thumbnails and FFmpeg](#video-thumbnails-and-ffmpeg)). It may still play; double-click it to try. |

Things to try in the grid:

| To do this | Do this |
|---|---|
| Scroll | Use the mouse wheel, the touchpad, or the scroll bar. |
| Change the order | Pick from the **Sort** box: **Date taken** (oldest or newest first), **Name** (A to Z or Z to A), or **Size** (smallest or largest first). The app opens in date order, oldest first. Numbers in names are ordered the way a file manager orders them: `IMG_9` comes before `IMG_10`. |
| See a photo's details | Click it and look at the **Properties** panel on the right. |
| Play a video | Double-click it. It opens in your computer's video player. |
| Save a copy of a photo or video somewhere else | Right-click it and choose **Save image as…** (see below). |
| Find the file on your disk | Right-click it and choose **Show in Explorer** (**Show in Finder** on a Mac). The folder opens with the file selected. |
| Hide or show the panel | Click **Properties** at the top right. |
| Make the tiles bigger or smaller | Drag the **Size** slider at the top right. |
| Select one tile | Click it. |
| Select several | Hold Ctrl (Command on a Mac) and click each one. Click one again to take it out. |
| Select a run of tiles | Click the first, then hold Shift and click the last. |
| Select everything in view | Press Ctrl+A (Command+A on a Mac). |
| Select nothing | Press Escape, or click the empty space between tiles. |
| Move with the keyboard | Use the arrow keys, Page Up, Page Down, Home, and End. Hold Shift to select as you go. |

The bottom-left corner shows how many items the view holds and how many are selected. Selecting does nothing else yet; it is there for the steps that come later (move, copy, delete).

What the **Properties** panel shows for the selected photo or video:

| Line | What it is |
|---|---|
| Name, Folder, Size | The file's name, the folder it is in, and how much disk space it takes. |
| Dimensions | Width and height in pixels, the right way up. |
| Length | For a video, how long it runs. |
| Date taken | The date and time the camera wrote into the photo, shown exactly as the camera's clock had it. For a video the line reads **Date recorded**. If the file holds no date of its own, the line reads **Date modified** and shows when the file was last changed; that is also the date it is sorted by. |
| Camera, Lens | The make and model, as written by the camera. |
| Exposure | Shutter time, lens opening, ISO, and focal length, for example `1/250 s · f/2.8 · ISO 100 · 50 mm`. |
| GPS | Where the photo was taken, as coordinates, if the camera or phone recorded it. |

A line is left out when the file does not hold that detail; a screenshot, for instance, has no camera. With several items selected the panel only says how many. For a file that is online only, the panel says so and shows just the name, folder, size, and date modified.

How dates are read:

- A photo's date is the "date taken" written by the camera. A date added later by editing software is not used.
- Cameras do not record a time zone, so the date is shown as the camera's clock had it and is never shifted to your computer's time zone.
- Most video files (MP4, MOV) store their recording time in universal time. Lightfolder turns that into your computer's local time. iPhone videos also store the local time where they were filmed, and that is used when present.
- A video from a camera whose clock was never set claims to be from 1904 or 1970. Lightfolder ignores such a date and uses the file's modified date instead.
- Two photos with the same date (a burst) are kept in name order.

Details are read from JPEG, HEIC, TIFF, PNG and WebP photos, from camera RAW files, and from MP4, MOV and MKV videos. Older video formats such as AVI are listed and sorted by their modified date. So is any file whose details sit more than 4 MB into the file, which is rare; Lightfolder reads no further than that, to stay quick.

Other things this version does:

- It remembers the list between runs, and the window's size and position.
- It remembers how you left the window: the thumbnail size, the sort order, the folder list's layout, which folders of the tree were closed, and whether the Properties panel was showing.
- Only one copy runs at a time. Opening Lightfolder while it is already open brings the open window to the front.
- If you close it in the middle of a scan, it finishes the scan the next time it opens.

What counts as a photo or video is decided by the end of the file's name (`.jpg`, `.heic`, `.png`, `.gif`, `.mp4`, `.mov`, camera raw files, and so on; for videos also the older and rarer kinds listed under [Video thumbnails and FFmpeg](#video-thumbnails-and-ffmpeg)). Hidden folders and files, and shortcuts that point at other folders, are skipped.

A thumbnail is at most 320 pixels on its longer side. If a photo or video is changed or replaced, its thumbnail is made again. 

**Very large pictures.** A picture of roughly 80 megapixels and up that is not a JPEG, such as a huge scan or a stitched panorama saved as TIFF or PNG, would need a great deal of memory to open whole. Lightfolder makes its thumbnail all the same, carefully:

- A PNG or TIFF is read a little at a time, each part shrunk and forgotten before the next, so even a picture of several hundred megapixels needs little memory. Nearly all giant pictures are of these two kinds.
- One that cannot be read that way (a TIFF stored as a single block, a BMP, a WebP) is opened whole if that takes no more than a quarter of the memory installed in the computer: 4 GB on a computer with 16 GB, which is a picture of about a billion pixels. Memory use rises while it is open and falls back afterwards.
- Large pictures are opened one at a time, never two together.
- One that would take more than that gets the crossed-out frame, and resting the pointer on it says that it is too large for this computer's memory and that the file itself is fine. It is remembered, so it is not tried every time, and tried again on a computer with more memory.

On a Mac running macOS 12 or 13, iCloud photos that are online only do not appear in the list at all, because those versions of macOS keep them as hidden stand-in files. They appear once downloaded. On macOS 14 and later they should be listed with a cloud; that has not yet been tried on a real iCloud folder.

### Moving pictures

An animated GIF plays in its tile, and so do animated WebP and PNG pictures. Within these limits, which keep a folder full of them from slowing the grid or filling memory:

- Only tiles on screen play, at most 12 at a time, and a tile starts once it has been on screen for a third of a second, so nothing starts while you scroll past.
- A picture plays if its file is no larger than 4 MB, it has no more pixels than a picture of 800 by 800, and it holds no more than 600 pictures. Anything larger shows its first picture, still, like any other photo.
- It plays at thumbnail size, in a loop, at the speed the file sets. A long one is played a little less sharp, and a very long one with some of its pictures left out, so that every one takes about the same small amount of memory.
- A file that is online only is not played: playing needs the file's contents, and Lightfolder does not download them.

How it works: Lightfolder does not hand the file to the window, which would open every picture in it at full size. The core reads the file once and lays its pictures out small, side by side, in one ordinary picture, a "film", of at most 2 megapixels. The window shows one part of the film after another, sliding it along behind an opening the size of the thumbnail; the film is an ordinary picture on the page, like the thumbnails. The films of the last 24 pictures played are kept in memory, so scrolling back is immediate; nothing is added to the thumbnail cache.

### Right-clicking a tile

Right-clicking a tile opens a small menu with two items. Both work on one photo or video at a time: with several selected they are greyed out.

| Item | What it does |
|---|---|
| **Save image as…** (**Save video as…** for a video) | Opens your system's usual save dialog, starting with the file's own name. The copy is the original file, byte for byte, with its original date: the full photo, not the small thumbnail. |
| **Show in Explorer** (**Show in Finder** on a Mac) | Opens the folder the file is in, with the file selected. Nothing is opened or changed. |

Saving a copy follows the rules the plan sets for anything that writes files:

- **The original is only read.** It is never moved, renamed, or changed.
- **Nothing is ever replaced.** If a file with the name you chose is already there, Lightfolder saves nothing and says so, even if the save dialog asked "replace it?" and you said yes. Pick another name.
- **A half-written copy never carries the name you chose.** The copy is first written under a temporary name ending in `.lightfolder-unfinished`, then read back and compared with the original byte for byte, and only then given its name. If the disk is full, the folder may not be written to, or the copy does not match, the temporary file is removed and a message says what went wrong. Should the computer lose power in the middle, the temporary file is what is left behind; it can be deleted.
- **The copy keeps the original's kind.** If you type a name without its ending, or with a different one, the original's ending is added, so a copy of `IMG_2041.jpg` saved as `holiday` becomes `holiday.jpg`.
- **A file that is online only is not downloaded.** The message says it is online only, and nothing is saved.

A large video takes a while to copy and check. The top of the grid says "Saving a copy of …" while it does, and where the copy went when it is done.

The installed app has none of a web browser's own menus and shortcuts. Lightfolder's window is drawn by the web engine built into your system, which would otherwise offer its own right-click menu (whose "Save image as" saves the small thumbnail), and act on keys such as F5 (reload), Ctrl+P (print), Ctrl+F (find), and Ctrl with plus or minus (zoom). These are switched off in the installed app, in `src/browserLeftovers.ts`. They stay on when working on the code, where the web engine's menu is how its inspector is opened.

### Video thumbnails and FFmpeg

Videos are opened by [FFmpeg](https://ffmpeg.org), the free program that most video software is built on. A small copy of it is installed with Lightfolder as a separate helper program, `lightfolder-ffmpeg`, next to Lightfolder's own program. Lightfolder starts it once for each video, takes one picture from it, and it closes again. Two videos are worked on at a time, each for at most 15 seconds, so a damaged or enormous video cannot hold up the rest, and photos never wait for videos.

The helper is built to understand as many kinds of video as it can, rather than only the common ones: every kind of video FFmpeg can open by itself, in every kind of file it can read. That covers what cameras and phones have made over the years (MP4 and MOV with H.264 or HEVC, AVI, WMV, MPG, MTS and M2TS from camcorders, MKV, WebM, 3GP) and the older and rarer kinds as well: Flash video (FLV, F4V), RealVideo (RM, RMVB), DivX, Ogg video (OGV, OGM), DVD files (VOB), television recordings (TS, WTV), DV tapes, camcorder MOD and TOD files, and professional MXF. **AV1**, the newest kind of web video, is opened by a second free project built into the helper, [dav1d](https://code.videolan.org/videolan/dav1d) from VideoLAN.

What it still does not do, and why:

- **Kinds of video that only work with one maker's hardware** (the readers FFmpeg has for particular phone and computer chips). The helper has to give the same answer on every computer.
- **A few rare kinds that FFmpeg cannot open by itself**, each of which would need another project's code built into the helper as dav1d is: AVS2 and AVS3 (Chinese television standards), and JPEG XS and JPEG XL used as video. None is something a camera, phone or download program saves. AVS2's reader is under the GPL, so it could not be included in any case; the others can be added if they ever turn up.
- **Anything FFmpeg offers only under the GPL or as "nonfree".** Apart from AVS2 above, those are parts for writing video, for reading a DVD disc as a disc (the VOB files copied from one are read), and for a few sound formats, none of which Lightfolder uses. The build stops if one were to be included.
- **Files that are a list of other files or of web addresses** rather than a video (playlists such as M3U8). The helper cannot open anything by name, on purpose.
- **HDR video** (some recent phones) gets a thumbnail, but its colours will probably look washed out. This has not been tried on a real HDR video.

A video that fails is remembered, so it is not tried again every time Lightfolder opens. It is tried again if the file changes.

The copy of FFmpeg is built from FFmpeg's own, unchanged source code, version 9.1, by the script `scripts/ffmpeg/build.sh`, and dav1d likewise from its version 1.5.5. Sound, writing video and the network are left out. With every kind of video in, the helper is 18.1 MB installed on Windows (it was 11.0 MB with only the common kinds) and 27.8 MB on a Mac, where it holds both kinds of Mac (it was 16.9 MB). Two safeguards are kept:

- It is the **LGPL** build. FFmpeg can be built under two licences; this one, the GNU Lesser General Public License version 2.1 or later, allows it to ship inside another app as long as the app says so and says where FFmpeg's source can be found. dav1d's licence (BSD, two clauses) allows it to be combined with that. Click **About** at the bottom right of Lightfolder's window to see both notices and both licences in full. The script stops if FFmpeg reports any other licence.
- It **cannot open a file by name and has no network code**. Lightfolder opens the video itself, through the same check that keeps online-only files from being downloaded, and hands the helper the already-open file. The helper could not cause a download even by mistake.

### Where Lightfolder keeps its notes

Lightfolder writes two files of its own, and never writes anything inside your photo folders:

- **The index** (`index.db`) is its list of your folders and files, with the details read from each file, and how you left the window (thumbnail size, sort order, and so on).
- **The thumbnail cache** (`thumbs.db`) holds the thumbnails, of photos and videos alike. It grows by roughly 10 MB for every 1,000 camera photos, so about 2 GB for a library of 200,000.

| System | The index | The thumbnail cache |
|---|---|---|
| Windows | `%LOCALAPPDATA%\com.lightfolder.desktop\index.db` | `%LOCALAPPDATA%\com.lightfolder.desktop\thumbs.db` |
| Mac | `~/Library/Application Support/com.lightfolder.desktop/index.db` | `~/Library/Caches/com.lightfolder.desktop/thumbs.db` |

Deleting `thumbs.db` while the app is closed only means the thumbnails are made again. Deleting the index as well makes Lightfolder forget everything and start fresh. Your photos are not affected either way.

## How the app is put together

Lightfolder is built with [Tauri](https://tauri.app), a toolkit for making normal installed apps. A Tauri app has two halves:

- **The UI** is the window you see. It is written in TypeScript with React, the same tools used to build websites. It lives in `src/`.
- **The core** does the real work (today: scanning folders, keeping the index, reading each file's details, and making thumbnails; later: moving files). It is written in Rust, a fast language that produces a normal program. It lives in `src-tauri/`.

A third, separate program ships beside them: the video helper, a small copy of FFmpeg that the core starts to get a picture out of a video (see [Video thumbnails and FFmpeg](#video-thumbnails-and-ffmpeg)).

The UI never touches your disk. It can only ask the core to do the things on one short list, which is kept in `src/core.ts` (the UI's side) and `src-tauri/src/commands.rs` (the core's side). Today the list has fifteen entries: "what is your name and version?", "what is in the library?", "let the user pick a folder and add it", "forget this folder", "which items are in this view, in this order?", "what are the names of these items?", "these tiles are on screen; what should each show?", "how is this moving picture laid out as a film?", "what is known about this item?", "how was the window left last time?", "remember this about the window", "open this video in the video player", "open this page in the web browser", "let the user pick where to save a copy of this item, and save it", and "show this item in the file manager". The last four are kept narrow: a photo or video is named by its number in the index, never by a file path, the place a copy goes is chosen by you in the system's save dialog and never by the window, and the only pages are the two links in the About box. The core also tells the UI whenever the library changes, when a thumbnail for a tile on screen is ready, how far the thumbnail work and the reading of details have got, and when a copy starts being written.

The index is a [SQLite](https://www.sqlite.org) database, a widely used format that stores tables in a single file.

The grid stays fast with any number of items because it never builds more than the tiles you can see, plus a few rows above and below. For a view of 50,000 items the core hands over 50,000 plain numbers in order, and the UI asks for names only for the few dozen tiles on screen.

Thumbnails work the same way. The UI tells the core which tiles are on screen and which are just off it. The core makes those first, then the rest of the open folder, then every other folder, newest first, using all of the computer's processors but one. Each finished thumbnail can be shown at once: the window loads it from an internal address (`thumb://`) that only the core answers. The film of a moving picture is loaded the same way, from `anim://`. It is written into the cache file just afterwards, many at a time, so a disk that pauses for a few seconds (a busy or slow one does) holds up the writing but not the tiles on screen. If the writing falls well behind, the background work waits for it, and thumbnails not yet written when Lightfolder closes are simply made again next time. A camera JPEG is never opened at full size: the format lets it be read at an eighth of its size, which is many times quicker.

Details (date taken, camera, and so on) are read by the same kind of queue: the tiles on screen first, then the open folder, then everything else. Only the first part of each file is read, at most 4 MB and usually far less, with [nom-exif](https://crates.io/crates/nom-exif), an existing library that needs nothing extra installed. What is read is saved in the index, so a file is read once and again only if it changes.

Video thumbnails go through the same queue as photos but have two workers of their own, so that slow videos never keep photos waiting. For each video the core opens the file, starts the helper with the open file as its input, asks for the picture nearest a tenth of the way in, shrunk to thumbnail size, and reads it back. If the video has no picture there, it takes the opening one instead. The helper also reports how long the video lasts, which is kept for the tile's label when the file's own details do not say (AVI, WMV and camcorder files do not).

Every time the core opens a photo or video, for a thumbnail or for its details, it goes through one small piece of code (`disk.rs`) that first checks whether the file's contents are on this computer, and refuses if they are not. That is what keeps online-only files from being downloaded. The video helper is given files that passed that check and cannot open any other; on a Mac it is also started with the system's own switch that forbids a program from fetching online-only files.

| Path | What it is |
|---|---|
| `src/` | The UI. `App.tsx` is the window's contents, `FolderList.tsx` is the list on the left, `folderViews.ts` works out its two layouts (by date and as a tree) and which of its rows are in view, since only those are drawn, and `Grid.tsx` is the grid. `gridLayout.ts` works out where each tile goes, `selection.ts` keeps track of what is selected, `useThumbnails.ts` asks the core for the thumbnails of the tiles on screen, `Film.tsx` plays a moving picture in its tile and `animations.ts` decides which tiles may play, `timeLeft.ts` works out the "about 10 minutes left", `settings.ts` remembers how the window was left, `TileMenu.tsx` is the menu a right-click on a tile opens, `browserLeftovers.ts` switches off the web engine's own menus and shortcuts in the installed app, `PropertiesPanel.tsx` is the panel on the right, `AboutDialog.tsx` is the About box, with the FFmpeg and dav1d licences it shows in `licences/`, and `format.ts` writes sizes, dates and exposure settings the way people read them. Files ending in `.test.ts` or `.test.tsx` are the tests. |
| `src-tauri/src/` | The part of the core that talks to the window. `commands.rs` holds what the UI may ask for, with its tests, and `reveal.rs` shows a file in Explorer or Finder. |
| `src-tauri/core/` | The part of the core that does the work, kept separate so it can be tested and timed without opening a window. `listing.rs` reads one folder, `scanner.rs` walks a whole folder tree, `index.rs` is the index file, `library.rs` ties them together, and `views.rs` answers "which items, in what order?". `disk.rs` is the only place a photo is opened, and where online-only files are turned away. `copy.rs` saves an exact copy of a file without ever replacing another. `settings.rs` keeps how the window was left, and `memory.rs` asks the system how much memory the computer has. |
| `src-tauri/core/src/thumbs/` | Thumbnails. `picture.rs` turns one photo into a thumbnail, `quick_jpeg.rs` is the fast way of reading camera JPEGs, `giant.rs` reads a very large PNG or TIFF a little at a time, `animation.rs` tells a moving picture from a still one and makes its film, `video.rs` gets a picture out of a video by running the video helper, `cache.rs` is the cache file, and `mod.rs` is the queue that decides what to make next. |
| `scripts/ffmpeg/build.sh` | Builds the video helper from FFmpeg's and dav1d's source, and says which kinds of video are left out. |
| `src-tauri/binaries/` | Where that script puts the helper. Not kept in the code's history; the automatic build makes it. |
| `src-tauri/core/src/metadata/` | Details. `read.rs` reads one file's date, camera and so on, and `mod.rs` is the queue that decides what to read next and saves the results in the index. |
| `src-tauri/core/assets/` | Small pictures and videos used by the tests and the test-library maker. Those in `details/` carry camera details written by other programs (ExifTool, FFmpeg), so the tests check Lightfolder against files it did not make itself. Those in `videos/` are short videos of each kind the helper must open, made with a full FFmpeg by the script beside them, and those in `pictures/` are a small moving GIF, WebP and PNG. |
| `src-tauri/core/src/bin/` | Five small helper programs: one makes a large test library, one times a scan, one times the core's answers for the grid, one times reading details, and one times thumbnails. See [Measuring speed](#measuring-speed). |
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

GitHub Actions is GitHub's build service: computers that run a list of instructions whenever the code changes. Lightfolder's instructions run for every pull request (a proposed change) and every change to `main`. They do four jobs:

| Job | Runs on | What it does |
|---|---|---|
| Video helper | Linux | Builds the video helper for Windows and for Linux from FFmpeg's and dav1d's source, and checks that it runs and is the LGPL build. The result is kept, so this takes seconds unless `scripts/ffmpeg/build.sh` has changed. The other jobs wait for it. |
| Checks (code style and tests) | Linux | Checks the code's style and runs the tests for the UI and the core. |
| Windows installer | Windows | Runs the core's tests, measures the core's speed (scanning, the grid's answers, reading details, and thumbnails, at 50,000 and 200,000 files), builds the `.exe` installer, installs it, and opens the app. Fails unless a Lightfolder window appears, a second copy refuses to open, and the video helper was installed beside the app and runs. Then it marks some photos of a 50,000-item library as online only, opens the installed app on it, takes a screenshot of the grid, checks that every one of the library's real videos (about 4,500) got a thumbnail, pages down 2,000 times, and reports how much memory the app is using along the way. Last, it right-clicks a tile and uses both items of the menu: Explorer must open with that file selected, and the saved copy must be identical to the original; saving again under a name that is taken, and answering "yes" to Windows's question, must leave the file that was there untouched. It then presses the keys a web browser would act on, and keeps a picture of every step. |
| Mac installer | Mac | The same, building the `.dmg` for both Apple Silicon and Intel Macs, with the video helper built on the Mac for both as well. (A Mac offers no way to mark a file as online only for a test, so that part is Windows only. On a Mac the right-click steps fail the build only if no Finder window opens; a Mac's save dialog does not reliably take typing from a script, so the saved copy is compared when the dialog could be driven and reported as not tried when it could not.) |

A green tick next to a run means all four passed. The speeds and memory each system measured are printed on the run's Summary page, above the downloads. Lightfolder itself is not offered for Linux; the first job uses Linux only because it is the quickest machine for checks.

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
5. Build the video helper, once: `scripts/ffmpeg/build.sh mac` on a Mac (needs `brew install nasm meson ninja pkgconf`), or `scripts/ffmpeg/build.sh linux` on Linux (needs `nasm`, `meson`, `ninja-build` and `pkg-config`). It downloads FFmpeg's and dav1d's source, checks each is the expected file, and takes several minutes. The app will not build without the helper in `src-tauri/binaries/`. The Windows helper is built on Linux (`scripts/ffmpeg/build.sh windows`, which is what the automatic build does); on a Windows computer, the simplest way to get it is to download `video-helper` from the **Artifacts** of any recent run on the [Build page](https://github.com/andy2b2/Lightfolder/actions/workflows/build.yml) and unzip it into `src-tauri/binaries/`.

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
| `npm run metadata-benchmark -- <folder>` | Times reading every file's details, and sorting by date and size. See below. |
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

The first command creates a new folder holding 50,000 small photos and videos (about 380 MB on disk) spread over 250 folders, plus a few files that must not be counted. The JPEG, PNG, TIFF and WebP files are real pictures, about a hundred different simple landscapes the size of a thumbnail, so the grid has something to show; one JPEG in 400 is damaged on purpose. The JPEG and RAW files carry the details a camera writes (date taken, one of five cameras, lens, exposure settings, and for the phone a GPS position), so there is something to read and sort by. The MP4 and MOV files are real videos of the simplest kind, each a dark opening picture followed by one still landscape, with a recording date and a length; the AVI and MTS files hold no video, to stand for the ones that cannot be opened. It refuses to write into a folder that already has anything in it. Add `--files 200000` for a library of the size every speed target must hold at (about 1.5 GB).

The second command scans that folder three times, each time into a fresh throwaway index, and prints how long each scan took. It ends with `PASS` or `FAIL` against the 10-second target and checks that exactly the expected number of files was found. It never touches the index the real app uses.

**The core's answers for the grid.** The plan's target is that a view of 50,000 items appears in under 0.2 seconds.

```
npm run view-benchmark -- C:\Temp\test-library --expect 50000
```

This scans the folder into a throwaway index, then asks the core the questions the grid asks (everything by name, the same reversed, one folder, the folder list with each folder's date, and the names for one screen of tiles) five times each. It prints the slowest answer to each and ends with `PASS` or `FAIL`.

**Reading details.** The plan's targets: details for a whole library of 50,000 read in under 2 minutes, and a change of sort order in under 0.2 seconds.

```
npm run metadata-benchmark -- C:\Temp\test-library --expect 50000
```

This scans the folder into a throwaway index, reads every file's details, and prints how long that took and how many files gave a date taken, a recording date, or neither. It then times sorting by date and by size both ways, looking up one item for the Properties panel, and the check a restart makes that nothing is left to read. It ends with `PASS` or `FAIL`.

The test library's files are tiny and have usually just been written, so this measures Lightfolder's own work. On a real library the time is mostly the disk's, and it has not yet been measured on one.

**Thumbnails.** The plan's targets: at least 100 photo thumbnails a second in the background, a screenful that has not been made yet within 1 second, and a screenful made earlier within 0.1 second.

```
npm run thumbnail-benchmark -- camera
npm run thumbnail-benchmark -- camera --megapixels 24 --photos 300
npm run thumbnail-benchmark -- library C:\Temp\test-library
npm run thumbnail-benchmark -- videos
```

The pictures in the test library are far smaller than real photos, so `camera` makes its own: 600 photos of 12 megapixels with the fine detail and grain of a real camera picture, in a scratch folder that it deletes afterwards. It times a screenful of 60, then the same screenful again, then the rest in the background, and prints the size of the cache and the most memory used. `library` makes every thumbnail for an existing folder, such as the test library, while asking for screenfuls all through it as scrolling does. That measures the queue and the cache at full size: 50,000 or 200,000 files. It also prints how long a screenful typically took and the five slowest, the longest any one thumbnail spent on each step, and how far the writing of the cache file fell behind, which is what to read when a screenful was slow.

Add `--video-helper src-tauri/binaries/<the helper's file>` to `library` to have the folder's videos made too. Those videos are tiny, so that measures starting the helper thousands of times, not reading real video. `videos` measures that: it makes 200 copies of a one-second Full HD video of the kind a phone records and times their thumbnails, two at a time. The plan sets no target for videos.

How fast thumbnails are made depends mostly on how many processors the computer has. On the 4-processor machine this was developed on, 12-megapixel photos were made at about 140 a second and 24-megapixel ones at about 80, and Full HD videos at about 25 a second. Real videos will be slower than that test video, 4K ones several times slower, because there is more to read in each picture; that has not been measured on a real library.

**The grid in the real app.** The plan's target is smooth scrolling, 60 frames per second, through 50,000 tiles.

```
cargo install tauri-driver --locked
npm run tauri build -- --no-bundle
npm run measure-grid -- src-tauri/target/release/lightfolder --expect 50000
```

Add the test library to Lightfolder first, in the app, so there is something to show. The command then opens the app by itself, jumps around the view timing how soon thumbnails appear, waits for the whole library's thumbnails, scrolls the grid at three speeds while timing every frame, changes the sort order six ways, opens a folder, selects everything, and switches the folder list to the tree and back, and prints how long each took. It also checks that the folder list has only drawn the rows in view: a list of thousands of folders drawn in full slows the whole window down. Close Lightfolder before running it, because only one copy can be open.

So far this only works on Linux, where it also needs the `webkit2gtk-driver` package. Apple offers no such tool for apps on a Mac. On Windows the tool exists (Microsoft's Edge WebDriver), but it could not reach the app's window when tried on GitHub's build machines, so the automatic build does not measure the grid on Windows; it only takes a screenshot of it.

It scrolls by moving the view from inside the window, 60 times a second. That measures whether the grid can keep up, but it is not the same as a person turning a mouse wheel, so try that by hand too.

Delete the test folder when you are done.
