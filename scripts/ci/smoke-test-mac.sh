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

note() {
  echo "$1"
  if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then echo "$1" >> "$GITHUB_STEP_SUMMARY"; fi
}

# How long the window's title took. The plan's 2 seconds is a usable grid
# on a laptop. This is only the title, on a build machine, so a slower
# title is written down and does not fail the build.
note_window_appeared() {
  local opened="$1" where="$2"
  local line
  line=$(OPENED="$opened" WHERE="$where" python3 -c 'import os, time
took = time.time() - float(os.environ["OPENED"])
where = os.environ["WHERE"]
print("The window'\''s title appeared %.1f seconds after opening%s. The plan'\''s target for a usable grid is under 2 seconds; this line is the title, on this build machine, and a slower title does not fail the build." % (took, where))')
  note "$line"
}

# The video helper (a small copy of FFmpeg, which opens videos so that they
# can have thumbnails) is inside the app, beside its program. Like the app
# it must run on both kinds of Mac, and be the LGPL build the plan requires.
helper="$app/Contents/MacOS/lightfolder-ffmpeg"
[ -x "$helper" ] || { ls -l "$app/Contents/MacOS"; fail "Lightfolder.app does not contain the video helper."; }
helper_kinds=$(lipo -archs "$helper")
[[ "$helper_kinds" == *arm64* && "$helper_kinds" == *x86_64* ]] || fail "Expected the video helper for both arm64 and x86_64, got: $helper_kinds"
"$helper" -hide_banner -version > "$work/helper-version.txt" || fail "The video helper inside the app did not run."
"$helper" -hide_banner -L > "$work/helper-licence.txt"
grep -q "GNU Lesser General Public" "$work/helper-licence.txt" || fail "The video helper does not say it is under the LGPL."
[ -z "${GITHUB_STEP_SUMMARY:-}" ] || echo "### The Mac installer" >> "$GITHUB_STEP_SUMMARY"
note "$(awk -v installer="$(stat -f %z "$dmg")" -v helper="$(stat -f %z "$helper")" -v version="$(head -n 1 "$work/helper-version.txt")" 'BEGIN {
  printf "Installer size: %.1f MB (the plan\047s target: under 60 MB). Of the app, the video helper is %.1f MB for both kinds of Mac: %s, LGPL", installer / 1048576, helper / 1048576, version
}')"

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
opened=$(python3 -c 'import time; print(time.time())')
open "$app"
wait_for_window
note_window_appeared "$opened" ""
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

picture() {
  screencapture -x "$MENU_SCREENSHOTS/$1" || echo "warning: could not take the picture $1" >&2
}

# Runs a command, giving up on it after a number of seconds.
within() {
  perl -e 'alarm shift; exec @ARGV' "$@"
}

count_windows() {
  "$work/list-windows" | grep -ci "^$1	" || true
}

# The right-click menu on a tile, tried as a person would use it, and the
# web engine's own leftovers, which must be gone. Pictures of each step are
# kept for a person to look at. The Mac's own dialogs cannot be relied on
# to take keys from a script, so the steps that need them are reported and
# do not fail the build; the copying itself is tested with the core.
try_the_menu() {
  mkdir -p "$MENU_SCREENSHOTS"
  swiftc -O scripts/ci/mac-input.swift -o "$work/input"
  [ -z "${GITHUB_STEP_SUMMARY:-}" ] || echo "### Right-clicking a tile: Mac" >> "$GITHUB_STEP_SUMMARY"
  local save_into="$work/saved-from-lightfolder" finder_before across down shown="" original=""
  mkdir -p "$save_into"
  finder_before=$(count_windows finder)

  # A point may fall between two tiles, where there is no menu: try several.
  for step in 0 1 2 3 4 5 6 7 8 9; do
    across=$(awk -v step="$step" 'BEGIN { print 0.32 + 0.045 * step }')
    down=$(awk -v step="$step" 'BEGIN { print 0.34 + 0.035 * step }')
    "$work/input" click "$across" "$down" rightclick "$across" "$down" wait 700
    picture 1-right-click-on-a-tile.png
    # "Show in Finder" follows open, open with, rename, batch rename, move,
    # split, and save. These seven downs land on show. End is Undo.
    "$work/input" key home wait 200 key down wait 80 key down wait 80 key down wait 80 key down wait 80 key down wait 80 key down wait 80 key down wait 80
    picture 1-show-in-finder-chosen.png
    "$work/input" key return
    for _ in $(seq 1 20); do
      if [ "$(count_windows finder)" -gt "$finder_before" ]; then
        shown=yes
        break
      fi
      sleep 0.5
    done
    if [ -n "$shown" ]; then
      sleep 1
      # The later Open step hands this file to Preview. A pretend camera
      # file is not a picture Preview can show, so that step would fail
      # even though Open did the right thing. Try another tile.
      candidate=$(within 15 osascript -e 'tell application "Finder" to POSIX path of ((item 1 of (get selection)) as alias)' 2>/dev/null || true)
      case "$(printf '%s' "$candidate" | tr '[:upper:]' '[:lower:]')" in
        *.jpg|*.jpeg|*.png|*.gif|*.webp|*.bmp|*.tif|*.tiff) original=$candidate; break ;;
        "") break ;;
        *)
          note "Show in Finder landed on $(basename "$candidate"), which Preview on this Mac does not open, so another tile is tried"
          shown=""
          within 15 osascript -e 'tell application "Finder" to close every window' >/dev/null 2>&1 || true
          open "$app"
          sleep 1
          ;;
      esac
    fi
    # Kept, to see afterwards what happened at each place that did not
    # lead to a Finder window.
    cp "$MENU_SCREENSHOTS/1-right-click-on-a-tile.png" "$MENU_SCREENSHOTS/place-$step-menu.png" 2>/dev/null || true
    cp "$MENU_SCREENSHOTS/1-show-in-finder-chosen.png" "$MENU_SCREENSHOTS/place-$step-chosen.png" 2>/dev/null || true
    picture "place-$step-afterwards.png"
    if [ "$(count_windows lightfolder)" -gt 1 ]; then
      # A dialog opened instead. It is closed without saving anything.
      echo "At place $step a dialog opened where a Finder window was expected; closing it." >&2
      "$work/input" key escape wait 800
    fi
  done
  if [ -z "$shown" ]; then
    picture 2-no-finder-window.png
    fail "Right-clicking ten places in the grid and choosing \"Show in Finder\" never opened a Finder window."
  fi
  sleep 2
  picture 2-show-in-finder.png
  # Which file Finder has selected, if this Mac lets a script ask.
  original=$(within 15 osascript -e 'tell application "Finder" to POSIX path of ((item 1 of (get selection)) as alias)' 2>/dev/null || true)
  if [ -n "$original" ] && [[ "$original" == *"$(basename "$GRID_LIBRARY")"* ]] && [ -f "$original" ]; then
    note "Show in Finder: Finder opened $(dirname "$original") with $(basename "$original") selected"
  else
    original=""
    note "Show in Finder: a Finder window opened (see the picture); this Mac did not let the script ask Finder which file is selected"
  fi
  within 15 osascript -e 'tell application "Finder" to close every window' >/dev/null 2>&1 || true
  open "$app"
  sleep 2

  # "Save image as…" follows open, open with, rename, batch rename, move, and split.
  "$work/input" click "$across" "$down" rightclick "$across" "$down" wait 700 key home wait 200 key down wait 80 key down wait 80 key down wait 80 key down wait 80 key down wait 80 key down wait 80 key return wait 2500
  picture 3-save-dialog.png
  if [ "$(count_windows lightfolder)" -gt 1 ]; then
    # "Go to folder", then the place and a name without its ending. They
    # are pasted: the box does not take letters typed by a script.
    printf '%s' "$save_into/copy-from-lightfolder" | pbcopy
    "$work/input" key cmd+shift+g wait 1500 key cmd+v wait 1200
    picture 4-typing-where-to-save.png
    "$work/input" key return wait 2000 key return
    local copy=""
    for _ in $(seq 1 40); do
      copy=$(find "$save_into" -type f ! -name "*.lightfolder-unfinished" | head -n 1)
      [ -n "$copy" ] && break
      sleep 0.5
    done
    sleep 1
    picture 5-after-saving.png
    if [ -n "$copy" ]; then
      if [ -z "$original" ]; then
        # Not known from Finder: look for it among the library's files of
        # the same size.
        while IFS= read -r candidate; do
          if cmp -s "$candidate" "$copy"; then
            original=$candidate
            break
          fi
        done < <(find "$GRID_LIBRARY" -type f -size "$(stat -f %z "$copy")c")
      fi
      [ -n "$original" ] || fail "The saved copy $copy is identical to no file in the library."
      cmp "$original" "$copy" || fail "The saved copy $copy is not identical to $original."
      [ "$(stat -f %m "$original")" = "$(stat -f %m "$copy")" ] || fail "The saved copy does not carry the original's date."
      [ "$(find "$save_into" -type f | wc -l | tr -d ' ')" = "1" ] || fail "Expected only the copy in $save_into."
      note "Save image as: the copy $(basename "$copy") ($(stat -f %z "$copy") bytes) is identical to the original $(basename "$original") and carries its date"
    else
      note "Save image as: the save dialog opened (see the picture), but the script could not type a place into it on this Mac, so no copy was saved here"
      "$work/input" key escape wait 500 key escape wait 500
    fi
  else
    note "Save image as: no save dialog was seen on this Mac (see the picture)"
    "$work/input" key escape
  fi
  if [ "$(count_windows lightfolder)" -gt 1 ]; then
    "$work/input" key escape wait 500 key escape wait 500
  fi

  # Double-clicking a photo opens it fitted to the window. It must not
  # start another app. Right then moves to the next photo, and Escape
  # returns to the grid. Open, the first item of the right-click menu,
  # then opens the original file in the app this Mac uses for that kind
  # of file. Told by a window of another app appearing; where Finder said
  # which file the tile is, it must be the app this Mac opens that file with.
  local windows_before windows_now opened="" opened_by="" expected_app="" opened_file=""
  swiftc -O scripts/ci/mac-default-app.swift -o "$work/default-app"
  [ -z "$original" ] || expected_app=$("$work/default-app" "$original" || true)
  # One line for each app with windows, with how many it has.
  windows_of_apps() {
    "$work/list-windows" | cut -f1 | sort | uniq -c | sed 's/^ *//' | sort
  }
  windows_before=$(windows_of_apps)
  "$work/input" click "$across" "$down" wait 900 doubleclick "$across" "$down"
  sleep 3
  picture double-click-opened-the-full-view.png
  opened=$(comm -13 <(echo "$windows_before") <(windows_of_apps) | sed 's/^[0-9]* //' | grep -vix 'lightfolder' || true)
  if [ -n "$opened" ]; then
    fail "Double-clicking a photo started another app ($opened). It should open the photo in Lightfolder."
  fi
  pgrep -x lightfolder >/dev/null || fail "Lightfolder closed by itself when a tile was double-clicked."
  "$work/input" key right wait 400 key escape wait 500
  "$work/input" rightclick "$across" "$down" wait 500 key home wait 200 key return
  for _ in $(seq 1 120); do
    windows_now=$(windows_of_apps)
    # The apps that have gained a window, Lightfolder aside.
    opened=$(comm -13 <(echo "$windows_before") <(echo "$windows_now") | sed 's/^[0-9]* //' | grep -vix 'lightfolder' || true)
    if [ -n "$expected_app" ]; then
      opened_by=$(echo "$opened" | grep -iFx "$expected_app" | head -n 1 || true)
    else
      opened_by=$(echo "$opened" | head -n 1)
    fi
    [ -n "$opened_by" ] && break
    sleep 0.5
  done
  sleep 3
  picture open-opened-the-original.png
  pgrep -x lightfolder >/dev/null || fail "Lightfolder closed by itself when a tile was double-clicked."
  if [ -z "$opened_by" ]; then
    echo "Windows before the double-click:" >&2
    echo "$windows_before" >&2
    echo "Windows a minute after it:" >&2
    echo "$windows_now" >&2
    if [ -n "$expected_app" ]; then
      fail "Open on the tile of $original opened no window of $expected_app, the app this Mac opens that file with. Apps that gained a window: ${opened:-none}."
    fi
    fail "Open on a tile opened no window of another app."
  fi
  # Which file the app has open, if this Mac lets a script ask.
  opened_file=$(within 15 osascript -e "tell application \"$opened_by\" to get path of front document" 2>/dev/null || true)
  if [ -n "$original" ] && [ -n "$opened_file" ] && [ "$opened_file" != "$original" ] && [ "/private$opened_file" != "$original" ] && [ "$opened_file" != "/private$original" ]; then
    fail "Open on the tile of $original had $opened_by open $opened_file instead."
  fi
  if [ -n "$original" ] && [ -n "$opened_file" ]; then
    note "Open on the tile of $(basename "$original") opened the original file in $opened_by, the app this Mac opens that kind of file with ($opened_by says the file it has open is $opened_file)"
  elif [ -n "$original" ]; then
    note "Open on the tile of $(basename "$original") opened a window of $opened_by, the app this Mac opens that kind of file with (see the picture; this Mac did not let the script ask $opened_by which file it has open)"
  else
    note "Open on a tile opened a window of $opened_by (see the picture); Finder had not said which file the tile is, so the script could not check that it is the app for that file"
  fi
  within 15 osascript -e "tell application \"$opened_by\" to quit" >/dev/null 2>&1 || true
  sleep 1
  pkill -x "$opened_by" 2>/dev/null || true
  open "$app"
  sleep 2

  # What a web browser would do with these: reload, print, find, zoom, back,
  # and a right-click away from the tiles. That opens the sort orders,
  # not the web engine's own menu. Escape closes it. The picture is taken
  # while the sort menu is open.
  "$work/input" click "$across" "$down" key cmd+r key cmd+p key cmd+f key cmd+= key cmd+= key cmd+[ wait 1000 \
    rightclick 0.5 0.975 wait 1500
  picture 6-after-browser-keys-and-a-right-click-off-the-tiles.png
  pgrep -x lightfolder >/dev/null || fail "Lightfolder closed by itself while the browser keys were pressed."
  "$work/input" key escape rightclick 0.1 0.5 wait 1500
  picture 7-right-click-on-the-folder-list.png
  "$work/input" key escape
  note "Browser keys (reload, print, find, zoom, back) and right-clicks away from the tiles were tried; the pictures show what happened"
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
  opened=$(python3 -c 'import time; print(time.time())')
  open "$app"
  wait_for_window
  note_window_appeared "$opened" " on the 50,000-file library"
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

  # The library's videos must have thumbnails too, made by the helper
  # inside the app. They are slower than photos and may still be going.
  if video_note=$(python3 scripts/ci/check-library-thumbnails.py "$index" "$cache" --wait-seconds 900); then
    note "$video_note"
  else
    note "$video_note"
    fail "The videos did not all get thumbnails; see the lines above."
  fi
  note "Every video was dealt with $(( $(date +%s) - started )) seconds after the app was opened"
  report_memory "with every thumbnail made and the first screen showing"

  swiftc -O scripts/ci/page-mac-grid.swift -o "$work/page-grid"

  # Seconds of processor time used so far by the programs whose command
  # line matches.
  processor_seconds() {
    ps -A -o time=,args= | awk -v which="$1" '
      function seconds(text,   parts, count, total, i) {
        count = split(text, parts, ":")
        total = 0
        for (i = 1; i <= count; i++) total = total * 60 + parts[i]
        return total
      }
      $0 ~ which { used += seconds($1) }
      END { printf "%.1f", used }'
  }

  # One round of 500 Page Downs, then the memory in use. Each Page Down
  # brings about six new tiles into this small window. Also written down,
  # so that a run in which the app fell behind the keys can be told from
  # one in which it kept up: how long the keys took, how much work the app
  # and the web engine did meanwhile, a picture of where the app had got
  # to, and what each thread of the app and of the web engine's helper
  # programs was doing just afterwards.
  round_of_paging() {
    local pages=$(( $1 * 500 )) began took app_before web_before app_used web_used sampling=""
    app_before=$(processor_seconds 'MacOS/lightfolder$')
    web_before=$(processor_seconds 'com[.]apple[.]WebKit')
    began=$(date +%s)
    "$work/page-grid" 500 || return
    took=$(( $(date +%s) - began ))
    if [ -n "${MENU_SCREENSHOTS:-}" ]; then
      mkdir -p "$MENU_SCREENSHOTS"
      (
        ps -A -o pid=,etime=,time=,pcpu=,args= | grep -E 'MacOS/lightfolder$|com[.]apple[.]WebKit' | cut -c1-200 \
          > "$MENU_SCREENSHOTS/programs-after-$pages-pages.txt" || true
        sudo -n sample lightfolder 2 -file "$MENU_SCREENSHOTS/threads-after-$pages-pages.txt" >/dev/null 2>&1 &
        for helper in $(pgrep -f 'com[.]apple[.]WebKit' || true); do
          sudo -n sample "$helper" 2 -file "$MENU_SCREENSHOTS/threads-after-$pages-pages-web-engine-$helper.txt" >/dev/null 2>&1 &
        done
        wait
      ) &
      sampling=$!
    fi
    sleep 3
    [ -z "$sampling" ] || wait "$sampling" || true
    app_used=$(echo "$(processor_seconds 'MacOS/lightfolder$') $app_before" | awk '{ printf "%.0f", $1 - $2 }')
    web_used=$(echo "$(processor_seconds 'com[.]apple[.]WebKit') $web_before" | awk '{ printf "%.0f", $1 - $2 }')
    report_memory "after paging down $pages times"
    note "Those 500 Page Downs took $took seconds; meanwhile Lightfolder worked for $app_used seconds and the web engine for $web_used"
    if [ -n "${MENU_SCREENSHOTS:-}" ]; then
      screencapture -x "$MENU_SCREENSHOTS/after-$pages-pages.png" || true
    fi
    # A round that keeps up costs the web engine 13 to 15 seconds of work
    # on these machines. Under 3 seconds means the keys did not arrive.
    # Return 3 for that, so the caller can open the app once more: a
    # drawing helper that has just closed leaves the window blank and
    # does not start answering, while the app itself is still idle.
    if [ "$web_used" -lt 3 ]; then
      return 3
    fi
  }

  # The web engine's drawing helper closed on one run and the window went
  # white. The app was idle, and the helper's process was waiting to be
  # created again, so more keys at that window did nothing. Open the same
  # library once more. The index and the thumbnail cache are left as they
  # are.
  reopen_after_a_stuck_web_engine() {
    note "The web engine did almost no work, and its drawing helper had stopped. Opening Lightfolder again on the same library, then pressing the keys once more."
    pkill -x lightfolder || true
    for _ in $(seq 1 20); do
      pgrep -x lightfolder >/dev/null || break
      sleep 1
    done
    pgrep -x lightfolder >/dev/null && fail "Lightfolder did not close after its web engine stopped answering."
    local opened
    opened=$(python3 -c 'import time; print(time.time())')
    open "$app"
    wait_for_window
    note_window_appeared "$opened" " again after the web engine stopped answering"
    sleep 5
    pgrep -x lightfolder >/dev/null || fail "Lightfolder closed by itself when opened again after the web engine stopped answering."
  }

  # One round, and if the web engine did no work, one fresh open of the
  # app and the same round again. Two quiet rounds means the grid has
  # stopped answering. A Mac that will not press keys returns 2, as before.
  press_page_down() {
    local round="$1" status=0
    round_of_paging "$round" || status=$?
    if [ "$status" -eq 0 ]; then
      return 0
    fi
    if [ "$status" -ne 3 ]; then
      return "$status"
    fi
    reopen_after_a_stuck_web_engine
    status=0
    round_of_paging "$round" || status=$?
    if [ "$status" -eq 0 ]; then
      return 0
    fi
    if [ "$status" -ne 3 ]; then
      return "$status"
    fi
    fail "Lightfolder did not keep up with the Page Down key: the web engine did almost no work in two rounds of 500, including once after the app was opened again. See the pictures and the lists of threads uploaded by this job."
  }

  # In rounds, to show whether memory keeps growing or levels off.
  if press_page_down 1; then
    for round in 2 3 4; do
      press_page_down "$round" || fail "Could not press Page Down in round $round."
    done
    pgrep -x lightfolder >/dev/null || fail "Lightfolder closed by itself while paging through the grid."
    if pgrep -f 'com[.]apple[.]WebKit[.]GPU' >/dev/null; then
      note "The web engine's helper program for canvases and video is running; Lightfolder is not meant to need it"
    else
      note "The web engine's helper program for canvases and video was never needed"
    fi
    if [ -n "${GRID_PAGED_SCREENSHOT_PATH:-}" ]; then
      screencapture -x "$GRID_PAGED_SCREENSHOT_PATH" || echo "warning: could not take a picture after paging" >&2
    fi
    if [ -n "${MENU_SCREENSHOTS:-}" ]; then
      try_the_menu
    fi
  else
    note "Memory after paging through the grid was not measured: this build machine does not let a script press keys."
  fi
  pkill -x lightfolder || true
fi

echo "Mac smoke test passed."
