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
$app = Start-Process -FilePath $program -PassThru
try {
  Wait-ForWindow $app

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
    # Every second JPEG among the first 16 photos of every folder. The grid
    # opens in date order, which shows one folder after another, so
    # whichever folder is oldest has some of these on the first screen.
    $marked = @(Get-ChildItem $env:GRID_LIBRARY -Recurse -File -Filter 'IMG_00*.jpg' |
      Where-Object { $_.BaseName -match '^IMG_00(0[2468]|1[0246])$' })
    foreach ($file in $marked) {
      $file.Attributes = $file.Attributes -bor [System.IO.FileAttributes]::Offline
      $online += $file
    }
    Write-Note "Marked $($online.Count) photos as online only"
  }

  Write-Host 'Opening Lightfolder on the prepared library ...'
  $started = Get-Date
  $app = Start-Process -FilePath $program -PassThru
  try {
    Wait-ForWindow $app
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
    $videoNote = (python scripts/ci/check-video-thumbnails.py (Join-Path $dataFolder 'index.db') $cache --wait-seconds 900 | Out-String).Trim()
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
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out RECT area);
[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32.dll")] public static extern void mouse_event(uint what, uint x, uint y, uint data, UIntPtr extra);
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
