# Updates an older version many times, with the application closed and open, and checks what happens
# to the folder of the vault. Both installers must be built with `config.json`, which makes them
# install "Kryv Test", so that the real Kryv and its vault are never touched. See
# docs/development.md.
param(
    [Parameter(Mandatory)] [string] $Old,
    [Parameter(Mandatory)] [string] $New,
    [Parameter(Mandatory)] [string] $Output,
    [int] $Runs = 10
)
$ErrorActionPreference = 'Stop'

$product = 'Kryv Test'
$vault = "$env:LOCALAPPDATA\$product"
$settings = "$env:LOCALAPPDATA\dev.kryv.test"
$program = "$env:LOCALAPPDATA\Programs\$product"
$entry = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$product"
$manifest = "$PSScriptRoot\manifest.ps1"
# The application would open the real vault without it.
$env:KRYV_HOME = $vault

# What an update may do to each file. Any other difference is an error. docs/development.md
# explains them.
$allowed = @(
    @{ File = 'kryv-app.exe'; Change = 'removed'; Open = $null }
    @{ File = 'uninstall.exe'; Change = 'removed'; Open = $null }
    @{ File = 'session'; Change = 'changed', 'removed'; Open = $true }
    @{ File = 'vault.db-wal'; Change = 'added', 'changed', 'removed'; Open = $true }
    @{ File = 'vault.db-shm'; Change = 'added', 'changed', 'removed'; Open = $true }
)

# `/NOPATH` because it would change the `PATH` of the user; command.ps1 checks that part.
function Invoke-Setup([string] $file) {
    $process = Start-Process $file '/S /NOPATH' -PassThru
    # Without reading it here, the exit code is lost.
    $null = $process.Handle
    if (-not $process.WaitForExit(90000)) { throw "$file does not end" }
    if ($process.ExitCode -ne 0) { throw "$file ended with $($process.ExitCode)" }
}

function Set-Vault([string] $state) {
    cargo run --quiet --locked -p kryv-core --example sample_vault -- $vault $state
    if ($LASTEXITCODE -ne 0) { throw 'the sample vault could not be prepared' }
}

function Get-App {
    @(Get-Process kryv-app -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -eq "$vault\kryv-app.exe" -or $_.Path -like "$program\*" })
}

function Wait-Until([string] $what, [scriptblock] $condition) {
    foreach ($attempt in 1..150) {
        if (& $condition) { return }
        Start-Sleep -Milliseconds 200
    }
    throw "timed out waiting until $what"
}

function Remove-Folder([string] $folder) {
    # The browser engine releases its files a moment after the application ends.
    Wait-Until "$folder is deleted" {
        Remove-Item -LiteralPath $folder -Recurse -Force -ErrorAction SilentlyContinue
        -not (Test-Path -LiteralPath $folder)
    }
}

function Remove-Everything {
    Invoke-Setup "$program\uninstall.exe"
    # It continues in a copy of itself.
    Wait-Until 'the program is uninstalled' {
        -not (Test-Path $entry) -and -not (Test-Path "$program\uninstall.exe")
    }
    # Also forgets the key of the session, which is not in the folder.
    Set-Vault 'locked'
    Remove-Folder $vault
    if (Test-Path -LiteralPath $settings) { Remove-Folder $settings }
}

# Starts the program that is about to be replaced, and waits until it stops touching the folder.
function Start-App([string] $name) {
    # The first installers put the program next to the vault.
    Start-Process ("$vault\kryv-app.exe", "$program\kryv-app.exe" | Where-Object { Test-Path $_ })
    Wait-Until 'the window opens' { (Get-App | Where-Object MainWindowHandle -ne 0) }
    Start-Sleep -Milliseconds 1500
    & $manifest -Folder $vault -Save "$name-before.txt"
    Wait-Until 'the application is idle' {
        Copy-Item "$name-before.txt" "$name-previous.txt"
        Start-Sleep -Milliseconds 500
        & $manifest -Folder $vault -Save "$name-before.txt"
        -not (& $manifest -Before "$name-previous.txt" -After "$name-before.txt")
    }
    Remove-Item "$name-previous.txt"
}

function Test-Update([bool] $open, [string] $state, [string] $name) {
    Invoke-Setup $Old
    Set-Vault $state
    [IO.File]::WriteAllText("$vault\notes.txt", 'a file that Kryv does not know')
    & $manifest -Folder $vault -Save "$name-before.txt"
    if ($open) {
        Copy-Item "$name-before.txt" "$name-closed.txt"
        Start-App $name
        Set-Content "$name-start-diff.txt" @(& $manifest -Before "$name-closed.txt" -After "$name-before.txt")
        if (-not (Get-App)) { throw "$name closed before the update" }
    }

    Invoke-Setup $New
    & $manifest -Folder $vault -Save "$name-after.txt"
    $diff = @(& $manifest -Before "$name-before.txt" -After "$name-after.txt")
    Set-Content "$name-diff.txt" $diff

    $wrong = @($diff | Where-Object {
        $null = $_ -match '^(\w+): (.+) \(\d+ bytes'
        $change, $file = $Matches[1], $Matches[2]
        -not ($allowed | Where-Object {
            $_.File -eq $file -and $_.Change -contains $change -and $_.Open -in $null, $open
        })
    })
    # Leaves everything as it is, so that it can be examined.
    if ($wrong) { throw "$name changed what it must not change:`n$($wrong -join "`n")" }
    if (Get-App) { throw "$name left the old program running" }
    if (Test-Path "$vault\*.exe") { throw "$name left a program next to the vault" }
    if (-not (Test-Path "$program\kryv-app.exe")) { throw "$name did not install the program" }
    if (-not (Test-Path "$program\bin\kryv.exe")) { throw "$name did not install the command" }
    $short = if ($diff) { ($diff -replace ' \(\d.*') -join ', ' } else { 'identical' }
    "$(Split-Path $name -Leaf): $short"
}

foreach ($setup in $Old, $New) {
    if ((Get-Item -LiteralPath $setup).VersionInfo.ProductName.Trim() -ne $product) {
        throw "$setup does not install $product"
    }
}
foreach ($path in $vault, $settings, $program, $entry) {
    if (Test-Path $path) { throw "$path already exists; remove it first" }
}
$Old, $New = $Old, $New | ForEach-Object { (Resolve-Path -LiteralPath $_).ProviderPath }
$Output = (New-Item -ItemType Directory -Force $Output).FullName

Push-Location $PSScriptRoot
try {
    foreach ($run in 1..$Runs) {
        $state = ('locked', 'unlocked', 'interrupted')[($run - 1) % 3]
        Test-Update $false $state ("$Output\closed-{0:d2}-$state" -f $run)
        Remove-Everything
    }
    foreach ($run in 1..$Runs) {
        $state = ('locked', 'unlocked')[($run - 1) % 2]
        Test-Update $true $state ("$Output\open-{0:d2}-$state" -f $run)
        Remove-Everything
    }
} finally {
    Pop-Location
}
"vault.db and device were identical in all $(2 * $Runs) updates."
