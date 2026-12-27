# Regenerate the public domain smoke fixture; never use personal audio here.
[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$env:PSModulePath = (Join-Path $PSHOME 'Modules') + ';' + $env:PSModulePath
$resources = Join-Path (Split-Path -Parent $PSScriptRoot) 'src-tauri\resources'
$target = Join-Path $resources 'test.wav'
$temp = Join-Path $resources ([System.IO.Path]::GetRandomFileName())
[void][System.IO.Directory]::CreateDirectory($resources)
try {
    $curl = Join-Path $env:SystemRoot 'System32/curl.exe'
    & $curl -fsSL --proto '=https' --proto-redir '=https' 'https://raw.githubusercontent.com/ggml-org/whisper.cpp/b5907/samples/jfk.wav' -o $temp
    if ($LASTEXITCODE -or (Get-FileHash -LiteralPath $temp).Hash -ne '59DFB9A4ACB36FE2A2AFFC14BACBEE2920FF435CB13CC314A08C13F66BA7860E') {
        throw 'Unexpected upstream JFK sample.'
    }
    # Keep the first 5.96s of 16 kHz mono PCM so the 1s rotation test writes six parts.
    # Strip this pinned source's 34-byte LIST chunk. Recalculate both RIFF sizes.
    $inputBytes = [IO.File]::ReadAllBytes($temp)
    $size = 95360 * 2
    $wav = [byte[]]::new(44 + $size)
    [Array]::Copy($inputBytes, 0, $wav, 0, 36)
    [Array]::Copy($inputBytes, 70, $wav, 36, 8 + $size)
    [BitConverter]::GetBytes([int]($size + 36)).CopyTo($wav, 4)
    [BitConverter]::GetBytes([int]$size).CopyTo($wav, 40)
    [IO.File]::WriteAllBytes($temp, $wav)
    if ((Get-FileHash -LiteralPath $temp).Hash -ne 'E980C2348A545BF8EDA700D835186BE38171A6C068D6FC048FF86BADD885C056') {
        throw 'Unexpected test fixture.'
    }
    [System.IO.File]::Copy($temp, $target, $true)
    Write-Host "Created $target"
} finally {
    [System.IO.File]::Delete($temp)
}
