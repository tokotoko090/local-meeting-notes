[CmdletBinding()]
param([switch]$AppOnly)
$ErrorActionPreference = 'Stop'
$env:PSModulePath = (Join-Path $PSHOME 'Modules') + ';' + $env:PSModulePath
Set-StrictMode -Version Latest
$root = Split-Path -Parent $PSScriptRoot
$target = Join-Path $root 'src-tauri/target'
$stage = Join-Path $target 'stable'
$cargo = Join-Path $HOME '.cargo/bin/cargo.exe'
if (-not (Test-Path -LiteralPath $cargo)) { $cargo = (Get-Command cargo.exe).Source }

Push-Location -LiteralPath $root
try {
    $version = (Get-Content -LiteralPath package.json -Raw -Encoding UTF8 | ConvertFrom-Json).version
    if ($version -notmatch '^\d+\.\d+\.\d+$') { throw 'Invalid stable release version.' }
    & npm.cmd run build:rust-ui
    if ($LASTEXITCODE) { throw 'React build failed.' }
    & $cargo build --manifest-path src-tauri/Cargo.toml --target-dir $target --locked --release --features stable
    if ($LASTEXITCODE) { throw 'Rust build failed.' }

    # Always package a fresh tree. Never pick up extra DLLs or data from a Dev deployment.
    $work = [IO.Directory]::CreateDirectory((Join-Path $target ('package-' + [guid]::NewGuid()))).FullName
    $exe = Join-Path $work 'LocalMeetingNotes.exe'
    Copy-Item -LiteralPath (Join-Path $target 'release/local-meeting-notes-dev.exe') -Destination $exe
    $info = [Diagnostics.FileVersionInfo]::GetVersionInfo($exe)
    if ($info.ProductName -ne 'Local Meeting Notes' -or $info.ProductVersion -ne $version) {
        throw "Unexpected Stable binary: $($info.ProductName) $($info.ProductVersion)"
    }
    $resources = [IO.Directory]::CreateDirectory((Join-Path $work 'resources')).FullName
    & (Join-Path $PSScriptRoot 'prepare-whisper.ps1') -Destination $resources
    & (Join-Path $PSScriptRoot 'prepare-notices.ps1') -Destination (Join-Path $resources 'notices')
    Copy-Item -LiteralPath 'src-tauri/resources/test.wav','installer/apply-update.ps1' -Destination $resources
    Copy-Item -LiteralPath 'src-tauri/icons/stable.ico' -Destination (Join-Path $resources 'AppIcon.ico')
    Copy-Item -LiteralPath 'THIRD_PARTY_NOTICES.md' -Destination $work
    $names = @('LocalMeetingNotes.exe','resources','THIRD_PARTY_NOTICES.md','Uninstall.exe')
    [IO.File]::WriteAllLines((Join-Path $resources 'update-files.txt'), $names)

    # Uninstall only known application files. The install directory also contains user recordings.
    $remove = foreach ($item in (Get-ChildItem -LiteralPath $work -Force -Recurse | Sort-Object { $_.FullName.Length } -Descending)) {
        $relative = $item.FullName.Substring($work.Length + 1)
        if ($relative -match '[$"]') { throw "Unexpected NSIS filename: $relative" }
        $command = if ($item.PSIsContainer) { 'RMDir' } else { 'Delete' }
        $command + ' "$INSTDIR\' + $relative + '"'
    }
    [IO.File]::WriteAllLines((Join-Path $target 'uninstall-stable.nsh'), [string[]]$remove, [Text.Encoding]::UTF8)
    if (Test-Path -LiteralPath $stage) {
        $old = Get-Item -LiteralPath $stage
        if ($old.FullName -ne $stage -or ($old.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw "Unexpected Stable build directory: $stage"
        }
        if (Get-Process -Name LocalMeetingNotes -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq (Join-Path $stage 'LocalMeetingNotes.exe') }) {
            throw 'Close the unpacked Stable app before rebuilding.'
        }
        Remove-Item -LiteralPath $stage -Recurse -Force
    }
    Move-Item -LiteralPath $work -Destination $stage
    if ($AppOnly) { return }

    $makensis = Get-Command makensis.exe -ErrorAction SilentlyContinue
    $compiler = if ($makensis) { $makensis.Source } else {
        @(
            (Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'NSIS/makensis.exe'),
            "$env:ProgramFiles\NSIS\makensis.exe",
            "$env:LOCALAPPDATA\Programs\NSIS\makensis.exe"
        ) | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
    }
    if (-not $compiler) { throw 'Install NSIS and retry.' }
    [void][IO.Directory]::CreateDirectory((Join-Path $root 'release'))
    & $compiler /INPUTCHARSET UTF8 "/DAPP_VERSION=$version" /DRUST_STABLE=1 installer/LocalMeetingNotes.nsi
    if ($LASTEXITCODE) { throw 'Stable installer packaging failed.' }
    $installer = Get-Item -LiteralPath (Join-Path $root "release/LocalMeetingNotesSetup-$version.exe")
    if ($installer.Length -gt 1GB) { throw 'Installer exceeds the v1.2.2 automatic update limit.' }
    Get-FileHash -LiteralPath $installer.FullName
} finally {
    Pop-Location
}
