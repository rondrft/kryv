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

function Remove-Value {
    $open = $registry.OpenSubKey($key, $true)
    try { $open.DeleteValue('Path') } finally { $open.Close() }
}

function Get-Choice {
    $open = $registry.OpenSubKey("$key\Choice")
    if ($null -eq $open) { return 'missing' }
    try { "$($open.GetValue('AddToPath', 'missing'))" } finally { $open.Close() }
}

function Start-Command([string] $folder) {
    $process = Start-Process "$folder\kryv.exe" '-n 60 127.0.0.1' -WindowStyle Hidden -PassThru
    $script:running += $process
    $process
}

# What the first installers with the command left.
function Set-OldLayout([string] $folder, [int] $choice = 1) {
    New-Item -ItemType Directory -Force $folder | Out-Null
    Copy-Item $command "$folder\kryv.exe"
    $open = $registry.CreateSubKey("$key\Uninstall")
    try {
        $open.SetValue('InstallLocation', $folder)
        if ($choice) { $open.SetValue('PathEntry', $folder) }
        $open.SetValue('AddToPath', $choice, 'DWord')
    } finally { $open.Close() }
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
!define PRODUCTNAME "kryv-test-$id\Choice"
!define MAINBINARYNAME "kryv-app"
!define MAINBINARYSRCPATH "$application"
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
  File "/oname=`${COMMANDDIR}\`${COMMANDFILE}" "$command"
  File "/oname=kryv-app.exe" "$application"
  WriteUninstaller "`$INSTDIR\uninstall.exe"
  WriteRegStr HKCU "`${UNINSTKEY}" "InstallLocation" "`$INSTDIR"
  Call UpdatePath
SectionEnd
Section Uninstall
  Call un.ClearCommand
  `${If} `${Errors}
    Abort
  `${EndIf}
  Call un.RemovePathEntry
  Call un.ForgetPathChoice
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
        $after = if ($text.EndsWith(';')) { "$before$first\bin;" } else { "$before;$first\bin" }
        Install $first
        Assert ((Get-Value) -ceq $after) "the folder was not added to a $kind of $($text.Length) characters"
        Assert (Test-Path "$first\bin\kryv.exe") 'the command was not installed'
        Install $first
        Assert ((Get-Value) -ceq $after) 'an update changed PATH'
        Uninstall $first
        Assert ((Get-Value) -ceq $before) "uninstalling did not restore a $kind of $($text.Length) characters"
        Assert (-not (Test-Path "$first\bin\kryv.exe")) 'the command is still there'
    }

    Remove-Value
    Install $first
    Assert ((Get-Value) -ceq "ExpandString $first\bin") 'a missing PATH was not created'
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

    # The choice lasts until the user makes another one, and goes with the program.
    Install $first '/NOPATH'
    Assert ((Get-Choice) -eq '0') '/NOPATH was not stored'
    Install $second
    Assert ((Get-Value) -ceq 'String C:\one') 'an update to another folder forgot the choice'
    Install $second '/PATH=1'
    Assert ((Get-Value) -ceq "String C:\one;$second\bin") '/PATH=1 did not add the entry'
    Assert ((Get-Choice) -eq '1') '/PATH=1 was not stored'
    Install $second '/PATH=0'
    Assert ((Get-Value) -ceq 'String C:\one' -and (Get-Choice) -eq '0') '/PATH=0 did not remove the entry'
    Install $second '/PATH=1 /NOPATH'
    Assert ((Get-Value) -ceq 'String C:\one') '/NOPATH did not win'
    Uninstall $second
    Assert ((Get-Choice) -eq 'missing') 'uninstalling left the choice behind'
    Assert ($null -eq $registry.OpenSubKey("$key\Choice")) 'uninstalling left an empty key'

    # Removing the entry by hand is a choice too, with and without other entries.
    foreach ($left in 'C:\one', '') {
        Set-Value 'C:\one' 'String'
        Install $first
        if ($left) { Set-Value $left 'String' } else { Remove-Value }
        $before = Get-Value
        Install $first
        Assert ((Get-Value) -ceq $before) 'an update brought back an entry removed by hand'
        Assert ((Get-Choice) -eq '0') 'the removal was not stored'
        Install $second
        Assert ((Get-Value) -ceq $before) 'the next update brought back an entry removed by hand'
        Install $second '/PATH=1'
        Assert ((Get-Value).EndsWith("$second\bin")) '/PATH=1 did not add the entry again'
        Uninstall $second
        Assert ((Get-Value) -ceq $before) 'uninstalling left the entry'
    }

    # Written in another way it is still there.
    Set-Value 'C:\one' 'String'
    Install $first
    Set-Value "C:\one;$first\BIN\" 'String'
    Install $first
    Assert ((Get-Value) -ceq "String C:\one;$first\BIN\" -and (Get-Choice) -eq '1') 'an entry written in another way was not recognized'
    Uninstall $first

    # PATH had no room, so the user removed nothing and the next update tries again.
    Set-Value ('x' * 32760) 'String'
    Install $first
    Assert ((Get-Value) -ceq "String $('x' * 32760)") 'a full PATH was changed'
    Set-Value 'C:\one' 'String'
    Install $first
    Assert ((Get-Value) -ceq "String C:\one;$first\bin") 'the update did not try again'
    Uninstall $first
    Set-Value 'C:\one' 'String'

    Install $first
    Install $second
    Assert ((Get-Value) -ceq "String C:\one;$second\bin") 'the entry did not follow the program to its new folder'
    Assert (-not (Test-Path "$first\bin\kryv.exe")) 'the previous folder still has the command'
    Uninstall $second
    Assert ((Get-Value) -ceq 'String C:\one') 'the entry of the new folder is still there'

    # Added by the user, so it is not for the uninstaller to remove.
    Set-Value "$first\bin;C:\one" 'String'
    Install $first
    Install $first
    Uninstall $first
    Assert ((Get-Value) -ceq "String $first\bin;C:\one") 'an entry of the user was changed'

    # A command that is running goes on, and does not stop an update or an uninstall.
    Install $first
    $one = Start-Command "$first\bin"
    Install $first
    Assert (-not $one.HasExited) 'an update ended a running command'
    $two = Start-Command "$first\bin"
    Uninstall $first
    Assert (-not $one.HasExited -and -not $two.HasExited) 'uninstalling ended a running command'
    Assert (-not (Test-Path "$first\bin")) 'uninstalling left a command behind'

    # The first installers with the command put it, and the entry, in the folder of the application.
    Set-OldLayout $first
    Set-Value "C:\one;$first;D:\two" 'String'
    $three = Start-Command $first
    Install $first
    Assert ((Get-Value) -ceq "String C:\one;D:\two;$first\bin") 'the old entry was not replaced'
    Assert (-not $three.HasExited) 'an update ended a command of the old folder'
    Assert (@(Get-ChildItem $first -Filter 'kryv*.exe').Name -join ',' -eq 'kryv-app.exe') 'a command is still in the old folder'
    Install $first
    Assert ((Get-Value) -ceq "String C:\one;D:\two;$first\bin") 'the entry is repeated'
    $three.Kill(); $three.WaitForExit()
    Install $first
    Assert (@(Get-ChildItem "$first\bin").Name -join ',' -eq 'kryv.exe') 'an old command was not deleted'
    Uninstall $first
    Assert ((Get-Value) -ceq 'String C:\one;D:\two') 'uninstalling did not leave PATH as it was'

    Set-OldLayout $first
    Set-Value "$first;C:\one" 'String'
    Install $second
    Assert ((Get-Value) -ceq "String C:\one;$second\bin") 'the old entry did not follow the program'
    Assert (-not (Test-Path "$first\kryv.exe")) 'the old folder still has the command'
    Uninstall $second

    # Both choices are respected when they come from the first installers.
    Set-Value 'C:\one' 'String'
    foreach ($choice in 0, 1) {
        Set-OldLayout $first $choice
        Install $first
        Assert ((Get-Value) -ceq 'String C:\one' -and (Get-Choice) -eq '0') "the old choice $choice, without an entry, was not respected"
        Assert (-not (Test-Path "$first\kryv.exe")) 'the old folder still has the command'
        Uninstall $first
    }

    # The folder of the previous command can be the one of the new command.
    Set-Value 'C:\one' 'String'
    Set-OldLayout "$second\bin"
    Set-Value "C:\one;$second\bin" 'String'
    Install $second
    Assert (Test-Path "$second\bin\kryv.exe") 'the new command was deleted with the old one'
    Assert ((Get-Value) -ceq "String C:\one;$second\bin") 'the entry was repeated or lost'

    # Files of the user stay.
    Set-Content "$second\bin\mine.txt" 'mine'
    Uninstall $second
    Assert ((Get-ChildItem "$second\bin").Name -join ',' -eq 'mine.txt') 'uninstalling touched a file of the user'
    Assert ((Get-Value) -ceq 'String C:\one') 'the entry is still there'
    'The command and PATH were as expected in every case.'
} finally {
    foreach ($process in $running) {
        if (-not $process.HasExited) { $process.Kill(); $process.WaitForExit() }
    }
    $registry.DeleteSubKeyTree($key, $false)
    if (Test-Path -LiteralPath $work) { Remove-Item -LiteralPath $work -Recurse -Force }
}
