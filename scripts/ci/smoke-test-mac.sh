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

echo "Opening Lightfolder ..."
open "$app"

found=""
for _ in $(seq 1 60); do
  if "$work/list-windows" | grep -qi "^lightfolder	"; then
    found=yes
    break
  fi
  sleep 1
done
if [ -z "$found" ]; then
  echo "Windows on screen:"
  "$work/list-windows" || true
  fail "No Lightfolder window appeared within 60 seconds."
fi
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
echo "Mac smoke test passed."
