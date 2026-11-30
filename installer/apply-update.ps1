param(
  [Parameter(Mandatory)][string]$Installer,
  [Parameter(Mandatory)][string]$Digest,
  [Parameter(Mandatory)][long]$Length,
  [Parameter(Mandatory)][string]$InstallDir,
  [Parameter(Mandatory)][int]$DesktopPid,
  [Parameter(Mandatory)][int]$BackendPid
)
$ErrorActionPreference = 'Stop'
$state = Join-Path $PSScriptRoot 'applying'
$failure = Join-Path $PSScriptRoot 'update-error.txt'
$backup = $null
$names = @()
$moved = @()
$installStarted = $false
try {
  Set-Content -LiteralPath $state -Value $PID -Encoding ASCII
  foreach ($processId in @($DesktopPid, $BackendPid)) {
    $process = Get-Process -Id $processId -ErrorAction SilentlyContinue
    if ($process -and -not $process.WaitForExit(45000)) { throw 'Application did not exit.' }
  }
  if ((Get-Item -LiteralPath $Installer).Length -ne $Length -or
      (Get-FileHash -LiteralPath $Installer -Algorithm SHA256).Hash -ne $Digest) {
    throw 'Installer integrity check failed.'
  }
  $exe = Join-Path $InstallDir 'LocalMeetingNotes.exe'
  $signature = Get-AuthenticodeSignature -LiteralPath $exe
  if ($signature.Status -eq 'Valid') {
    $incoming = Get-AuthenticodeSignature -LiteralPath $Installer
    if ($incoming.Status -ne 'Valid' -or $incoming.SignerCertificate.Subject -ne $signature.SignerCertificate.Subject) {
      throw 'Installer publisher signature does not match.'
    }
  }
  # Only packaged application paths are eligible for replacement. Settings and recordings share this root.
  $manifest = Join-Path $InstallDir 'resources\update-files.txt'
  $names = @(Get-Content -LiteralPath $manifest -Encoding UTF8)
  if ('LocalMeetingNotes.exe' -notin $names -or 'resources' -notin $names -or
      ($names | Where-Object { $_ -notmatch '^(resources|locales|LICENSES\.chromium\.html|LICENSE|THIRD_PARTY_NOTICES\.md|version|[A-Za-z0-9_.-]+\.(exe|dll|pak|dat|bin|json))$' -or $_ -eq 'settings.json' })) {
    throw 'Application file list is invalid.'
  }
  $backup = Join-Path $InstallDir ('.update-backup-' + [guid]::NewGuid().ToString('N'))
  New-Item -ItemType Directory -Path $backup | Out-Null
  foreach ($name in $names) {
    $source = Join-Path $InstallDir $name
    if (-not (Test-Path -LiteralPath $source)) { continue }
    if ((Get-Item -LiteralPath $source).Attributes -band [IO.FileAttributes]::ReparsePoint) {
      throw 'Application file list contains a linked path.'
    }
    Move-Item -LiteralPath $source -Destination $backup
    $moved += $name
  }
  $installStarted = $true
  $install = Start-Process -FilePath $Installer -ArgumentList ("/S /D=" + $InstallDir) -WindowStyle Hidden -PassThru -Wait
  if ($install.ExitCode -ne 0) { throw "Installer failed with exit code $($install.ExitCode)." }
  if (-not (Test-Path -LiteralPath $exe)) { throw 'Installed executable is missing.' }
} catch {
  $message = $_.Exception.Message
  try {
    if ($installStarted) {
      $failed = Join-Path $backup 'failed'
      New-Item -ItemType Directory -Path $failed | Out-Null
      foreach ($name in $names) {
        $target = Join-Path $InstallDir $name
        if (Test-Path -LiteralPath $target) { Move-Item -LiteralPath $target -Destination $failed }
      }
    }
    foreach ($name in $moved) { Move-Item -LiteralPath (Join-Path $backup $name) -Destination $InstallDir }
  } catch { $message += " Restore failed. Backup: $backup. " + $_.Exception.Message }
  [IO.File]::WriteAllText($failure, $message)
  exit 1
} finally {
  Remove-Item -LiteralPath $state -Force -ErrorAction SilentlyContinue
}
if ($backup -and [IO.Path]::GetDirectoryName($backup) -eq $InstallDir -and [IO.Path]::GetFileName($backup) -match '^\.update-backup-[a-f0-9]{32}$') {
  Remove-Item -LiteralPath $backup -Recurse -Force -ErrorAction SilentlyContinue
}
Remove-Item -LiteralPath $failure,$Installer -Force -ErrorAction SilentlyContinue
