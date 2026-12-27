# Run with Windows PowerShell 5.1 at build time only. Keep the UTF-8 BOM for the Japanese text.
[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Speech
$resources = Join-Path (Split-Path -Parent $PSScriptRoot) 'src-tauri\resources'
$target = Join-Path $resources 'test.wav'
$synth = [System.Speech.Synthesis.SpeechSynthesizer]::new()
$temp = Join-Path $resources ([System.IO.Path]::GetRandomFileName())
try {
    $voice = $synth.GetInstalledVoices() |
        Where-Object { $_.Enabled -and $_.VoiceInfo.Culture.Name -eq 'ja-JP' } |
        Select-Object -First 1
    if (-not $voice) {
        throw 'A Japanese Windows desktop speech voice is required to regenerate test.wav.'
    }
    $synth.SelectVoice($voice.VoiceInfo.Name)
    $format = [System.Speech.AudioFormat.SpeechAudioFormatInfo]::new(
        16000, [System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen,
        [System.Speech.AudioFormat.AudioChannel]::Mono)
    [void][System.IO.Directory]::CreateDirectory($resources)
    $synth.SetOutputToWaveFile($temp, $format)
    $synth.Speak('こんにちは。これは会議の音声を確認するためのテストです。')
    $synth.SetOutputToNull()
    if ((Get-Item -LiteralPath $temp).Length -lt 32000) { throw 'Speech synthesis produced too little audio.' }
    [System.IO.File]::Copy($temp, $target, $true)
    Write-Host "Created $target using $($voice.VoiceInfo.Name)"
} finally {
    $synth.Dispose()
    [System.IO.File]::Delete($temp)
}
