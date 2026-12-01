#!/usr/bin/env python3
"""Puts HEVC pictures into a HEIC file the way phones and cameras do.

    make-heic.py out.heic --main a.mp4 [b.mp4 ...] [options]

Each picture is given as an MP4 file holding one HEVC frame (ffmpeg makes
those); this takes the frame and its settings out and writes them as the
items of a HEIC file.

    --grid COLUMNS WIDTH HEIGHT   the main pictures are the parts of one
                                  picture of WIDTH by HEIGHT, as an iPhone
                                  stores its photos
    --main-size WIDTH HEIGHT      the size the file gives for a main picture
                                  stored whole, if smaller than it is stored
    --turns N                     quarter turns anticlockwise for showing
    --small small.mp4 WIDTH HEIGHT
                                  a small copy of the picture, and the size
                                  the file gives for it (cameras store it
                                  padded to a larger size)
    --notes notes.bin             the camera's notes: a TIFF file

Only what Lightfolder's tests need is written. This is how the test files
were made; they are kept in the repository.
"""
import struct
import sys


def box(name, contents):
    return struct.pack(">I", 8 + len(contents)) + name + contents


def full(name, version, flags, contents):
    return box(name, bytes([version]) + flags.to_bytes(3, "big") + contents)


def boxes_in(data, start, end):
    at = start
    while at + 8 <= end:
        length, name = struct.unpack(">I4s", data[at:at + 8])
        if length < 8:
            return
        yield name, at + 8, at + length
        at += length


def find(data, path, start=0, end=None):
    """The contents of the box at `path`, a list of names, as (start, end)."""
    end = len(data) if end is None else end
    for name, inner, stop in boxes_in(data, start, end):
        if name == path[0]:
            if len(path) == 1:
                return inner, stop
            # Boxes that hold a few bytes of their own before their children.
            lead = {b"stsd": 8}.get(name, 0)
            if name in (b"hvc1", b"hev1"):
                lead = 78
            return find(data, path[1:], inner + lead, stop)
    raise SystemExit("no %r box" % path[0])


def frame_of(path):
    """One HEVC frame from an MP4 file: its settings, its bytes, its size."""
    data = open(path, "rb").read()
    table = [b"moov", b"trak", b"mdia", b"minf", b"stbl"]
    start, end = find(data, table + [b"stsd"])
    entry = None
    for name, inner, stop in boxes_in(data, start + 8, end):
        if name in (b"hvc1", b"hev1"):
            entry = (name, inner, stop)
    if entry is None:
        raise SystemExit(path + " holds no HEVC picture")
    name, inner, stop = entry
    width, height = struct.unpack(">HH", data[inner + 24:inner + 28])
    start, end = find(data, [name, b"hvcC"], inner - 8, stop)
    settings = data[start:end]
    start, _ = find(data, table + [b"stsz"])
    size, count = struct.unpack(">II", data[start + 4:start + 12])
    if size == 0:
        size = struct.unpack(">I", data[start + 12:start + 16])[0]
    start, _ = find(data, table + [b"stco"])
    offset = struct.unpack(">I", data[start + 8:start + 12])[0]
    return settings, data[offset:offset + size], width, height


def main():
    arguments = sys.argv[1:]
    out = arguments.pop(0)
    mains, grid, main_size, turns, small, notes = [], None, None, 0, None, None
    while arguments:
        word = arguments.pop(0)
        if word == "--main":
            while arguments and not arguments[0].startswith("--"):
                mains.append(frame_of(arguments.pop(0)))
        elif word == "--grid":
            grid = tuple(int(arguments.pop(0)) for _ in range(3))
        elif word == "--main-size":
            main_size = tuple(int(arguments.pop(0)) for _ in range(2))
        elif word == "--turns":
            turns = int(arguments.pop(0))
        elif word == "--small":
            small = (frame_of(arguments.pop(0)), int(arguments.pop(0)), int(arguments.pop(0)))
        elif word == "--notes":
            notes = open(arguments.pop(0), "rb").read()
        else:
            raise SystemExit("unknown option " + word)

    # The items: (number, kind, bytes kept in the "mdat" box or None,
    # bytes kept inside the tables or None).
    items = []
    # What is said about pictures, and which of it applies to which item.
    said, applies = [], {}

    def say(item, contents):
        if contents not in said:
            said.append(contents)
        applies.setdefault(item, []).append(said.index(contents) + 1)

    def size(width, height):
        return full(b"ispe", 0, 0, struct.pack(">II", width, height))

    number = 0
    for settings, frame, width, height in mains:
        number += 1
        items.append((number, b"hvc1", frame, None))
        say(number, box(b"hvcC", settings))
        say(number, size(*(main_size if main_size and not grid else (width, height))))
    references = []
    if grid:
        columns, width, height = grid
        rows = len(mains) // columns
        number += 1
        primary = number
        described = struct.pack(">BBBBHH", 0, 0, rows - 1, columns - 1, width, height)
        items.append((primary, b"grid", None, described))
        say(primary, size(width, height))
        references.append(box(b"dimg", struct.pack(">HH", primary, len(mains))
                              + b"".join(struct.pack(">H", part + 1) for part in range(len(mains)))))
    else:
        primary = 1
    turned = box(b"irot", bytes([turns]))
    if turns:
        say(primary, turned)
    if small:
        (settings, frame, _, _), width, height = small
        number += 1
        items.append((number, b"hvc1", frame, None))
        say(number, box(b"hvcC", settings))
        say(number, size(width, height))
        if turns:
            say(number, turned)
        references.append(box(b"thmb", struct.pack(">HHH", number, 1, primary)))
    if notes:
        number += 1
        # Four bytes that say how far on the notes start, then "Exif".
        items.append((number, b"Exif", struct.pack(">I", 6) + b"Exif\0\0" + notes, None))
        references.append(box(b"cdsc", struct.pack(">HHH", number, 1, primary)))

    def tables(first_place):
        place, inside, where = first_place, b"", []
        for item, kind, outside, kept in items:
            if kept is not None:
                where.append(struct.pack(">HHHHII", item, 1, 0, 1, len(inside), len(kept)))
                inside += kept
            else:
                where.append(struct.pack(">HHHHII", item, 0, 0, 1, place, len(outside)))
                place += len(outside)
        parts = [
            full(b"hdlr", 0, 0, struct.pack(">I4s", 0, b"pict") + bytes(12) + b"\0"),
            full(b"pitm", 0, 0, struct.pack(">H", primary)),
            full(b"iloc", 1, 0, struct.pack(">BBH", 0x44, 0x00, len(items)) + b"".join(where)),
            full(b"iinf", 0, 0, struct.pack(">H", len(items)) + b"".join(
                full(b"infe", 2, 1 if kind == b"hvc1" and grid and item <= len(mains) else 0,
                     struct.pack(">HH4s", item, 0, kind) + b"\0")
                for item, kind, _, _ in items)),
        ]
        if references:
            parts.append(full(b"iref", 0, 0, b"".join(references)))
        parts.append(box(b"iprp", box(b"ipco", b"".join(said)) + full(
            b"ipma", 0, 0, struct.pack(">I", len(applies)) + b"".join(
                struct.pack(">HB", item, len(places)) + bytes(0x80 | place for place in places)
                for item, places in sorted(applies.items())))))
        if inside:
            parts.append(box(b"idat", inside))
        return full(b"meta", 0, 0, b"".join(parts))

    opening = box(b"ftyp", b"heic" + bytes(4) + b"mif1heic")
    length = len(opening) + len(tables(0)) + 8
    contents = b"".join(outside for _, _, outside, _ in items if outside is not None)
    with open(out, "wb") as file:
        file.write(opening + tables(length) + box(b"mdat", contents))


main()
