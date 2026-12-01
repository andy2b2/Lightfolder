#!/bin/sh
# Makes the iPhone photos (HEIC) the pretend library is filled with: six
# small scenes, stored the ways phones and cameras store them. The
# program that makes the pretend library (`generate-library`) cannot
# write this kind of picture itself, so it copies these and writes each
# file's own camera notes into the space left for them.
#
# Needs ffmpeg (with libx265), ImageMagick and python3. The files are kept
# in the repository; this is only how they were made.
set -eu
cd "$(dirname "$0")"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
heic=../stills/make-heic.py

# The space for the camera's notes: an empty set of notes, a line of text
# to find it by, and room up to 1024 bytes.
python3 - "$work/notes.bin" <<'PYTHON'
import sys
notes = b"II*\0\x08\0\0\0" + b"\0\0" + b"\0\0\0\0" + b"LIGHTFOLDER NOTES GO HERE"
open(sys.argv[1], "wb").write(notes.ljust(1024, b"\0"))
PYTHON

# scene WIDTH HEIGHT SKY HORIZON GROUND SUN FILE: a sky, some ground and a
# sun, drawn upright.
scene() {
  convert -size "$1x$2" "gradient:$3-$4" \
    \( -size "$1x$(($2 / 3))" "gradient:$5-black" \) -gravity south -composite \
    -fill "$6" -draw "circle $(($1 / 4)),$(($2 / 4)) $(($1 / 4 + $2 / 9)),$(($2 / 4))" \
    -attenuate 0.4 +noise Gaussian -strip -depth 8 -type TrueColor \
    -define png:color-type=2 "$7"
}

hevc() {
  ffmpeg -hide_banner -loglevel error -y -i "$1" -frames:v 1 -c:v libx265 \
    -x265-params log-level=error -crf 30 -pix_fmt yuv420p -tag:v hvc1 "$2"
}

# iphone NAME TURNS: 448 by 320 as stored, in four parts of 256 by 256
# that overhang the picture, as an iPhone stores its photos.
iphone() {
  convert "$work/$1.png" -background black -extent 512x512 "$work/whole.png"
  number=0
  for corner in +0+0 +256+0 +0+256 +256+256; do
    convert "$work/whole.png" -crop "256x256$corner" +repage "$work/part$number.png"
    hevc "$work/part$number.png" "$work/part$number.mp4"
    number=$((number + 1))
  done
  "$heic" "$1.heic" \
    --main "$work/part0.mp4" "$work/part1.mp4" "$work/part2.mp4" "$work/part3.mp4" \
    --grid 2 448 320 --turns "$2" --notes "$work/notes.bin"
}

# Held the usual way.
scene 448 320 '#6fa8dc' '#fce5cd' '#38761d' '#fff2cc' "$work/landscape.png"
iphone landscape 0

# Held upright: stored lying down, with a note to show it turned a
# quarter turn clockwise (cameras call this 6).
scene 320 448 '#3d85c6' '#ead1dc' '#7f6000' '#ffffff' "$work/upright.png"
convert "$work/upright.png" -rotate -90 "$work/portrait.png"
iphone portrait 3

# Held upright the other way (8).
scene 320 448 '#674ea7' '#f9cb9c' '#274e13' '#ffe599' "$work/upright.png"
convert "$work/upright.png" -rotate 90 "$work/portrait-other.png"
iphone portrait-other 1

# A camera's: stored whole, with a small copy of itself, both padded.
scene 480 320 '#45818e' '#fff2cc' '#b45f06' '#ffffff' "$work/camera.png"
convert "$work/camera.png" -background black -extent 480x384 "$work/camera-padded.png"
hevc "$work/camera-padded.png" "$work/camera.mp4"
convert "$work/camera.png" -resize 320x212! -background black -extent 320x256 "$work/small.png"
hevc "$work/small.png" "$work/small.mp4"
"$heic" camera.heic --main "$work/camera.mp4" --main-size 480 320 \
  --small "$work/small.mp4" 320 212 --notes "$work/notes.bin"

# Stored whole and upright, as other programs save them.
scene 320 240 '#a64d79' '#fce5cd' '#134f5c' '#fff2cc' "$work/saved.png"
hevc "$work/saved.png" "$work/saved.mp4"
"$heic" saved.heic --main "$work/saved.mp4" --notes "$work/notes.bin"

scene 240 320 '#0b5394' '#d9ead3' '#783f04' '#ffffff' "$work/saved-upright.png"
hevc "$work/saved-upright.png" "$work/saved-upright.mp4"
"$heic" saved-upright.heic --main "$work/saved-upright.mp4" --notes "$work/notes.bin"

# One photo of an iPhone's real size, 12 megapixels, for measuring speed:
# 4032 by 3024 in 48 parts of 512 by 512, held upright. The picture is
# fine detail all over, which takes the longest to read; the file comes to
# about 1 MB, where an iPhone's own are 1 to 3 MB.
ffmpeg -hide_banner -loglevel error -y -f lavfi \
  -i "mandelbrot=size=4032x3024:rate=1:start_scale=0.6,noise=alls=7" -frames:v 1 "$work/large.png"
convert "$work/large.png" -background black -extent 4096x3072 "$work/large-whole.png"
parts=""
number=0
for row in 0 1 2 3 4 5; do
  for column in 0 1 2 3 4 5 6 7; do
    convert "$work/large-whole.png" -crop "512x512+$((column * 512))+$((row * 512))" +repage \
      "$work/large-part.png"
    ffmpeg -hide_banner -loglevel error -y -i "$work/large-part.png" -frames:v 1 -c:v libx265 \
      -x265-params log-level=error -crf 18 -pix_fmt yuv420p -tag:v hvc1 "$work/large$number.mp4"
    parts="$parts $work/large$number.mp4"
    number=$((number + 1))
  done
done
# shellcheck disable=SC2086
"$heic" iphone-12-megapixels.heic --main $parts --grid 8 4032 3024 --turns 3 \
  --notes "$work/notes.bin"
