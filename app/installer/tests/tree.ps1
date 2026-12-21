# Checks that the uninstaller deletes the settings folder without following links out of it:
#   tree.ps1 -Makensis PATH
# Builds a small program from tree.nsh, runs it on a folder full of junctions and hard links in a
# new temporary folder, and fails if anything outside that folder changes.
param([Parameter(Mandatory)] [string] $Makensis)
$ErrorActionPreference = 'Stop'

$work = Join-Path ([IO.Path]::GetTempPath()) "kryv-tree-$([Guid]::NewGuid().ToString('N'))"
$settings = Join-Path $work 'settings with spaces ñ'
$outside = Join-Path $work 'outside'
try {
    New-Item -ItemType Directory -Force "$settings\EBWebView\Default", $outside | Out-Null
    Set-Content -LiteralPath "$outside\keep.txt" 'not a Kryv file'
    Set-Content -LiteralPath "$settings\EBWebView\Default\cache.txt" 'cache'
    Set-Content -LiteralPath "$settings\appearance.json" '{}'
    foreach ($link in "$settings\link", "$settings\EBWebView\Default\deep link") {
        New-Item -ItemType Junction -Path $link -Target $outside | Out-Null
    }
    New-Item -ItemType HardLink -Path "$settings\hard.txt" -Target "$outside\keep.txt" | Out-Null

    $tree = Join-Path $PSScriptRoot '..\tree.nsh' | Resolve-Path
    $program = Join-Path $work 'tree.exe'
    @"
Unicode true
OutFile "$program"
RequestExecutionLevel user
SilentInstall silent
!include LogicLib.nsh
!include "$tree"
!insertmacro TreeFunctions ""
Section
  Push "$settings"
  Call RemoveTree
SectionEnd
"@ | Set-Content -Encoding utf8 "$work\tree.nsi"
    & $Makensis -V1 "$work\tree.nsi"
    if ($LASTEXITCODE -ne 0) { throw 'makensis failed' }
    Start-Process -FilePath $program -Wait

    $failures = @()
    if (Test-Path -LiteralPath $settings) { $failures += 'the settings folder is still there' }
    if (-not (Test-Path -LiteralPath "$outside\keep.txt")) {
        $failures += 'a file outside the settings folder was deleted'
    } elseif ((Get-Content -LiteralPath "$outside\keep.txt") -ne 'not a Kryv file') {
        $failures += 'a file outside the settings folder was changed'
    }
    if ($failures) { throw ($failures -join '; ') }
    'The settings folder was deleted, and nothing outside it.'
} finally {
    if (Test-Path -LiteralPath $work) {
        # Junctions first, so that removing the work folder cannot reach their targets.
        Get-ChildItem -LiteralPath $work -Recurse -Force -Attributes ReparsePoint -ErrorAction SilentlyContinue |
            ForEach-Object { $_.Delete() }
        Remove-Item -LiteralPath $work -Recurse -Force
    }
}
