# Installs Kryv on a Windows without WebView2, and checks what happens. For the machine of vm-create.ps1:
#   vm-run.ps1 -Setup FILE -Script webview.ps1 -WithoutWebView [-Network -Arguments -Online]
# Without -Online it expects a clear message and no change. With it, WebView2 and the application.
param(
    [Parameter(Mandatory)] [string] $Setup,
    [string] $Old,
    [Parameter(Mandatory)] [string] $Output,
    [switch] $Online
)
$Rehearsal = $false
. "$PSScriptRoot\steps.ps1"

$client = 'Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
function Get-WebView([string] $root) { (Get-ItemProperty "$root\$client" -ErrorAction SilentlyContinue).pv }
function Assert-NoWebView {
    Assert (-not (Get-WebView 'HKLM:\SOFTWARE\WOW6432Node') -and -not (Get-WebView 'HKCU:\Software')) 'WebView2 is there'
}
function Assert-Nothing {
    Assert (-not (Test-Path -LiteralPath $program)) 'the program is there'
    Assert-NoWebView
    Assert-Clean
}
function Get-Code([string] $arguments) {
    $process = [Diagnostics.Process]::Start((New-Object Diagnostics.ProcessStartInfo $Setup, $arguments -Property @{ UseShellExecute = $false }))
    if (-not $process.WaitForExit(120000)) { $process.Kill(); throw 'the installer does not end' }
    $process.ExitCode
}

New-Item -ItemType Directory $work | Out-Null
$baseline = @(Get-Traces)
$title = "$product Setup"
try {
    Write-Result "$product, SHA-256 $((Get-FileHash -LiteralPath $Setup).Hash), $(if ($Online) { 'with' } else { 'without' }) network"
    Test-Step 'this Windows has no WebView2' { Assert-NoWebView }
    if ($Online) {
        $null = Wait-Until 'there is a network' { try { [Net.Dns]::GetHostEntry('go.microsoft.com') } catch { } }
        Test-Step 'the installer adds WebView2 for this user, without more rights' {
            Start-Process $Setup
            Step-Page $title 'Welcome to Kryv'
            Step-Page $title 'I Agree'
            Step-Page $title 'Only the program goes here'
            Step-Page $title 'Add kryv to PATH'
            Start-Sleep -Seconds 3
            Save-Screen 'downloading'
            $null = Wait-Until 'the installer ends' { Get-Dialog $title 'Kryv is ready' } 400
            Step-Page $title 'Kryv is ready' 'ready' @{ 0 = $false }
            Assert-Installed $program
            Assert (-not (Get-WebView 'HKLM:\SOFTWARE\WOW6432Node')) 'it was installed for everybody'
            Assert ([bool] (Get-WebView 'HKCU:\Software')) 'WebView2 is not registered for the user'
            "WebView2 $(Get-WebView 'HKCU:\Software')"
        }
        Test-Step 'the application opens with it' { Open-App 'Create your vault' $program 'app'; Close-App }
    } else {
        Test-Step 'a silent installation ends with 3 and changes nothing' {
            $code = Get-Code '/S'
            Assert ($code -eq 3) "it ended with $code"
            Assert-Nothing
        }
        Test-Step 'the pages explain it, can try again, and change nothing' {
            Start-Process $Setup
            Step-Page $title 'Welcome to Kryv'
            Step-Page $title 'I Agree'
            Step-Page $title 'Only the program goes here'
            Step-Page $title 'Add kryv to PATH'
            # 4 is Retry, and 2 Cancel.
            Step-Page $title 'needs Microsoft Edge WebView2' 'message' @{} 4
            Start-Sleep -Seconds 1
            Step-Page $title 'needs Microsoft Edge WebView2' $null @{} 2
            $null = Wait-Until 'the page says it' { Get-Dialog $title 'Not installed' }
            Start-Sleep -Seconds 1
            Save-Screen 'not-installed'
            Assert-Nothing
        }
    }
    Stop-Leftovers
} catch {
    $script:failed++
    Write-Result "FAIL  the test itself: $_"
} finally {
    Write-Result "$(if ($script:failed) { "$($script:failed) steps FAILED" } else { 'No step failed' })"
    Set-Content -LiteralPath "$Output\done.txt" $script:failed
}
