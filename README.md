# Lightfolder

Lightfolder is a lightweight desktop app for Windows and Mac that shows the photos and videos in the folders you pick as fast-scrolling thumbnails, and lets you organise them. It is a replacement for Picasa.

**Where it is today:** early. You can add a folder, and Lightfolder finds every photo and video inside it. It shows them as a grid of thumbnails that you can scroll, sort by date taken, name or size, resize, and select from, however many there are. The folders are listed on the left, either by date (grouped by year, newest first, as Picasa did) or as a tree (nested as they are on disk). Select a photo and a panel on the right shows its date taken, camera, lens, and exposure settings. Thumbnails are made for photos of nearly every kind (JPEG, PNG, iPhone HEIC, camera RAW files and many more; see [Kinds of picture](#kinds-of-picture)) and for videos, the ones on screen first, and are kept so they are only made once. A video's tile shows how long it lasts. Press Enter or Space on a photo to see it fitted to the window, and the left and right arrow keys to move through the folder. Double-clicking a tile opens the original photo or video in the program your computer uses for it, as Explorer or Finder would. A folder set to watch is kept current while Lightfolder is open: a photo added, renamed, or deleted in Explorer or Finder shows up on its own. A folder on a network share is checked every 15 minutes instead. Right-click a tile to save a copy of the original file somewhere else, or to show the file in Explorer or Finder. Press S to star the selection and H to hide it; hidden items leave the grid until “Show hidden” is on, and hiding a folder hides everything inside it. A star or a hide is also written into a small hidden file, `.lightfolder.ini`, in that folder, so the marks come back if the index is rebuilt or the folder is copied. The photo or video itself is not changed. The top bar has Photos, Videos, and All, plus Starred and Geotagged. Installers for Windows and Mac are built automatically every time the code changes.

**Your files are safe.** A photo or video is moved, renamed, or deleted only when you ask, and only after a sentence says what will happen. A folder is renamed in its parent the same way: the photos in it keep their stars, and nothing else is moved. A name that is already there is not replaced. Delete sends files to the Recycle Bin or Trash, and it is switched off on a drive that has no bin. A copy from "Save image as" replaces a file only when the save dialog asked and you said yes (see [Right-clicking a tile](#right-clicking-a-tile)).

**Files kept online (OneDrive, iCloud) are never downloaded.** If a photo or video is listed in a folder but its contents are only in the cloud, Lightfolder shows a cloud on its tile and leaves it alone. Reading the date taken or the camera from such a file would download it too, so Lightfolder does not do that either: until the file is on your computer it is sorted by the date the file was last changed. Its thumbnail and details appear by themselves once the file is on your computer, for instance after you open it or choose "Always keep on this device". The one thing that does fetch such a file is your own choice to open it: Open, or a double-click on a video, hands the file to the program your computer uses for it, and opening it there downloads it, as it would from the file manager. Double-clicking a photo opens it in Lightfolder and does not download it. "Save image as" does not fetch it: for a file that is online only it says so and saves nothing.

## Try it

You do not need to install any developer tools to try the app. GitHub builds the installers for you.

### 1. Download the installer

Open the [download page](https://github.com/andy2b2/Lightfolder/releases/tag/latest-build) and, under **Assets**, click the file for your computer. Or use these direct links:

| Your computer | File to download |
|---|---|
| Windows 10 or 11 | [`Lightfolder-Windows-setup.exe`](https://github.com/andy2b2/Lightfolder/releases/download/latest-build/Lightfolder-Windows-setup.exe) |
| Mac (macOS 12 or later, Apple Silicon or Intel) | [`Lightfolder-Mac.dmg`](https://github.com/andy2b2/Lightfolder/releases/download/latest-build/Lightfolder-Mac.dmg) |

You do not need a GitHub account, and the links never change. The page always holds the newest build: every time the code on `main` changes and passes its checks, the two files are replaced. GitHub marks the page "Pre-release" because Lightfolder is a work in progress, not a finished version. The text on the page says which change the files were built from, and when.

A numbered release is a separate page. It is published when a version tag such as `v0.1.0` is pushed, and only when that tag is the version of the app and the commit already has a Build of `main` that passed. Its files keep the version in the name, `Lightfolder_0.1.0_x64-setup.exe` and `Lightfolder_0.1.0_universal.dmg`. The links above stay the newest build, whatever number a tagged release has.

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

A window titled "Lightfolder" with **Folder manager** and **Add folder** at the top left and "No folders yet" in the middle.

1. Click **Add folder**, or open **Folder manager** and click **Add folder** there, and pick a folder that holds photos or videos. Its subfolders are included.
2. The list on the left fills with every folder that holds photos or videos, each with a count. The bottom-left corner shows the total. A folder of 50,000 files takes well under a second on a normal disk. The two buttons above the list choose how it is laid out (see "The folder list" below).
3. The main area fills with a grid of tiles, one for each photo and video, with the file's name under each. Each thumbnail appears within a moment, the ones on screen first. Videos take a little longer than photos. **All photos** at the top of the list shows everything; click a folder to see only what is in it.
4. While thumbnails for the rest of the library are being made, the bottom of the window says how far it has got and about how long is left, for example "Making thumbnails 8,120 of 51,204, about 10 minutes left". You can scroll anywhere meanwhile; whatever is on screen jumps the queue. The next time you open Lightfolder the thumbnails are there at once.
5. At the same time Lightfolder reads the details stored inside each file: the date it was taken, the camera, and so on. The bottom of the window says "Reading details 8,120 of 51,204" while it does, with the time left if it goes on long enough to matter. Only a small part of each file is read, so this is far quicker than making thumbnails. The grid is in date order, and until a file has been read it is placed by the date it was last changed, so some tiles may move to their proper place while the reading goes on.
6. Click a photo. The **Properties** panel on the right shows what is known about it (see below).
7. Double-click a photo. It fills the window, fitted, the same view as Enter or Space. Left and right move through the photos and videos you are looking at, and Esc goes back. Double-click a video and the original file opens in your video player. Lightfolder does not play video itself.
8. **Folder manager**, in the top bar, lists every folder you added. Select one. A green check means **Scan once** (checked when you add it or ask). Blue arrows mean **Watch always** (kept up to date; a network folder says **Checking every 15 minutes**). Those two are choices for the selected folder, next to **Rescan now** and **Remove**. Clear a box to leave a folder inside it out. Those controls, and whether a folder is watched, offline, or still being scanned, are only in that window. The list on the left of the main window is for moving around: **All photos**, **By date** or **Tree**, and the folders that hold photos. Removing a folder only makes Lightfolder forget it. Nothing on your disk is deleted or changed, and you can add the folder again at any time. A folder whose drive is missing says **Offline**, and nothing is removed from it.

**The folder list.** Two buttons above it choose between two layouts. Lightfolder starts with **By date** and after that opens with the one you left it on.

| Button | What the list shows |
|---|---|
| **By date** | One list of every folder, whichever folder you added it with, under a heading for each year, newest first. This is how Picasa listed folders. Each row shows the folder's own name; rest the pointer on it to see where it is on disk. |
| **Tree** | Folders inside one another, as they are on disk, in name order. Click the small arrow beside a folder to close or open it. A folder that holds only other folders, and no photos of its own, has no count; clicking it closes or opens it. |

In both, the number beside a folder counts the photos and videos directly inside it, not those in folders inside it. Right-click a folder for **Show in Explorer** (**Show in Finder** on a Mac), which opens that folder, for **Rename**, and for **Hide**. Rename changes that folder's name in its parent. Press F2 on a folder row for the same box. Hide only tucks the folder out of the list. A hidden folder stays in the list, dimmed, only while **Show hidden** is on. Right-click that dimmed row for **Unhide**, which shows the folder again at once. There is no PIN, and the computer is not asked to confirm. Unhide is not a button in the top bar.

A folder's date is the date of its newest photo or video, and the same date puts the folders in order inside a year. A date in the future is passed over (a camera whose clock was set wrong): the folder then goes by its newest date that is not after today, with a day's allowance for time zones. Until Lightfolder has read the dates inside the files (step 5 above), a folder goes by when its files were last changed, so right after adding a folder some rows may move to another year while "Reading details" is showing.

What a tile can show:

| The tile shows | It means |
|---|---|
| A picture | The photo's thumbnail. The whole photo is shown, fitted inside the square, and turned the right way up if the camera was held on its side. |
| A picture with a small dark label in the corner, such as `▶ 0:42` | A video, and how long it lasts (minutes and seconds; hours too for a long one). The picture is taken a tenth of the way into the video, because many videos open on a black frame. The label shows only the triangle until the length is known. |
| A picture that moves | An animated GIF, WebP or PNG, playing while it is on screen (see [Moving pictures](#moving-pictures)). |
| A grey square | The thumbnail is on its way. |
| A cloud | The file's contents are online only (OneDrive, iCloud). Lightfolder does not download it. Choosing Open, or double-clicking a video, starts the program your computer uses, and that program downloads the file. |
| A picture with a small cloud in its corner | The file went online only after Lightfolder had made its thumbnail. The thumbnail is kept, and the cloud says the photo itself is no longer on this computer. Lightfolder finds this out from the mark the system keeps on the file, without opening it. |
| A crossed-out frame | The file could not be read as a picture: it is damaged, it is not really a picture, or it is one of the few kinds Lightfolder cannot show (see [Kinds of picture](#kinds-of-picture)). Rest the pointer on it for a note; a picture too large for this computer's memory says so (see below). Double-clicking it still opens the file in your computer's program for it, which may read what Lightfolder cannot. |
| A strip of film | No picture could be had from the video: it is damaged, or of a kind Lightfolder's video helper does not open (see [Video thumbnails and FFmpeg](#video-thumbnails-and-ffmpeg)). It may still play; double-click it to try. |

Things to try in the grid:

| To do this | Do this |
|---|---|
| Scroll | Use the mouse wheel, the touchpad, or the scroll bar. |
| Change the order | Pick from the **Sort** box: **Date taken** (oldest or newest first), **Name** (A to Z or Z to A), or **Size** (smallest or largest first). The app opens in date order, oldest first. Numbers in names are ordered the way a file manager orders them: `IMG_9` comes before `IMG_10`. |
| See a photo's details | Click it and look at the **Properties** panel on the right. |
| See a photo large | Double-click it, or press Enter or Space. It fills the window, fitted, with no white frame. Left and right move through the photos and videos you are looking at, Home and End jump, and Esc goes back to the same place in the grid. A kind of picture the window cannot show itself (an iPhone photo, a RAW file, and others) is prepared by Lightfolder at the size of the window. A video shows its thumbnail and a button, **Open in default player**. |
| Open the original file | Right-click it and choose **Open**. A double-click does this for a video. The original file opens in the program your computer uses for that kind of file, as it would from Explorer or Finder. If nothing on your computer opens that kind of file, your computer asks what to use, as it would there. |
| Open with another program | Right-click it and choose **Open with…**. Your computer's own Open With dialog opens. Closing that dialog changes nothing. |
| Rename one file | Select it and press F2, or right-click and choose **Rename…**. The ending stays as it is. A sentence says what will change, and nothing changes until you choose Rename. |
| Rename several files | Select them, right-click, and choose **Batch rename…**. A table shows each old name and the name it would get. A name that is already there, or that two files would share, is flagged and nothing is renamed until that is fixed. |
| Save a copy of a photo or video somewhere else | Right-click it and choose **Save image as…** (see below). |
| Find the file on your disk | Right-click it and choose **Show in Explorer** (**Show in Finder** on a Mac). The folder opens with the file selected. |
| Hide or show the panel | Click **Properties** at the top right. |
| Make the tiles bigger or smaller | Drag the **Size** slider at the bottom right. Tiles go from 48 pixels to 640. |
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

Details are read from JPEG, HEIC, AVIF, TIFF, PNG, WebP, JPEG XL and Photoshop pictures, from camera RAW files of the makers listed under [Kinds of picture](#kinds-of-picture), and from MP4, MOV and MKV videos. Older video formats such as AVI are listed and sorted by their modified date. Only a small part of each file is read, a few megabytes at the very most and usually far less, wherever in the file the details are kept; a file that would need more than that is sorted by its modified date as well, which is rare.

Other things this version does:

- It remembers the list between runs, and the window's size and position.
- It remembers how you left the window: the thumbnail size, the sort order, the folder list's layout, which folders of the tree were closed, whether the Properties panel was showing, and how hard background work may run (see below).
- Only one copy runs at a time. Opening Lightfolder while it is already open brings the open window to the front.
- If you close it in the middle of a scan, it finishes the scan the next time it opens.

What counts as a photo or video is decided by the end of the file's name (`.jpg`, `.heic`, `.png`, `.gif`, `.mp4`, `.mov`, camera raw files, and so on; the full lists are under [Kinds of picture](#kinds-of-picture) and [Video thumbnails and FFmpeg](#video-thumbnails-and-ffmpeg)). Hidden folders and files, and shortcuts that point at other folders, are skipped.

A thumbnail is at most 320 pixels on its longer side. If a photo or video is changed or replaced, its thumbnail is made again. 

**Very large pictures.** A picture of roughly 80 megapixels and up that is not a JPEG, such as a huge scan or a stitched panorama saved as TIFF or PNG, would need a great deal of memory to open whole. Lightfolder makes its thumbnail all the same, carefully:

- A PNG or TIFF is read a little at a time, each part shrunk and forgotten before the next, so even a picture of several hundred megapixels needs little memory. Nearly all giant pictures are of these two kinds.
- One that cannot be read that way (a TIFF stored as a single block, a BMP, a WebP) is opened whole if that takes no more than the memory limit: a quarter of the memory installed in the computer at most (4 GB on a computer with 16 GB, a picture of about a billion pixels), and less when Settings says so. Memory use rises while it is open and falls back afterwards.
- Large pictures are opened one at a time, never two together.
- One that would take more than that gets the crossed-out frame, and resting the pointer on it says that it is too large for the memory limit and that the file itself is fine. It is remembered, so it is not tried every time, and tried again when the limit is higher (a larger choice in Settings, or a computer with more memory).

The less common kinds keep to the same limit, each in its own way. A Photoshop file is read a row at a time, like a PNG, so its size does not matter. A camera RAW file's stored photo is a JPEG and is read small. A JPEG XL picture has to be opened whole and takes a good deal of memory while it is open (about 40 bytes for every pixel, so half a gigabyte for a 12-megapixel photo); it is opened if that fits in the limit, one at a time when large. The video helper, which opens iPhone photos, is told how large a picture it may open, and all the copies of it running at one moment are together kept within the same limit.

**Settings**, at the bottom of the window next to About, is where that limit is chosen, and how many processors thumbnail making, scans, and reading details may use at once. A new window uses 2 processors (1 on a computer with only one or two) and 512 MB, or less when the computer has less to spare. Those three jobs share the processors, so they do not each take the whole computer. The photo on screen still has one thread of its own, so the grid does not wait behind the rest of the library. Photos on screen, then the ones just off it, then the folder being looked at, are done before the rest of the library. Raising either slider uses more of the computer; lowering it does the opposite. **No limits** turns both caps off, so indexing and thumbnails use the whole computer; that order stays, and the sliders are there again when limits are turned back on. A picture that would take more memory than the limit says is left unopened, and the file itself is not changed. Online-only files are still never downloaded. The choice, including No limits, is remembered for next time.

On a Mac running macOS 12 or 13, iCloud photos that are online only do not appear in the list at all, because those versions of macOS keep them as hidden stand-in files. They appear once downloaded. On macOS 14 and later they should be listed with a cloud; that has not yet been tried on a real iCloud folder.

### Kinds of picture

Lightfolder aims to show every kind of photo and picture file it safely can, not only the common ones. A kind is left out only where reading it is truly hard or unsafe, and those are listed at the end of this section with the reason.

| Kind | File names end in | How it is shown |
|---|---|---|
| The everyday kinds | `.jpg` `.jpeg` `.jpe` `.jfif` `.jif` `.png` `.apng` `.gif` `.bmp` `.dib` `.tif` `.tiff` `.webp` | The picture itself. |
| iPhone photos (HEIC), the same from cameras (HEIF), and AVIF | `.heic` `.heif` `.hif` `.avif` `.heics` `.heifs` `.avifs` | The picture itself, turned and trimmed as the file says. These are stored the way video is, so the video helper opens them (see [Video thumbnails and FFmpeg](#video-thumbnails-and-ffmpeg)). |
| Camera RAW files | Canon `.cr2` `.cr3` `.crw`, Nikon `.nef` `.nrw`, Sony `.arw` `.srf` `.sr2` `.arq`, Adobe and phones `.dng`, Olympus `.orf` `.ori`, Panasonic and Leica `.rw2` `.rwl` `.raw`, Fujifilm `.raf`, Pentax `.pef`, Samsung `.srw`, Sigma `.x3f`, Hasselblad `.3fr` `.fff`, Phase One `.iiq`, Mamiya `.mef`, Leaf `.mos`, Epson `.erf`, Minolta `.mrw`, Kodak `.kdc` `.dcr`, GoPro `.gpr` | The photo the camera stored inside the file (see below). |
| JPEG XL | `.jxl` | The picture itself. |
| Photoshop | `.psd` `.psb` | The finished picture Photoshop keeps in the file beside the layers. |
| Two photos in one file, from cameras with two lenses | `.mpo` | The first of the two. |
| Icons | `.ico` | The largest picture in the file. |
| Kinds from other programs and other decades | `.tga` `.icb` `.vda` `.vst` `.pbm` `.pgm` `.ppm` `.pnm` `.pam` `.qoi` `.hdr` `.exr` | The picture itself. |
| JPEG 2000, and pictures from old paint programs, scanners, Macs, workstations, games and Kodak's Photo CD | `.jp2` `.j2k` `.jpf` `.jpx` `.j2c` `.jpc` `.pcx` `.sgi` `.ras` `.dpx` `.pict` `.pct` `.pcd` `.xbm` `.xpm` `.xwd` `.dds` | The picture itself, opened by the video helper. |
| Drawings | `.svg` `.pdf` | The drawing itself. A PDF shows its first page only. |

A file is judged by what is in it, not only by its name: a JPEG that someone renamed to `.heic` still gets its thumbnail.

**Drawings.** An SVG drawing and the first page of a PDF are drawn into the same kind of thumbnail as a photo, and the full-window view shows that same picture larger. The reader is never told where the file sits. An SVG cannot open a picture or a font the file names, and it does not use the network; a picture carried inside the file is shown when it is small, and text is set in the computer's own fonts. A PDF that points at another file does not open it. A password-protected PDF, and a file that cannot be drawn, shows the crossed-out frame. A smaller copy saved from one of these is a JPEG of that same picture. A drawing has no camera date, so it is sorted by the file's modified time. Illustrator (`.ai`) and PostScript (`.eps`) stay unlisted.

**Camera RAW files.** A RAW file holds what the camera's sensor recorded, which only the maker's own software turns into a finished photo. Beside it, the camera stores the photo as it saw it, as an ordinary JPEG; that is the picture you see on the back of the camera. Lightfolder shows that stored photo, turned the right way up, and never works on the sensor's record. The thumbnail therefore looks the way the camera made the photo look, and it is quick. This was tried on 259 sample files from over 200 camera models of every maker in the table, taken from [raw.pixls.us](https://raw.pixls.us), a public collection of RAW files; 231 gave a thumbnail. The ones that did not are listed below.

There is one exception. Some phones write a RAW file (DNG) with no stored photo in it at all. For those, and only those, Lightfolder makes a small picture from the sensor's record, which such files keep in a plain form. It is a fair likeness, but it will not match the phone's own photo: the phone brightens shadows and sharpens, and Lightfolder does not.

The Properties panel shows a RAW file's date taken, camera, lens and exposure settings like any photo's. A few older kinds say less than the rest: old Canon `.crw` files give the date and camera but not the exposure settings, and some Leaf, Sigma and Phase One files leave out a line or two.

**What takes longer.** An iPhone photo takes about ten times as long to open as a JPEG of the same size, because of the way it is stored; on the 4-processor machine this was developed on, 12-megapixel iPhone photos were made at about 19 a second, against about 140 for JPEGs. A JPEG XL picture of that size takes most of a second. RAW files are quick, about 280 a second, because the stored photo is small. Whatever is on screen still goes first.

**Without the video helper** (it is always installed with the app, so this only happens if its file has been removed), the kinds it opens keep a grey square, and every other kind gets its thumbnail as usual.

**Kinds that are listed but show the crossed-out frame.** Where the file holds a date and camera, the Properties panel still shows them.

- GoPro `.gpr`: the file holds no stored photo, and its sensor record is packed in GoPro's own way. (A GoPro saves an ordinary JPEG beside each one, and that is shown.)
- Kodak `.dcr` from its professional cameras of the early 2000s: the stored photo is packed in Kodak's own way.
- Very old RAW files from before cameras stored a photo in them: early Panasonic and Leica `.raw` files, and a few Minolta and Kodak models.
- "RAW" files made by add-on software for Canon compact cameras (CHDK): they are the sensor's numbers and nothing else, with no date or camera either.
- Phone DNG files that hold no stored photo and whose sensor record is packed rather than plain.

**Kinds that are not listed at all**, and why:

| Kind | Why it is left out |
|---|---|
| JPEG XR (`.jxr`, `.wdp`, `.hdp`), an older Microsoft kind | No safe reader exists: FFmpeg does not open it, and the only other reader is one Microsoft stopped looking after years ago. |
| Illustrator and PostScript drawings: `.ai`, `.eps` | They are instructions for drawing a page. SVG and PDF are shown; these two are not, because there is no reader for them that stays inside the file. |
| Working files of other paint programs: GIMP `.xcf`, Krita `.kra` and the like | They hold layers and no finished picture, so showing one means redoing the program's own work of combining them. |
| Pictures from telescopes and laboratories (FITS) | They hold measurements, not a picture ready to look at; what you would see depends on choices their own programs make. |
| Film scans in Kodak's Cineon kind (`.cin`) | FFmpeg does not open it. DPX, which took its place, is shown. |
| Black-and-white pictures from mobile phones of around 2000 (`.wbmp`), and scanned pages saved as JPEG 2000 documents (`.jpm`) | The helper could not open the sample files tried. |
| Kodak's `.k25` and `.dcs`, from the 1990s | No stored photo, and no sample files to test a reader on. |
| `.pfm` | The name is used both for a rare kind of picture from graphics research and for a kind of font file. |

### Moving pictures

An animated GIF plays in its tile, and so do animated WebP and PNG pictures. Within these limits, which keep a folder full of them from slowing the grid or filling memory:

- Only tiles on screen play, at most 12 at a time, and a tile starts once it has been on screen for a third of a second, so nothing starts while you scroll past.
- A picture plays if its file is no larger than 4 MB, it has no more pixels than a picture of 800 by 800, and it holds no more than 600 pictures. Anything larger shows its first picture, still, like any other photo.
- It plays at thumbnail size, in a loop, at the speed the file sets. A long one is played a little less sharp, and a very long one with some of its pictures left out, so that every one takes about the same small amount of memory.
- A file that is online only is not played: playing needs the file's contents, and Lightfolder does not download them.

How it works: Lightfolder does not hand the file to the window, which would open every picture in it at full size. The core reads the file once and lays its pictures out small, side by side, in one ordinary picture, a "film", of at most 2 megapixels. The window shows one part of the film after another, sliding it along behind an opening the size of the thumbnail; the film is an ordinary picture on the page, like the thumbnails. The films of the last 24 pictures played are kept in memory, so scrolling back is immediate; nothing is added to the thumbnail cache.

### Right-clicking a tile

Right-clicking a tile opens a menu. Open, Open with…, Rename, and Show in folder work on one photo or video at a time: with several selected they are greyed out.

| Item | What it does |
|---|---|
| **Open** | Opens the original file in the program your computer uses for it. A double-click does this for a video. A double-click on a photo opens the full-window view instead. |
| **Open with…** | Opens your computer's own Open With dialog. On Windows that is the Open with dialog. On a Mac it is the dialog that asks which application to use. Closing it changes nothing. Lightfolder does not list programs itself, and it does not open the file. |
| **Rename…** | Asks for a new name. The ending stays exactly as it is, and a name already there is refused. Notes kept beside the photo (`.xmp` and `.aae`) are renamed with it. Nothing changes until you choose Rename. |
| **Batch rename…** | Renames the selected files from one pattern (text, the date taken, a number, the original name). The table shows every old name and new name first. A clash is flagged and nothing is renamed until it is fixed. |
| **Move to new folder…** | Moves the selected files into a new folder. A sentence says where, and nothing moves until you choose Move. |
| **Split folder here** | Moves this photo and the ones after it into a new folder. |
| **Save image as…** (**Save video as…** for a video) | Opens your system's usual save dialog, starting with the file's own name. The copy is the original file, byte for byte, with its original date: the full photo, not the small thumbnail. |
| **Show in Explorer** (**Show in Finder** on a Mac) | Opens the folder the file is in, with the file selected. Nothing is opened or changed. |
| **Copy full path** | Copies the file's path. The file is not opened. With several tiles selected this is greyed out. |
| **Copy** | Copies the original files, so pasting into Explorer or Finder gets those files. One photo or video, or several selected. The files are not opened. A file that is online only is not downloaded; it is left out, and the message says so. |
| **Delete** | Sends the selected files to the Recycle Bin or Trash, after a sentence says how many. Undo does not bring them back; restore them from the bin. On a drive with no bin, nothing is deleted. |
| **Rotate right** / **Rotate left** | Turns the selected photos a quarter turn. A camera JPEG has its orientation note changed and nothing else. Every other photo is left untouched and the turn is remembered. A video is not turned. Nothing changes until you choose Turn. |
| **Export…** | Writes a smaller JPEG copy of each selected photo into a folder you pick. You choose the longest side and the quality. An ordinary video is skipped. A Live Photo's `.mov` (a still with the same name beside it, or any `.mov` of at most 8 seconds) is saved as a JPEG of a frame you choose: the window shows the movie and a slider, starting on the opening frame. When the still is selected as well, that frame is the copy that is saved. A name already there is left. The originals are not changed. A file that is online only is not opened. |
| **Undo** | Puts the latest move or rename back. |

### Finding duplicates

Find duplicates is in the top bar. It looks at the open folder, or the whole library when All photos is open. A duplicate is a file with exactly the same contents. The list shows each set, marks one copy keep, and lets you tick the others. Move ticked to Recycle Bin or Trash sends only those, and refuses to take every copy in a set. Hidden files, offline folders, and online-only files are skipped, and an online-only file is never downloaded.

Saving a copy follows the rules the plan sets for anything that writes files:

- **The original is only read.** It is never moved, renamed, or changed.
- **A file is replaced only when you say yes.** If a file with the name you chose is already there, the save dialog asks. Yes replaces that one file with the copy. A folder, a link, and the original itself are never replaced. With several tiles selected, "Save the selected as…" copies each one into a folder you pick, and a name already in that folder is skipped. A bar shows how far the copy has got, and Cancel stops it.
- **A half-written copy never carries the name you chose.** The copy is first written under a temporary name ending in `.lightfolder-unfinished`, then read back and compared with the original byte for byte, and only then given its name. If the disk is full, the folder may not be written to, or the copy does not match, the temporary file is removed and a message says what went wrong. Should the computer lose power in the middle, the temporary file is what is left behind; it can be deleted.
- **The copy keeps the original's kind.** If you type a name without its ending, or with a different one, the original's ending is added, so a copy of `IMG_2041.jpg` saved as `holiday` becomes `holiday.jpg`.
- **A file that is online only is not downloaded.** The message says it is online only, and nothing is saved.

A large video takes a while to copy and check. The top of the grid says "Saving a copy of …" while it does, and where the copy went when it is done.

The installed app has none of a web browser's own menus and shortcuts. Lightfolder's window is drawn by the web engine built into your system, which would otherwise offer its own right-click menu (whose "Save image as" saves the small thumbnail), and act on keys such as F5 (reload), Ctrl+P (print), Ctrl+F (find), and Ctrl with plus or minus (zoom). These are switched off in the installed app, in `src/browserLeftovers.ts`. They stay on when working on the code, where the web engine's menu is how its inspector is opened.

### Video thumbnails and FFmpeg

Videos are opened by [FFmpeg](https://ffmpeg.org), the free program that most video software is built on. A small copy of it is installed with Lightfolder as a separate helper program, `lightfolder-ffmpeg`, next to Lightfolder's own program. Lightfolder starts it once for each video, takes one picture from it, and it closes again. Two videos are worked on at a time, each for at most 15 seconds, so a damaged or enormous video cannot hold up the rest, and photos never wait for videos.

The same helper opens a few kinds of still picture: iPhone photos (HEIC) and AVIF, which are stored the way video is, and the older kinds named in the last row of the table under [Kinds of picture](#kinds-of-picture). These do not share the two video workers; they are made alongside the other photos, as many at a time as the computer has processors to spare and memory for.

The helper is built to understand as many kinds of video as it can, rather than only the common ones: every kind of video FFmpeg can open by itself, in every kind of file it can read. That covers what cameras and phones have made over the years (MP4 and MOV with H.264 or HEVC, AVI, WMV, MPG, MTS and M2TS from camcorders, MKV, WebM, 3GP) and the older and rarer kinds as well: Flash video (FLV, F4V), RealVideo (RM, RMVB), DivX, Ogg video (OGV, OGM), DVD files (VOB), television recordings (WTV and M2T), DV tapes, camcorder TOD files, and professional MXF. Files ending `.ts` or `.mod` are not listed: those endings are also used for program code and an old music format. **AV1**, the newest kind of web video, is opened by a second free project built into the helper, [dav1d](https://code.videolan.org/videolan/dav1d) from VideoLAN.

What it still does not do, and why:

- **Kinds of video that only work with one maker's hardware** (the readers FFmpeg has for particular phone and computer chips). The helper has to give the same answer on every computer.
- **A few rare kinds that FFmpeg cannot open by itself**, each of which would need another project's code built into the helper as dav1d is: AVS2 and AVS3 (Chinese television standards), and JPEG XS and JPEG XL used as video. None is something a camera, phone or download program saves. AVS2's reader is under the GPL, so it could not be included in any case; the others can be added if they ever turn up.
- **Anything FFmpeg offers only under the GPL or as "nonfree".** Apart from AVS2 above, those are parts for writing video, for reading a DVD disc as a disc (the VOB files copied from one are read), and for a few sound formats, none of which Lightfolder uses. The build stops if one were to be included.
- **Files that are a list of other files or of web addresses** rather than a video (playlists such as M3U8). The helper cannot open anything by name, on purpose.
- **HDR video** (some recent phones) gets a thumbnail, but its colours will probably look washed out. It is tried on a small made-up video stored the way phones store HDR, with ten bits for each colour, not yet on one from a real phone. (Until this version such videos got no thumbnail at all; they are tried again by themselves after the update.)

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
- **The core** does the real work: scanning folders, keeping the index, reading each file's details, making thumbnails, and moving or renaming a file when you confirm it. It is written in Rust, a fast language that produces a normal program. It lives in `src-tauri/`.

A third, separate program ships beside them: the video helper, a small copy of FFmpeg that the core starts to get a picture out of a video, an iPhone photo, or one of a few older kinds of picture (see [Video thumbnails and FFmpeg](#video-thumbnails-and-ffmpeg)).

The UI never touches your disk. It can only ask the core to do the things on one short list, which is kept in `src/core.ts` (the UI's side) and `src-tauri/src/commands.rs` (the core's side). Today the list has thirty-nine entries: "what is your name and version?", "what is in the library?", "let the user pick a folder and add it", "watch this folder or scan it once", "list this folder again now", "star or unstar these items", "hide or show these items", "hide or show this folder", "forget this folder", "which items are in this view, in this order?", "what dates does this view cover?", "what are the names of these items?", "these tiles are on screen; what should each show?", "how is this moving picture laid out as a film?", "what is known about this item?", "how was the window left last time?", "remember this about the window", "open this photo or video in the program the computer uses for it", "open this page in the web browser", "let the user pick where to save a copy of this item, and save it", "save these selected items into a folder", "stop the copy that is being written", "show this item in the file manager", "what would this move do?", "move these files", "put the last move back", "what would this rename do?", "rename this file", "open this photo or video with a program from the system's list", "what would this delete do?", "delete these files", "what would this batch rename do?", "rename these files", "what would this turn do?", "turn these photos", "export smaller copies of these photos", "find identical files", "stop that search", and "move these duplicate copies to the bin". A move, split, merge, rename, or delete names items and folders by their numbers in the index, and nothing is changed until that sentence has been shown and confirmed. The ones that open, save, or show a file are kept narrow: a photo or video is named by its number in the index, never by a file path, the place a copy goes is chosen by you in the system's save dialog and never by the window, and the only pages are the two links in the About box. The core also tells the UI whenever the library changes, when a thumbnail for a tile on screen is ready, how far the thumbnail work and the reading of details have got, and how far a copy has got.

The index is a [SQLite](https://www.sqlite.org) database, a widely used format that stores tables in a single file.

The grid stays fast with any number of items because it never builds more than the tiles you can see, plus a few rows above and below. For a view of 50,000 items the core hands over 50,000 plain numbers in order, and the UI asks for names only for the few dozen tiles on screen.

Thumbnails work the same way. The UI tells the core which tiles are on screen and which are just off it. The core makes those first, then the rest of the open folder, then every other folder, newest first, using all of the computer's processors but one. Each finished thumbnail can be shown at once: the window loads it from an internal address (`thumb://`) that only the core answers. The film of a moving picture is loaded the same way, from `anim://`. It is written into the cache file just afterwards, many at a time, so a disk that pauses for a few seconds (a busy or slow one does) holds up the writing but not the tiles on screen. If the writing falls well behind, the background work waits for it, and thumbnails not yet written when Lightfolder closes are simply made again next time. A camera JPEG is never opened at full size: the format lets it be read at an eighth of its size, which is many times quicker.

Details (date taken, camera, and so on) are read by the same kind of queue: the tiles on screen first, then the open folder, then everything else. Only a small part of each file is read, a few megabytes at the very most and usually far less, with [nom-exif](https://crates.io/crates/nom-exif), an existing library that needs nothing extra installed. Camera RAW files are the exception: that library follows only a few makers' layouts, so Lightfolder reads a RAW file's tables itself, the same tables that say where the stored photo is. What is read is saved in the index, so a file is read once and again only if it changes.

The less common kinds of picture each have their reader. iPhone photos (HEIC) and AVIF go to the video helper: the core reads the file's opening tables to learn the photo's size, which way up it goes, and whether it keeps a small copy of itself, and asks the helper for the small copy when there is one large enough, or else for the photo's parts put together. JPEG XL is read by [jxl-oxide](https://crates.io/crates/jxl-oxide), an existing library written in Rust. Photoshop files and camera RAW files are read by Lightfolder's own code, which only has to find a picture already stored in the file. SVG drawings are drawn by [resvg](https://crates.io/crates/resvg), and the first page of a PDF by [hayro](https://crates.io/crates/hayro), both existing libraries written in Rust. Neither is given the file's name, and both are set so a file cannot send them to another file or to the network. Like every other reader, these are handed files that passed the online-only check below, and are tested on damaged and cut-short files.

Video thumbnails go through the same queue as photos but have two workers of their own, so that slow videos never keep photos waiting. For each video the core opens the file, starts the helper with the open file as its input, asks for the picture nearest a tenth of the way in, shrunk to thumbnail size, and reads it back. If the video has no picture there, it takes the opening one instead. The helper also reports how long the video lasts, which is kept for the tile's label when the file's own details do not say (AVI, WMV and camcorder files do not).

Every time the core opens a photo or video, for a thumbnail or for its details, it goes through one small piece of code (`disk.rs`) that first checks whether the file's contents are on this computer, and refuses if they are not. That is what keeps online-only files from being downloaded. The video helper is given files that passed that check and cannot open any other; on a Mac it is also started with the system's own switch that forbids a program from fetching online-only files.

| Path | What it is |
|---|---|
| `src/` | The UI. `App.tsx` is the window's contents, `FolderList.tsx` is the list on the left, `folderViews.ts` works out its two layouts (by date and as a tree) and which of its rows are in view, since only those are drawn, and `Grid.tsx` is the grid. `gridLayout.ts` works out where each tile goes, `selection.ts` keeps track of what is selected, `useThumbnails.ts` asks the core for the thumbnails of the tiles on screen, `Film.tsx` plays a moving picture in its tile and `animations.ts` decides which tiles may play, `timeLeft.ts` works out the "about 10 minutes left", `settings.ts` remembers how the window was left, `TileMenu.tsx` is the menu a right-click on a tile opens, `browserLeftovers.ts` switches off the web engine's own menus and shortcuts in the installed app, `PropertiesPanel.tsx` is the panel on the right, `SettingsDialog.tsx` is the Settings box for how hard background work may run, `AboutDialog.tsx` is the About box, with the FFmpeg, dav1d and other open-source licences it shows in `licences/`, and `format.ts` writes sizes, dates and exposure settings the way people read them. Files ending in `.test.ts` or `.test.tsx` are the tests. |
| `src-tauri/src/` | The part of the core that talks to the window. `commands.rs` holds what the UI may ask for, with its tests, and `reveal.rs` shows a file in Explorer or Finder. |
| `src-tauri/core/` | The part of the core that does the work, kept separate so it can be tested and timed without opening a window. `listing.rs` reads one folder, `scanner.rs` walks a whole folder tree, `index.rs` is the index file, `library.rs` ties them together, and `views.rs` answers "which items, in what order?". `disk.rs` is the only place a photo is opened, and where online-only files are turned away. `media.rs` lists which file names count as photos and videos. `stills/` tells one kind of still picture from another by its contents and holds the readers for the less common kinds: `heif.rs` reads an iPhone photo's tables, `raw.rs` finds the photo stored in a camera RAW file, with the camera's notes in `raw/notes.rs` and the phone-DNG exception in `raw/sensor.rs`, and `psd.rs` reads Photoshop files. `copy.rs` saves an exact copy of a file without ever replacing another. `settings.rs` keeps how the window was left, and `memory.rs` asks the system how much memory the computer has. |
| `src-tauri/core/src/thumbs/` | Thumbnails. `picture.rs` turns one photo into a thumbnail, whatever its kind, and keeps to the memory limits, `quick_jpeg.rs` is the fast way of reading camera JPEGs, `giant.rs` reads a very large PNG or TIFF a little at a time, `animation.rs` tells a moving picture from a still one and makes its film, `video.rs` gets a picture out of a video, or out of a still picture of the helper's kinds, by running the video helper, `cache.rs` is the cache file, and `mod.rs` is the queue that decides what to make next. |
| `scripts/ffmpeg/build.sh` | Builds the video helper from FFmpeg's and dav1d's source, and says which kinds of video and picture are left out. |
| `src-tauri/binaries/` | Where that script puts the helper. Not kept in the code's history; the automatic build makes it. |
| `src-tauri/core/src/metadata/` | Details. `read.rs` reads one file's date, camera and so on, and `mod.rs` is the queue that decides what to read next and saves the results in the index. |
| `src-tauri/core/assets/` | Small pictures and videos used by the tests and the test-library maker. Those in `details/` carry camera details written by other programs (ExifTool, FFmpeg), so the tests check Lightfolder against files it did not make itself. Those in `videos/` are short videos of each kind the helper must open, made with a full FFmpeg by the script beside them, those in `pictures/` are a small moving GIF, WebP and PNG, those in `stills/` are small pictures of the less common kinds (HEIC, AVIF, JPEG XL, Photoshop and the older ones), made by the script beside them, and those in `library/` are the iPhone photos the test-library maker copies, among them one of full size, 12 megapixels, for measuring speed. The RAW files the tests use are put together by the tests themselves, in each maker's layout. |
| `src-tauri/core/src/bin/` | Five small helper programs: one makes a large test library, one times a scan, one times the core's answers for the grid, one times reading details, and one times thumbnails. See [Measuring speed](#measuring-speed). |
| `src-tauri/tauri.conf.json` | App settings: name, window size, and how the installers are built. |
| `src-tauri/icons/` | The app icon: a cream L on a teal tile, the foot of the L a beam of light. `source.svg` is the drawing the other files were made from, and the About box shows the same drawing. |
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
| Windows installer | Windows | Runs the core's tests, measures the core's speed (scanning, the grid's answers, reading details, and thumbnails, at 50,000 and 200,000 files, and thumbnails of full-size iPhone photos and RAW files), builds the `.exe` installer, installs it, and opens the app. Fails unless a Lightfolder window appears, a second copy refuses to open, and the video helper was installed beside the app and runs. Then it marks some photos of a 50,000-item library as online only, iPhone photos and RAW files among them, opens the installed app on it, takes a screenshot of the grid, checks that every one of the library's real videos (about 4,500), iPhone photos (about 3,600), RAW files, and AVIF, JPEG XL and Photoshop pictures got a thumbnail, and that none of the ones marked online only did, pages down 2,000 times, and reports how much memory the app is using along the way. Last, it right-clicks a tile and uses both items of the menu: Explorer must open with that file selected, and the saved copy must be identical to the original; saving again under a name that is taken, and answering "yes" to Windows's question, must leave the file that was there untouched. It double-clicks the tile: the photo must open in Lightfolder and no other program may start. It then chooses Open from the menu: a program must start that is handed the original file, the same program that starts when the file is opened the way Explorer opens it. It then presses the keys a web browser would act on, and keeps a picture of every step. |
| Mac installer | Mac | The same, building the `.dmg` for both Apple Silicon and Intel Macs, with the video helper built on the Mac for both as well. (A Mac offers no way to mark a file as online only for a test, so that part is Windows only. On a Mac the right-click steps fail the build only if no Finder window opens; a Mac's save dialog does not reliably take typing from a script, so the saved copy is compared when the dialog could be driven and reported as not tried when it could not. The double-click fails the build if another app opens. Open, the first menu item, fails the build unless a window of another app opens, and, where Finder said which file the tile is, unless it is the app the Mac opens that file with.) |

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

The first command creates a new folder holding 50,000 small photos and videos (about 400 MB on disk) spread over 250 folders, plus a few files that must not be counted. The mix is about what a family library holds: mostly JPEGs, about one in fourteen an iPhone photo (HEIC), one in twenty a camera RAW file (Canon, Nikon, Sony and DNG), some PNG, TIFF and WebP, a handful of AVIF, JPEG XL and Photoshop files, and one in ten a video. All the pictures are real ones, about a hundred different simple landscapes the size of a thumbnail, so the grid has something to show; one JPEG in 400 is damaged on purpose. A RAW file is laid out as a camera lays it out, with the camera's notes and a stored photo to show. The iPhone photos are six scenes made beforehand (upright, on either side, with and without a small copy), each given its own notes. The JPEG, HEIC and RAW files carry the details a camera writes (date taken, one of five cameras, lens, exposure settings, and for the phone a GPS position), so there is something to read and sort by. The MP4 and MOV files are real videos of the simplest kind, each a dark opening picture followed by one still landscape, with a recording date and a length; the AVI and MTS files hold no video, to stand for the ones that cannot be opened. It refuses to write into a folder that already has anything in it. Add `--files 200000` for a library of the size every speed target must hold at (about 1.6 GB).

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
npm run thumbnail-benchmark -- stills --video-helper src-tauri/binaries/<the helper's file>
```

The pictures in the test library are far smaller than real photos, so `camera` makes its own: 600 photos of 12 megapixels with the fine detail and grain of a real camera picture, in a scratch folder that it deletes afterwards. It times a screenful of 60, then the same screenful again, then the rest in the background, and prints the size of the cache and the most memory used. `library` makes every thumbnail for an existing folder, such as the test library, while asking for screenfuls all through it as scrolling does. That measures the queue and the cache at full size: 50,000 or 200,000 files. It also prints how long a screenful typically took and the five slowest, the longest any one thumbnail spent on each step, and how far the writing of the cache file fell behind, which is what to read when a screenful was slow.

Add `--video-helper src-tauri/binaries/<the helper's file>` to `library` to have the folder's videos and iPhone photos made too; without it they are left alone, and the count at the end says how many. Those videos and photos are tiny, so that measures starting the helper thousands of times, not reading real video. `videos` measures that: it makes 200 copies of a one-second Full HD video of the kind a phone records and times their thumbnails, two at a time. The plan sets no target for videos.

`stills` does the same for the two kinds of photo that are not opened like a JPEG: 300 copies of a 12-megapixel iPhone photo, stored as an iPhone stores it (in 48 parts), and 300 RAW files with a stored photo of the size cameras keep. For each it times one alone, a screenful of 60, and the rest in the background. It prints the speeds and sets no pass mark: the plan's 100 a second was set for JPEGs, and an iPhone photo is several times more work to open.

How fast thumbnails are made depends mostly on how many processors the computer has. On the 4-processor machine this was developed on, 12-megapixel photos were made at about 140 a second and 24-megapixel ones at about 80, Full HD videos at about 25 a second, 12-megapixel iPhone photos at about 19 a second (a screenful of 60 in about 3 seconds), and RAW files at about 280 a second. Real videos will be slower than that test video, 4K ones several times slower, because there is more to read in each picture; that has not been measured on a real library.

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
