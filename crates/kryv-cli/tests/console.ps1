# Runs `kryv` in classic consoles of several widths and checks what is on their screens: that no
# word is broken and that no line reaches the edge. It never opens a vault: KRYV_HOME is empty.
#
#   powershell -ExecutionPolicy Bypass -File crates\kryv-cli\tests\console.ps1 -Program target\debug\kryv.exe
param([Parameter(Mandatory)][string]$Program, [string]$Output, [int]$Inside = 0)
$ErrorActionPreference = 'Stop'

if ($Inside) {
    # In the console that is being checked.
    $ui = $Host.UI.RawUI
    $ui.WindowSize = New-Object Management.Automation.Host.Size([Math]::Min($Inside, $ui.WindowSize.Width), 40)
    $ui.BufferSize = New-Object Management.Automation.Host.Size($Inside, 400)
    $ui.WindowSize = New-Object Management.Automation.Host.Size($Inside, 40)
    Clear-Host
    foreach ($arguments in @('--help'), @('login', '--help'), @('doctor'), @('status'), @('nonsense')) {
        & $Program @arguments
    }
    $end = $ui.CursorPosition.Y
    $area = New-Object Management.Automation.Host.Rectangle(0, 0, ($Inside - 1), $end)
    $cells = $ui.GetBufferContents($area)
    $lines = foreach ($y in 0..$end) { (-join (0..($Inside - 1) | ForEach-Object { $cells[$y, $_].Character })).TrimEnd() }
    [IO.File]::WriteAllLines($Output, [string[]]$lines)
    exit
}

$Program = (Resolve-Path $Program).Path
$folder = Join-Path ([IO.Path]::GetTempPath()) ([Guid]::NewGuid())
New-Item -ItemType Directory $folder | Out-Null
$env:KRYV_HOME = Join-Path $folder 'home'
$failed = $false
try {
    $runs = foreach ($width in 40, 60, 80, 120) {
        $file = Join-Path $folder "$width.txt"
        $start = "powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$PSCommandPath`" -Program `"$Program`" -Output `"$file`" -Inside $width"
        # The classic console, whatever the default terminal is.
        $process = Start-Process conhost.exe $start -WindowStyle Hidden -WorkingDirectory $folder -PassThru
        @{ Width = $width; File = $file; Process = $process }
    }
    foreach ($run in $runs) {
        if (-not $run.Process.WaitForExit(30000)) { $run.Process.Kill(); throw "The console of $($run.Width) columns did not end" }
        $lines = [IO.File]::ReadAllLines($run.File)
        if ($Output) { Copy-Item $run.File (Join-Path $Output "$($run.Width).txt") }
        # A path stays whole, so that it can be copied.
        $wide = @($lines | Where-Object { $_.Length -ge $run.Width -and $_.Trim().Contains(' ') })
        $text = ($lines -join ' ') -replace '\s+', ' '
        # Whole sentences, which a broken word would interrupt.
        $missing = @('Encrypted vault for the .env files of your projects', 'Exchange changes with the other computers of the account',
            'failed before starting the program', 'create one with `kryv init`', "unrecognized subcommand 'nonsense'") | Where-Object { -not $text.Contains($_) }
        $isGood = -not $wide -and -not $missing
        if (-not $isGood) { $failed = $true }
        '{0,-4} {1} columns, {2} lines' -f $(if ($isGood) { 'ok' } else { 'FAIL' }), $run.Width, $lines.Count
        $wide | ForEach-Object { "     too wide: $_" }
        $missing | ForEach-Object { "     missing: $_" }
    }
} finally {
    Remove-Item -Recurse -Force $folder
}
if ($failed) { exit 1 }
