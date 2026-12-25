# Checks that the uninstaller deletes everything that Kryv leaves next to the vault, and nothing else:
#   vault.ps1 -Makensis PATH
# Builds a small program with the lines of installer.nsi that delete it, and runs it on a new temporary
# folder with one file of each kind.
param([Parameter(Mandatory)] [string] $Makensis)
$ErrorActionPreference = 'Stop'

$work = Join-Path ([IO.Path]::GetTempPath()) "kryv-vault-$([Guid]::NewGuid().ToString('N'))"
$vault = Join-Path $work 'vault'
try {
    New-Item -ItemType Directory -Force $vault | Out-Null
    $ours = 'vault.db', 'vault.db-wal', 'vault.db-shm', 'device', 'session', 'session-1.tmp', 'sync.lock',
        'replaced-1.db', 'replaced-1.db-wal', 'incoming-1.db', 'incoming-1.db-shm', 'before-format-4-1.db',
        'before-format-4-1.db.0a.partial', 'before-format-4-1.db.0a.partial-journal'
    foreach ($name in $ours) { Set-Content -LiteralPath "$vault\$name" 'fake' }

    $script = Get-Content -Raw (Join-Path $PSScriptRoot '..\installer.nsi')
    $body = [regex]::Match($script, '(?s)Function un\.DeleteVaultFiles\r?\n(.*?)FunctionEnd').Groups[1].Value
    $lines = $body -split '\r?\n' | Where-Object { $_ -match '^\s+(Delete|RMDir) "\$\{VAULTDIR\}' }
    if (-not $lines) { throw 'installer.nsi has no lines that delete the vault' }
    $program = Join-Path $work 'vault.exe'
    @"
Unicode true
OutFile "$program"
RequestExecutionLevel user
SilentInstall silent
!define VAULTDIR "$vault"
Section
$($lines -join "`r`n")
SectionEnd
"@ | Set-Content -Encoding utf8 "$work\vault.nsi"
    & $Makensis -V1 "$work\vault.nsi"
    if ($LASTEXITCODE -ne 0) { throw 'makensis failed' }

    Start-Process -FilePath $program -Wait
    if (Test-Path -LiteralPath $vault) {
        throw "still there: $((Get-ChildItem -LiteralPath $vault -Name) -join ', ')"
    }
    New-Item -ItemType Directory $vault | Out-Null
    Set-Content -LiteralPath "$vault\notes.db" 'not a Kryv file'
    Start-Process -FilePath $program -Wait
    if (-not (Test-Path -LiteralPath "$vault\notes.db")) { throw 'a file of the user was deleted' }
    'The vault was deleted, and nothing else.'
} finally {
    if (Test-Path -LiteralPath $work) { Remove-Item -LiteralPath $work -Recurse -Force }
}
