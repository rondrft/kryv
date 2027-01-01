# What guest.ps1 and screens.ps1 share. They need $Setup, $Output and $Rehearsal.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing, UIAutomationClient, UIAutomationTypes
Add-Type @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

public class Control { public IntPtr Dialog; public IntPtr Handle; public int Id; public string Class; public string Text; public int Kind; public int Top; }

public static class Windows {
    delegate bool Each(IntPtr window, IntPtr data);
    [StructLayout(LayoutKind.Sequential)] struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32")] static extern bool EnumWindows(Each each, IntPtr data);
    [DllImport("user32")] static extern bool EnumChildWindows(IntPtr parent, Each each, IntPtr data);
    [DllImport("user32", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr window, StringBuilder text, int size);
    [DllImport("user32", CharSet = CharSet.Unicode)] static extern IntPtr SendMessage(IntPtr window, int message, IntPtr size, StringBuilder text);
    [DllImport("user32")] static extern bool PostMessage(IntPtr window, int message, IntPtr first, IntPtr second);
    [DllImport("user32")] static extern int GetWindowThreadProcessId(IntPtr window, out int process);
    [DllImport("user32")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32")] static extern bool IsWindowEnabled(IntPtr window);
    [DllImport("user32")] static extern int GetDlgCtrlID(IntPtr window);
    [DllImport("user32")] static extern int GetWindowLong(IntPtr window, int index);
    [DllImport("user32")] static extern bool GetWindowRect(IntPtr window, out Rect rect);
    [DllImport("user32", EntryPoint = "SendMessage")] static extern IntPtr Send(IntPtr window, int message, IntPtr first, IntPtr second);

    static string Class(IntPtr window) { var text = new StringBuilder(128); GetClassName(window, text, 128); return text.ToString(); }
    static string Text(IntPtr window) { var text = new StringBuilder(4096); SendMessage(window, 13, (IntPtr) 4096, text); return text.ToString(); }

    /// The dialogs with this title that are on the screen.
    public static IntPtr[] Dialogs(string title) {
        var found = new List<IntPtr>();
        EnumWindows((window, data) => {
            if (IsWindowVisible(window) && Class(window) == "#32770" && Text(window).Trim() == title) found.Add(window);
            return true;
        }, IntPtr.Zero);
        return found.ToArray();
    }

    public static Control[] Controls(IntPtr dialog) {
        var found = new List<Control>();
        EnumChildWindows(dialog, (window, data) => {
            Rect rect;
            if (IsWindowVisible(window) && GetWindowRect(window, out rect))
                found.Add(new Control { Dialog = dialog, Handle = window, Id = GetDlgCtrlID(window), Class = Class(window),
                    Text = Text(window), Kind = GetWindowLong(window, -16) & 15, Top = rect.Top });
            return true;
        }, IntPtr.Zero);
        return found.ToArray();
    }

    /// The window of the application, if it is open. `MainWindowHandle` can be another one without content.
    public static IntPtr AppWindow(int process) {
        var found = IntPtr.Zero;
        EnumWindows((window, data) => {
            int owner;
            GetWindowThreadProcessId(window, out owner);
            if (owner != process || !IsWindowVisible(window) || Class(window) != "Tauri Window") return true;
            found = window;
            return false;
        }, IntPtr.Zero);
        return found;
    }

    public static void Close(IntPtr window) { PostMessage(window, 0x10, IntPtr.Zero, IntPtr.Zero); }
    public static bool Enabled(IntPtr window) { return IsWindowEnabled(window); }
    public static bool Checked(IntPtr window) { return Send(window, 0xF0, IntPtr.Zero, IntPtr.Zero) == (IntPtr) 1; }
    public static void Click(IntPtr window) { PostMessage(window, 0xF5, IntPtr.Zero, IntPtr.Zero); }
    /// What a dialog receives when its button is pressed. A click gets lost if the dialog is not active.
    public static void Press(IntPtr dialog, int button, IntPtr window) { PostMessage(dialog, 0x111, (IntPtr) button, window); }
}
'@

$info = (Get-Item -LiteralPath $Setup).VersionInfo
$product = $info.ProductName.Trim()
if ($Rehearsal -and $product -ne 'Kryv Rehearsal') { throw 'build the installer with rehearsal.json' }
$identifier = if ($Rehearsal) { 'dev.kryv.rehearsal' } else { 'dev.kryv.desktop' }
$paths = -not $Rehearsal
$quiet = if ($paths) { '/S' } else { '/S /NOPATH' }

$work = Join-Path $env:TEMP "kryv-guest-$([Guid]::NewGuid().ToString('N'))"
$program = "$env:LOCALAPPDATA\Programs\$product"
$vault = "$env:LOCALAPPDATA\$product"
$settings = "$env:LOCALAPPDATA\$identifier"
$other = "$work\other vault"
$entry = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$product"
$choice = "HKCU:\Software\$product"
$shortcuts = "$([Environment]::GetFolderPath('Programs'))\$product.lnk", "$([Environment]::GetFolderPath('Desktop'))\$product.lnk"
$password = 'fake plum tractor umbrella'
# On a computer in use, nothing may ever open the real vault.
$env:KRYV_HOME = $other
$script:failed = 0
$script:shots = 0
$script:terminals = 0

function Assert([bool] $condition, [string] $what) { if (-not $condition) { throw $what } }

function Wait-Until([string] $what, [scriptblock] $condition, [int] $seconds = 60) {
    $limit = (Get-Date).AddSeconds($seconds)
    while ($true) {
        $found = & $condition
        if ($found) { return $found }
        if ((Get-Date) -gt $limit) { throw "timed out waiting until $what" }
        Start-Sleep -Milliseconds 200
    }
}

function Write-Result([string] $line) {
    $line
    Add-Content -LiteralPath "$Output\results.txt" $line -Encoding utf8
}

# The whole screen, or a part of it.
function Save-Screen([string] $name, [Drawing.Rectangle] $bounds = [Windows.Forms.SystemInformation]::VirtualScreen) {
    try {
        $image = New-Object Drawing.Bitmap $bounds.Width, $bounds.Height
        $canvas = [Drawing.Graphics]::FromImage($image)
        $canvas.CopyFromScreen($bounds.Location, [Drawing.Point]::Empty, $bounds.Size)
        $image.Save(('{0}\{1:00}-{2}.png' -f $Output, ++$script:shots, $name))
        $canvas.Dispose(); $image.Dispose()
    } catch { Write-Result "note  no screenshot of ${name}: $($_.Exception.Message)" }
}

# So that a step that fails does not make the next ones fail.
function Stop-Leftovers {
    Get-Process | Where-Object { $_.Path -and ($_.Path -eq $Setup -or $_.Path -like "$env:LOCALAPPDATA\Programs\*\kryv-app.exe" -and $_.Id -notin $script:others) } |
        Stop-Process -Force -ErrorAction SilentlyContinue
}

function Test-Step([string] $name, [scriptblock] $body, [bool] $applies = $true) {
    if (-not $applies) { Write-Result "SKIP  $name"; return }
    try {
        $note = @(& $body) -join '; '
        Write-Result "PASS  $name$(if ($note) { " ($note)" })"
    } catch {
        $script:failed++
        if (-not $Rehearsal) { Save-Screen 'failure' }
        Write-Result "FAIL  ${name}: $($_.Exception.Message)"
        Stop-Leftovers
    }
}

function Invoke-Program([string] $file, [string] $arguments, [int] $seconds = 120) {
    # Start-Process loses the exit code of a program that ends at once.
    $start = New-Object Diagnostics.ProcessStartInfo $file, $arguments
    $start.UseShellExecute = $false
    $process = [Diagnostics.Process]::Start($start)
    if (-not $process.WaitForExit($seconds * 1000)) { throw "$(Split-Path $file -Leaf) $arguments does not end" }
    Assert ($process.ExitCode -eq 0) "$(Split-Path $file -Leaf) $arguments ended with $($process.ExitCode)"
}

function Get-UserPath {
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment')
    try {
        $text = $key.GetValue('Path', $null, 'DoNotExpandEnvironmentNames')
        if ($null -eq $text) { 'missing' } else { "$($key.GetValueKind('Path')) $text" }
    } finally { $key.Close() }
}

function Test-InPath([string] $folder) { ((Get-UserPath) -replace '^\w+ ') -split ';' -contains "$folder\bin" }

# Everything that an installation can leave outside of its own folder.
function Get-Traces {
    @("PATH $(Get-UserPath)")
    foreach ($key in 'HKCU:\Software', 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall') {
        Get-ChildItem $key | Where-Object PSChildName -match 'kryv' | ForEach-Object { "key $($_.Name)" }
    }
    foreach ($folder in [Environment]::GetFolderPath('Programs'), [Environment]::GetFolderPath('Desktop'),
        "$env:LOCALAPPDATA\Programs", $env:LOCALAPPDATA, $env:APPDATA) {
        if (Test-Path -LiteralPath $folder) {
            Get-ChildItem -LiteralPath $folder -Force | Where-Object Name -match 'kryv' | ForEach-Object { "file $($_.FullName)" }
        }
    }
    Get-ChildItem -LiteralPath $env:TEMP -Filter 'kryv-old-*' | ForEach-Object { "file $($_.FullName)" }
}

function Assert-Clean([string[]] $kept = @()) {
    $extra = Compare-Object $baseline @(Get-Traces) | ForEach-Object { "$($_.SideIndicator) $($_.InputObject)" } |
        Where-Object { $line = $_; -not ($kept | Where-Object { $line -eq "=> file $_" }) }
    Assert (-not $extra) "left behind: $($extra -join ', ')"
}

function Assert-Installed([string] $folder) {
    foreach ($file in 'kryv-app.exe', 'uninstall.exe', 'bin\kryv.exe') {
        Assert (Test-Path -LiteralPath "$folder\$file") "$file is not in $folder"
    }
    $properties = Get-ItemProperty -LiteralPath $entry
    Assert ($properties.InstallLocation -eq $folder) "the entry in Settings says $($properties.InstallLocation)"
    Assert ($properties.DisplayVersion -eq $info.ProductVersion.Trim()) 'the entry in Settings has another version'
    Assert (Test-Path -LiteralPath $shortcuts[0]) 'there is no shortcut in the Start menu'
}

# What a new terminal says about the command. Explorer opens it, with the variables that any new one gets.
function Get-NewTerminal {
    $script:terminals++
    $file = "$work\terminal-$script:terminals"
    Set-Content -LiteralPath "$file.cmd" "@where kryv > `"$file.txt`" 2>&1`r`n@kryv --version >> `"$file.txt`" 2>&1`r`n@echo end >> `"$file.txt`"" -Encoding ascii
    explorer.exe "$file.cmd"
    $null = Wait-Until 'the terminal ends' { (Get-Content "$file.txt" -ErrorAction SilentlyContinue) -match '^end' } 30
    Get-Content "$file.txt"
}

function Assert-Command([string] $folder = $program) {
    $lines = @(Get-NewTerminal)
    Assert ($lines[0] -eq "$folder\bin\kryv.exe" -and $lines[1] -match '^kryv \d') "a new terminal says: $($lines -join ' / ')"
    $lines[1]
}

function Assert-NoCommand {
    $lines = @(Get-NewTerminal)
    Assert (($lines -join ' ') -match 'Could not find files' -and ($lines -join ' ') -match 'is not recognized') "a new terminal says: $($lines -join ' / ')"
}

function Uninstall([string] $folder = $program) {
    Start-Process "$folder\uninstall.exe" '/S'
    # It continues in a copy of itself.
    $null = Wait-Until 'the program is uninstalled' { -not (Test-Path -LiteralPath $entry) -and -not (Test-Path -LiteralPath $folder) }
}

function Get-Record([string] $folder) {
    Get-ChildItem -LiteralPath $folder -Recurse -File -Force | Sort-Object FullName |
        ForEach-Object { "$($_.FullName) $((Get-FileHash -LiteralPath $_.FullName).Hash)" }
}

# Runs the command in a console of its own, and types there the answers that it reads from the console.
function Invoke-Kryv([string] $command, [string] $arguments, [string[]] $answers = @(), [string] $folder = $work) {
    $result = "$work\code-$([Guid]::NewGuid().ToString('N')).txt"
    $typed = ($answers | ForEach-Object { "$_`r" }) -join ''
    $script = @"
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class Keys {
    [StructLayout(LayoutKind.Explicit, CharSet = CharSet.Unicode)] struct Input {
        [FieldOffset(0)] public short Kind; [FieldOffset(4)] public int Down; [FieldOffset(8)] public short Repeat;
        [FieldOffset(10)] public short Key; [FieldOffset(12)] public short Scan; [FieldOffset(14)] public char Char; [FieldOffset(16)] public int State;
    }
    [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)] static extern IntPtr CreateFile(string name, uint access, int share, IntPtr security, int mode, int flags, IntPtr template);
    [DllImport("kernel32", EntryPoint = "WriteConsoleInputW", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool Write(IntPtr console, Input[] input, int count, out int written);
    public static void Type(string text) {
        IntPtr console = CreateFile("CONIN$", 0xC0000000, 3, IntPtr.Zero, 3, 0, IntPtr.Zero);
        foreach (char letter in text) {
            int written;
            short key = (short) (letter == '\r' ? 13 : 0);
            var input = new[] { new Input { Kind = 1, Down = 1, Repeat = 1, Key = key, Char = letter }, new Input { Kind = 1, Repeat = 1, Key = key, Char = letter } };
            if (!Write(console, input, 2, out written)) throw new System.ComponentModel.Win32Exception();
        }
    }
}
'@
`$start = New-Object Diagnostics.ProcessStartInfo '$command', '$arguments'
`$start.UseShellExecute = `$false
`$start.WorkingDirectory = '$folder'
`$process = [Diagnostics.Process]::Start(`$start)
foreach (`$answer in '$typed' -split '(?<=\r)') { if (`$answer) { Start-Sleep -Milliseconds 700; [Keys]::Type(`$answer) } }
if (-not `$process.WaitForExit(60000)) { `$process.Kill(); exit }
Set-Content -LiteralPath '$result' `$process.ExitCode
"@
    $file = "$work\console.ps1"
    Set-Content -LiteralPath $file $script -Encoding utf8
    $console = Start-Process powershell.exe "-NoProfile -ExecutionPolicy Bypass -File `"$file`"" -WindowStyle Hidden -PassThru
    if (-not $console.WaitForExit(90000)) { $console.Kill(); throw "kryv $arguments does not end" }
    Assert (Test-Path -LiteralPath $result) "kryv $arguments did not end by itself"
    $code = Get-Content -LiteralPath $result
    Assert ($code -eq '0') "kryv $arguments ended with $code"
}

function New-Vault([string] $folder, [string] $installed = $program) {
    $env:KRYV_HOME = $folder
    Invoke-Kryv "$installed\bin\kryv.exe" 'init' $password, $password
    Assert (Test-Path -LiteralPath "$folder\vault.db") 'there is no vault.db'
}

function Get-App([string] $folder = $program) { Get-Process kryv-app -ErrorAction SilentlyContinue | Where-Object Path -eq "$folder\kryv-app.exe" }

function Get-PageText([Diagnostics.Process] $app) {
    [Windows.Automation.AutomationElement]::FromHandle([Windows]::AppWindow($app.Id)).FindAll('Descendants', [Windows.Automation.Condition]::TrueCondition) |
        ForEach-Object { $_.Current.Name } | Where-Object { $_ }
}

function Open-App([string] $expected, [string] $folder = $program, [string] $shot) {
    Start-Process "$folder\kryv-app.exe"
    $app = Wait-Until 'the window opens' { Get-App $folder | Where-Object { [Windows]::AppWindow($_.Id) -ne 0 } }
    $names = Wait-Until "the window shows '$expected'" { $all = @(Get-PageText $app); if ($all -match $expected) { $all } }
    if ($shot -and -not $Rehearsal) { Start-Sleep -Seconds 1; Save-Screen $shot }
    "shows '$(@($names -match $expected)[0])'"
}

function Close-App([string] $folder = $program) {
    Invoke-Program "$folder\kryv-app.exe" '--quit'
    $null = Wait-Until 'the application closes' { -not (Get-App $folder) }
}

# ---------------------------------------------------------------- The pages of the installer

function Get-Dialog([string] $title, [string] $text) {
    foreach ($dialog in [Windows]::Dialogs($title)) {
        $controls = [Windows]::Controls($dialog)
        if (@($controls | ForEach-Object Text) -match $text) { return ,$controls }
    }
}

# Waits for a page, changes its options and goes on. Options are found by their order on the page.
function Step-Page([string] $title, [string] $text, [string] $shot, [hashtable] $options = @{}, [int] $button = 1) {
    $controls = Wait-Until "'$text' appears in '$title'" { Get-Dialog $title $text }
    Start-Sleep -Milliseconds 300
    $boxes = @($controls | Where-Object { $_.Class -eq 'Button' -and $_.Kind -in 2, 3, 4, 9 } | Sort-Object Top)
    foreach ($index in $options.Keys) {
        if ([Windows]::Checked($boxes[$index].Handle) -ne $options[$index]) { [Windows]::Click($boxes[$index].Handle) }
        $null = Wait-Until 'the option changes' { [Windows]::Checked($boxes[$index].Handle) -eq $options[$index] } 5
    }
    if ($shot -and -not $Rehearsal) { Save-Screen $shot }
    $go = $controls | Where-Object { $_.Class -eq 'Button' -and $_.Id -eq $button } | Select-Object -First 1
    Assert ($null -ne $go) "'$text' has no button $button"
    $null = Wait-Until 'the button can be used' { [Windows]::Enabled($go.Handle) }
    [Windows]::Press($go.Dialog, $button, $go.Handle)
}

function Install-WithPages([bool] $path, [string] $shot, [string] $welcome = 'Welcome to Kryv') {
    $title = "$product Setup"
    Start-Process $Setup
    Step-Page $title $welcome $(if ($shot) { "$shot-welcome" })
    Step-Page $title 'I Agree' $(if ($shot) { "$shot-license" })
    Step-Page $title 'Only the program goes here' $(if ($shot) { "$shot-folder" })
    Step-Page $title 'Add kryv to PATH' $(if ($shot) { "$shot-path" }) @{ 0 = $path }
    # Opening it from here would not get KRYV_HOME.
    Step-Page $title 'Kryv is ready|is now version' $(if ($shot) { "$shot-finish" }) @{ 0 = $false; 1 = $true }
    $null = Wait-Until 'the installer closes' { -not [Windows]::Dialogs($title) }
}

function Uninstall-WithPages([bool] $delete, [string] $shot) {
    $title = "Uninstall $product"
    Start-Process "$program\uninstall.exe"
    Step-Page $title 'Choose what happens to your vault' "$shot-choice" @{ $(if ($delete) { 1 } else { 0 }) = $true }
    if ($delete) { Step-Page $title 'Delete your vault for good' "$shot-confirm" @{} 6 }
    Step-Page $title 'Kryv is uninstalled' "$shot-finish"
    $null = Wait-Until 'the program is uninstalled' { -not [Windows]::Dialogs($title) -and -not (Test-Path -LiteralPath $entry) }
}
