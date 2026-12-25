# Opens every main screen of Kryv, and the pages of the installer, with several screens and scales. It
# saves a picture of each one, and checks that the window is inside the screen and that nothing is
# outside of the window. For the machine of vm-create.ps1: vm-screens.ps1 starts it.
#   screens.ps1 -Setup FILE -Output FOLDER -Screens 1024x768@100,1920x1080@150 [-Window] [-Text]
# -Window also moves, maximizes and reopens the window, and changes the screen under it. -Text also
# tries the text size of Windows and the zoom of the page.
param(
    [Parameter(Mandatory)] [string] $Setup,
    [string] $Old,
    [Parameter(Mandatory)] [string] $Output,
    [Parameter(Mandatory)] [string] $Screens,
    [switch] $Window,
    [switch] $Text
)
$Rehearsal = $false
. "$PSScriptRoot\steps.ps1"
Add-Type @'
using System;
using System.Runtime.InteropServices;
using System.Text;

public static class Display {
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct Mode {
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string Device;
        public short Spec, Driver, Size, Extra; public int Fields, X, Y, Orientation, Output;
        public short Color, Duplex, Resolution, TrueType, Collate;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string Form;
        public short LogPixels; public int Bits, Width, Height, Flags, Frequency;
        public int A, B, C, D, E, F, G, H;
    }
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom;
        public override string ToString() { return string.Format("{0},{1} {2}x{3}", Left, Top, Right - Left, Bottom - Top); } }
    [StructLayout(LayoutKind.Sequential)] struct Bar { public int Size; public IntPtr Window; public int Message, Edge; public Rect Area; public IntPtr Data; }
    [DllImport("user32", CharSet = CharSet.Unicode)] static extern bool EnumDisplaySettings(string device, int index, ref Mode mode);
    [DllImport("user32", CharSet = CharSet.Unicode)] static extern int ChangeDisplaySettings(ref Mode mode, int flags);
    [DllImport("user32")] static extern int GetDisplayConfigBufferSizes(int flags, out int paths, out int modes);
    [DllImport("user32")] static extern int QueryDisplayConfig(int flags, ref int paths, byte[] path, ref int modes, byte[] mode, IntPtr topology);
    [DllImport("user32")] static extern int DisplayConfigGetDeviceInfo(byte[] packet);
    [DllImport("user32")] static extern int DisplayConfigSetDeviceInfo(byte[] packet);
    [DllImport("user32")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32")] public static extern int GetDpiForWindow(IntPtr window);
    [DllImport("user32")] static extern bool SystemParametersInfo(int action, int size, out Rect area, int flags);
    [DllImport("dwmapi")] static extern int DwmGetWindowAttribute(IntPtr window, int name, out Rect frame, int size);
    [DllImport("user32")] public static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int width, int height, int flags);
    [DllImport("user32")] public static extern bool ShowWindow(IntPtr window, int how);
    [DllImport("user32")] public static extern bool IsZoomed(IntPtr window);
    [DllImport("user32")] public static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32")] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32")] static extern void mouse_event(int what, int x, int y, int data, IntPtr extra);
    public static void Click(int x, int y) { SetCursorPos(x, y); mouse_event(2, 0, 0, 0, IntPtr.Zero); mouse_event(4, 0, 0, 0, IntPtr.Zero); }
    [DllImport("shell32")] static extern IntPtr SHAppBarMessage(int message, ref Bar bar);
    [DllImport("user32", CharSet = CharSet.Unicode)] static extern IntPtr SendMessageTimeout(IntPtr window, int message, IntPtr first, string second, int flags, int time, out IntPtr result);

    static readonly int[] Scales = { 100, 125, 150, 175, 200, 225, 250, 300, 350, 400, 450, 500 };

    /// Real pixels in everything that this thread asks.
    public static void UseRealPixels() { SetThreadDpiAwarenessContext((IntPtr) (-4)); }

    public static void SetSize(int width, int height) {
        var mode = new Mode(); mode.Size = (short) Marshal.SizeOf(typeof(Mode));
        for (int i = 0; EnumDisplaySettings(null, i, ref mode); i++) {
            if (mode.Width != width || mode.Height != height || mode.Bits != 32) continue;
            int result = ChangeDisplaySettings(ref mode, 0);
            if (result != 0) throw new Exception("the screen does not change: " + result);
            return;
        }
        throw new Exception("the screen has no such size");
    }

    static byte[] Packet(int type, int size) {
        int paths, modes;
        GetDisplayConfigBufferSizes(2, out paths, out modes);
        var path = new byte[72 * paths];
        if (QueryDisplayConfig(2, ref paths, path, ref modes, new byte[64 * modes], IntPtr.Zero) != 0) throw new Exception("no screen");
        var packet = new byte[size];
        BitConverter.GetBytes(type).CopyTo(packet, 0);
        BitConverter.GetBytes(size).CopyTo(packet, 4);
        Array.Copy(path, 0, packet, 8, 12);
        return packet;
    }

    /// What the Settings of Windows do. There is no documented function for it.
    public static void SetScale(int percent) {
        var now = Packet(-3, 32);
        if (DisplayConfigGetDeviceInfo(now) != 0) throw new Exception("no scale");
        int step = Array.IndexOf(Scales, percent) + BitConverter.ToInt32(now, 20);
        if (step > BitConverter.ToInt32(now, 28)) throw new Exception("this screen does not offer the scale");
        var wanted = Packet(-4, 24);
        BitConverter.GetBytes(step).CopyTo(wanted, 20);
        if (DisplayConfigSetDeviceInfo(wanted) != 0) throw new Exception("the scale does not change");
    }

    public static Rect WorkArea() { Rect area; SystemParametersInfo(48, 0, out area, 0); return area; }
    /// Without the invisible borders.
    public static Rect Frame(IntPtr window) { Rect frame; DwmGetWindowAttribute(window, 9, out frame, 16); return frame; }

    /// Takes an edge of the screen as the taskbar does: 0 left, 1 top, 2 right, 3 bottom.
    public static void Dock(IntPtr window, int edge, int size, int width, int height) {
        var bar = new Bar { Size = Marshal.SizeOf(typeof(Bar)), Window = window, Message = 0x500, Edge = edge };
        bar.Area = new Rect { Right = width, Bottom = height };
        if (edge == 0) bar.Area.Right = size; else if (edge == 1) bar.Area.Bottom = size;
        else if (edge == 2) bar.Area.Left = width - size; else bar.Area.Top = height - size;
        SHAppBarMessage(0, ref bar); SHAppBarMessage(2, ref bar); SHAppBarMessage(3, ref bar);
    }
    public static void Undock(IntPtr window) { var bar = new Bar { Size = Marshal.SizeOf(typeof(Bar)), Window = window }; SHAppBarMessage(1, ref bar); }
    public static void Announce(string what) { IntPtr result; SendMessageTimeout((IntPtr) 0xFFFF, 0x1A, IntPtr.Zero, what, 2, 2000, out result); }
}
'@
[Display]::UseRealPixels()

$Output = (New-Item -ItemType Directory -Force $Output).FullName
New-Item -ItemType Directory $work | Out-Null
# Otherwise the window is not in the pictures of the screens with a key.
New-Item -ItemType Directory -Force "$env:LOCALAPPDATA\dev.kryv.desktop" | Out-Null
Set-Content -LiteralPath "$env:LOCALAPPDATA\dev.kryv.desktop\shield.json" '{"hidesSecrets":false}' -Encoding ascii
$script:others = @()
$remembered = "$settings\window.json"
$tree = [Windows.Automation.Condition]::TrueCondition
$long = 'fake-extraordinarily-long-project-name-that-does-not-fit-anywhere-at-all'
$key = "NEXT_PUBLIC_$('VERY_LONG_VARIABLE_NAME_' * 3)END"

function Get-Handle { [Windows]::AppWindow((Get-App).Id) }

# Every element of the page, read in one go.
function Get-Elements {
    $request = New-Object Windows.Automation.CacheRequest
    foreach ($property in 'Name', 'ControlType', 'BoundingRectangle', 'IsOffscreen', 'IsEnabled') {
        $request.Add([Windows.Automation.AutomationElement]::"${property}Property")
    }
    $active = $request.Activate()
    try { @([Windows.Automation.AutomationElement]::FromHandle((Get-Handle)).FindAll('Descendants', $tree)) } finally { $active.Dispose() }
}

function Find-Element([string] $name, [string] $type) {
    Wait-Until "there is a $type '$name'" {
        Get-Elements | Where-Object { $_.Cached.Name -match $name -and $_.Cached.IsEnabled -and $_.Cached.ControlType.ProgrammaticName -eq "ControlType.$type" } | Select-Object -First 1
    } 15
}

function Press([string] $name, [string] $type = 'Button') {
    (Find-Element $name $type).GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()
}
function Write-Field([string] $name, [string] $value) {
    (Find-Element $name 'Edit').GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue($value)
}
function Wait-Text([string] $text) { $null = Wait-Until "the page shows '$text'" { @(Get-Elements | ForEach-Object { $_.Cached.Name }) -match $text } 20 }

function Send-Key([string] $keys) {
    $null = [Display]::SetForegroundWindow((Get-Handle))
    Start-Sleep -Milliseconds 200
    [Windows.Forms.SendKeys]::SendWait($keys)
    # A dialog gives the focus back after it closes.
    Start-Sleep -Seconds 1
}

function Assert-Window([string] $when) {
    $handle = Get-Handle
    $area = [Display]::WorkArea()
    $frame = [Display]::Frame($handle)
    Assert ($frame.Left -ge $area.Left -and $frame.Top -ge $area.Top -and $frame.Right -le $area.Right -and $frame.Bottom -le $area.Bottom) `
        "$when, the window is at $frame, and the free screen is $area"
    "$frame"
}

# Takes the picture and checks what the page has. A name that is cut with dots counts as inside.
function Save-Page([string] $name) {
    Start-Sleep -Milliseconds 700
    $frame = [Display]::Frame((Get-Handle))
    if ($name -eq 'unlock') { Save-Screen "$script:screen-$name" }
    else { Save-Screen "$script:screen-$name" ([Drawing.Rectangle]::FromLTRB($frame.Left, $frame.Top, $frame.Right, $frame.Bottom)) }
    $null = Assert-Window "in $name"
    foreach ($element in Get-Elements) {
        $box = $element.Cached.BoundingRectangle
        if ($element.Cached.IsOffscreen -or $box.IsEmpty -or $box.Width -lt 2) { continue }
        Assert ($box.Left -ge $frame.Left - 2 -and $box.Right -le $frame.Right + 2) "in $name, '$($element.Cached.Name)' goes from $($box.Left) to $($box.Right), and the window is $frame"
    }
}

function Start-Kryv([string] $expected) { $null = Open-App $expected }

function Set-Screen([string] $text) {
    $script:screen = $text -replace '@', '-'
    $width, $height, $scale = $text -split '[x@]' | ForEach-Object { [int] $_ }
    [Display]::SetSize($width, $height)
    [Display]::SetScale($scale)
    Start-Sleep -Seconds 2
    $area = [Display]::WorkArea()
    Assert ($area.Right -eq $width) "the screen is $area"
}

function Test-Setup {
    $title = 'Kryv Setup'
    Start-Process $Setup
    foreach ($page in @('Welcome to Kryv|Reinstall Kryv', 'welcome'), @('I Agree', 'license'), @('Only the program goes here', 'folder')) {
        Step-Page $title $page[0] "$script:screen-setup-$($page[1])"
    }
    Step-Page $title 'Add kryv to PATH' "$script:screen-setup-path" @{ 0 = $true }
    Step-Page $title 'Kryv is ready' "$script:screen-setup-finish" @{ 0 = $false }
    $null = Wait-Until 'the installer closes' { -not [Windows]::Dialogs($title) }
}

# Every main screen of a vault with projects.
function Test-Pages {
    $env:KRYV_HOME = $other
    Remove-Item -LiteralPath $remembered -ErrorAction SilentlyContinue
    Start-Kryv 'Unlock'
    $place = Assert-Window 'when it opens'
    Assert ([Display]::GetDpiForWindow((Get-Handle)) * 100 / 96 -eq [int] ($script:screen -split '-')[1]) 'the window has another scale'
    Save-Page 'unlock'
    Write-Field 'Master password' $password
    Press '^Unlock'
    Wait-Text '^Projects$'
    if (@(Get-Elements | ForEach-Object { $_.Cached.Name }) -match '^Skip') { Save-Page 'tour'; Press '^Skip' }
    Save-Page 'projects'
    Press $long
    Wait-Text 'How variables reach the project'
    Save-Page 'detail'
    Press '^Edit '
    Save-Page 'edit'
    Press '^History'
    Save-Page 'history'
    # Back to the variable, and then to the project.
    Send-Key '{ESC}'
    Send-Key '{ESC}'
    Press '^Add variable'
    Save-Page 'add-variable'
    Send-Key '{ESC}'
    Press '^Compare'
    Save-Page 'compare'
    Send-Key '{ESC}'
    Press '^Security'
    Save-Page 'security'
    Press '^Account'
    Save-Page 'account'
    Press '^Restore'
    Save-Page 'restore'
    Close-App
    Invoke-Kryv "$program\bin\kryv.exe" 'lock'
    $place
}

# What a new user sees.
function Test-FirstRun {
    $env:KRYV_HOME = "$work\new-$script:screen"
    Remove-Item -LiteralPath $settings -Recurse -Force -ErrorAction SilentlyContinue
    Start-Kryv 'Create your vault'
    Write-Field '^Master password' $password
    Write-Field 'Repeat' $password
    Save-Page 'create'
    Press '^Create vault'
    Wait-Text 'Save your recovery key'
    Save-Page 'recovery-key'
    $group = @(Get-Elements | ForEach-Object { $_.Cached.Name } | Where-Object { $_ -cmatch '^[A-Z0-9]{4,8}$' })[-1]
    Write-Field 'last group' $group
    Press '^I saved it'
    Write-Field 'Master password' $password
    Press '^Unlock'
    Wait-Text '^Skip'
    Save-Page 'tour'
    Press '^Skip'
    Save-Page 'no-projects'
    Close-App
    Invoke-Kryv "$program\bin\kryv.exe" 'lock'
}

# A step that failed closed it.
function Assert-Open { if (-not (Get-App)) { Start-Kryv 'Unlock' } }

function Restart-Kryv { Close-App; Start-Kryv 'Unlock' }

function Test-Window {
    $env:KRYV_HOME = $other
    $first, $second = [Display]::WorkArea(), $null
    Remove-Item -LiteralPath $remembered -ErrorAction SilentlyContinue
    Start-Kryv 'Unlock'
    Test-Step 'the window comes back where it was' {
        $null = [Display]::SetWindowPos((Get-Handle), 0, $first.Right - 1140, $first.Bottom - 840, 1100, 800, 0x14)
        Start-Sleep 1
        $before = "$([Display]::Frame((Get-Handle)))"
        Restart-Kryv
        Start-Sleep 1
        Restart-Kryv
        Start-Sleep 1
        Assert ("$([Display]::Frame((Get-Handle)))" -eq $before) "it was at $before, and now at $([Display]::Frame((Get-Handle)))"
        $before
    }
    Test-Step 'it comes back maximized, and restores to its size' {
        Assert-Open
        $before = "$([Display]::Frame((Get-Handle)))"
        $null = [Display]::ShowWindow((Get-Handle), 3)
        Start-Sleep 1
        Restart-Kryv
        Start-Sleep 1
        Assert ([Display]::IsZoomed((Get-Handle))) 'it is not maximized'
        Save-Screen "$script:screen-maximized"
        $null = [Display]::ShowWindow((Get-Handle), 9)
        Start-Sleep 1
        Assert ("$([Display]::Frame((Get-Handle)))" -eq $before) "it was at $before, and now at $([Display]::Frame((Get-Handle)))"
    }
    Test-Step 'a place outside of the screen is corrected when it opens' {
        Close-App
        foreach ($saved in '{"x":9000,"y":-4000,"width":9000,"height":20,"isMaximized":false}', '{"x":-3000,"y":100,"width":1200,"height":800,"isMaximized":true}', 'not json') {
            Set-Content -LiteralPath $remembered $saved -Encoding ascii
            Start-Kryv 'Unlock'
            if (-not [Display]::IsZoomed((Get-Handle))) { Assert-Window "with $saved" }
            Close-App
        }
        Remove-Item -LiteralPath $remembered
        Start-Kryv 'Unlock'
    }
    $form = New-Object Windows.Forms.Form
    $null = $form.Handle
    Test-Step 'it leaves room for a bar on any edge' {
        Assert-Open
        foreach ($edge in 0, 1, 2, 3) {
            [Display]::Dock($form.Handle, $edge, 300, $first.Right, [Windows.Forms.Screen]::PrimaryScreen.Bounds.Height)
            Start-Sleep 2
            $area = "$([Display]::WorkArea())"
            Assert ($area -ne "$first") 'the bar takes no room'
            $null = Assert-Window "with a bar on edge $edge and the window open"
            Close-App
            Remove-Item -LiteralPath $remembered -ErrorAction SilentlyContinue
            Start-Kryv 'Unlock'
            "edge ${edge}: $(Assert-Window "opened with a bar on edge $edge")"
            [Display]::Undock($form.Handle)
            Start-Sleep 1
        }
    }
    [Display]::Undock($form.Handle)
    Test-Step 'the screen and the scale change under it' {
        Assert-Open
        $handle = Get-Handle
        $null = [Display]::SetWindowPos($handle, 0, $first.Right - 1700, $first.Bottom - 1100, 1700, 1100, 0x14)
        foreach ($next in '1024x768@100', '3840x2160@200', '3840x2160@175', '3840x2160@125', '1920x1080@150', '1366x768@100') {
            Set-Screen $next
            Start-Sleep 1
            $dpi = [Display]::GetDpiForWindow((Get-Handle))
            "${next}: $(Assert-Window "after changing to $next"), $dpi dpi"
            Save-Page 'changed'
        }
    }
    Close-App
}

function Set-TextSize([int] $percent) {
    $null = New-Item -Force HKCU:\Software\Microsoft\Accessibility
    Set-ItemProperty HKCU:\Software\Microsoft\Accessibility TextScaleFactor $percent -Type DWord
    [Display]::Announce('Accessibility')
}

function Test-Text {
    $env:KRYV_HOME = $other
    try {
        foreach ($percent in 150, 225) {
            Set-TextSize $percent
            Remove-Item -LiteralPath $remembered -ErrorAction SilentlyContinue
            Start-Kryv 'Unlock'
            Save-Page "text-$percent-unlock"
            Write-Field 'Master password' $password
            Press '^Unlock'
            Wait-Text '^Projects$'
            Save-Page "text-$percent-projects"
            Press '^Security'
            Save-Page "text-$percent-security"
            Close-App
            Invoke-Kryv "$program\bin\kryv.exe" 'lock'
        }
    } finally { Set-TextSize 100 }
    Start-Kryv 'Unlock'
    Write-Field 'Master password' $password
    Press '^Unlock'
    Wait-Text '^Projects$'
    Press $long
    Wait-Text 'How variables reach the project'
    # Pressing a button from another program leaves the focus in a window of the browser engine that
    # ignores these keys. A click brings it back.
    $box = (Find-Element '^Compare' 'Button').Cached.BoundingRectangle
    [Display]::Click([int] ($box.Left - 40), [int] ($box.Top + $box.Height / 2))
    foreach ($step in @('^{-}', 'smaller', 2, 0.8), @('^{+}', 'larger', 7, 2), @('^0', 'none', 1, 1)) {
        foreach ($time in 1..$step[2]) { Send-Key $step[0] }
        Save-Page "zoom-$($step[1])"
        $share = (Find-Element '^Compare' 'Button').Cached.BoundingRectangle.Height / $box.Height
        Assert ([Math]::Abs($share - $step[3]) -lt 0.1) "with the zoom $($step[1]), the page has $share of its size"
    }
    Close-App
    Invoke-Kryv "$program\bin\kryv.exe" 'lock'
}

try {
    Write-Result "$((Get-CimInstance Win32_OperatingSystem).Caption), $product $($info.ProductVersion.Trim()), SHA-256 $((Get-FileHash -LiteralPath $Setup).Hash)"
    $list = $Screens -split ','
    foreach ($size in $list) {
        Test-Step "$size installer" { Set-Screen $size; Test-Setup }
        if ($size -eq $list[0]) {
            Test-Step 'a vault with projects' {
                New-Vault $other
                Invoke-Kryv "$program\bin\kryv.exe" 'unlock' $password
                foreach ($name in $long, 'shop', 'blog', 'api', 'notes') {
                    $folder = "$work\code\$name"
                    New-Item -ItemType Directory $folder | Out-Null
                    $lines = 'DATABASE_URL=postgres://fake:fake@localhost/shop', "$key=$('fake-value-' * 40)", 'PORT=3000', 'LOG_LEVEL=debug'
                    Set-Content -LiteralPath "$folder\.env" $lines -Encoding ascii
                    Set-Content -LiteralPath "$folder\.env.production" ($lines[0, 2] + 'ONLY_HERE=1') -Encoding ascii
                    Set-Content -LiteralPath "$folder\.env.example" 'DATABASE_URL=', 'PORT=', 'MISSING_ONE=' -Encoding ascii
                    foreach ($command in 'project add', 'push') { Invoke-Kryv "$program\bin\kryv.exe" $command @() $folder }
                }
                Set-Content -LiteralPath "$work\code\shop\.env" 'DATABASE_URL=fake-changed' -Encoding ascii
                Invoke-Kryv "$program\bin\kryv.exe" 'lock'
            }
        }
        Test-Step "$size screens" { Test-Pages }
        Test-Step "$size first run" { Test-FirstRun }
    }
    if ($Text) { Test-Step 'text size of Windows and zoom' { Set-Screen $list[-1]; Test-Text } }
    if ($Window) { Set-Screen '3840x2160@100'; Test-Window }
} catch {
    $script:failed++
    Write-Result "FAIL  the test itself: $_"
} finally {
    Write-Result "$(if ($script:failed) { "$($script:failed) steps FAILED" } else { 'No step failed' })"
    Set-Content -LiteralPath "$Output\done.txt" $script:failed
}
