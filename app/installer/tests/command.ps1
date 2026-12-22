# Checks how the installer adds the `kryv` command and changes `PATH`:
#   command.ps1 -Makensis PATH -Program PATH
# PROGRAM is the `path_entry` example of `app`, which takes the place of the application and changes a
# temporary registry key instead of the variables of the user. Builds a small installer from
# command.nsh in a new temporary folder and runs it there.
param(
    [Parameter(Mandatory)] [string] $Makensis,
    [Parameter(Mandatory)] [string] $Program
)
$ErrorActionPreference = 'Stop'

$id = [Guid]::NewGuid().ToString('N')
$work = Join-Path ([IO.Path]::GetTempPath()) "kryv-command-$id"
$first = Join-Path $work 'first folder ñ'
$second = Join-Path $work 'second folder'
$temp = Join-Path $work 'temp'
$key = "Software\kryv-test-$id"
$registry = [Microsoft.Win32.Registry]::CurrentUser
$running = @()

function Assert([bool] $condition, [string] $what) {
    if (-not $condition) { throw $what }
}

function Invoke-Program([string] $file, [string] $arguments, [int] $expected = 0) {
    $process = Start-Process $file $arguments -PassThru
    $null = $process.Handle
    if (-not $process.WaitForExit(30000)) { throw "$file does not end" }
    Assert ($process.ExitCode -eq $expected) "$file $arguments ended with $($process.ExitCode)"
}

# `/D=` and `_?=` go last and take the rest of the line, without quotes.
function Install([string] $folder, [string] $options = '') { Invoke-Program "$work\kryv-test-setup.exe" "/S $options /D=$folder" }
function Uninstall([string] $folder) { Invoke-Program "$folder\uninstall.exe" "/S _?=$folder" }

function Get-Value {
    $open = $registry.OpenSubKey($key)
    try {
        $text = $open.GetValue('Path', $null, 'DoNotExpandEnvironmentNames')
        if ($null -eq $text) { 'missing' } else { "$($open.GetValueKind('Path')) $text" }
    } finally { $open.Close() }
}

function Set-Value([string] $text, [string] $kind) {
    $open = $registry.CreateSubKey($key)
    try { $open.SetValue('Path', $text, $kind) } finally { $open.Close() }
}

function Start-Command([string] $folder) {
    $process = Start-Process "$folder\kryv.exe" '-n 60 127.0.0.1' -WindowStyle Hidden -PassThru
    $script:running += $process
    $process
}

try {
    New-Item -ItemType Directory -Force $temp | Out-Null
    $env:KRYV_TEST_KEY = $key
    $env:TEMP = $env:TMP = $temp
    $registry.CreateSubKey($key).Close()

    $source = Join-Path $PSScriptRoot '..\command.nsh' | Resolve-Path
    $application = Resolve-Path -LiteralPath $Program
    # Any console program that keeps running does.
    $command = "$env:SystemRoot\System32\PING.EXE"
    @"
Unicode true
OutFile "$work\kryv-test-setup.exe"
RequestExecutionLevel user
!include LogicLib.nsh
!include FileFunc.nsh
!include WinMessages.nsh
!define UNINSTKEY "$key\Uninstall"
!define MAINBINARYNAME "kryv-app"
Var PreviousDir
!include "$source"
!insertmacro CommandFunctions ""
!insertmacro CommandFunctions "un."
Function .onInit
  ReadRegStr `$PreviousDir HKCU "`${UNINSTKEY}" "InstallLocation"
  Call ReadPathChoice
FunctionEnd
Section
  SetOutPath `$INSTDIR
  Call ClearCommand
  `${If} `${Errors}
    Abort
  `${EndIf}
  File "/oname=`${COMMANDFILE}" "$command"
  File "/oname=kryv-app.exe" "$application"
  WriteUninstaller "`$INSTDIR\uninstall.exe"
  WriteRegStr HKCU "`${UNINSTKEY}" "InstallLocation" "`$INSTDIR"
  Call UpdatePath
  `${If} `$PreviousDir != ""
  `${AndIf} `$PreviousDir != `$INSTDIR
    Call ClearPreviousCommand
  `${EndIf}
SectionEnd
Section Uninstall
  Call un.ClearCommand
  `${If} `${Errors}
    Abort
  `${EndIf}
  Call un.RemovePathEntry
  Delete "`$INSTDIR\kryv-app.exe"
  DeleteRegKey HKCU "`${UNINSTKEY}"
SectionEnd
"@ | Set-Content -Encoding utf8 "$work\setup.nsi"
    & $Makensis -V2 -WX "$work\setup.nsi"
    if ($LASTEXITCODE -ne 0) { throw 'makensis failed' }

    # Longer than the strings of the installer.
    $long = (1..300 | ForEach-Object { "C:\tools\number $_\bin" }) -join ';'
    foreach ($case in @(
        @('String', 'C:\one;D:\two'), @('ExpandString', '%USERPROFILE%\bin;C:\one;'),
        @('ExpandString', $long), @('String', $long)
    )) {
        $kind, $text = $case
        Set-Value $text $kind
        $before = Get-Value
        $after = if ($text.EndsWith(';')) { "$before$first;" } else { "$before;$first" }
        Install $first
        Assert ((Get-Value) -ceq $after) "the folder was not added to a $kind of $($text.Length) characters"
        Assert (Test-Path "$first\kryv.exe") 'the command was not installed'
        Install $first
        Assert ((Get-Value) -ceq $after) 'an update changed PATH'
        Uninstall $first
        Assert ((Get-Value) -ceq $before) "uninstalling did not restore a $kind of $($text.Length) characters"
        Assert (-not (Test-Path "$first\kryv.exe")) 'the command is still there'
    }

    $open = $registry.OpenSubKey($key, $true); $open.DeleteValue('Path'); $open.Close()
    Install $first
    Assert ((Get-Value) -ceq "ExpandString $first") 'a missing PATH was not created'
    Uninstall $first
    Assert ((Get-Value) -eq 'missing') 'the PATH that Setup created is still there'

    Set-Value 'C:\one' 'String'
    Install $first '/NOPATH'
    Assert ((Get-Value) -ceq 'String C:\one') '/NOPATH changed PATH'
    Install $first
    Assert ((Get-Value) -ceq 'String C:\one') 'an update forgot the choice'
    Uninstall $first
    Install $first
    Install $first '/NOPATH'
    Assert ((Get-Value) -ceq 'String C:\one') '/NOPATH did not remove the entry of the previous installation'
    Uninstall $first

    Install $first
    Install $second
    Assert ((Get-Value) -ceq "String C:\one;$second") 'the entry did not follow the program to its new folder'
    Assert (-not (Test-Path "$first\kryv.exe")) 'the previous folder still has the command'
    Uninstall $second
    Assert ((Get-Value) -ceq 'String C:\one') 'the entry of the new folder is still there'

    # Added by the user, so it is not for the uninstaller to remove.
    Set-Value "$first;C:\one" 'String'
    Install $first
    Install $first
    Uninstall $first
    Assert ((Get-Value) -ceq "String $first;C:\one") 'an entry of the user was changed'

    # A command that is running goes on, and does not stop an update or an uninstall.
    Install $first
    $one = Start-Command $first
    Install $first
    Assert (-not $one.HasExited) 'an update ended a running command'
    $two = Start-Command $first
    Uninstall $first
    Assert (-not $one.HasExited -and -not $two.HasExited) 'uninstalling ended a running command'
    Assert (@(Get-ChildItem $first -Filter 'kryv*').Count -eq 0) 'uninstalling left a command behind'
    'The command and PATH were as expected in every case.'
} finally {
    foreach ($process in $running) {
        if (-not $process.HasExited) { $process.Kill(); $process.WaitForExit() }
    }
    $registry.DeleteSubKeyTree($key, $false)
    if (Test-Path -LiteralPath $work) { Remove-Item -LiteralPath $work -Recurse -Force }
}
