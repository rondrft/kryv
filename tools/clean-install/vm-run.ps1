# Tests an installer on a clean Windows, in the machine of vm-create.ps1:
#   vm-run.ps1 -Setup FILE [-Old FILE] [-Output FOLDER]
# It always starts from the checkpoint, so nothing is left from the last test. Run it as administrator.
param(
    [Parameter(Mandatory)] [string] $Setup,
    [string] $Old,
    [string] $Output = (Join-Path $env:TEMP "kryv-clean-install-$(Get-Date -Format yyyyMMdd-HHmmss)"),
    [string] $Folder = 'C:\kryv-vm',
    [string] $Name = 'kryv-clean',
    [int] $Minutes = 20
)
$ErrorActionPreference = 'Stop'

$Output = (New-Item -ItemType Directory -Force $Output).FullName
if (Get-ChildItem -LiteralPath $Output) { throw "$Output is not empty" }
$credential = Import-Clixml "$Folder\$Name.credential.xml"
Restore-VMSnapshot -VMName $Name -Name clean -Confirm:$false
if ((Get-VM $Name).State -ne 'Running') { Start-VM $Name }
try {
    $limit = (Get-Date).AddMinutes(5)
    while (-not $session) {
        try { $session = New-PSSession -VMName $Name -Credential $credential } catch {
            if ((Get-Date) -gt $limit) { throw }
            Start-Sleep -Seconds 2
        }
    }
    Invoke-Command $session { $null = New-Item -ItemType Directory C:\kryv-setup, C:\kryv-results; icacls C:\kryv-results /grant 'tester:(OI)(CI)M' | Out-Null }
    Copy-Item -LiteralPath "$PSScriptRoot\guest.ps1" -Destination C:\kryv-setup -ToSession $session
    Copy-Item -LiteralPath $Setup -Destination C:\kryv-setup\new.exe -ToSession $session
    if ($Old) { Copy-Item -LiteralPath $Old -Destination C:\kryv-setup\old.exe -ToSession $session }
    Invoke-Command $session {
        # On the desktop of the user, with the rights of the user. This session has neither.
        $action = New-ScheduledTaskAction powershell.exe '-NoProfile -WindowStyle Minimized -ExecutionPolicy Bypass -File C:\kryv-setup\guest.ps1 -Setup C:\kryv-setup\new.exe -Old C:\kryv-setup\old.exe -Output C:\kryv-results'
        $user = New-ScheduledTaskPrincipal -UserId tester -LogonType Interactive -RunLevel Limited
        $null = Register-ScheduledTask kryv-test -Action $action -Principal $user
        Start-ScheduledTask kryv-test
    }
    $limit = (Get-Date).AddMinutes($Minutes)
    while (-not (Invoke-Command $session { Test-Path C:\kryv-results\done.txt })) {
        if ((Get-Date) -gt $limit) { Write-Warning "no end after $Minutes minutes"; break }
        Start-Sleep -Seconds 2
    }
    Copy-Item C:\kryv-results\* -Destination $Output -FromSession $session
} finally {
    if ($session) { Remove-PSSession $session }
    Stop-VM $Name -TurnOff -Force
}
Get-Content "$Output\results.txt"
"Results and screenshots: $Output"
if (-not (Test-Path "$Output\done.txt")) { exit 1 }
exit [int] (Get-Content "$Output\done.txt")
