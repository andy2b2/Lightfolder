#!/usr/bin/env bash
# Makes the short videos here, which the tests of video thumbnails use.
# Needs a full FFmpeg (the one a Linux distribution installs will do):
#   bash make-clips.sh .
# Each lasts ten seconds: black for the first half second, then red on the
# left and blue on the right.
set -euo pipefail
out="$1"
F="ffmpeg -y -loglevel error"
# src <size> <rate> : black for the first half second, then red left / blue right, ten seconds in all.
src() {
  local w=$1 h=$2 r=$3
  echo "-f lavfi -i color=c=black:s=${w}x${h}:r=$r:d=0.5 -f lavfi -i color=c=0xDC1414:s=$((w/2))x${h}:r=$r:d=9.5 -f lavfi -i color=c=0x1414DC:s=$((w/2))x${h}:r=$r:d=9.5 -filter_complex [1][2]hstack[c];[0][c]concat=n=2:v=1[v] -map [v]"
}
$F $(src 320 240 5) -c:v libx264 -preset veryslow -crf 30 -g 2 -pix_fmt yuv420p "$out/phone.mp4"
$F $(src 320 240 5) -c:v libx265 -preset medium -crf 32 -g 2 -x265-params log-level=error:keyint=2:min-keyint=2 -tag:v hvc1 -pix_fmt yuv420p "$out/phone-hevc.mov"
# As newer phones record: ten bits for each colour (HDR).
$F $(src 320 240 5) -c:v libx265 -preset medium -crf 32 -g 2 -x265-params log-level=error:keyint=2:min-keyint=2 -tag:v hvc1 -pix_fmt yuv420p10le "$out/phone-hdr.mov"
$F $(src 320 240 5) -c:v mpeg4 -q:v 12 -g 2 "$out/old-camera.avi"
$F $(src 320 240 2) -c:v mjpeg -q:v 14 "$out/camera-mjpeg.avi"
$F $(src 320 240 5) -c:v wmv2 -q:v 12 -g 2 "$out/windows.wmv"
$F $(src 320 240 25) -c:v mpeg2video -q:v 14 -g 12 -f mpeg "$out/camcorder.mpg"
$F $(src 320 240 25) -c:v libx264 -preset veryslow -crf 30 -g 12 -keyint_min 12 -pix_fmt yuv420p -f mpegts "$out/camcorder.mts"
$F $(src 320 240 5) -c:v libvpx-vp9 -crf 45 -b:v 0 -g 2 "$out/web.webm"
$F $(src 320 240 5) -c:v libvpx -crf 40 -b:v 60k -g 2 "$out/web.mkv"
$F $(src 176 144 5) -c:v h263 -q:v 12 -g 2 "$out/old-phone.3gp"
$F -display_rotation -90 -i "$out/phone.mp4" -c copy "$out/phone-upright.mp4"
$F $(src 160 120 5) -c:v libx264 -preset veryslow -crf 30 -g 2 -pix_fmt yuv420p "$out/small.mp4"
$F $(src 720 480 25) -c:v mpeg2video -q:v 20 -g 12 -aspect 16:9 -f mpeg "$out/widescreen.mpg"
$F $(src 320 240 5) -c:v libsvtav1 -preset 10 -crf 50 -g 2 -pix_fmt yuv420p "$out/newest-web.mp4"
$F $(src 320 240 5) -c:v flv -q:v 12 -g 2 "$out/flash.flv"
$F $(src 320 240 5) -c:v libtheora -q:v 3 -g 2 "$out/old-web.ogv"
$F $(src 320 240 5) -c:v rv10 -q:v 12 -g 2 "$out/real.rm"
$F $(src 320 240 25) -c:v mpeg2video -q:v 14 -g 12 -f vob "$out/dvd.vob"
$F $(src 320 240 5) -c:v msmpeg4v3 -q:v 12 -g 2 -f avi "$out/old-download.divx"
# One second of Full HD as a phone records it, for measuring speed: what
# takes the time is reading one whole picture of that size. The picture is
# fine detail all over, which is the hardest kind to read.
$F -f lavfi -i "mandelbrot=size=1920x1080:rate=5:start_scale=0.6,noise=alls=7" -frames:v 1 "$out/full-hd-still.png"
$F -loop 1 -framerate 5 -i "$out/full-hd-still.png" -t 1 -c:v libx264 -profile:v high -pix_fmt yuv420p -g 5 -crf 26 -preset medium -movflags +faststart -an "$out/full-hd.mp4"
rm "$out/full-hd-still.png"
