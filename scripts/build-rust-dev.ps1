[CmdletBinding()]
param([switch]$Shortcut)
$ErrorActionPreference = 'Stop'
$env:PSModulePath = (Join-Path $PSHOME 'Modules') + ';' + $env:PSModulePath
Set-StrictMode -Version Latest
$root = Split-Path -Parent $PSScriptRoot
$out = Join-Path $root 'rust-dev'
$exe = Join-Path $out 'LocalMeetingNotesDev.exe'
$cargo = Join-Path $HOME '.cargo/bin/cargo.exe'
if (-not (Test-Path -LiteralPath $cargo)) { $cargo = (Get-Command cargo.exe).Source }
Push-Location -LiteralPath $root
try {
    if (Get-Process -Name LocalMeetingNotesDev -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }) {
        throw 'Close the running Rust Dev app before rebuilding.'
    }
    & npm.cmd run build:rust-ui
    if ($LASTEXITCODE) { throw 'React build failed.' }
    & (Join-Path $PSScriptRoot 'prepare-whisper.ps1')
    $target = Join-Path $root 'src-tauri/target'
    & $cargo build --manifest-path src-tauri/Cargo.toml --target-dir $target --locked --release
    if ($LASTEXITCODE) { throw 'Rust build failed.' }
    [void][IO.Directory]::CreateDirectory($out)
    $resources = Join-Path $out 'resources'
    [void][IO.Directory]::CreateDirectory($resources)
    foreach ($backend in 'cpu','gpu') {
        Copy-Item -LiteralPath (Join-Path $root "src-tauri/resources/$backend") -Destination $resources -Recurse -Force
    }
    Copy-Item -LiteralPath 'src-tauri/resources/test.wav' -Destination $resources -Force
    Copy-Item -LiteralPath (Join-Path $target 'release/local-meeting-notes-dev.exe') -Destination $exe -Force
    if ($Shortcut) {
        $desktop = [Environment]::GetFolderPath('DesktopDirectory')
        $link = Join-Path $desktop 'Local Meeting Notes (Dev).lnk'
        $shell = New-Object -ComObject WScript.Shell
        $shortcutFile = $shell.CreateShortcut($link)
        if ((Test-Path -LiteralPath $link) -and $shortcutFile.TargetPath -ne $exe) {
            $backup = Join-Path $root '.validation/pre-rust-dev.lnk'
            if (-not (Test-Path -LiteralPath $backup)) { Copy-Item -LiteralPath $link -Destination $backup }
        }
        $shortcutFile.TargetPath = $exe
        $shortcutFile.Arguments = ''
        $shortcutFile.WorkingDirectory = $out
        $shortcutFile.IconLocation = "$exe,0"
        $shortcutFile.Save()
        if ($shell.CreateShortcut($link).TargetPath -ne $exe) { throw 'Shortcut verification failed.' }
    }
    Write-Host "Ready: $exe"
} finally {
    Pop-Location
}
