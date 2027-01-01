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
. "$PSScriptRoot\steps.ps1"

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
    Test-Step 'a second start opens the window of the first one and ends' {
        $null = Open-App 'Unlock'
        $first = @(Get-App)[0].Id
        [Windows]::Close([Windows]::AppWindow($first))
        $null = Wait-Until 'the window closes' { [Windows]::AppWindow($first) -eq [IntPtr]::Zero }
        $second = Start-Process "$program\kryv-app.exe" -PassThru
        Assert ($second.WaitForExit(15000)) 'the second one is still running'
        $null = Wait-Until 'the window opens again' { [Windows]::AppWindow($first) -ne [IntPtr]::Zero }
        Assert (@(Get-App).Count -eq 1) 'there is more than one'
        Close-App
    }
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
