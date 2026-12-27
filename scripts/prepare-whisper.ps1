# Windows x64 builds. These are pinned release inputs, never user models.
[CmdletBinding()]
param([string]$Destination)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
Add-Type -AssemblyName System.IO.Compression.FileSystem

$tag = 'b5907'
$repo = 'ggml-org/whisper.cpp'
$root = Split-Path -Parent $PSScriptRoot
$cache = [IO.Directory]::CreateDirectory((Join-Path $root ".validation/whisper-$tag")).FullName
$resources = if ($Destination) { $Destination } else { Join-Path $root 'src-tauri/resources' }

# App-local dependencies for whisper-cli and the dynamically loaded GGML CPU DLLs.
# Use the installed build tools' x64 redistributables, never DLLs copied from System32.
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
$vs = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if (-not $vs) { throw 'Install Visual Studio Build Tools with the C++ x64 toolchain.' }
$version = [IO.File]::ReadAllText((Join-Path $vs 'VC/Auxiliary/Build/Microsoft.VCRedistVersion.default.txt')).Trim()
$redist = Join-Path $vs "VC/Redist/MSVC/$version/x64"
$crt = Get-ChildItem -LiteralPath $redist -Directory -Filter 'Microsoft.VC*.CRT' | Select-Object -First 1
$omp = Get-ChildItem -LiteralPath $redist -Directory -Filter 'Microsoft.VC*.OpenMP' | Select-Object -First 1
if (-not $crt -or -not $omp) { throw "Missing CRT or OpenMP x64 redistributables in $redist" }

function Get-VerifiedWhisperFile([string]$Uri, [string]$Name, [string]$Sha256) {
    $path = Join-Path $cache $Name
    if ((Test-Path -LiteralPath $path -PathType Leaf) -and
        (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -eq $Sha256) {
        return $path
    }
    $partial = "$path.part"
    Write-Host "Downloading $Name"
    $curl = Join-Path $env:SystemRoot 'System32/curl.exe'
    & $curl --proto '=https' --proto-redir '=https' --fail --location --retry 2 --silent --show-error --output $partial $Uri
    if ($LASTEXITCODE -ne 0) { throw "Download failed: $Name" }
    if ((Get-FileHash -LiteralPath $partial -Algorithm SHA256).Hash -ne $Sha256) {
        throw "Unexpected SHA-256: $Name"
    }
    Move-Item -LiteralPath $partial -Destination $path -Force
    return $path
}

function Install-WhisperBackend([string]$Backend, [string]$Name, [string]$Sha256) {
    $archive = Get-VerifiedWhisperFile "https://github.com/$repo/releases/download/$tag/$Name" $Name $Sha256
    $dir = [IO.Directory]::CreateDirectory((Join-Path $resources $Backend)).FullName
    $files = @('whisper-cli.exe','whisper.dll','ggml.dll','ggml-base.dll','ggml-cpu-x64.dll')
    if ($Backend -eq 'gpu') {
        $files += 'ggml-cuda.dll','cublas64_12.dll','cublasLt64_12.dll','cudart64_12.dll'
    }
    $zip = [IO.Compression.ZipFile]::OpenRead($archive)
    try {
        # The backend loader picks the best CPU instruction set supported by this machine.
        foreach ($entry in $zip.Entries) {
            if ($entry.FullName -cmatch '^Release/ggml-cpu-[a-z0-9]+\.dll$' -and $entry.Name -notin $files) {
                $files += $entry.Name
            }
        }
        foreach ($file in $files) {
            $entry = $zip.GetEntry("Release/$file")
            if ($null -eq $entry) { throw "Missing $file in $Name" }
            $path = Join-Path $dir $file
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, "$path.part", $true)
            Move-Item -LiteralPath "$path.part" -Destination $path -Force
        }
    } finally {
        $zip.Dispose()
    }
    foreach ($file in 'msvcp140.dll','vcruntime140.dll','vcruntime140_1.dll') {
        Copy-Item -LiteralPath (Join-Path $crt.FullName $file) -Destination $dir -Force
    }
    Copy-Item -LiteralPath (Join-Path $omp.FullName 'vcomp140.dll') -Destination $dir -Force
    Copy-Item -LiteralPath $license -Destination (Join-Path $dir 'LICENSE-whisper.cpp.txt') -Force
    if ($Backend -eq 'gpu') {
        Copy-Item -LiteralPath $cudaLicense -Destination (Join-Path $dir 'NVIDIA-CUDA-12.4-EULA.html') -Force
    }

    # Verify the relocated executable with no developer tools or CUDA SDK on PATH.
    $info = [Diagnostics.ProcessStartInfo]::new((Join-Path $dir 'whisper-cli.exe'), '--help')
    $info.UseShellExecute = $false
    $info.WorkingDirectory = $dir
    $info.EnvironmentVariables['PATH'] = Join-Path $env:SystemRoot 'System32'
    $info.CreateNoWindow = $true
    $info.RedirectStandardError = $true
    $process = [Diagnostics.Process]::Start($info)
    try {
        $help = $process.StandardError.ReadToEnd()
        $process.WaitForExit()
        if ($process.ExitCode -ne 0 -or $help -notmatch '--output-json' -or $help -notmatch '--no-gpu') {
            throw "$Backend whisper-cli smoke failed (exit $($process.ExitCode)): $help"
        }
    } finally {
        $process.Dispose()
    }
    Write-Host "Verified whisper.cpp $tag ($Backend) in $dir"
}

$license = Get-VerifiedWhisperFile "https://raw.githubusercontent.com/$repo/$tag/LICENSE" 'LICENSE' '94f29bbed6a22c35b992c5c6ebf0e7c92f13b836b90f36f461c9cf2f0f1d010d'
$cudaLicense = Get-VerifiedWhisperFile 'https://docs.nvidia.com/cuda/archive/12.4.0/eula/index.html' 'CUDA.html' '182734e0cee7c6217b911ef88fc92c4a1f487d1003c24dd9dab1597a399fb7c5'
Install-WhisperBackend 'cpu' 'whisper-bin-x64.zip' 'ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b'
Install-WhisperBackend 'gpu' 'whisper-bin-win-cuda-12.4.0-x64.zip' '34f872ce724ca1ff0a4afca481853e5ee74250f8cb22153e499f953562846039'
