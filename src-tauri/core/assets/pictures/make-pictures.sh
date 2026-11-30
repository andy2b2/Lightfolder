#!/bin/sh
# Makes the small moving pictures the tests use: six pictures of 64 by 48,
# a fifth of a second each, from red to blue, as a GIF, a WebP and a PNG.
# Needs ffmpeg with libwebp. The files are kept in the repository; this is
# only how they were made.
set -eu
cd "$(dirname "$0")"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
number=0
for colour in FE0000 FEFE00 00FE00 00FEFE FE00FE 0000FE; do
  ffmpeg -hide_banner -loglevel error -y -f lavfi -i "color=c=0x$colour:s=64x48" -frames:v 1 "$work/$number.png"
  number=$((number + 1))
done
from="-framerate 5 -i $work/%d.png"
# shellcheck disable=SC2086
ffmpeg -hide_banner -loglevel error -y $from -filter_complex "split[x][y];[x]palettegen=stats_mode=full[p];[y][p]paletteuse=dither=none" moving.gif
# shellcheck disable=SC2086
ffmpeg -hide_banner -loglevel error -y $from -c:v libwebp_anim -lossless 1 -loop 0 moving.webp
# shellcheck disable=SC2086
ffmpeg -hide_banner -loglevel error -y $from -f apng -plays 0 moving.png
