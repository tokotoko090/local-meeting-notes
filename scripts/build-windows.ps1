param([switch]$UseInstalledPythonDependencies, [switch]$AppOnly, [switch]$Dev, [string]$PythonPath)

$ErrorActionPreference = "Stop"

$root = Resolve-Path (Join-Path $PSScriptRoot "..")
Set-Location $root

$version = (node -p "require('./package.json').version").Trim()
if (-not $version) {
  throw "Could not read package.json version."
}

$suffix = if ($Dev) { "Dev" } else { "" }
Write-Host "Building Local Meeting Notes $suffix $version"

npm.cmd run build
if ($LASTEXITCODE -ne 0) { throw "Build command failed with exit code $LASTEXITCODE" }

$python = $PythonPath
if ($python) {
  $python = (Resolve-Path -LiteralPath $python).Path
} else {
  $python = Join-Path $root ".venv\Scripts\python.exe"
  if (-not (Test-Path -LiteralPath $python)) { $python = "python" }
}

if (-not $UseInstalledPythonDependencies) {
  & $python -m pip install -r backend\installer-requirements.txt -r backend\build-requirements.txt
  if ($LASTEXITCODE -ne 0) { throw "Build command failed with exit code $LASTEXITCODE" }
}

$ffmpeg = Join-Path $root "vendor/ffmpeg-windows-x64"
if (-not (Test-Path -LiteralPath (Join-Path $ffmpeg "ffmpeg.exe"))) {
  $ffmpegRun = gh run list --repo tokotoko090/local-meeting-notes --workflow ffmpeg-windows.yml --status success --limit 1 --json databaseId --jq ".[0].databaseId"
  if ($LASTEXITCODE -ne 0 -or -not $ffmpegRun) { throw "Obtain the pinned FFmpeg artifact. See docs/RELEASING.md." }
  gh run download $ffmpegRun --repo tokotoko090/local-meeting-notes --name ffmpeg-windows-x64 --dir $ffmpeg
  if ($LASTEXITCODE -ne 0) { throw "Could not obtain the pinned FFmpeg artifact." }
}
& $python scripts/verify-bundled-ffmpeg.py $ffmpeg
if ($LASTEXITCODE -ne 0) { throw "The bundled FFmpeg did not pass validation." }

$workPath = Join-Path "build" ("pyinstaller-" + (Get-Date -Format "yyyyMMddHHmmss"))
if (Test-Path -LiteralPath "dist-app") {
  $distPath = (Resolve-Path -LiteralPath "dist-app").Path
  if ($distPath -ne (Join-Path $root "dist-app")) { throw "Unexpected dist-app target: $distPath" }
  if ((Get-Item -LiteralPath $distPath).Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "Refusing to remove a linked dist-app directory." }
  Remove-Item -LiteralPath $distPath -Recurse -Force
}
New-Item -ItemType Directory -Force -Path release | Out-Null

& $python -m PyInstaller --noconfirm --clean --distpath dist-app --workpath $workPath LocalMeetingNotes.spec
if ($LASTEXITCODE -ne 0) { throw "Build command failed with exit code $LASTEXITCODE" }

$iconArgs = @("scripts/build-icon.py", "dist-app")
$packageArgs = @("scripts/package-windows.cjs")
if ($Dev) {
  $iconArgs += "--dev"
  $packageArgs += "--dev"
}
& $python @iconArgs
if ($LASTEXITCODE -ne 0) { throw "Windows icon generation failed." }

node @packageArgs
if ($LASTEXITCODE -ne 0) { throw "Electron packaging failed with exit code $LASTEXITCODE" }
if (-not (Test-Path -LiteralPath "dist-app\desktop\LocalMeetingNotes$suffix.exe")) {
  throw "The packaged executable does not match the requested edition."
}

if (-not $AppOnly) {
  $makensis = Get-Command makensis.exe -ErrorAction SilentlyContinue
  $makensisPath = if ($makensis) { $makensis.Source } else { $null }
  if (-not $makensis) {
    $candidateMakensis = @(
      "${env:ProgramFiles(x86)}\NSIS\makensis.exe",
      "$env:ProgramFiles\NSIS\makensis.exe",
      "$env:LOCALAPPDATA\Programs\NSIS\makensis.exe"
    ) | Where-Object { $_ -and (Test-Path -LiteralPath $_) } | Select-Object -First 1
    if ($candidateMakensis) {
      $makensisPath = $candidateMakensis
    } else {
      throw "makensis.exe was not found. Install NSIS and retry."
    }
  }

  $nsisOptions = @("/INPUTCHARSET", "UTF8", "/DAPP_VERSION=$version")
  if ($Dev) { $nsisOptions += "/DDEV_EDITION=1" }
  $nsisOptions += "installer/LocalMeetingNotes.nsi"
  & $makensisPath @nsisOptions
  if ($LASTEXITCODE -ne 0) { throw "Build command failed with exit code $LASTEXITCODE" }

  $installer = Join-Path $root "release\LocalMeetingNotes${suffix}Setup-$version.exe"
  if (-not (Test-Path -LiteralPath $installer)) {
    throw "NSIS did not create $installer"
  }

  Get-Item -LiteralPath $installer | Select-Object FullName, Length, LastWriteTime
}

$production = Join-Path $root $(if ($Dev) { "production-dev" } else { "production" })
$previous = Join-Path $root "dist-app\previous-production"
$running = Get-Process "LocalMeetingNotes$suffix",LocalMeetingNotesBackend -ErrorAction SilentlyContinue |
  Where-Object { $_.Path -and $_.Path.StartsWith("$production\", [StringComparison]::OrdinalIgnoreCase) }
if ($running) { throw "Close the project app before replacing the production build." }
if (Test-Path -LiteralPath $production) {
  $existing = Get-Item -LiteralPath $production
  if ($existing.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "Unexpected production link." }
  Move-Item -LiteralPath $production -Destination $previous
}
try {
  Move-Item -LiteralPath (Join-Path $root "dist-app\desktop") -Destination $production
} catch {
  if (Test-Path -LiteralPath $previous) { Move-Item -LiteralPath $previous -Destination $production }
  throw
}
Write-Host "Production app: $production\LocalMeetingNotes$suffix.exe"

foreach ($generated in @((Join-Path $root "dist-app"), (Join-Path $root "dist"), (Join-Path $root $workPath))) {
  $item = Get-Item -LiteralPath $generated
  if ($item.FullName -ne $generated -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
    throw "Unexpected build directory: $generated"
  }
  Remove-Item -LiteralPath $generated -Recurse -Force
}
