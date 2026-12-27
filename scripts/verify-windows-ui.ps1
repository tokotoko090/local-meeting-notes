# Uses only the designated app, a temporary profile and a disposable split fixture.
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -and !$env:LMN_TEST_BASE_MODEL) { throw 'Specify a local test model' }
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
$testRoot = Join-Path $env:RUNNER_TEMP ('profile-' + [guid]::NewGuid())
[void][IO.Directory]::CreateDirectory($testRoot)
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    [void][IO.Directory]::CreateDirectory((Join-Path $testRoot 'rust-models'))
    Copy-Item -LiteralPath $env:LMN_TEST_BASE_MODEL -Destination (Join-Path $testRoot 'rust-models/ggml-base.bin')
}
[IO.File]::WriteAllText((Join-Path $testRoot '.lmn-test'), '')
[IO.File]::WriteAllText((Join-Path $testRoot 'settings.json'), '{"model":"base","transcribe_device":"auto","custom":42}')
$env:LMN_TEST_NO_PREVIEW = '1'
$env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $testRoot 'webview'
$split = (Get-Item -LiteralPath $env:LMN_SPLIT).FullName
if ((Split-Path -Parent $split) -ne (Get-Item -LiteralPath $env:RUNNER_TEMP).FullName -or
    (Split-Path -Leaf $split) -ne '分割 テスト') { throw 'Expected disposable fixture' }
function Get-AppElements {
    $proc.Refresh()
    if ($proc.HasExited) { throw "App exited $($proc.ExitCode)" }
    if (!$proc.MainWindowHandle.ToInt64()) { return }
    $root = [Windows.Automation.AutomationElement]::FromHandle($proc.MainWindowHandle)
    $root.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition)
}
function Wait-Control([string]$Name, [string]$Type = 'Button', [int]$Seconds = 45) {
    $limit = [DateTime]::UtcNow.AddSeconds($Seconds)
    do {
        $items = @(Get-AppElements)
        foreach ($el in $items) {
            try { $current = $el.Current } catch [Windows.Automation.ElementNotAvailableException] { continue }
            if ((!$Name -or ([string]$current.Name).Trim() -eq $Name) -and (!$Type -or $current.ControlType.ProgrammaticName -eq "ControlType.$Type") -and $current.IsEnabled) {
                return $el
            }
            if ($current.Name -eq 'もう一度セットアップ') { $limit = [DateTime]::MinValue }
        }
        Start-Sleep -Milliseconds 400
    } while ([DateTime]::UtcNow -lt $limit)
    $items | ForEach-Object { Write-Host $_.Current.ControlType.ProgrammaticName $_.Current.Name }
    throw "Timed out: $Name ($Type)"
}
function Invoke-AppButton([string]$Text) {
    $button = Wait-Control $Text
    $button.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()
    Write-Host "Clicked $Text"
}
function Open-SplitRecording {
    Invoke-AppButton '保存済み音声'
    $inputBox = Wait-Control '' 'Edit'
    $inputBox.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue($split)
    Invoke-AppButton '録音を開く'
}
function Read-TestData([string]$Path) {
    Get-Content -LiteralPath $Path -Encoding UTF8 -Raw | ConvertFrom-Json
}
foreach ($first in @($true, $false)) {
    $proc = Start-Process -FilePath $env:LMN_TEST_EXE -ArgumentList "--test-profile ""$testRoot""" -PassThru
    try {
        [void](Wait-Control 'STABLE' '')
        if ($first) {
            Invoke-AppButton 'セットアップを開始'
            [void](Wait-Control '保存済み音声' 'Button' 600)
            $settings = Read-TestData (Join-Path $testRoot 'settings.json')
            $marker = Read-TestData (Join-Path $testRoot 'rust-setup-v1.json')
            if ($settings.model -ne 'base' -or $settings.custom -ne 42 -or $marker.actual -notin 'cpu','cuda') { throw 'Setup verification failed' }
            Write-Host "PASS setup $($marker.actual)"
            Open-SplitRecording
            Invoke-AppButton '文字起こしを開始'
            [void](Wait-Control '再度文字起こし' 'Button' 180)
            foreach ($source in 'mic','system') {
                $track = Read-TestData (Join-Path $split ($source + '_transcript.json'))
                if ($track.source_files.Count -ne 6 -or !$track.segments.Count -or $track.segments[-1].end -le 6) { throw "Missing speech in $source" }
            }
            $promptPath = Join-Path $split 'chatgpt_prompt.md'
            $before = (Get-FileHash -LiteralPath $promptPath).Hash
            Write-Host 'PASS synchronized split transcript'
        } else {
            Open-SplitRecording
            Invoke-AppButton '再度文字起こし'
            [void](Wait-Control '戻る')
            Invoke-AppButton '再度文字起こし'
            Invoke-AppButton '中止'
            [void](Wait-Control '再度文字起こし')
            if ((Get-FileHash -LiteralPath $promptPath).Hash -ne $before) { throw 'Cancel changed prompt' }
            Invoke-AppButton '再度文字起こし'
            [void](Wait-Control '戻る')
            Invoke-AppButton '再度文字起こし'
            Invoke-AppButton '残った音声で続行'
            [void](Wait-Control '再度文字起こし' 'Button' 180)
            $track = Read-TestData (Join-Path $split 'mic_transcript.json')
            if (!$track.warnings.Count -or $track.segments[-1].end -le 6) { throw 'Missing warning or offset' }
            Write-Host 'PASS restart, missing file warning, cancel and continue'
        }
        if (!$proc.CloseMainWindow() -or !$proc.WaitForExit(20000) -or $proc.ExitCode) { throw 'Normal exit failed' }
    } finally {
        if (!$proc.HasExited) { $proc.Kill() }
    }
    if ($first) { Rename-Item -LiteralPath (Join-Path $split 'mic_002.wav') -NewName 'removed.wav' }
}
