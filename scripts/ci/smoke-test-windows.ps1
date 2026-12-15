# Installs the freshly built Windows installer the way a user would (silently),
# opens Lightfolder, and fails unless a window titled "Lightfolder" appears and
# stays open. Used by the automatic build in .github/workflows/build.yml.
#
# If GRID_INDEX (a prepared index file) and GRID_SCREENSHOT_PATH are set, it
# then reopens the app on that index and takes a picture of the grid.

$ErrorActionPreference = 'Stop'

$installer = Get-ChildItem 'src-tauri/target/release/bundle/nsis/Lightfolder_*_x64-setup.exe' |
  Select-Object -First 1
if (-not $installer) { throw 'No Windows installer was built.' }

Write-Host "Installing $($installer.Name) ..."
$install = Start-Process -FilePath $installer.FullName -ArgumentList '/S' -Wait -PassThru
if ($install.ExitCode -ne 0) { throw "The installer failed with exit code $($install.ExitCode)." }

# The plan promises a per-user install here, with no administrator password.
$installFolder = Join-Path $env:LOCALAPPDATA 'Lightfolder'
$program = Join-Path $installFolder 'lightfolder.exe'
if (-not (Test-Path $program)) {
  Get-ChildItem $installFolder -ErrorAction SilentlyContinue | Out-Host
  throw "Expected the app at $program after installing, but it is not there."
}
Write-Host "Installed to $installFolder"

function Write-Note($text) {
  Write-Host $text
  if ($env:GITHUB_STEP_SUMMARY) { Add-Content -Path $env:GITHUB_STEP_SUMMARY -Value $text }
}

# The video helper (a small copy of FFmpeg, which opens videos so that they
# can have thumbnails) is installed beside the app. It must run on a
# computer with nothing else installed, and be the LGPL build the plan
# requires.
$helper = Join-Path $installFolder 'lightfolder-ffmpeg.exe'
if (-not (Test-Path $helper)) {
  Get-ChildItem $installFolder | Out-Host
  throw "Expected the video helper at $helper after installing, but it is not there."
}
# All of its output is taken before the first line is picked out: stopping
# a program early leaves PowerShell without its exit code.
$helperSays = @(& $helper -hide_banner -version)
if ($LASTEXITCODE -ne 0) { throw "The installed video helper did not run (exit code $LASTEXITCODE)." }
$helperVersion = $helperSays[0]
$helperLicence = (& $helper -hide_banner -L | Out-String)
if ($LASTEXITCODE -ne 0) { throw "The installed video helper did not print its licence (exit code $LASTEXITCODE)." }
if ($helperLicence -notmatch 'GNU Lesser General Public') {
  throw "The installed video helper does not say it is under the LGPL: $helperLicence"
}
if ($env:GITHUB_STEP_SUMMARY) { Add-Content -Path $env:GITHUB_STEP_SUMMARY -Value '### The Windows installer' }
Write-Note ("Installer size: {0:N1} MB (the plan's target: under 60 MB). Of the installed app, the video helper is {1:N1} MB: {2}, LGPL" -f ($installer.Length / 1MB), ((Get-Item $helper).Length / 1MB), $helperVersion)

function Save-Screenshot($path) {
  if (-not $path) { return }
  try {
    Add-Type -AssemblyName System.Windows.Forms, System.Drawing
    $screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $bitmap = New-Object System.Drawing.Bitmap $screen.Width, $screen.Height
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    $graphics.CopyFromScreen($screen.Location, [System.Drawing.Point]::Empty, $screen.Size)
    $bitmap.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    Write-Host "Saved a screenshot to $path"
  } catch {
    Write-Warning "Could not take a screenshot: $_"
  }
}

function Wait-ForWindow($process) {
  $deadline = (Get-Date).AddSeconds(60)
  $title = ''
  while ((Get-Date) -lt $deadline) {
    if ($process.HasExited) { throw "Lightfolder closed by itself with exit code $($process.ExitCode)." }
    $process.Refresh()
    $title = $process.MainWindowTitle
    if ($title -eq 'Lightfolder') { break }
    Start-Sleep -Seconds 1
  }
  if ($title -ne 'Lightfolder') { throw 'No window titled "Lightfolder" appeared within 60 seconds.' }
  Write-Host 'A window titled "Lightfolder" is open.'
}

$dataFolder = Join-Path $env:LOCALAPPDATA 'com.lightfolder.desktop'

Write-Host 'Opening Lightfolder ...'
$opened = Get-Date
$app = Start-Process -FilePath $program -PassThru
try {
  Wait-ForWindow $app
  $appeared = [math]::Round(((Get-Date) - $opened).TotalSeconds, 1)
  Write-Note "The window's title appeared $appeared seconds after opening. The plan's target for a usable grid is under 2 seconds; this line is the title, on this build machine, and a slower title does not fail the build."

  # Give the window time to draw, then make sure the app did not crash meanwhile.
  Start-Sleep -Seconds 5
  if ($app.HasExited) { throw "Lightfolder closed by itself with exit code $($app.ExitCode)." }

  # The plan promises the index lives here, outside any photo folder.
  $index = Join-Path $dataFolder 'index.db'
  if (-not (Test-Path $index)) {
    Write-Host "Contents of ${dataFolder}:"
    Get-ChildItem $dataFolder -ErrorAction SilentlyContinue | Out-Host
    throw "Expected the index at $index, but it is not there."
  }
  Write-Host "The index is at $index"

  # Only one copy may run: opening the app again must hand over to the copy
  # that is already open, then close by itself.
  Write-Host 'Opening Lightfolder a second time ...'
  $second = Start-Process -FilePath $program -PassThru
  if (-not $second.WaitForExit(20000)) {
    Stop-Process -Id $second.Id
    throw 'A second copy of Lightfolder stayed open next to the first.'
  }
  $copies = @(Get-Process -Name lightfolder -ErrorAction SilentlyContinue).Count
  if ($app.HasExited -or $copies -ne 1) { throw "Expected exactly one copy of Lightfolder to be running, found $copies." }
  Write-Host 'The second copy closed by itself; one copy is running.'
} finally {
  # Taken on failure too: a picture of the screen is the quickest way to see
  # what went wrong.
  Save-Screenshot $env:SCREENSHOT_PATH
  if (-not $app.HasExited) { Stop-Process -Id $app.Id }
}

# A picture of the grid showing a big library, for a person to look at.
# Some photos are first marked the way OneDrive marks files whose contents
# are online only; they must show a cloud and never be opened. Then the grid
# is paged through, to see how much memory the app uses once many thumbnails
# have been shown.

# Lightfolder's own process and the web engine's helpers, as Task Manager's
# "Memory" column counts them.
function Write-Memory($label) {
  $processes = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process |
    Where-Object { $_.Name -match '^(lightfolder|msedgewebview2)(#\d+)?$' }
  $core = ($processes | Where-Object Name -match '^lightfolder' | Measure-Object WorkingSetPrivate -Sum).Sum / 1MB
  $web = ($processes | Where-Object Name -match '^msedgewebview2' | Measure-Object WorkingSetPrivate -Sum).Sum / 1MB
  Write-Note ("Memory {0}: Lightfolder {1:N0} MB, web engine {2:N0} MB, together {3:N0} MB (target: under 400 MB)" -f $label, $core, $web, ($core + $web))
}

if ($env:GRID_INDEX -and $env:GRID_SCREENSHOT_PATH) {
  if (-not $app.WaitForExit(20000)) { throw 'Lightfolder did not close.' }
  Remove-Item (Join-Path $dataFolder 'index.db*') -Force
  Copy-Item $env:GRID_INDEX (Join-Path $dataFolder 'index.db')
  # On Windows the thumbnail cache is in the same folder as the index.
  $cache = Join-Path $dataFolder 'thumbs.db'
  Remove-Item "$cache*" -Force -ErrorAction SilentlyContinue
  if ($env:GITHUB_STEP_SUMMARY) { Add-Content -Path $env:GITHUB_STEP_SUMMARY -Value '### The installed app on a 50,000-file library: Windows' }

  $online = @()
  if ($env:GRID_LIBRARY) {
    # Every second photo among the first 16 of every folder, where it is a
    # JPEG, an iPhone photo (HEIC) or a camera RAW file. The grid opens
    # with the newest folder first, so that folder's first photos are on
    # the first screen, and they are among the files marked here. The
    # iPhone photos and RAW files are there because they are opened another
    # way than JPEGs (the first by the helper program), which must not
    # open an online-only file either.
    $marked = @(Get-ChildItem $env:GRID_LIBRARY -Recurse -File -Filter 'IMG_00*' |
      Where-Object {
        $_.BaseName -match '^IMG_00(0[2468]|1[0246])$' -and
        $_.Extension -match '^\.(jpg|heic|cr2|nef|arw|dng)$'
      })
    foreach ($file in $marked) {
      $file.Attributes = $file.Attributes -bor [System.IO.FileAttributes]::Offline
      $online += $file
    }
    $newer = @($online | Where-Object { $_.Extension -ne '.jpg' }).Count
    Write-Note "Marked $($online.Count) photos as online only, $newer of them iPhone photos and camera RAW files"
  }

  Write-Host 'Opening Lightfolder on the prepared library ...'
  $started = Get-Date
  # What Lightfolder says when something goes wrong is kept, to be shown
  # if a step below fails.
  $said = Join-Path $env:RUNNER_TEMP 'lightfolder-said.txt'
  $app = Start-Process -FilePath $program -PassThru -RedirectStandardError $said
  try {
    Wait-ForWindow $app
    $appeared = [math]::Round(((Get-Date) - $started).TotalSeconds, 1)
    Write-Note "On the 50,000-file library, the window's title appeared $appeared seconds after opening (plan: a usable grid in under 2 seconds; this is the title, and a slower title does not fail the build)."
    Start-Sleep -Seconds 8
    if ($app.HasExited) { throw "Lightfolder closed by itself with exit code $($app.ExitCode)." }
    Save-Screenshot $env:GRID_SCREENSHOT_PATH
    if (-not (Test-Path $cache)) { throw "Expected the thumbnail cache at $cache, but it is not there." }

    # The whole library's thumbnails are made in the background. They are
    # done when the cache has stopped growing.
    $before = -1
    $now = 0
    for ($i = 0; $i -lt 60; $i++) {
      $now = [math]::Floor((Get-ChildItem "$cache*" | Measure-Object Length -Sum).Sum / 1MB)
      if ($now -eq $before) { break }
      $before = $now
      Start-Sleep -Seconds 5
    }
    $seconds = [math]::Round(((Get-Date) - $started).TotalSeconds)
    Write-Note "Thumbnails for the whole library: the cache stopped growing at $now MB, $seconds seconds after the app was opened"

    # The library's videos must have thumbnails too, made by the installed
    # helper. They are slower than photos and may still be going.
    $videoNote = (python scripts/ci/check-library-thumbnails.py (Join-Path $dataFolder 'index.db') $cache --wait-seconds 900 | Out-String).Trim()
    $videoCheck = $LASTEXITCODE
    Write-Note $videoNote
    if ($videoCheck -ne 0) { throw 'The videos did not all get thumbnails; see the lines above.' }
    $seconds = [math]::Round(((Get-Date) - $started).TotalSeconds)
    Write-Note "Every video was dealt with $seconds seconds after the app was opened"
    Write-Memory 'with every thumbnail made and the first screen showing'

    # Click in the grid, then press Page Down 2,000 times.
    Add-Type -AssemblyName System.Windows.Forms
    Add-Type -Namespace Lightfolder -Name Desktop -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
[DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out RECT area);
[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32.dll")] public static extern void mouse_event(uint what, uint x, uint y, uint data, UIntPtr extra);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string className, string title);
public struct RECT { public int Left, Top, Right, Bottom; }
'@
    $app.Refresh()
    $window = $app.MainWindowHandle
    $area = New-Object Lightfolder.Desktop+RECT
    [void][Lightfolder.Desktop]::SetForegroundWindow($window)
    [void][Lightfolder.Desktop]::GetWindowRect($window, [ref]$area)
    $x = [int]($area.Left + ($area.Right - $area.Left) * 0.7)
    $y = [int]($area.Top + ($area.Bottom - $area.Top) * 0.5)
    [void][Lightfolder.Desktop]::SetCursorPos($x, $y)
    [Lightfolder.Desktop]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
    [Lightfolder.Desktop]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 500
    # Each Page Down brings about six new tiles into this small window. In
    # rounds, to show whether memory keeps growing or levels off.
    foreach ($round in 1..4) {
      for ($i = 0; $i -lt 500; $i++) {
        [System.Windows.Forms.SendKeys]::SendWait('{PGDN}')
        Start-Sleep -Milliseconds 30
      }
      Start-Sleep -Seconds 3
      if ($app.HasExited) { throw "Lightfolder closed by itself while paging through the grid." }
      Write-Memory "after paging down $($round * 500) times"
    }
    Save-Screenshot $env:GRID_PAGED_SCREENSHOT_PATH

    # The right-click menu on a tile, tried as a person would use it, and
    # the web engine's own leftovers, which must be gone. Pictures of each
    # step are kept for a person to look at.
    if ($env:MENU_SCREENSHOTS) {
      New-Item -ItemType Directory -Force $env:MENU_SCREENSHOTS | Out-Null
      if ($env:GITHUB_STEP_SUMMARY) { Add-Content -Path $env:GITHUB_STEP_SUMMARY -Value '### Right-clicking a tile: Windows' }
      $library = (Resolve-Path $env:GRID_LIBRARY).Path
      $saveInto = Join-Path $env:RUNNER_TEMP 'saved-from-lightfolder'
      Remove-Item $saveInto -Recurse -Force -ErrorAction SilentlyContinue
      New-Item -ItemType Directory -Force $saveInto | Out-Null
      $shell = New-Object -ComObject Shell.Application

      function Press($keys, $pause = 400) {
        [System.Windows.Forms.SendKeys]::SendWait($keys)
        Start-Sleep -Milliseconds $pause
      }
      function Click-At($px, $py, [switch]$Right) {
        [void][Lightfolder.Desktop]::SetCursorPos($px, $py)
        Start-Sleep -Milliseconds 150
        if ($Right) {
          [Lightfolder.Desktop]::mouse_event(0x0008, 0, 0, 0, [UIntPtr]::Zero)
          [Lightfolder.Desktop]::mouse_event(0x0010, 0, 0, 0, [UIntPtr]::Zero)
        } else {
          [Lightfolder.Desktop]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
          [Lightfolder.Desktop]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
        }
        Start-Sleep -Milliseconds 700
      }
      # The Explorer window showing a folder of the library, if there is one.
      function Find-ExplorerWindow {
        foreach ($candidate in @($shell.Windows())) {
          try {
            $folder = $candidate.Document.Folder.Self.Path
            if ($folder -and $folder.StartsWith($library, [StringComparison]::OrdinalIgnoreCase)) { return $candidate }
          } catch { }
        }
        return $null
      }
      function Find-SaveDialog {
        foreach ($title in 'Save a copy of the photo', 'Save a copy of the video') {
          # A plain $null would be handed over as an empty class name, which
          # no window has.
          $dialog = [Lightfolder.Desktop]::FindWindow([NullString]::Value, $title)
          if ($dialog -ne [IntPtr]::Zero) { return $dialog }
        }
        return [IntPtr]::Zero
      }
      # The save dialog, once it is open and is the window that keys go
      # to. On a slow build machine that is a moment after it appears, and
      # letters typed before then are lost.
      function Wait-ForSaveDialog {
        $dialog = [IntPtr]::Zero
        foreach ($wait in 1..20) {
          $dialog = Find-SaveDialog
          if ($dialog -ne [IntPtr]::Zero) { break }
          Start-Sleep -Milliseconds 500
        }
        if ($dialog -eq [IntPtr]::Zero) { return $dialog }
        foreach ($wait in 1..20) {
          if ([Lightfolder.Desktop]::GetForegroundWindow() -eq $dialog) { break }
          Start-Sleep -Milliseconds 500
        }
        if ([Lightfolder.Desktop]::GetForegroundWindow() -ne $dialog) {
          [void][Lightfolder.Desktop]::SetForegroundWindow($dialog)
        }
        Start-Sleep -Milliseconds 1500
        return $dialog
      }
      # Puts a path into the save dialog's name box and confirms it.
      # The whole path is pasted, over whatever name the box was showing.
      # Typing it letter by letter lets the box finish a name that is
      # already in the folder: the t of "taken" is completed to taken.heic,
      # and the letters that follow replace the rest, so the copy is saved
      # as aken.heic and the file that was there is never the one replaced.
      # Ctrl+A and Ctrl+V go as two strings. The .NET 10 SendKeys parser
      # rejects one string that holds both ("^a^v{ENTER}"), and accepts
      # each of them on its own.
      function Type-Path($path) {
        Set-Clipboard -Value $path
        Press '^a' 200
        Press '^v' 200
        Press '{ENTER}' 1500
      }

      $width = $area.Right - $area.Left
      $height = $area.Bottom - $area.Top
      $original = $null
      $copy = $null
      # A point may fall between two tiles, where there is no menu, or on a
      # photo marked online only, which is rightly not saved: try several.
      foreach ($step in 0..9) {
        $px = [int]($area.Left + $width * (0.32 + 0.045 * $step))
        $py = [int]($area.Top + $height * (0.34 + 0.035 * $step))
        # A miss can leave the full-window view open, and the next keys
        # would then move that view instead of the menu.
        Press '{ESC}' 150
        Press '{ESC}' 150
        Click-At $px $py
        Click-At $px $py -Right
        Save-Screenshot (Join-Path $env:MENU_SCREENSHOTS '1-right-click-on-a-tile.png')
        # Off the menu, so the pointer is not resting on a row while the
        # keys move the highlight.
        [void][Lightfolder.Desktop]::SetCursorPos([int]($area.Left + 8), [int]($area.Top + 40))
        Start-Sleep -Milliseconds 200

        # "Show in Explorer" follows open, open with, rename, batch rename,
        # move, split, and save. Home, then these seven downs, land on show.
        # One key at a time: a single burst can arrive before the menu has
        # the highlight.
        Press '{HOME}' 150
        foreach ($down in 1..7) { Press '{DOWN}' 80 }
        Press '{ENTER}'
        $explorer = $null
        foreach ($wait in 1..20) {
          $explorer = Find-ExplorerWindow
          if ($explorer) { break }
          Start-Sleep -Milliseconds 500
        }
        if (-not $explorer) { continue }
        $selected = @()
        foreach ($wait in 1..20) {
          $selected = @($explorer.Document.SelectedItems())
          if ($selected.Count -eq 1) { break }
          Start-Sleep -Milliseconds 500
        }
        Save-Screenshot (Join-Path $env:MENU_SCREENSHOTS '2-show-in-explorer.png')
        if ($selected.Count -ne 1) {
          $focused = try { $explorer.Document.FocusedItem.Path } catch { '(could not be asked)' }
          $saidSoFar = if (Test-Path $said) { (Get-Content $said -Raw) } else { '' }
          throw "Explorer opened $($explorer.Document.Folder.Self.Path) with $($selected.Count) files selected; expected the one that was right-clicked. The file with the focus there is $focused. Lightfolder said: [$saidSoFar]"
        }
        $original = Get-Item -LiteralPath $selected[0].Path
        $explorer.Quit()
        Start-Sleep -Seconds 1

        # "Save image as…" is the third item. It opens the system's save
        # dialog, where a name is typed without its ending.
        Click-At $px $py
        Click-At $px $py -Right
        [void][Lightfolder.Desktop]::SetCursorPos([int]($area.Left + 8), [int]($area.Top + 40))
        Start-Sleep -Milliseconds 200
        # Home, then six downs, land on Save image as.
        Press '{HOME}' 150
        foreach ($down in 1..6) { Press '{DOWN}' 80 }
        Press '{ENTER}'
        $dialog = Wait-ForSaveDialog
        if ($dialog -eq [IntPtr]::Zero) {
          # An online-only photo: the window says so and no dialog opens.
          Save-Screenshot (Join-Path $env:MENU_SCREENSHOTS "save-not-offered-at-point-$step.png")
          Press '{ESC}'
          $original = $null
          continue
        }
        Save-Screenshot (Join-Path $env:MENU_SCREENSHOTS '3-save-dialog.png')
        Type-Path (Join-Path $saveInto 'copy-from-lightfolder')
        $expected = Join-Path $saveInto ('copy-from-lightfolder' + $original.Extension)
        foreach ($wait in 1..60) {
          if (Test-Path -LiteralPath $expected) { break }
          Start-Sleep -Milliseconds 500
        }
        Start-Sleep -Seconds 1
        Save-Screenshot (Join-Path $env:MENU_SCREENSHOTS '4-after-saving.png')
        if (-not (Test-Path -LiteralPath $expected)) {
          Get-ChildItem $saveInto | Out-Host
          throw "Saving a copy of $($original.FullName) did not produce $expected."
        }
        $copy = Get-Item -LiteralPath $expected
        break
      }
      if (-not $original -or -not $copy) { throw 'Right-clicking ten places in the grid never led to Explorer opening and a copy being saved.' }

      Write-Note "Show in Explorer: Explorer opened $($original.DirectoryName) with $($original.Name) selected"
      if ((Get-FileHash -LiteralPath $copy.FullName).Hash -ne (Get-FileHash -LiteralPath $original.FullName).Hash) {
        throw "The saved copy $($copy.FullName) is not identical to $($original.FullName)."
      }
      if ($copy.LastWriteTimeUtc -ne $original.LastWriteTimeUtc) {
        throw "The saved copy is dated $($copy.LastWriteTimeUtc), the original $($original.LastWriteTimeUtc)."
      }
      $left = @(Get-ChildItem $saveInto)
      if ($left.Count -ne 1) {
        $left | Out-Host
        throw "Expected only the copy in $saveInto, found $($left.Count) files."
      }
      Write-Note "Save image as: the copy of $($original.Name) ($($copy.Length) bytes) is identical to the original, carries its date, and got the ending $($copy.Extension) that was not typed"

      # Saving again under a name that is taken: Windows asks whether to
      # replace the file. Answering yes replaces that ordinary file with
      # the copy (Andrew, 1 December 2026).
      $taken = Join-Path $saveInto ('taken' + $original.Extension)
      Set-Content -LiteralPath $taken -Value 'This file was here first.' -NoNewline
      Click-At $px $py
      Click-At $px $py -Right
      [void][Lightfolder.Desktop]::SetCursorPos([int]($area.Left + 8), [int]($area.Top + 40))
      Start-Sleep -Milliseconds 200
      Press '{HOME}' 150
      foreach ($down in 1..6) { Press '{DOWN}' 80 }
      Press '{ENTER}'
      if ((Wait-ForSaveDialog) -eq [IntPtr]::Zero) { throw 'The save dialog did not open a second time.' }
      Type-Path (Join-Path $saveInto 'taken')
      Save-Screenshot (Join-Path $env:MENU_SCREENSHOTS '5-windows-asks-whether-to-replace.png')
      Press 'y' 3000
      $wanted = (Get-FileHash -LiteralPath $original.FullName).Hash
      foreach ($wait in 1..60) {
        if ((Test-Path -LiteralPath $taken) -and (Get-FileHash -LiteralPath $taken).Hash -eq $wanted) { break }
        Start-Sleep -Milliseconds 500
      }
      Save-Screenshot (Join-Path $env:MENU_SCREENSHOTS '6-replaced-the-file.png')
      if ((Find-SaveDialog) -ne [IntPtr]::Zero) { throw 'The save dialog is still open after answering its question.' }
      if ((Get-FileHash -LiteralPath $taken).Hash -ne $wanted) { throw "$taken was not replaced with the original." }
      $left = @(Get-ChildItem $saveInto | Where-Object { $_.Name -notlike '*.lightfolder-*' })
      if ($left.Count -ne 2) {
        $left | Out-Host
        throw "Expected the first copy and the replaced file in $saveInto, found $($left.Count)."
      }
      Write-Note 'Save image as, under a name that is taken, answering "Yes" to Windows''s question: that file is replaced by an identical copy of the original'

      # Double-clicking a photo opens it fitted to the window and must not
      # start another program. Right moves to the next photo and Escape
      # returns to the grid. Open, the first item of the right-click menu,
      # then opens the original file in the program Windows uses for that
      # kind of file. Told by the programs that start: one of them must be
      # handed the file, or Windows must ask which program to use (its
      # Open With dialog) because none is set. The same file is then opened
      # the way Explorer opens it, to see that the same program answers.
      function Find-ProgramsShowing($file, $runningBefore) {
        $found = @{}
        foreach ($wait in 1..60) {
          $now = @(Get-CimInstance Win32_Process | Where-Object {
            $runningBefore -notcontains $_.ProcessId -and (
              ($_.CommandLine -and $_.CommandLine.IndexOf($file.Name, [StringComparison]::OrdinalIgnoreCase) -ge 0) -or
              # No program is set for this kind of file, so Windows asks
              # which one to use. That dialog is not handed the file's name
              # on its command line; the shell passes the file another way.
              $_.Name -eq 'OpenWith.exe'
            )
          })
          foreach ($one in $now) { $found[$one.ProcessId] = $one }
          # One program may start another to do the showing: a little
          # longer is waited after the first, for the rest.
          if ($found.Count -gt 0 -and $wait -ge 8) { break }
          Start-Sleep -Milliseconds 500
        }
        return @($found.Values)
      }
      function Get-NewPrograms($runningBefore) {
        (Get-CimInstance Win32_Process | Where-Object { $runningBefore -notcontains $_.ProcessId } |
          ForEach-Object { "$($_.Name) [$($_.CommandLine)]" }) -join '; '
      }
      function Close-Programs($programs) {
        foreach ($one in $programs) { Stop-Process -Id $one.ProcessId -Force -ErrorAction SilentlyContinue }
        Start-Sleep -Seconds 2
      }
      # Windows's own Open with window: the classic title, the question
      # Windows 11 asks, or the OpenWith program that hosts that window.
      function Find-OpenWith($runningBefore) {
        $dialog = [Lightfolder.Desktop]::FindWindow([NullString]::Value, 'Open with')
        if ($dialog -eq [IntPtr]::Zero) {
          $dialog = [Lightfolder.Desktop]::FindWindow([NullString]::Value, 'How do you want to open this file?')
        }
        $program = @(Get-CimInstance Win32_Process | Where-Object {
          $runningBefore -notcontains $_.ProcessId -and $_.Name -eq 'OpenWith.exe'
        })
        $titled = @(Get-Process | Where-Object { $_.MainWindowTitle -match 'Open with|How do you want to open|Select an app' })
        $seen = ($dialog -ne [IntPtr]::Zero) -or ($program.Count -gt 0) -or ($titled.Count -gt 0)
        return [pscustomobject]@{ Dialog = $dialog; Program = $program; Titled = $titled; Seen = $seen }
      }
      # Right-click at a point, choose Open with (the second row), and fail
      # unless Windows's own dialog appears. Escape closes it, so no program
      # is picked and the file is not opened. The file on disk must be unchanged.
      function Show-OpenWith($clickX, $clickY, $pictureName) {
        $beforeHash = (Get-FileHash -LiteralPath $original.FullName).Hash
        $beforeWrite = $original.LastWriteTimeUtc
        $beforeLength = $original.Length
        $runningBefore = @(Get-CimInstance Win32_Process | ForEach-Object { $_.ProcessId })
        [void][Lightfolder.Desktop]::SetForegroundWindow($window)
        Click-At $clickX $clickY -Right
        [void][Lightfolder.Desktop]::SetCursorPos([int]($area.Left + 8), [int]($area.Top + 40))
        Start-Sleep -Milliseconds 200
        Press '{HOME}' 150
        Press '{DOWN}' 80
        Press '{ENTER}'
        $found = $null
        foreach ($wait in 1..30) {
          $found = Find-OpenWith $runningBefore
          if ($found.Seen) { break }
          Start-Sleep -Milliseconds 500
        }
        if ($found.Dialog -eq [IntPtr]::Zero) {
          foreach ($one in @($found.Program)) {
            $proc = Get-Process -Id $one.ProcessId -ErrorAction SilentlyContinue
            if ($proc -and $proc.MainWindowHandle -ne [IntPtr]::Zero) {
              $found.Dialog = $proc.MainWindowHandle
              break
            }
          }
        }
        if ($found.Dialog -eq [IntPtr]::Zero) {
          foreach ($one in @($found.Titled)) {
            if ($one.MainWindowHandle -ne [IntPtr]::Zero) {
              $found.Dialog = $one.MainWindowHandle
              break
            }
          }
        }
        if ($found.Dialog -ne [IntPtr]::Zero) {
          [void][Lightfolder.Desktop]::SetForegroundWindow($found.Dialog)
        }
        Start-Sleep -Milliseconds 500
        Save-Screenshot (Join-Path $env:MENU_SCREENSHOTS $pictureName)
        if (-not $found.Seen) {
          $titles = @(Get-Process | Where-Object MainWindowTitle | ForEach-Object { "$($_.ProcessName): $($_.MainWindowTitle)" }) -join ' | '
          $saidSoFar = if (Test-Path $said) { (Get-Content $said -Raw) } else { '' }
          throw "Open with on $($original.FullName) showed no Windows Open with dialog. Windows that have titles: $titles. Lightfolder said: [$saidSoFar]"
        }
        Press '{ESC}' 800
        Get-Process -Name OpenWith -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
        Start-Sleep -Seconds 1
        $still = Find-OpenWith $runningBefore
        if ($still.Seen) {
          if ($still.Dialog -ne [IntPtr]::Zero) { [void][Lightfolder.Desktop]::SetForegroundWindow($still.Dialog) }
          Press '{ESC}' 400
          Press '%{F4}' 800
          Get-Process -Name OpenWith -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
          Start-Sleep -Seconds 1
        }
        $original.Refresh()
        if ((Get-FileHash -LiteralPath $original.FullName).Hash -ne $beforeHash -or
            $original.Length -ne $beforeLength -or
            $original.LastWriteTimeUtc -ne $beforeWrite) {
          throw "Open with changed $($original.FullName) on disk."
        }
        if ($app.HasExited) { throw 'Lightfolder closed by itself when Open with was chosen.' }
      }
      $runningBefore = @(Get-CimInstance Win32_Process | ForEach-Object { $_.ProcessId })
      [void][Lightfolder.Desktop]::SetCursorPos($px, $py)
      Start-Sleep -Milliseconds 150
      foreach ($press in 1..2) {
        [Lightfolder.Desktop]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
        [Lightfolder.Desktop]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 80
      }
      Start-Sleep -Seconds 3
      $fromDoubleClick = @(Get-CimInstance Win32_Process | Where-Object {
        $runningBefore -notcontains $_.ProcessId -and $_.CommandLine -and
          $_.CommandLine.IndexOf($original.Name, [StringComparison]::OrdinalIgnoreCase) -ge 0
      })
      Save-Screenshot (Join-Path $env:MENU_SCREENSHOTS 'double-click-opened-the-full-view.png')
      if ($fromDoubleClick.Count -ne 0) {
        throw "Double-clicking the tile of $($original.FullName) started a program ($($fromDoubleClick.Name -join ', ')). It should open the photo in Lightfolder."
      }
      if ($app.HasExited) { throw 'Lightfolder closed by itself when a tile was double-clicked.' }
      Press '{RIGHT}' 400
      Press '{ESC}' 500
      Click-At $px $py -Right
      [void][Lightfolder.Desktop]::SetCursorPos([int]($area.Left + 8), [int]($area.Top + 40))
      Start-Sleep -Milliseconds 200
      Press '{HOME}' 150
      Press '{ENTER}'
      $fromLightfolder = @(Find-ProgramsShowing $original $runningBefore)
      Save-Screenshot (Join-Path $env:MENU_SCREENSHOTS 'open-opened-from-lightfolder.png')
      if ($fromLightfolder.Count -eq 0) {
        $saidSoFar = if (Test-Path $said) { (Get-Content $said -Raw) } else { '' }
        throw "Open on the tile of $($original.FullName) started no program that was handed that file. Programs started since: $(Get-NewPrograms $runningBefore). Lightfolder said: [$saidSoFar]"
      }
      if ($app.HasExited) { throw 'Lightfolder closed by itself when Open was chosen.' }
      Close-Programs $fromLightfolder

      $runningBefore = @(Get-CimInstance Win32_Process | ForEach-Object { $_.ProcessId })
      $shell.NameSpace($original.DirectoryName).ParseName($original.Name).InvokeVerb()
      $fromExplorer = @(Find-ProgramsShowing $original $runningBefore)
      Save-Screenshot (Join-Path $env:MENU_SCREENSHOTS 'double-click-2-opened-the-way-explorer-does.png')
      if ($fromExplorer.Count -eq 0) {
        throw "Opening $($original.FullName) the way Explorer does started no program that was handed that file. Programs started since: $(Get-NewPrograms $runningBefore)"
      }
      Close-Programs $fromExplorer
      $ours = @($fromLightfolder | ForEach-Object { $_.Name } | Sort-Object -Unique)
      $theirs = @($fromExplorer | ForEach-Object { $_.Name } | Sort-Object -Unique)
      if (-not ($ours | Where-Object { $theirs -contains $_ })) {
        throw "Open on $($original.Name) in Lightfolder started $($ours -join ', '), but Explorer's way of opening it starts $($theirs -join ', ')."
      }
      Write-Note "Open on the tile of $($original.Name) started $($ours -join ', ') with the original file ($($original.FullName)), the same program that opening the file from Explorer starts"

      # Open with, from the grid and from the full-window view. The second
      # row of the same menu. Windows's own dialog must appear, and closing
      # it must leave the file as it was. Home, then one down, lands on it.
      Show-OpenWith $px $py 'open-with-from-the-grid.png'
      Write-Note "Open with on the tile of $($original.Name) opened Windows's own Open with dialog, and closing it left the file unchanged"
      [void][Lightfolder.Desktop]::SetForegroundWindow($window)
      [void][Lightfolder.Desktop]::SetCursorPos($px, $py)
      Start-Sleep -Milliseconds 150
      foreach ($press in 1..2) {
        [Lightfolder.Desktop]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
        [Lightfolder.Desktop]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 80
      }
      Start-Sleep -Seconds 1
      Save-Screenshot (Join-Path $env:MENU_SCREENSHOTS 'open-with-full-view-before.png')
      Show-OpenWith ([int]($area.Left + $width * 0.5)) ([int]($area.Top + $height * 0.42)) 'open-with-from-the-full-view.png'
      Press '{ESC}' 500
      Write-Note "Open with on the full-window view of $($original.Name) opened Windows's own Open with dialog, and closing it left the file unchanged"

      # What a web browser would do with these: reload, print, find, view
      # source, zoom, and a menu on a right-click away from the tiles. The
      # picture taken afterwards must show the grid where it was, and
      # nothing else.
      Click-At $px $py
      foreach ($keys in '{F5}', '^r', '^p', '^f', '^u', '^{ADD}', '^{ADD}', '%{LEFT}') { Press $keys 700 }
      # On the empty part of the bar at the top. The line at the bottom of
      # the window can lie below the edge of a small screen.
      Click-At ([int]($area.Left + $width * 0.5)) ($area.Top + 56) -Right
      Start-Sleep -Seconds 2
      Save-Screenshot (Join-Path $env:MENU_SCREENSHOTS '7-after-browser-keys-and-a-right-click-off-the-tiles.png')
      if ($app.HasExited) { throw 'Lightfolder closed by itself while the browser keys were pressed.' }
      Click-At ([int]($area.Left + 120)) ([int]($area.Top + $height * 0.5)) -Right
      Save-Screenshot (Join-Path $env:MENU_SCREENSHOTS '8-right-click-on-the-folder-list.png')
      Press '{ESC}'
      Write-Note 'Browser keys (reload, print, find, view source, zoom, back) and right-clicks away from the tiles were tried; the pictures show what happened'

      # A photo whose thumbnail is on screen goes online only, as when
      # OneDrive frees up space. Its tile must keep the thumbnail and gain
      # a small cloud; the picture shows whether it did. Paging down and
      # back has the grid ask about its tiles again.
      $original.Attributes = $original.Attributes -bor [System.IO.FileAttributes]::Offline
      Click-At $px $py
      Press '{PGDN}' 1500
      Press '{PGUP}' 4000
      Save-Screenshot (Join-Path $env:MENU_SCREENSHOTS '9-a-photo-went-online-only.png')
      # And it comes back: the cloud must go without anything being touched.
      $original.Attributes = $original.Attributes -band (-bnot [int][System.IO.FileAttributes]::Offline)
      Start-Sleep -Seconds 9
      Save-Screenshot (Join-Path $env:MENU_SCREENSHOTS '10-the-photo-is-back-on-this-computer.png')
      Write-Note "Marked $($original.Name), whose thumbnail was on screen, as online only, and took the mark off again; the pictures show its tile with and without the small cloud"
    }

    # The app must leave the online-only mark alone: it never opened them.
    foreach ($file in $online) {
      $file.Refresh()
      if (-not ($file.Attributes -band [System.IO.FileAttributes]::Offline)) {
        throw "$($file.FullName) lost its online-only mark."
      }
    }
  } finally {
    if (-not $app.HasExited) {
      if (-not (Test-Path $env:GRID_SCREENSHOT_PATH)) { Save-Screenshot $env:GRID_SCREENSHOT_PATH }
      Stop-Process -Id $app.Id
    }
  }
}

Write-Host 'Windows smoke test passed.'
