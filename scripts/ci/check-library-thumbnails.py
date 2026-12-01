#!/usr/bin/env python3
"""Checks that the installed app gave the pretend library's videos, iPhone
photos and camera RAW files thumbnails.

    check-library-thumbnails.py <index.db> <thumbs.db> [--wait-seconds 600]

Used by the smoke tests in this folder, while the app is open. It reads the
app's index (which files there are) and its thumbnail cache (which have a
thumbnail), waiting until every video has been dealt with.

The pretend library's MP4 and MOV videos are real videos and must each get
a thumbnail. Its AVI and MTS files hold no video, and must each be
remembered as one that could not be opened.

Its iPhone photos (HEIC), camera RAW files (CR2, NEF, ARW, DNG) and
pictures of the less common kinds (AVIF, JPEG XL, Photoshop) are real too,
and must each get a thumbnail. The one exception: a file marked "online
only" (the Windows test marks some) must have none, because the app must
never open such a file.

Prints two lines for the build's summary and fails if anything is wrong.
"""

import os
import pathlib
import sqlite3
import sys
import time

# The kinds of still picture that had no thumbnail before milestone 7, and
# what each is called in the summary.
NEWER_STILLS = {
    ".heic": "iPhone photos (HEIC)",
    ".cr2": "camera RAW files",
    ".nef": "camera RAW files",
    ".arw": "camera RAW files",
    ".dng": "camera RAW files",
    ".avif": "AVIF, JPEG XL and Photoshop pictures",
    ".jxl": "AVIF, JPEG XL and Photoshop pictures",
    ".psd": "AVIF, JPEG XL and Photoshop pictures",
}
# Windows' mark for a file whose contents are not on this computer.
ONLINE_ONLY = 0x1000


def is_online_only(path):
    """Whether a file carries Windows' "online only" mark."""
    try:
        return bool(getattr(os.stat(path), "st_file_attributes", 0) & ONLINE_ONLY)
    except OSError:
        return False


def check_stills(index, thumbs):
    """The summary line for the newer kinds of still picture, and what is
    wrong, if anything."""
    stills = [
        (number, name, os.path.join(library, *below.split("/"), name) if below else os.path.join(library, name))
        for number, name, below, library in read(
            index,
            "SELECT items.id, items.name, folders.rel_path, library_folders.path "
            "FROM items JOIN folders ON folders.id = items.folder_id "
            "JOIN library_folders ON library_folders.id = folders.library_folder_id "
            "WHERE items.kind = 0",
        )
        if os.path.splitext(name)[1].lower() in NEWER_STILLS
    ]
    if not stills:
        return "", ["the index holds no iPhone photos or camera RAW files"]
    have = {number for number, ok in read(thumbs, "SELECT item_id, ok FROM thumbs") if ok}

    counts = {}
    without = []
    opened = []
    online_only = 0
    for number, name, path in stills:
        kind = NEWER_STILLS[os.path.splitext(name)[1].lower()]
        made, total = counts.get(kind, (0, 0))
        if is_online_only(path):
            online_only += 1
            if number in have:
                opened.append(name)
            continue
        counts[kind] = (made + (number in have), total + 1)
        if number not in have:
            without.append(name)

    line = "Thumbnails of the newer kinds of picture: " + "; ".join(
        f"{made:,} of {total:,} {kind} have one" for kind, (made, total) in counts.items()
    )
    if online_only:
        line += (
            f"; {online_only:,} more were marked online only, and "
            f"{len(opened):,} of those were given a thumbnail (there must be none)"
        )
    problems = []
    if without:
        problems.append(
            f"{len(without)} iPhone photos, RAW files or other pictures got no "
            f"thumbnail, such as {without[0]}"
        )
    if opened:
        problems.append(
            f"{len(opened)} files marked online only were opened, such as {opened[0]}"
        )
    return line, problems


def read(database, query):
    """Rows from a database the app has open, without changing it."""
    address = pathlib.Path(database).resolve().as_uri() + "?mode=ro"
    for attempt in range(10):
        try:
            connection = sqlite3.connect(address, uri=True, timeout=10)
            try:
                return connection.execute(query).fetchall()
            finally:
                connection.close()
        except sqlite3.OperationalError:
            if attempt == 9:
                raise
            time.sleep(1)


def main():
    arguments = sys.argv[1:]
    wait_seconds = 600
    if "--wait-seconds" in arguments:
        at = arguments.index("--wait-seconds")
        wait_seconds = int(arguments[at + 1])
        del arguments[at : at + 2]
    if len(arguments) != 2:
        sys.exit(__doc__)
    index, thumbs = arguments

    videos = dict(read(index, "SELECT id, name FROM items WHERE kind = 1"))
    if not videos:
        sys.exit("error: the index holds no videos")
    real = {
        number
        for number, name in videos.items()
        if name.lower().endswith((".mp4", ".mov"))
    }

    started = time.time()
    while True:
        made = {
            number: ok
            for number, ok in read(thumbs, "SELECT item_id, ok FROM thumbs")
            if number in videos
        }
        if len(made) == len(videos) or time.time() - started > wait_seconds:
            break
        time.sleep(5)

    have = sum(1 for ok in made.values() if ok)
    failed = len(made) - have
    waiting = len(videos) - len(made)
    print(
        f"Video thumbnails: {have:,} of {len(videos):,} videos have one; "
        f"{failed:,} could not be opened (the pretend AVI and MTS files, "
        f"which hold no video); "
        + (
            f"{waiting:,} were still waiting after "
            f"{time.time() - started:.0f} seconds of checking"
            if waiting
            else "none are left waiting"
        )
    )

    # The stills are made before the videos are finished: the videos have
    # threads of their own and are the slower.
    stills_line, problems = check_stills(index, thumbs)
    if stills_line:
        print(stills_line)
    if waiting:
        problems.append(f"{waiting} videos were never dealt with")
    without = [videos[number] for number in real if not made.get(number)]
    if without and not waiting:
        problems.append(
            f"{len(without)} real videos got no thumbnail, such as {without[0]}"
        )
    surprising = [
        videos[number] for number, ok in made.items() if ok and number not in real
    ]
    if surprising:
        problems.append(
            f"{len(surprising)} files that hold no video got a thumbnail, "
            f"such as {surprising[0]}"
        )
    if problems:
        sys.exit("error: " + "; ".join(problems))


if __name__ == "__main__":
    main()
