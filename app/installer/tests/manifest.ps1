# Records every file of a folder, or prints what differs between two records:
#   manifest.ps1 -Folder FOLDER -Save FILE
#   manifest.ps1 -Before FILE -After FILE
# Each line of a record is the SHA-256, the size and the relative path of a file.
param(
    [Parameter(Mandatory, ParameterSetName = 'Save')] [string] $Folder,
    [Parameter(Mandatory, ParameterSetName = 'Save')] [string] $Save,
    [Parameter(Mandatory, ParameterSetName = 'Compare')] [string] $Before,
    [Parameter(Mandatory, ParameterSetName = 'Compare')] [string] $After
)
$ErrorActionPreference = 'Stop'

function Get-Record([string] $root) {
    $root = (Resolve-Path -LiteralPath $root).ProviderPath.TrimEnd('\')
    Get-ChildItem -LiteralPath $root -Recurse -Force -File | Sort-Object FullName | ForEach-Object {
        # Get-FileHash cannot read a file that a running application has open for writing.
        $file = [IO.File]::Open($_.FullName, 'Open', 'Read', 'ReadWrite, Delete')
        $sha = [Security.Cryptography.SHA256]::Create()
        try {
            $hash = [BitConverter]::ToString($sha.ComputeHash($file)).Replace('-', '')
            "$hash $($file.Length) $($_.FullName.Substring($root.Length + 1))"
        } finally {
            $file.Dispose()
            $sha.Dispose()
        }
    }
}

function Read-Record([string] $path) {
    $files = @{}
    foreach ($line in [IO.File]::ReadAllLines((Resolve-Path -LiteralPath $path).ProviderPath)) {
        $hash, $size, $name = $line.Split(' ', 3)
        $files[$name] = "$size bytes, SHA-256 $hash"
    }
    $files
}

if ($Folder) {
    foreach ($attempt in 1..20) {
        try {
            $record = [string[]] @(Get-Record $Folder)
            break
        } catch {
            # The application may delete or lock a file between listing it and reading it.
            if ($attempt -eq 20) { throw }
            Start-Sleep -Milliseconds 100
        }
    }
    [IO.File]::WriteAllLines($ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Save), $record)
    return
}

$old = Read-Record $Before
$new = Read-Record $After
foreach ($name in @($old.Keys) + @($new.Keys) | Sort-Object -Unique) {
    if (-not $new.ContainsKey($name)) {
        "removed: $name ($($old[$name]))"
    } elseif (-not $old.ContainsKey($name)) {
        "added: $name ($($new[$name]))"
    } elseif ($old[$name] -ne $new[$name]) {
        "changed: $name ($($old[$name]) -> $($new[$name]))"
    }
}
