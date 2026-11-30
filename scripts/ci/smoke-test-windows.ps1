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
if ($env:GRID_INDEX -and $env:GRID_SCREENSHOT_PATH) {
  if (-not $app.WaitForExit(20000)) { throw 'Lightfolder did not close.' }
  Remove-Item (Join-Path $dataFolder 'index.db*') -Force
  Copy-Item $env:GRID_INDEX (Join-Path $dataFolder 'index.db')
  Write-Host 'Opening Lightfolder on the prepared library ...'
  $app = Start-Process -FilePath $program -PassThru
  try {
    Wait-ForWindow $app
    Start-Sleep -Seconds 8
    if ($app.HasExited) { throw "Lightfolder closed by itself with exit code $($app.ExitCode)." }
  } finally {
    Save-Screenshot $env:GRID_SCREENSHOT_PATH
    if (-not $app.HasExited) { Stop-Process -Id $app.Id }
  }
}

Write-Host 'Windows smoke test passed.'
