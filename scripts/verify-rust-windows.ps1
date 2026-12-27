# Installs software and updates HKCU and desktop shortcuts. Ephemeral hosted CI only.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:RUNNER_OS -ne 'Windows') {
    throw 'This test must run on an ephemeral Windows GitHub-hosted runner.'
}
Set-Location -LiteralPath (Split-Path -Parent $PSScriptRoot)
$version = (Get-Content -LiteralPath 'package.json' -Raw -Encoding UTF8 | ConvertFrom-Json).version
$stable = (Get-Item -LiteralPath "release/LocalMeetingNotesSetup-$version.exe").FullName
$legacy = Join-Path $env:RUNNER_TEMP 'LocalMeetingNotesSetup-1.2.2.exe'
$registry = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\LocalMeetingNotes'
$install = Join-Path $env:RUNNER_TEMP '会議 テスト'
$exe = Join-Path $install 'LocalMeetingNotes.exe'
if ((Test-Path -LiteralPath $registry) -or (Test-Path -LiteralPath $install)) {
    throw 'The test requires a clean installation environment.'
}
& "$env:SystemRoot\System32\curl.exe" --fail --location --retry 3 --output $legacy https://github.com/tokotoko090/local-meeting-notes/releases/download/v1.2.2/LocalMeetingNotesSetup-1.2.2.exe
if ($LASTEXITCODE -or (Get-FileHash -LiteralPath $legacy -Algorithm SHA256).Hash -ne '7dd286079e82a755d2c7b683ece2cf17e17622d787b2648f32b51bac39240f47') {
    throw 'Failed to verify the published v1.2.2 installer.'
}

function Install-MeetingNotesForCI([string]$Installer, [string]$ExpectedVersion, [string]$Options) {
    $process = Start-Process -FilePath $Installer -ArgumentList $Options -WindowStyle Hidden -Wait -PassThru
    if ($process.ExitCode -ne 0) { throw "Installer failed: $($process.ExitCode)" }
    $registration = Get-ItemProperty -LiteralPath $registry
    $registered = (Get-Item -LiteralPath $registration.InstallLocation).FullName
    if ($registration.DisplayVersion -ne $ExpectedVersion -or $registered -ne (Get-Item -LiteralPath $install).FullName -or
        -not (Test-Path -LiteralPath $exe -PathType Leaf)) {
        throw "Wrong installation or registry entry for $ExpectedVersion"
    }
}

# NSIS /D= is unquoted and must be the final argument. The upgrade must reuse HKCU.
Install-MeetingNotesForCI $legacy '1.2.2' "/S /D=$install"
$previous = (Get-FileHash -LiteralPath $exe).Hash
$audio = Join-Path $install 'output/テスト/mic.wav'
$settings = Join-Path $install 'settings.json'
[void][IO.Directory]::CreateDirectory((Split-Path -Parent $audio))
Copy-Item -LiteralPath 'src-tauri/resources/test.wav' -Destination $audio
[IO.File]::WriteAllText($settings, '{"model":"base","custom":42}')
$before = Get-FileHash -LiteralPath $audio,$settings
Install-MeetingNotesForCI $stable $version '/S'
if ($previous -eq (Get-FileHash -LiteralPath $exe).Hash) { throw 'The old executable was not replaced.' }
foreach ($item in $before) {
    if ((Get-FileHash -LiteralPath $item.Path).Hash -ne $item.Hash) { throw "Upgrade changed $($item.Path)" }
}
# A clean install must not rely on leftover Electron or Python files from the upgrade.
$upgraded = (Get-FileHash -LiteralPath $exe).Hash
$install = Join-Path $env:RUNNER_TEMP '新規 インストール'
if (Test-Path -LiteralPath $install) { throw 'Clean install destination is not empty.' }
$exe = Join-Path $install 'LocalMeetingNotes.exe'
Install-MeetingNotesForCI $stable $version "/S /D=$install"
if ($upgraded -ne (Get-FileHash -LiteralPath $exe).Hash) { throw 'Clean and upgraded executable hashes differ.' }
$env:LMN_TEST_EXE = $exe
Get-Service Audiosrv,AudioEndpointBuilder
Start-Service Audiosrv
Get-Service Audiosrv,AudioEndpointBuilder
$node = (Get-Command node.exe).Source
Get-Item -LiteralPath $exe | Format-List FullName,Length,VersionInfo
Get-ChildItem -LiteralPath (Join-Path (Get-Item 'Env:ProgramFiles(x86)').Value 'Microsoft\EdgeWebView\Application') -ErrorAction Continue
Get-Process -Id $PID | Format-List SessionId,Name
Get-ItemProperty 'HKLM:\SOFTWARE\Policies\Microsoft\Edge*' -ErrorAction Continue | Select-Object DeveloperToolsAvailability,RemoteDebuggingAllowed
$env:Path = Join-Path $env:SystemRoot 'System32'
& $node scripts/test-rust-dev.cjs --setup --stable --download
if ($LASTEXITCODE) { throw 'Installed app test failed.' }
