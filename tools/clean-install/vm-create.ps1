# Creates a Hyper-V machine with a clean Windows for vm-run.ps1, where Windows Sandbox does not work:
#   vm-create.ps1 -Iso FILE [-Folder FOLDER]
# FILE is the ISO of the Windows 11 Enterprise evaluation, from the Evaluation Center of Microsoft. Run it
# as administrator. The machine has no network. It ends with the checkpoint `clean`, taken after the first
# sign-in of an ordinary user; besides the accounts, only the screen timeout was changed in that Windows. If it
# stops half way, run it again: it goes on with the machine that is there.
param(
    [Parameter(Mandatory)] [string] $Iso,
    [string] $Folder = 'C:\kryv-vm',
    [string] $Name = 'kryv-clean'
)
$ErrorActionPreference = 'Stop'

if (Get-VMSnapshot -VMName $Name -Name clean -ErrorAction SilentlyContinue) { throw "the machine $Name already exists" }
$Iso = (Resolve-Path -LiteralPath $Iso).ProviderPath
$Folder = (New-Item -ItemType Directory -Force $Folder).FullName

function New-Password {
    $bytes = New-Object byte[] 18
    [Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
    "Aa1$([Convert]::ToBase64String($bytes) -replace '[+/=]')"
}
if (-not (Get-VM $Name -ErrorAction SilentlyContinue)) {
    $disk = "$Folder\$Name.vhdx"
    if (Test-Path -LiteralPath $disk) { throw "$disk already exists" }

    # For this machine only. The file can only be read by the user who creates it.
    $owner, $tester = (New-Password), (New-Password)
    $credential = New-Object pscredential 'owner', (ConvertTo-SecureString $owner -AsPlainText -Force)
    $credential | Export-Clixml "$Folder\$Name.credential.xml"

    # The accounts, and no questions. `tester` is not an administrator, because Kryv must not need one.
    $answers = @"
<?xml version="1.0" encoding="utf-8"?>
<unattend xmlns="urn:schemas-microsoft-com:unattend" xmlns:wcm="http://schemas.microsoft.com/WMIConfig/2002/State">
  <settings pass="specialize">
    <component name="Microsoft-Windows-Shell-Setup" processorArchitecture="amd64" publicKeyToken="31bf3856ad364e35" language="neutral" versionScope="nonSxS">
      <ComputerName>KRYV-CLEAN</ComputerName>
    </component>
  </settings>
  <settings pass="oobeSystem">
    <component name="Microsoft-Windows-International-Core" processorArchitecture="amd64" publicKeyToken="31bf3856ad364e35" language="neutral" versionScope="nonSxS">
      <InputLocale>en-US</InputLocale><SystemLocale>en-US</SystemLocale><UILanguage>en-US</UILanguage><UserLocale>en-US</UserLocale>
    </component>
    <component name="Microsoft-Windows-Shell-Setup" processorArchitecture="amd64" publicKeyToken="31bf3856ad364e35" language="neutral" versionScope="nonSxS">
      <OOBE>
        <HideEULAPage>true</HideEULAPage>
        <HideOnlineAccountScreens>true</HideOnlineAccountScreens>
        <HideWirelessSetupInOOBE>true</HideWirelessSetupInOOBE>
        <ProtectYourPC>3</ProtectYourPC>
      </OOBE>
      <UserAccounts><LocalAccounts>
        <LocalAccount wcm:action="add"><Name>owner</Name><Group>Administrators</Group><Password><Value>$owner</Value><PlainText>true</PlainText></Password></LocalAccount>
        <LocalAccount wcm:action="add"><Name>tester</Name><Group>Users</Group><Password><Value>$tester</Value><PlainText>true</PlainText></Password></LocalAccount>
      </LocalAccounts></UserAccounts>
      <AutoLogon><Enabled>true</Enabled><Username>tester</Username><LogonCount>9999</LogonCount><Password><Value>$tester</Value><PlainText>true</PlainText></Password></AutoLogon>
    </component>
  </settings>
</unattend>
"@

    'Copying Windows to the disk of the machine...'
    $source = Mount-DiskImage $Iso -PassThru
    try {
        $image = "$(($source | Get-Volume).DriveLetter):\sources\install.wim"
        $null = New-VHD $disk -SizeBytes 64GB -Dynamic
        try {
            $number = (Mount-VHD $disk -NoDriveLetter -PassThru | Get-Disk).Number
            Initialize-Disk $number -PartitionStyle GPT
            Get-Partition -DiskNumber $number -ErrorAction SilentlyContinue | Remove-Partition -Confirm:$false
            $boot = New-Partition $number -Size 260MB -GptType '{c12a7328-f81f-11d2-ba4b-00a0c93ec93b}' -AssignDriveLetter
            $null = $boot | Format-Volume -FileSystem FAT32 -Confirm:$false
            $null = New-Partition $number -Size 16MB -GptType '{e3c9e316-0b5c-4db8-817d-f92df00215ae}'
            $main = New-Partition $number -UseMaximumSize -AssignDriveLetter
            $null = $main | Format-Volume -FileSystem NTFS -Confirm:$false
            $windows = "$($main.DriveLetter):"
            $null = Expand-WindowsImage -ImagePath $image -Index 1 -ApplyPath "$windows\"
            bcdboot "$windows\Windows" /s "$($boot.DriveLetter):" /f UEFI | Out-Null
            if ($LASTEXITCODE -ne 0) { throw 'bcdboot failed' }
            $null = New-Item -ItemType Directory -Force "$windows\Windows\Panther"
            [IO.File]::WriteAllText("$windows\Windows\Panther\unattend.xml", $answers)
        } finally { Dismount-VHD $disk }
    } finally { $null = Dismount-DiskImage $Iso }

    $machine = New-VM $Name -Generation 2 -MemoryStartupBytes 4GB -VHDPath $disk -Path $Folder
    Get-VMNetworkAdapter $machine | Remove-VMNetworkAdapter
    Set-VM $machine -ProcessorCount 4 -StaticMemory -CheckpointType Standard -AutomaticCheckpointsEnabled $false -AutomaticStopAction TurnOff
    Start-VM $machine
}
$machine = Get-VM $Name
$credential = Import-Clixml "$Folder\$Name.credential.xml"
if ($machine.State -ne 'Running') { Start-VM $machine }

'Waiting for the first sign-in...'
$limit = (Get-Date).AddMinutes(30)
while ($true) {
    try {
        $ready = Invoke-Command -VMName $Name -Credential $credential -ErrorAction Stop {
            # The desktop of the user, once Windows has finished preparing it.
            $shell = Get-Process explorer -IncludeUserName -ErrorAction SilentlyContinue | Where-Object UserName -like '*\tester'
            [bool] $shell -and -not (Get-Process FirstLogonAnim, msoobe -ErrorAction SilentlyContinue)
        }
        $last = 'it still prepares the desktop'
        if ($ready) { break }
    } catch { $last = $_.Exception.Message }
    if ((Get-Date) -gt $limit) { throw "the machine does not reach the desktop ($last); look at it with vmconnect" }
    Start-Sleep -Seconds 5
}
# Without this the screen turns off, and the pages cannot be photographed.
Invoke-Command -VMName $Name -Credential $credential { powercfg /change monitor-timeout-ac 0; powercfg /change standby-timeout-ac 0; Remove-Item C:\Windows\Panther\unattend.xml -ErrorAction SilentlyContinue }
Start-Sleep -Seconds 60
Checkpoint-VM $machine -SnapshotName clean
"The machine $Name is ready, with the checkpoint 'clean'."
