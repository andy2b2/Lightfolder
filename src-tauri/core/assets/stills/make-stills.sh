#!/bin/sh
# Makes the small pictures the tests use for the less common kinds of
# still picture. Each shows four quarters: red top left, green top right,
# blue bottom left, yellow bottom right, so that a test can tell which way
# up a thumbnail came out.
#
# Needs ffmpeg (with libx265, libaom and libjxl), ImageMagick, exiftool
# and python3. The files are kept in the repository; this is only how they
# were made.
set -eu
cd "$(dirname "$0")"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

red='rgb(220,20,20)'
green='rgb(20,180,20)'
blue='rgb(20,20,220)'
yellow='rgb(230,230,40)'

# quarters WIDTH HEIGHT FILE
quarters() {
  convert \
    \( -size "$(($1 / 2))x$(($2 / 2))" "xc:$red" "xc:$green" +append \) \
    \( -size "$(($1 / 2))x$(($2 / 2))" "xc:$blue" "xc:$yellow" +append \) \
    -append -strip -depth 8 -type TrueColor -define png:color-type=2 "$3"
}

# hevc PICTURE FILE: one HEVC frame in an MP4 file.
hevc() {
  ffmpeg -hide_banner -loglevel error -y -i "$1" -frames:v 1 -c:v libx265 \
    -x265-params log-level=error -pix_fmt yuv420p -tag:v hvc1 "$2"
}

# The camera's notes, as a phone writes them.
quarters 64 48 "$work/noted.png"
convert "$work/noted.png" "$work/noted.jpg"
exiftool -q -overwrite_original \
  -Make='Lightfolder' -Model='Test Phone 7' -Orientation#=6 \
  -DateTimeOriginal='2024:05:17 14:03:59' -CreateDate='2024:05:17 14:03:59' \
  -ExposureTime=1/250 -FNumber=1.8 -ISO=64 -FocalLength=5.1 \
  -LensModel='Test Phone 7 back camera 5.1mm f/1.8' \
  -GPSLatitude=47.6205 -GPSLatitudeRef=N -GPSLongitude=122.3493 -GPSLongitudeRef=W \
  "$work/noted.jpg"
exiftool -q -b -Exif "$work/noted.jpg" >"$work/notes.bin"

# An iPhone photo: 448 by 320, stored as four parts of 256 by 256 (the
# parts overhang the picture, as an iPhone's do) and shown turned a
# quarter turn clockwise. No small copy, as in newer iPhones' files.
quarters 448 320 "$work/phone.png"
convert "$work/phone.png" -background black -extent 512x512 "$work/phone-whole.png"
number=0
for corner in +0+0 +256+0 +0+256 +256+256; do
  convert "$work/phone-whole.png" -crop "256x256$corner" +repage "$work/part$number.png"
  hevc "$work/part$number.png" "$work/part$number.mp4"
  number=$((number + 1))
done
./make-heic.py phone.heic \
  --main "$work/part0.mp4" "$work/part1.mp4" "$work/part2.mp4" "$work/part3.mp4" \
  --grid 2 448 320 --turns 3 --notes "$work/notes.bin"

# A camera's HEIF: 480 by 320, stored whole with padding below it, shown
# turned a quarter turn anticlockwise, with a small copy of 320 by 212
# stored padded to 320 by 256, as Sony's cameras do. The small copy has a
# white square in the middle, so that a test can tell it was the one used.
quarters 480 320 "$work/camera.png"
convert "$work/camera.png" -background black -extent 480x384 "$work/camera-padded.png"
hevc "$work/camera-padded.png" "$work/camera.mp4"
quarters 320 212 "$work/small.png"
convert "$work/small.png" -fill white -draw 'rectangle 130,76 190,136' \
  -background black -extent 320x256 "$work/small-padded.png"
hevc "$work/small-padded.png" "$work/small.mp4"
./make-heic.py camera.heic --main "$work/camera.mp4" --main-size 480 320 --turns 1 \
  --small "$work/small.mp4" 320 212 --notes "$work/notes.bin"

# A HEIC stored whole and upright, with nothing else in the file, and
# smaller than a thumbnail.
quarters 256 192 "$work/plain.png"
hevc "$work/plain.png" "$work/plain.mp4"
./make-heic.py plain.heic --main "$work/plain.mp4"

# AVIF.
quarters 400 300 "$work/picture.png"
ffmpeg -hide_banner -loglevel error -y -i "$work/picture.png" -frames:v 1 \
  -c:v libaom-av1 -still-picture 1 -crf 30 -pix_fmt yuv420p picture.avif

# JPEG XL, bare and wrapped in boxes.
ffmpeg -hide_banner -loglevel error -y -i "$work/picture.png" -frames:v 1 -c:v libjxl bare.jxl
python3 - <<'PYTHON'
import struct
picture = open("bare.jxl", "rb").read()
box = lambda name, contents: struct.pack(">I", 8 + len(contents)) + name + contents
with open("boxed.jxl", "wb") as file:
    file.write(box(b"JXL ", b"\r\n\x87\n"))
    file.write(box(b"ftyp", b"jxl " + bytes(4) + b"jxl "))
    file.write(box(b"jxlc", picture))
PYTHON
# The wrapped one again, with the camera's notes in a box of their own.
# The notes say "turned"; the picture itself says it is not, and that is
# what counts.
python3 - "$work/notes.bin" <<'PYTHON'
import struct, sys
picture = open("boxed.jxl", "rb").read()
notes = open(sys.argv[1], "rb").read()
with open("noted.jxl", "wb") as file:
    file.write(picture)
    file.write(struct.pack(">I", 12 + len(notes)) + b"Exif" + bytes(4) + notes)
PYTHON
# A JPEG XL that says it is to be shown turned a quarter turn clockwise:
# the bare one, with its heading written out in full so as to say so.
python3 - <<'PYTHON'
picture = open("bare.jxl", "rb").read()
bits = [byte >> bit & 1 for byte in picture[:5] for bit in range(8)]
# After the size (31 bits): "everything about this picture is as usual",
# and the same for its colours; the rest of the fifth byte is padding.
assert bits[31:] == [1, 1, 0, 0, 0, 0, 0, 0, 0]
heading = bits[:31]
heading += [0, 1]                  # not as usual; there are extra notes
heading += [1, 0, 1]               # which way up: 6, written as 5
heading += [0, 0, 0]               # no other size, small copy or movement
heading += [0, 0, 0, 1, 0, 0, 1]   # eight bits a colour, no extra channels
heading += [1, 1, 0, 0]            # usual colours and brightness, no more
heading += [1]                     # usual colours, as before
heading += [0] * (56 - len(heading))
packed = bytes(sum(heading[8 * byte + bit] << bit for bit in range(8)) for byte in range(7))
with open("turned.jxl", "wb") as file:
    file.write(packed + picture[5:])
PYTHON

# Photoshop files of each kind of colour, 64 by 48. The first has two
# layers, which are not what is shown: the finished picture after them is.
quarters 64 48 "$work/small64.png"
convert "$work/small64.png" \( "$work/small64.png" -negate \) layers.psd
convert "$work/small64.png" -depth 16 -compress None deep.psd
convert "$work/small64.png" -colorspace CMYK print.psd
convert "$work/small64.png" -colorspace Gray grey.psd
convert "$work/small64.png" -type Palette -colors 16 few-colours.psd
convert "$work/small64.png" -colorspace Lab lab.psd
convert "$work/small64.png" large-kind.psb
exiftool -q -overwrite_original -tagsfromfile "$work/noted.jpg" -exif:all layers.psd

# The kinds only the helper program reads.
for kind in jp2 j2k pcx sgi ras xpm xwd; do
  convert "$work/small64.png" "other.$kind"
done
convert "$work/small64.png" -monochrome other.xbm
# Film scans, which hold ten bits for each colour.
convert "$work/small64.png" -depth 10 other.dpx
# An old Mac's picture, of the full-colour kind. (The helper does not
# read every kind of these.)
convert "$work/small64.png" -type TrueColorAlpha other.pict
# Kodak Photo CD pictures come in one size only.
quarters 768 512 "$work/photo-cd.png"
convert "$work/photo-cd.png" photo-cd.pcd

# A kind the picture library reads but cannot write.
convert "$work/small64.png" -define dds:compression=dxt1 picture.dds
