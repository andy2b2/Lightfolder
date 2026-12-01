#!/usr/bin/env bash
# Builds Lightfolder's video helper: a small copy of FFmpeg that can open
# videos and hand back one frame, and nothing else (v1 plan, section 8).
# It opens some still pictures the same way: iPhone photos (HEIC) and
# their relations (AVIF), which are stored the way video is, and the
# older kinds of picture FFmpeg reads (JPEG 2000, PCX, DPX and so on).
#
#   scripts/ffmpeg/build.sh linux     on Linux, for developing and testing
#   scripts/ffmpeg/build.sh windows   on Linux, makes the Windows helper
#   scripts/ffmpeg/build.sh mac       on a Mac, for Apple Silicon and Intel
#
# The result goes to src-tauri/binaries/, named the way Tauri looks for
# programs that ship beside the app.
#
# What is left out, and why:
# - Everything FFmpeg offers under the GPL or as "nonfree". This build is
#   LGPL 2.1 or later, which lets it ship with Lightfolder as long as the
#   app says so and says where FFmpeg's source is. The script stops if
#   FFmpeg's own summary says anything other than LGPL.
# - Opening files by name, and the network. The helper can only read what
#   Lightfolder hands it already open, so it can never be the cause of a
#   cloud-only file being downloaded, and never reads anything else.
# - Sound, writing video, and the kinds of video that only work with one
#   maker's hardware.
#
# What is in: every kind of video and of still picture FFmpeg can open
# by itself, and every container it can read (see "What is understood"
# below). One kind needs a
# second project's code: AV1, the newest web video, is opened by dav1d
# from VideoLAN, which is built here from source too. Its licence (BSD,
# two clauses) is one that may be combined with an LGPL FFmpeg.
#
# Needs: a C compiler, make, nasm (for Intel processors), curl, zlib,
# pkg-config, and meson with ninja (which build dav1d).
# For the Windows helper also mingw-w64 and its zlib. On Ubuntu:
#   sudo apt-get install nasm meson ninja-build pkg-config mingw-w64 libz-mingw-w64-dev zlib1g-dev
# On a Mac: Xcode's command line tools, and
#   brew install nasm meson ninja pkgconf

set -euo pipefail

VERSION=9.1
SOURCE_URL="https://ffmpeg.org/releases/ffmpeg-$VERSION.tar.xz"
# Of the file above, checked against the FFmpeg project's signature
# (key FCF9 86EA 15E6 E293 A564 4F10 B432 2F04 D676 58D8).
SOURCE_SHA256=1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433

DAV1D_VERSION=1.5.5
DAV1D_URL="https://downloads.videolan.org/pub/videolan/dav1d/$DAV1D_VERSION/dav1d-$DAV1D_VERSION.tar.xz"
# Of the file above, checked against VideoLAN's signature
# (key 65F7 C6B4 206B D057 A7EB 7378 7180 713B E58D 1ADC).
DAV1D_SHA256=ca96b1d0ba3f01f55de7231d775892b64994ba061aaeeaaa4f662a390b3abf9e

# What is understood.
#
# Containers: all that FFmpeg reads, but for the few that are lists of
# other files or of places on the network rather than videos. (The helper
# could not follow such a list anyway: it cannot open anything by name.)
DEMUXERS_LEFT_OUT=concat,dash,hls,imf,image2,rtp,rtsp,sap,sdp,webm_dash_manifest
# Kinds of video: all that FFmpeg opens by itself, which `video_decoders`
# reads from FFmpeg's own list, and AV1 by way of dav1d. Left out are the
# ones that hand the work to one maker's hardware, which this build does
# not have, and FFmpeg's own AV1 reader, which only works with such
# hardware and would otherwise be asked before dav1d.
DECODERS_LEFT_OUT='_(v4l2m2m|mediacodec|mmal|qsv|rkmpp)$|^wrapped_avframe$'
# What is done to the picture: it is shrunk and handed over as plain red,
# green and blue. An iPhone photo is stored as dozens of small parts,
# which are put side by side (xstack) and trimmed to the photo's own size
# (crop).
FILTERS=scale,format,null,xstack,crop

platform="${1:-}"
root="$(cd "$(dirname "$0")/../.." && pwd)"
out="$root/src-tauri/binaries"
work="${FFMPEG_WORK:-${TMPDIR:-/tmp}/lightfolder-ffmpeg}"
jobs="$(getconf _NPROCESSORS_ONLN 2>/dev/null || echo 2)"

fail() {
  echo "build.sh: $*" >&2
  exit 1
}

sha256_of() {
  if command -v sha256sum >/dev/null; then
    sha256sum "$1" | cut -d' ' -f1
  else
    shasum -a 256 "$1" | cut -d' ' -f1
  fi
}

fetch_source() {
  mkdir -p "$work"
  local archive="$work/ffmpeg-$VERSION.tar.xz"
  if [ ! -f "$archive" ] || [ "$(sha256_of "$archive")" != "$SOURCE_SHA256" ]; then
    echo "Downloading $SOURCE_URL"
    curl --fail --silent --show-error --location --retry 3 -o "$archive" "$SOURCE_URL"
  fi
  [ "$(sha256_of "$archive")" = "$SOURCE_SHA256" ] ||
    fail "$archive is not the FFmpeg $VERSION source this script expects"
  if [ ! -f "$work/ffmpeg-$VERSION/configure" ]; then
    tar -xf "$archive" -C "$work"
  fi
}

fetch_dav1d() {
  mkdir -p "$work"
  local archive="$work/dav1d-$DAV1D_VERSION.tar.xz"
  if [ ! -f "$archive" ] || [ "$(sha256_of "$archive")" != "$DAV1D_SHA256" ]; then
    echo "Downloading $DAV1D_URL"
    curl --fail --silent --show-error --location --retry 3 -o "$archive" "$DAV1D_URL"
  fi
  [ "$(sha256_of "$archive")" = "$DAV1D_SHA256" ] ||
    fail "$archive is not the dav1d $DAV1D_VERSION source this script expects"
  if [ ! -f "$work/dav1d-$DAV1D_VERSION/meson.build" ]; then
    tar -xf "$archive" -C "$work"
  fi
}

# Every kind of video FFmpeg opens by itself, as a list with commas. In
# FFmpeg's list of all it knows, the kinds of video come first, up to the
# line that starts the kinds of sound.
video_decoders() {
  local list="$work/ffmpeg-$VERSION/libavcodec/allcodecs.c"
  grep -q '^/\* audio codecs \*/$' "$list" ||
    fail "FFmpeg's list of what it opens is not laid out as this script expects"
  sed -n '1,/^\/\* audio codecs \*\/$/p' "$list" |
    sed -n 's/^extern const FFCodec ff_\([a-z0-9_]*\)_decoder;.*/\1/p' |
    grep -Ev "$DECODERS_LEFT_OUT" | paste -sd, -
}

# build_dav1d <name for the build folder> <extra options for meson...>
# Leaves dav1d, as a library to be built into the helper, in
# $work/dav1d-<name>.
build_dav1d() {
  local name="$1"
  shift
  local folder="$work/dav1d-build-$name" into="$work/dav1d-$name"
  rm -rf "$folder" "$into"
  echo "Building dav1d for $name"
  meson setup "$folder" "$work/dav1d-$DAV1D_VERSION" \
    --prefix="$into" --libdir=lib --buildtype=release --default-library=static \
    -Denable_tools=false -Denable_tests=false \
    "$@" >"$work/dav1d-$name-setup.log" 2>&1 ||
    { tail -n 30 "$work/dav1d-$name-setup.log" >&2; fail "setting up dav1d failed for $name"; }
  ninja -C "$folder" install >"$work/dav1d-$name-build.log" 2>&1 ||
    { tail -n 40 "$work/dav1d-$name-build.log" >&2; fail "building dav1d failed for $name"; }
}

# build <name for the build folder> <extra options for FFmpeg's configure...>
# Needs dav1d built under the same name. Leaves the helper at
# $work/build-<name>/ffmpeg (or ffmpeg.exe).
build() {
  local name="$1"
  shift
  local folder="$work/build-$name"
  rm -rf "$folder"
  mkdir -p "$folder"
  echo "Building the helper for $name"
  (
    cd "$folder"
    # Only the dav1d built above may be found, not anything this
    # computer happens to have installed.
    export PKG_CONFIG_LIBDIR="$work/dav1d-$name/lib/pkgconfig"
    unset PKG_CONFIG_PATH
    "$work/ffmpeg-$VERSION/configure" \
      --disable-everything --disable-autodetect --disable-doc --disable-debug \
      --disable-network --disable-ffplay --disable-ffprobe \
      --disable-avdevice --disable-swresample \
      --enable-zlib \
      --pkg-config=pkg-config --pkg-config-flags=--static --enable-libdav1d \
      --enable-protocol=fd,pipe \
      --enable-demuxers --disable-demuxer="$DEMUXERS_LEFT_OUT" \
      --enable-decoder="$(video_decoders),libdav1d" --disable-decoder=av1 \
      --enable-parsers \
      --enable-encoder=ppm --enable-muxer=image2pipe \
      --enable-filter="$FILTERS" \
      "$@" >configure.log 2>&1 ||
      { tail -n 30 configure.log >&2; fail "FFmpeg's configure failed for $name"; }
    grep -q '^License: LGPL version 2.1 or later$' configure.log ||
      fail "FFmpeg says its licence would not be LGPL 2.1 or later: $(grep '^License' configure.log)"
    make -j"$jobs" >make.log 2>&1 ||
      { tail -n 40 make.log >&2; fail "building FFmpeg failed for $name"; }
  )
}

install_as() {
  mkdir -p "$out"
  cp "$1" "$out/$2"
  chmod +x "$out/$2"
  echo "Made $out/$2 ($(($(wc -c <"$out/$2") / 1024)) KB)"
}

need() {
  command -v "$1" >/dev/null || fail "$1 is needed and was not found. $2"
}

case "$platform" in
linux)
  need nasm "Install it with: sudo apt-get install nasm"
  need meson "Install it with: sudo apt-get install meson ninja-build"
  need pkg-config "Install it with: sudo apt-get install pkg-config"
  fetch_source
  fetch_dav1d
  build_dav1d linux
  build linux --extra-ldflags=-static
  install_as "$work/build-linux/ffmpeg" "lightfolder-ffmpeg-$(uname -m)-unknown-linux-gnu"
  ;;
windows)
  need nasm "Install it with: sudo apt-get install nasm"
  need x86_64-w64-mingw32-gcc "Install it with: sudo apt-get install mingw-w64 libz-mingw-w64-dev"
  need meson "Install it with: sudo apt-get install meson ninja-build"
  need pkg-config "Install it with: sudo apt-get install pkg-config"
  fetch_source
  fetch_dav1d
  build_dav1d windows \
    --cross-file="$work/dav1d-$DAV1D_VERSION/package/crossfiles/x86_64-w64-mingw32.meson"
  # Windows' own threads, so the helper needs no extra file beside it.
  build windows \
    --arch=x86_64 --target-os=mingw32 --enable-cross-compile \
    --cross-prefix=x86_64-w64-mingw32- \
    --disable-pthreads --enable-w32threads \
    --extra-ldflags=-static
  install_as "$work/build-windows/ffmpeg.exe" lightfolder-ffmpeg-x86_64-pc-windows-msvc.exe
  ;;
mac)
  [ "$(uname -s)" = Darwin ] || fail "the Mac helper can only be built on a Mac"
  need nasm "Install it with: brew install nasm"
  need lipo "Install Xcode's command line tools: xcode-select --install"
  need meson "Install it with: brew install meson ninja"
  need pkg-config "Install it with: brew install pkgconf"
  fetch_source
  fetch_dav1d
  # The oldest macOS that Lightfolder itself runs on.
  oldest=-mmacosx-version-min=12.0
  for arch in arm64 x86_64; do
    # Tells meson which kind of Mac to build for, whichever kind this is.
    family=$arch
    [ "$arch" = arm64 ] && family=aarch64
    cat >"$work/mac-$arch.meson" <<MESON
[binaries]
c = ['clang', '-arch', '$arch']
ar = 'ar'
strip = 'strip'

[built-in options]
c_args = ['$oldest']
c_link_args = ['$oldest']

[host_machine]
system = 'darwin'
cpu_family = '$family'
cpu = '$arch'
endian = 'little'
MESON
    build_dav1d "mac-$arch" --cross-file="$work/mac-$arch.meson"
    build "mac-$arch" \
      --arch="$arch" --target-os=darwin --enable-cross-compile \
      --cc="clang -arch $arch" \
      --extra-cflags="$oldest" --extra-ldflags="$oldest"
  done
  install_as "$work/build-mac-arm64/ffmpeg" lightfolder-ffmpeg-aarch64-apple-darwin
  install_as "$work/build-mac-x86_64/ffmpeg" lightfolder-ffmpeg-x86_64-apple-darwin
  # One file for both kinds of Mac, which is what goes into the app.
  lipo -create -output "$work/ffmpeg-universal" \
    "$work/build-mac-arm64/ffmpeg" "$work/build-mac-x86_64/ffmpeg"
  install_as "$work/ffmpeg-universal" lightfolder-ffmpeg-universal-apple-darwin
  ;;
*)
  fail "say which helper to build: linux, windows, or mac"
  ;;
esac
