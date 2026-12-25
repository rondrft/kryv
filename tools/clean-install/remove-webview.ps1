# Leaves a Windows without WebView2, as some editions come. Only for the machine of vm-create.ps1:
# vm-run.ps1 -WithoutWebView starts it as administrator, and the checkpoint brings it back.
$ErrorActionPreference = 'Stop'
if ($env:COMPUTERNAME -ne 'KRYV-CLEAN') { throw 'this is not the test machine' }
$client = 'Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
foreach ($root in 'HKLM:\SOFTWARE\WOW6432Node', 'HKLM:\SOFTWARE') { Remove-Item "$root\$client" -Recurse -ErrorAction SilentlyContinue }
Get-Process msedgewebview2 -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
$folder = "${env:ProgramFiles(x86)}\Microsoft\EdgeWebView"
if (Test-Path $folder) {
    takeown /f $folder /r /d y | Out-Null
    icacls $folder /grant '*S-1-5-32-544:F' /t /q | Out-Null
    # Windows opens it again for its own panels.
    foreach ($attempt in 1..10) {
        Get-Process msedgewebview2 -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
        Remove-Item $folder -Recurse -Force -ErrorAction SilentlyContinue
        if (-not (Test-Path $folder)) { break }
        Start-Sleep -Seconds 1
    }
    if (Test-Path $folder) { throw 'WebView2 is still there' }
}
