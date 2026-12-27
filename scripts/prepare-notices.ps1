[CmdletBinding()]
param([Parameter(Mandatory=$true)][string]$Destination)
$ErrorActionPreference = 'Stop'
$env:Path = (Join-Path $HOME '.cargo/bin') + ';' + $env:Path
& node.exe (Join-Path $PSScriptRoot 'prepare-notices.cjs') $Destination x86_64-pc-windows-msvc
if ($LASTEXITCODE) { throw 'Third-party notice assembly failed.' }
Copy-Item -LiteralPath (Join-Path $PSScriptRoot '../notices/runtime-terms.txt') -Destination $Destination
