#!/usr/bin/env bash
# Opens the freshly built Mac disk image the way a user would, copies
# Lightfolder.app out of it, opens it, and fails unless a window appears and
# stays open. Used by the automatic build in .github/workflows/build.yml.

set -euo pipefail

fail() {
  echo "error: $*" >&2
  exit 1
}

dmg=$(ls src-tauri/target/universal-apple-darwin/release/bundle/dmg/Lightfolder_*_universal.dmg | head -n 1)
[ -n "$dmg" ] || fail "No Mac disk image was built."

work=$(mktemp -d)
echo "Opening $(basename "$dmg") ..."
hdiutil attach "$dmg" -nobrowse -readonly -mountpoint "$work/dmg" >/dev/null
cp -R "$work/dmg/Lightfolder.app" "$work/"
hdiutil detach "$work/dmg" >/dev/null

app="$work/Lightfolder.app"
program="$app/Contents/MacOS/lightfolder"
[ -x "$program" ] || fail "Lightfolder.app does not contain its program."

# The plan promises one download that runs on Apple Silicon and Intel Macs,
# on macOS 12 and later.
kinds=$(lipo -archs "$program")
echo "Built for: $kinds"
[[ "$kinds" == *arm64* && "$kinds" == *x86_64* ]] || fail "Expected both arm64 and x86_64, got: $kinds"

oldest=$(/usr/libexec/PlistBuddy -c "Print :LSMinimumSystemVersion" "$app/Contents/Info.plist")
echo "Oldest supported macOS: $oldest"
[ "$oldest" = "12.0" ] || fail "Expected the oldest supported macOS to be 12.0, got: $oldest"

# Apple Silicon Macs refuse to run an app with no signature at all. The build
# gives it a free "ad-hoc" one, which this confirms is intact.
codesign --verify --deep --strict "$app" || fail "The app's ad-hoc signature is not valid."

swiftc -O scripts/ci/list-mac-windows.swift -o "$work/list-windows"

wait_for_window() {
  for _ in $(seq 1 60); do
    if "$work/list-windows" | grep -qi "^lightfolder	"; then
      return
    fi
    sleep 1
  done
  echo "Windows on screen:"
  "$work/list-windows" || true
  fail "No Lightfolder window appeared within 60 seconds."
}

echo "Opening Lightfolder ..."
open "$app"
wait_for_window
echo "A Lightfolder window is open: $("$work/list-windows" | grep -i "^lightfolder	" | head -n 1)"

# Give the window time to draw, then make sure the app did not crash meanwhile.
sleep 5
pgrep -x lightfolder >/dev/null || fail "Lightfolder closed by itself."

# The plan promises the index lives here, outside any photo folder.
index="$HOME/Library/Application Support/com.lightfolder.desktop/index.db"
[ -f "$index" ] || fail "Expected the index at $index, but it is not there."
echo "The index is at $index"

# Only one copy may run: opening the app again ("-n" insists on a new copy)
# must hand over to the copy that is already open, then close by itself.
echo "Opening Lightfolder a second time ..."
open -n "$app"
copies=""
for _ in $(seq 1 20); do
  sleep 1
  copies=$( (pgrep -x lightfolder || true) | wc -l | tr -d ' ')
  [ "$copies" = "1" ] && break
done
[ "$copies" = "1" ] || fail "Expected exactly one copy of Lightfolder to be running, found $copies."
windows=$("$work/list-windows" | grep -ci "^lightfolder	" || true)
[ "$windows" = "1" ] || fail "Expected exactly one Lightfolder window, found $windows."
echo "The second copy closed by itself; one copy and one window are open."

if [ -n "${SCREENSHOT_PATH:-}" ]; then
  if screencapture -x "$SCREENSHOT_PATH"; then
    echo "Saved a screenshot to $SCREENSHOT_PATH"
  else
    echo "warning: could not take a screenshot" >&2
  fi
fi

pkill -x lightfolder || true

# There is no tool to drive the Mac's web engine from a script, so the grid
# is checked by eye: open the app on a ready-made 50,000-file library and
# take a picture for a person to look at. Then page through the grid, to
# see how much memory the app uses once many thumbnails have been shown.
note() {
  echo "$1"
  if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then echo "$1" >> "$GITHUB_STEP_SUMMARY"; fi
}

# Lightfolder's own process and the Mac web engine's helpers, as Activity
# Monitor counts them.
report_memory() {
  note "$(top -l 1 -stats command,mem | awk -v label="$1" '
    function megabytes(text) {
      number = text + 0
      if (text ~ /G/) return number * 1024
      if (text ~ /K/) return number / 1024
      if (text ~ /M/) return number
      return number / 1048576
    }
    tolower($1) ~ /^lightfolder/ { core += megabytes($NF) }
    $1 ~ /^com\.apple\.WebKit/ { web += megabytes($NF) }
    END {
      printf "Memory %s: Lightfolder %.0f MB, web engine %.0f MB, together %.0f MB (target: under 400 MB)", label, core, web, core + web
    }')"
}

megabytes_of() {
  local total=0 size
  for file in "$@"; do
    size=$(stat -f %z "$file" 2>/dev/null || echo 0)
    total=$((total + size))
  done
  echo $((total / 1048576))
}

if [ -n "${GRID_INDEX:-}" ] && [ -n "${GRID_SCREENSHOT_PATH:-}" ]; then
  echo "Opening Lightfolder on a ready-made library ..."
  for _ in $(seq 1 20); do
    pgrep -x lightfolder >/dev/null || break
    sleep 1
  done
  pgrep -x lightfolder >/dev/null && fail "Lightfolder did not close."
  rm -f "${index}"*
  cp "$GRID_INDEX" "$index"
  # Thumbnails are kept in the cache folder, which the system may empty.
  cache="$HOME/Library/Caches/com.lightfolder.desktop/thumbs.db"
  rm -f "${cache}"*
  [ -z "${GITHUB_STEP_SUMMARY:-}" ] || echo "### The installed app on a 50,000-file library: Mac" >> "$GITHUB_STEP_SUMMARY"
  started=$(date +%s)
  open "$app"
  wait_for_window
  sleep 8
  pgrep -x lightfolder >/dev/null || fail "Lightfolder closed by itself on the ready-made library."
  if screencapture -x "$GRID_SCREENSHOT_PATH"; then
    echo "Saved a picture of the grid to $GRID_SCREENSHOT_PATH"
  else
    echo "warning: could not take a picture of the grid" >&2
  fi
  [ -f "$cache" ] || fail "Expected the thumbnail cache at $cache, but it is not there."

  # The whole library's thumbnails are made in the background. They are
  # done when the cache has stopped growing.
  before=-1
  for _ in $(seq 1 60); do
    now=$(megabytes_of "$cache" "$cache-wal")
    [ "$now" = "$before" ] && break
    before=$now
    sleep 5
  done
  note "Thumbnails for the whole library: the cache stopped growing at $now MB, $(( $(date +%s) - started )) seconds after the app was opened"
  report_memory "with every thumbnail made and the first screen showing"

  swiftc -O scripts/ci/page-mac-grid.swift -o "$work/page-grid"
  # Each Page Down brings about six new tiles into this small window. In
  # rounds, to show whether memory keeps growing or levels off.
  if "$work/page-grid" 500; then
    sleep 3
    report_memory "after paging down 500 times"
    for round in 2 3 4; do
      "$work/page-grid" 500
      sleep 3
      report_memory "after paging down $(( round * 500 )) times"
    done
    pgrep -x lightfolder >/dev/null || fail "Lightfolder closed by itself while paging through the grid."
    if [ -n "${GRID_PAGED_SCREENSHOT_PATH:-}" ]; then
      screencapture -x "$GRID_PAGED_SCREENSHOT_PATH" || echo "warning: could not take a picture after paging" >&2
    fi
  else
    note "Memory after paging through the grid was not measured: this build machine does not let a script press keys."
  fi
  pkill -x lightfolder || true
fi

echo "Mac smoke test passed."
