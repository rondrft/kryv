# Tests an installer on a clean Windows, in the machine of vm-create.ps1:
#   vm-run.ps1 -Setup FILE [-Old FILE] [-Output FOLDER]
# vm-screens.ps1 uses it to run screens.ps1, with another screen.
# It always starts from the checkpoint, so nothing is left from the last test. Run it as administrator.
param(
    [Parameter(Mandatory)] [string] $Setup,
    [string] $Old,
    [string] $Output = (Join-Path $env:TEMP "kryv-clean-install-$(Get-Date -Format yyyyMMdd-HHmmss)"),
    [string] $Folder = 'C:\kryv-vm',
    [string] $Name = 'kryv-clean',
    [int] $Minutes = 20,
    [string] $Script = 'guest.ps1',
    [string] $Arguments,
    # The largest screen, or the only one with -Only. Without them, the machine goes on from the checkpoint.
    [int] $Width,
    [int] $Height,
    [switch] $Only,
    [switch] $WithoutWebView,
    [switch] $Network
)
$ErrorActionPreference = 'Stop'

$Output = (New-Item -ItemType Directory -Force $Output).FullName
if (Get-ChildItem -LiteralPath $Output) { throw "$Output is not empty" }
$credential = Import-Clixml "$Folder\$Name.credential.xml"
Restore-VMSnapshot -VMName $Name -Name clean -Confirm:$false
$adapter = 'kryv-test'
if ($Width -or $Network) {
    # A machine that is only paused keeps its devices.
    Remove-VMSavedState -VMName $Name
    if ($Width) { Set-VMVideo $Name -HorizontalResolution $Width -VerticalResolution $Height -ResolutionType $(if ($Only) { 'Single' } else { 'Maximum' }) }
    # The next test restores the checkpoint, which has no network.
    if ($Network) { Add-VMNetworkAdapter $Name -Name $adapter -SwitchName 'Default Switch' }
}
if ((Get-VM $Name).State -ne 'Running') { Start-VM $Name }
try {
    $limit = (Get-Date).AddMinutes(5)
    while (-not $session) {
        try { $session = New-PSSession -VMName $Name -Credential $credential } catch {
            if ((Get-Date) -gt $limit) { throw }
            Start-Sleep -Seconds 2
        }
    }
    Invoke-Command $session {
        $limit = (Get-Date).AddMinutes(3)
        while (-not (Get-Process explorer -IncludeUserName -ErrorAction SilentlyContinue | Where-Object UserName -like '*\tester')) {
            if ((Get-Date) -gt $limit) { throw 'the user does not sign in' }
            Start-Sleep -Seconds 1
        }
    }
    if ($WithoutWebView) { Invoke-Command $session -FilePath "$PSScriptRoot\remove-webview.ps1" }
    Invoke-Command $session { $null = New-Item -ItemType Directory C:\kryv-setup, C:\kryv-results; icacls C:\kryv-results /grant 'tester:(OI)(CI)M' | Out-Null }
    foreach ($file in 'steps.ps1', $Script) { Copy-Item -LiteralPath "$PSScriptRoot\$file" -Destination C:\kryv-setup -ToSession $session }
    Copy-Item -LiteralPath $Setup -Destination C:\kryv-setup\new.exe -ToSession $session
    if ($Old) { Copy-Item -LiteralPath $Old -Destination C:\kryv-setup\old.exe -ToSession $session }
    Invoke-Command $session -ArgumentList $Script, $Arguments {
        param($script, $arguments)
        # On the desktop of the user, with the rights of the user. This session has neither.
        $action = New-ScheduledTaskAction powershell.exe "-NoProfile -WindowStyle Minimized -ExecutionPolicy Bypass -File C:\kryv-setup\$script -Setup C:\kryv-setup\new.exe -Old C:\kryv-setup\old.exe -Output C:\kryv-results $arguments"
        $user = New-ScheduledTaskPrincipal -UserId tester -LogonType Interactive -RunLevel Limited
        $null = Register-ScheduledTask kryv-test -Action $action -Principal $user
        Start-ScheduledTask kryv-test
    }
    $limit = (Get-Date).AddMinutes($Minutes)
    while (-not (Invoke-Command $session { Test-Path C:\kryv-results\done.txt })) {
        if ((Get-Date) -gt $limit) { Write-Warning "no end after $Minutes minutes"; break }
        $isRunning = Invoke-Command $session { (Get-ScheduledTask kryv-test).State -eq 'Running' -or (Test-Path C:\kryv-results\done.txt) }
        if (-not $isRunning) { Write-Warning 'the script stopped before its end'; break }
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
