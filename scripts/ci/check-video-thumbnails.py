#!/usr/bin/env python3
"""Checks that the installed app gave the pretend library's videos thumbnails.

    check-video-thumbnails.py <index.db> <thumbs.db> [--wait-seconds 600]

Used by the smoke tests in this folder, while the app is open. It reads the
app's index (which files are videos) and its thumbnail cache (which have a
thumbnail), waiting until every video has been dealt with.

The pretend library's MP4 and MOV videos are real videos and must each get
a thumbnail. Its AVI and MTS files hold no video, and must each be
remembered as one that could not be opened.

Prints one line for the build's summary and fails if anything is wrong.
"""

import pathlib
import sqlite3
import sys
import time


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

    problems = []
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
