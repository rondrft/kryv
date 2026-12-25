# Tests an installer on a clean Windows, in Windows Sandbox without network:
#   run.ps1 -Setup FILE [-Old FILE] [-Output FOLDER]
# OLD is an earlier installer, for the update test. The sandbox closes when it ends, and the results stay
# in OUTPUT. docs/development.md explains it, and how to use another virtual machine.
param(
    [Parameter(Mandatory)] [string] $Setup,
    [string] $Old,
    [string] $Output = (Join-Path $env:TEMP "kryv-clean-install-$(Get-Date -Format yyyyMMdd-HHmmss)"),
    [int] $Minutes = 20
)
$ErrorActionPreference = 'Stop'

$sandbox = "$env:SystemRoot\System32\WindowsSandbox.exe"
if (-not (Test-Path $sandbox)) {
    throw "Windows Sandbox is not enabled. As administrator: Enable-WindowsOptionalFeature -Online -FeatureName Containers-DisposableClientVM -All; then restart Windows."
}
if (Get-Process WindowsSandbox* -ErrorAction SilentlyContinue) { throw 'Windows Sandbox is already open; close it first' }

$Output = (New-Item -ItemType Directory -Force $Output).FullName
if (Get-ChildItem -LiteralPath $Output) { throw "$Output is not empty" }
$work = (New-Item -ItemType Directory (Join-Path $env:TEMP "kryv-setup-$([Guid]::NewGuid().ToString('N'))")).FullName
try {
    $stage = (New-Item -ItemType Directory "$work\setup").FullName
    Copy-Item -LiteralPath $Setup "$stage\new.exe"
    if ($Old) { Copy-Item -LiteralPath $Old "$stage\old.exe" }
    $text = Get-Content -Raw "$PSScriptRoot\kryv.wsb"
    foreach ($pair in @('@SETUP@', $stage), @('@SCRIPTS@', $PSScriptRoot), @('@RESULTS@', $Output)) {
        $text = $text.Replace($pair[0], [Security.SecurityElement]::Escape($pair[1]))
    }
    [IO.File]::WriteAllText("$work\kryv.wsb", $text)
    Start-Process $sandbox "`"$work\kryv.wsb`""

    $limit = (Get-Date).AddMinutes($Minutes)
    while (-not (Test-Path "$Output\done.txt")) {
        if ((Get-Date) -gt $limit) { throw "no result after $Minutes minutes; see the sandbox window and $Output" }
        Start-Sleep -Seconds 2
    }
    Get-Content "$Output\results.txt"
    "Results and screenshots: $Output"
    $code = [int] (Get-Content "$Output\done.txt")
    foreach ($attempt in 1..60) {
        if (-not (Get-Process WindowsSandbox* -ErrorAction SilentlyContinue)) { break }
        Start-Sleep -Seconds 1
    }
} finally {
    Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
}
exit $code
