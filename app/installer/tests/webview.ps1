# Checks what the installer does when WebView2 is missing:
#   webview.ps1 -Makensis PATH
# Builds a small installer from webview.nsh with a stand-in for the installer of Microsoft, and looks
# for WebView2 in a temporary registry key, so nothing is downloaded or installed.
param([Parameter(Mandatory)] [string] $Makensis)
$ErrorActionPreference = 'Stop'

$id = [Guid]::NewGuid().ToString('N')
$work = Join-Path ([IO.Path]::GetTempPath()) "kryv-webview-$id"
$key = "HKCU:\Software\kryv-test-$id"
$temp = Join-Path $work 'temp'

function Assert([bool] $condition, [string] $what) { if (-not $condition) { throw $what } }

# `$code` is how the stand-in ends, and `$version` what it leaves in the registry, if anything.
function Install([string] $arguments, [int] $code, [string] $version) {
    Remove-Item "$work\ran.txt", "$work\installed.txt" -ErrorAction SilentlyContinue
    $env:KRYV_TEST_CODE = $code
    $env:KRYV_TEST_VERSION = $version
    $process = Start-Process "$work\kryv-test-setup.exe" $arguments -PassThru
    $null = $process.Handle
    if (-not $process.WaitForExit(30000)) { $process.Kill(); throw 'the installer does not end' }
    @{
        Code = $process.ExitCode
        Ran = @(Get-Content "$work\ran.txt" -ErrorAction SilentlyContinue)
        Installed = Test-Path "$work\installed.txt"
    }
}

try {
    New-Item -ItemType Directory $work, $temp | Out-Null
    $env:TEMP = $env:TMP = $temp
    @"
Unicode true
OutFile "$work\stand-in.exe"
RequestExecutionLevel user
SilentInstall silent
!include LogicLib.nsh
!include FileFunc.nsh
Section
  `${GetParameters} `$0
  FileOpen `$1 "$work\ran.txt" a
  FileSeek `$1 0 END
  FileWrite `$1 "`$EXEPATH|`$0`$\r`$\n"
  FileClose `$1
  ReadEnvStr `$0 KRYV_TEST_VERSION
  `${If} `$0 != ""
    WriteRegStr HKCU "Software\kryv-test-$id" "pv" `$0
  `${EndIf}
  ReadEnvStr `$0 KRYV_TEST_CODE
  SetErrorLevel `$0
SectionEnd
"@ | Set-Content -Encoding utf8 "$work\stand-in.nsi"
    $source = Join-Path $PSScriptRoot '..\webview.nsh' | Resolve-Path
    @"
Unicode true
OutFile "$work\kryv-test-setup.exe"
RequestExecutionLevel user
!include LogicLib.nsh
!define WEBVIEWCLIENT "kryv-test-$id"
!define WEBVIEW2BOOTSTRAPPERPATH "$work\stand-in.exe"
Var PassiveMode
!include "$source"
Function .onInit
  StrCpy `$PassiveMode 0
FunctionEnd
Section
  FileOpen `$0 "$work\installed.txt" w
  FileClose `$0
SectionEnd
"@ | Set-Content -Encoding utf8 "$work\setup.nsi"
    foreach ($name in 'stand-in', 'setup') {
        & $Makensis -V2 -WX "$work\$name.nsi"
        if ($LASTEXITCODE -ne 0) { throw 'makensis failed' }
    }

    $run = Install '/S' 0 '140.0.1.2'
    Assert ($run.Code -eq 0 -and $run.Installed) "installing WebView2 ended with $($run.Code)"
    Assert ($run.Ran.Count -eq 1) "it ran $($run.Ran.Count) times"
    $file, $arguments = $run.Ran[0] -split '\|'
    Assert ($arguments.Trim() -eq '/silent /install') "it ran with $arguments"
    Assert ((Split-Path (Split-Path $file)) -like '*\temp' -and (Split-Path $file -Leaf) -eq 'MicrosoftEdgeWebview2Setup.exe') "it ran from $file"
    Assert (-not (Test-Path -LiteralPath $file)) 'it was left behind'

    $run = Install '/S' 0 ''
    Assert ($run.Code -eq 0 -and $run.Installed -and -not $run.Ran) 'it was installed again'

    # Neither an error, nor an end without WebView2, nor an installation that did not finish.
    foreach ($case in @(5, ''), @(0, ''), @(0, '0.0.0.0')) {
        Remove-Item $key -ErrorAction SilentlyContinue
        $run = Install '/S' $case[0] $case[1]
        Assert ($run.Code -eq 3 -and -not $run.Installed) "after a failure ($case), it ended with $($run.Code)"
        Assert ($run.Ran.Count -eq 1) 'a silent installation tried again'
    }
    # The next attempt, with a version that is there but says that nothing is installed.
    $run = Install '/S' 0 '140.0.1.2'
    Assert ($run.Code -eq 0 -and $run.Installed) 'it did not recover from an installation that did not finish'
    'WebView2 was handled as expected in every case.'
} finally {
    Remove-Item $key -Recurse -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $work -Recurse -Force
}
