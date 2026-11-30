# Loads a prepared 50,000-item library into the installed app, then drives
# the app's window to measure the grid: scrolling, sorting, selecting.
# Used by the automatic build in .github/workflows/build.yml, after
# smoke-test-windows.ps1 has installed the app.
#
# Needs GRID_INDEX (the prepared index file) and GRID_SCREENSHOT_PATH.

$ErrorActionPreference = 'Stop'

$program = Join-Path $env:LOCALAPPDATA 'Lightfolder\lightfolder.exe'
if (-not (Test-Path $program)) { throw "Lightfolder is not installed at $program." }

# Only one copy can run, so the copy the step before opened must be gone.
$deadline = (Get-Date).AddSeconds(20)
while (Get-Process -Name lightfolder -ErrorAction SilentlyContinue) {
  if ((Get-Date) -gt $deadline) { throw 'Lightfolder is still running from the step before.' }
  Start-Sleep -Milliseconds 500
}

$dataFolder = Join-Path $env:LOCALAPPDATA 'com.lightfolder.desktop'
Remove-Item (Join-Path $dataFolder 'index.db*') -Force
Copy-Item $env:GRID_INDEX (Join-Path $dataFolder 'index.db')
Write-Host "Put the prepared index at $dataFolder\index.db"

# The window is drawn by Microsoft's web engine (WebView2), and the tool
# that drives it (Edge WebDriver) must be the very same version.
function Get-WebEngineVersion {
  $client = 'Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
  foreach ($root in 'HKLM:\SOFTWARE\WOW6432Node', 'HKLM:\SOFTWARE', 'HKCU:\SOFTWARE') {
    $entry = Get-ItemProperty -LiteralPath "$root\$client" -Name pv -ErrorAction SilentlyContinue
    if ($entry -and $entry.pv -and $entry.pv -ne '0.0.0.0') { return $entry.pv }
  }
  throw 'Could not find which version of WebView2 is installed.'
}

function Get-DriverVersion($driver) {
  if ("$(& $driver --version)" -match '\d+\.\d+\.\d+\.\d+') { return $Matches[0] }
  throw "Could not read the version of $driver."
}

$engineVersion = Get-WebEngineVersion
$driver = Join-Path $env:EdgeWebDriver 'msedgedriver.exe'
$driverVersion = Get-DriverVersion $driver
Write-Host "WebView2 is version $engineVersion; the Edge WebDriver on this machine is version $driverVersion."

if ($driverVersion -ne $engineVersion) {
  $folder = Join-Path $env:RUNNER_TEMP "edgedriver-$engineVersion"
  $zip = "$folder.zip"
  $downloaded = $false
  foreach ($site in 'https://msedgedriver.microsoft.com', 'https://msedgedriver.azureedge.net') {
    $address = "$site/$engineVersion/edgedriver_win64.zip"
    try {
      Invoke-WebRequest -Uri $address -OutFile $zip
      $downloaded = $true
      Write-Host "Downloaded the matching Edge WebDriver from $address"
      break
    } catch {
      Write-Warning "Could not download ${address}: $_"
    }
  }
  if (-not $downloaded) { throw "No Edge WebDriver for WebView2 $engineVersion could be downloaded." }
  Expand-Archive -Path $zip -DestinationPath $folder -Force
  $driver = Join-Path $folder 'msedgedriver.exe'
  Write-Host "Using Edge WebDriver version $(Get-DriverVersion $driver)."
}

# Start the app with its web engine listening for the driver. Letting the
# driver start the app was tried on GitHub's Windows machines and did not
# work: the engine started without that option, and the driver waited a
# minute for a window that never answered. Why is not known.
$port = 9222
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=$port"
$app = Start-Process -FilePath $program -PassThru
Remove-Item Env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS

try {
  $engine = $null
  $deadline = (Get-Date).AddSeconds(60)
  while (-not $engine -and (Get-Date) -lt $deadline) {
    if ($app.HasExited) { throw "Lightfolder closed by itself with exit code $($app.ExitCode)." }
    try {
      $engine = Invoke-RestMethod -Uri "http://127.0.0.1:$port/json/version" -TimeoutSec 2
    } catch {
      Start-Sleep -Seconds 1
    }
  }
  if (-not $engine) {
    Write-Host 'The web engine was started like this:'
    Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" |
      Where-Object { $_.CommandLine -notmatch '--type=' } |
      ForEach-Object { Write-Host $_.CommandLine }
    throw "The app's web engine did not listen on port $port within 60 seconds."
  }
  Write-Host "The app's web engine ($($engine.Browser)) is listening on port $port."

  Add-Content $env:GITHUB_STEP_SUMMARY "### The grid in the installed app: Windows`n``````"
  node scripts/measure-grid.mjs --attach "127.0.0.1:$port" --native-driver $driver --expect 50000 `
    --screenshot $env:GRID_SCREENSHOT_PATH --summary $env:GITHUB_STEP_SUMMARY
  $result = $LASTEXITCODE
  Add-Content $env:GITHUB_STEP_SUMMARY '```'
  if ($result -ne 0) { throw 'Measuring the grid failed; see above.' }
} finally {
  if (-not $app.HasExited) { Stop-Process -Id $app.Id }
}
