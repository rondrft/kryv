# Installs, uses, updates and uninstalls Kryv, and checks what each step leaves. For a clean Windows that
# can be thrown away: run.ps1 starts it in Windows Sandbox.
#   guest.ps1 -Setup FILE [-Old FILE] -Output FOLDER [-Shutdown]
# With -Rehearsal it can run on any computer, to try the script itself. The installer must then be built
# with rehearsal.json, and PATH is never changed, so nothing is checked about it.
param(
    [Parameter(Mandatory)] [string] $Setup,
    [string] $Old,
    [Parameter(Mandatory)] [string] $Output,
    [switch] $Rehearsal,
    [switch] $Shutdown
)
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

function Save-Screen([string] $name) {
    try {
        $bounds = [Windows.Forms.SystemInformation]::VirtualScreen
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
    [Windows.Automation.AutomationElement]::FromHandle($app.MainWindowHandle).FindAll('Descendants', [Windows.Automation.Condition]::TrueCondition) |
        ForEach-Object { $_.Current.Name } | Where-Object { $_ }
}

function Open-App([string] $expected, [string] $folder = $program, [string] $shot) {
    foreach ($attempt in 1, 2) {
        Start-Process "$folder\kryv-app.exe"
        $app = Wait-Until 'the window opens' { Get-App $folder | Where-Object MainWindowHandle -ne 0 }
        try {
            $names = Wait-Until "the window shows '$expected'" { $all = @(Get-PageText $app); if ($all -match $expected) { $all } } 20
            break
        } catch {
            # The first time that the browser engine runs for a user, it shows the page but gives no text to
            # other programs. The picture tells whether the page was there.
            if (-not $Rehearsal) { Save-Screen "no-text-$attempt" }
            if ($attempt -eq 2) { throw "$($_.Exception.Message); it has: $(@(Get-PageText $app) -join ' / ')" }
            "opened twice, because the page gave no text the first time; see the picture"
            Close-App $folder
        }
    }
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

# ---------------------------------------------------------------- The test

$Output = (New-Item -ItemType Directory -Force $Output).FullName
New-Item -ItemType Directory $work | Out-Null
foreach ($path in $program, $vault, $settings, $entry, $choice) {
    if (Test-Path -LiteralPath $path) { throw "$path already exists; this needs a computer without $product" }
}
$Setup = (Resolve-Path -LiteralPath $Setup).ProviderPath
# A program that was already open is not of this test.
$script:others = @(Get-Process kryv-app -ErrorAction SilentlyContinue | ForEach-Object Id)
$baseline = @(Get-Traces)
$system = Get-CimInstance Win32_OperatingSystem
$engine = 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'HKCU:\Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}' |
    ForEach-Object { (Get-ItemProperty $_ -ErrorAction SilentlyContinue).pv } | Select-Object -First 1
Write-Result "$($system.Caption) $($system.Version), WebView2 $(if ($engine) { $engine } else { 'missing' })"
Write-Result "$product $($info.ProductVersion.Trim()), SHA-256 $((Get-FileHash -LiteralPath $Setup).Hash)"
if ($Rehearsal) { Write-Result 'REHEARSAL: this is not a clean Windows, and PATH is not checked.' }

try {
    Test-Step 'silent install' {
        Invoke-Program $Setup $quiet
        Assert-Installed $program
        Assert (Test-Path -LiteralPath $shortcuts[1]) 'there is no shortcut on the desktop'
    }
    Test-Step 'silent install adds kryv to PATH' { Assert (Test-InPath $program) "PATH is $(Get-UserPath)" } $paths
    Test-Step 'a new terminal finds kryv' {
        Assert-Command
    } $paths
    Test-Step 'create a vault in KRYV_HOME and use a project' {
        New-Vault $other
        $shop = "$work\my shop"
        New-Item -ItemType Directory $shop | Out-Null
        Set-Content -LiteralPath "$shop\.env" 'KRYV_GUEST=works' -Encoding ascii
        Invoke-Kryv "$program\bin\kryv.exe" 'unlock' $password
        foreach ($command in 'project add', 'push', 'status', 'run -- cmd.exe /c if not %KRYV_GUEST%==works exit 9', 'lock') {
            Invoke-Kryv "$program\bin\kryv.exe" $command @() $shop
        }
        Assert (-not (Test-Path -LiteralPath $vault)) 'it also created the default folder'
    }
    Test-Step 'the application opens that vault' { Open-App 'Unlock' $program 'app'; Close-App }
    Test-Step 'the application offers to create a vault without one' {
        $env:KRYV_HOME = "$work\empty"
        try { Open-App 'Create your vault' $program 'app-first-run'; Close-App } finally { $env:KRYV_HOME = $other }
    }
    Test-Step '/NOPATH takes kryv out of PATH, and updates remember it' {
        Invoke-Program $Setup '/S /NOPATH'
        Assert (-not (Test-InPath $program)) 'it is still in PATH'
        Assert ((Get-UserPath) -ceq ($baseline[0] -replace '^PATH ')) 'PATH is not as it was before the installation'
        Invoke-Program $Setup '/S'
        Assert (-not (Test-InPath $program)) 'an update added it again'
        Assert-NoCommand
    } $paths
    Test-Step '/PATH=1 adds kryv to PATH once' {
        Invoke-Program $Setup '/S /PATH=1'
        Invoke-Program $Setup '/S /PATH=1'
        Assert (@((Get-UserPath) -split ';' | Where-Object { $_ -like "*$program\bin" }).Count -eq 1) "PATH is $(Get-UserPath)"
        Assert-Command
    } $paths
    Test-Step 'an update with the application open closes it' {
        $null = Open-App 'Unlock'
        Invoke-Program $Setup $quiet
        Assert (-not (Get-App)) 'the old program is still running'
        Assert-Installed $program
    }
    Test-Step 'silent uninstall keeps the vault and leaves nothing else' {
        New-Vault $vault
        $before = @(Get-Record $vault) + @(Get-Record $other)
        Uninstall
        $after = @(Get-Record $vault) + @(Get-Record $other)
        Assert (-not (Compare-Object $before $after)) 'the files of a vault changed'
        Assert-Clean $vault, $settings
        if ($paths) { Assert-NoCommand }
        "kept $(Split-Path $vault -Leaf) and $(Split-Path $settings -Leaf)"
    }
    Test-Step 'update over the earlier build' {
        Invoke-Program $Old $quiet
        $env:KRYV_HOME = $vault
        # The first installers put the program next to the vault.
        $from = Split-Path (Get-ItemProperty -LiteralPath $entry).UninstallString.Trim('"')
        $first = (Get-FileHash -LiteralPath "$from\kryv-app.exe").Hash
        $before = Get-Record $vault | Where-Object { $_ -notmatch '\.exe \w+$' }
        Invoke-Program $Setup $quiet
        Assert-Installed $program
        Assert (-not (Compare-Object $before (Get-Record $vault))) 'the files of the vault changed'
        $second = (Get-FileHash -LiteralPath "$program\kryv-app.exe").Hash
        if ($paths) {
            Assert (@((Get-UserPath) -split ';' | Where-Object { $_ -match 'kryv' }).Count -eq 1) "PATH is $(Get-UserPath)"
            Assert-Command
        }
        Invoke-Kryv "$program\bin\kryv.exe" 'unlock' $password
        Invoke-Kryv "$program\bin\kryv.exe" 'lock'
        Open-App 'Unlock' $program 'app-after-update'
        Close-App
        "from $from"
        if ($first -eq $second) { 'both installers carry the same program' }
        Uninstall
        Assert-Clean $vault, $settings
    } ([bool] $Old -and (Test-Path -LiteralPath $Old))
    Test-Step 'install in a folder with spaces' {
        $folder = "$env:LOCALAPPDATA\Programs\My kryv programs\Kryv app"
        # `/D=` goes last and takes the rest of the line, without quotes.
        Invoke-Program $Setup "$quiet /D=$folder"
        Assert-Installed $folder
        if ($paths) { Assert (Test-InPath $folder) 'it is not in PATH' }
        Invoke-Kryv "$folder\bin\kryv.exe" '--version'
        Open-App 'Unlock' $folder
        Close-App $folder
        Uninstall $folder
        # Setup made the parent folder, but it cannot know whether the user wants it.
        $parent = Split-Path $folder
        if (Test-Path -LiteralPath $parent) {
            Assert (-not (Get-ChildItem -LiteralPath $parent -Force)) 'the parent folder is not empty'
            Remove-Item -LiteralPath $parent
            'the empty parent folder stays'
        }
        Assert-Clean $vault, $settings
    }
    Test-Step 'install with the pages, without PATH' {
        Install-WithPages $false 'install'
        Assert-Installed $program
        Assert (Test-Path -LiteralPath $shortcuts[1]) 'there is no shortcut on the desktop'
        Assert (-not (Test-InPath $program)) 'it is in PATH'
        if ($paths) { Assert-NoCommand }
    }
    Test-Step 'reinstall with the pages, with PATH' {
        Install-WithPages $true $null 'Reinstall Kryv'
        Assert (Test-InPath $program) "PATH is $(Get-UserPath)"
        Assert-Command
    } $paths
    Test-Step 'uninstall with the pages and keep the vault' {
        $before = Get-Record $vault
        Uninstall-WithPages $false 'keep'
        Assert (-not (Compare-Object $before (Get-Record $vault))) 'the files of the vault changed'
        Assert-Clean $vault, $settings
    }
    Test-Step 'uninstall with the pages and delete the vault' {
        Invoke-Program $Setup $quiet
        $before = Get-Record $other
        Uninstall-WithPages $true 'delete'
        Assert (-not (Test-Path -LiteralPath $vault)) "$vault is still there"
        Assert (-not (Test-Path -LiteralPath $settings)) "$settings is still there"
        Assert (-not (Compare-Object $before (Get-Record $other))) 'the vault in the other folder changed'
        Assert-Clean
    }
} finally {
    Write-Result "$(if ($script:failed) { "$($script:failed) steps FAILED" } else { 'No step failed' })"
    Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
    Set-Content -LiteralPath "$Output\done.txt" $script:failed
    if ($Shutdown) { Stop-Computer -Force }
}
exit $script:failed
