#!/usr/bin/env bash
# Builds Lightfolder's video helper: a small copy of FFmpeg that can open
# videos and hand back one frame, and nothing else (v1 plan, section 8).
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
# - Sound, writing video, and every format not on the list below.
#
# Needs: a C compiler, make, nasm (for Intel processors), curl, and zlib.
# For the Windows helper also mingw-w64 and its zlib. On Ubuntu:
#   sudo apt-get install nasm mingw-w64 libz-mingw-w64-dev zlib1g-dev
# On a Mac: Xcode's command line tools, and `brew install nasm`.

set -euo pipefail

VERSION=9.1
SOURCE_URL="https://ffmpeg.org/releases/ffmpeg-$VERSION.tar.xz"
# Of the file above, checked against the FFmpeg project's signature
# (key FCF9 86EA 15E6 E293 A564 4F10 B432 2F04 D676 58D8).
SOURCE_SHA256=1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433

# The containers and the kinds of video inside them that are understood.
DEMUXERS=mov,matroska,avi,asf,mpegps,mpegts,mpegvideo,flv,ogg,rm,dv,m4v,h264,hevc,ivf,mxf,wtv
DECODERS=h264,hevc,mpeg4,msmpeg4v1,msmpeg4v2,msmpeg4v3,wmv1,wmv2,wmv3,vc1,mpeg1video,mpeg2video,mpegvideo,h263,h263i,flv,vp3,vp6,vp6a,vp6f,vp8,vp9,theora,mjpeg,mjpegb,dvvideo,prores,svq1,svq3,cinepak,indeo2,indeo3,indeo4,indeo5,rv10,rv20,rv30,rv40,qtrle,rawvideo,png,huffyuv,ffvhuff
PARSERS=h264,hevc,mpeg4video,mpegvideo,vc1,vp3,vp8,vp9,mjpeg,h263,rv34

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

# build <name for the build folder> <extra options for FFmpeg's configure...>
# Leaves the helper at $work/build-<name>/ffmpeg (or ffmpeg.exe).
build() {
  local name="$1"
  shift
  local folder="$work/build-$name"
  rm -rf "$folder"
  mkdir -p "$folder"
  echo "Building the helper for $name"
  (
    cd "$folder"
    "$work/ffmpeg-$VERSION/configure" \
      --disable-everything --disable-autodetect --disable-doc --disable-debug \
      --disable-network --disable-ffplay --disable-ffprobe \
      --disable-avdevice --disable-swresample \
      --enable-zlib \
      --enable-protocol=fd,pipe \
      --enable-demuxer="$DEMUXERS" \
      --enable-decoder="$DECODERS" \
      --enable-parser="$PARSERS" \
      --enable-encoder=ppm --enable-muxer=image2pipe \
      --enable-filter=scale,format,null \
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
  fetch_source
  build linux --extra-ldflags=-static
  install_as "$work/build-linux/ffmpeg" "lightfolder-ffmpeg-$(uname -m)-unknown-linux-gnu"
  ;;
windows)
  need nasm "Install it with: sudo apt-get install nasm"
  need x86_64-w64-mingw32-gcc "Install it with: sudo apt-get install mingw-w64 libz-mingw-w64-dev"
  fetch_source
  # Windows' own threads, so the helper needs no extra file beside it.
  build windows \
    --arch=x86_64 --target-os=mingw32 --enable-cross-compile \
    --cross-prefix=x86_64-w64-mingw32- --pkg-config=false \
    --disable-pthreads --enable-w32threads \
    --extra-ldflags=-static
  install_as "$work/build-windows/ffmpeg.exe" lightfolder-ffmpeg-x86_64-pc-windows-msvc.exe
  ;;
mac)
  [ "$(uname -s)" = Darwin ] || fail "the Mac helper can only be built on a Mac"
  need nasm "Install it with: brew install nasm"
  need lipo "Install Xcode's command line tools: xcode-select --install"
  fetch_source
  # The oldest macOS that Lightfolder itself runs on.
  oldest=-mmacosx-version-min=12.0
  for arch in arm64 x86_64; do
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
