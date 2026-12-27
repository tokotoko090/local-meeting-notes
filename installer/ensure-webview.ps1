# Executed from NSIS's private plugin directory before any installed files change.
$ErrorActionPreference = 'Stop'
$env:PSModulePath = (Join-Path $PSHOME 'Modules') + ';' + $env:PSModulePath
$key = 'SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
function Test-WebViewRuntime {
    foreach ($hive in 'LocalMachine','CurrentUser') {
        $base = [Microsoft.Win32.RegistryKey]::OpenBaseKey($hive, 'Registry32')
        try {
            $client = $base.OpenSubKey($key)
            if ($client) {
                try {
                    $version = $client.GetValue('pv') -as [version]
                    if ($version -gt [version]'0.0.0.0') { return $true }
                } finally { $client.Dispose() }
            }
        } finally { $base.Dispose() }
    }
    return $false
}
if (Test-WebViewRuntime) { exit 0 }
$bootstrapper = Join-Path $PSScriptRoot 'MicrosoftEdgeWebview2Setup.exe'
$curl = Join-Path $env:SystemRoot 'System32\curl.exe'
& $curl --proto '=https' --proto-redir '=https' --fail --location --retry 2 --max-time 90 --silent --show-error --output $bootstrapper 'https://go.microsoft.com/fwlink/p/?LinkId=2124703'
if ($LASTEXITCODE) { throw 'WebView2 bootstrapper download failed.' }
$signature = Get-AuthenticodeSignature -LiteralPath $bootstrapper
if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch '^CN=Microsoft Corporation,') {
    throw 'Invalid WebView2 bootstrapper signature.'
}
$setup = Start-Process -FilePath $bootstrapper -ArgumentList '/silent /install' -WindowStyle Hidden -PassThru -Wait
if ($setup.ExitCode -ne 0 -or -not (Test-WebViewRuntime)) { throw 'WebView2 Runtime setup failed.' }
