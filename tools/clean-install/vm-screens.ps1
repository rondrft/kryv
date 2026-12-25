# Opens Kryv with several screens and scales, in the machine of vm-create.ps1, and saves the pictures:
#   vm-screens.ps1 -Setup FILE -Output FOLDER [-Only 1,2,3]
# Each group starts the machine from its checkpoint with a screen that can show all of its sizes.
param(
    [Parameter(Mandatory)] [string] $Setup,
    [Parameter(Mandatory)] [string] $Output,
    [int[]] $Only = (1, 2, 3, 4)
)
$ErrorActionPreference = 'Stop'

$groups = @(
    @{ Width = 3840; Height = 2160; Arguments = '-Screens 1024x768@100,1366x768@125,1920x1080@100,1920x1080@150' }
    @{ Width = 3840; Height = 2160; Arguments = '-Screens 3840x2160@200 -Window' }
    @{ Width = 2560; Height = 1440; Only = $true; Arguments = '-Screens 2560x1440@150 -Text' }
    @{ Width = 3440; Height = 1440; Only = $true; Arguments = '-Screens 3440x1440@100' }
)
$failed = 0
foreach ($number in $Only) {
    $group = $groups[$number - 1]
    & "$PSScriptRoot\vm-run.ps1" -Setup $Setup -Script screens.ps1 -Output "$Output\$number" @group
    if ($LASTEXITCODE -ne 0) { $failed++ }
}
exit $failed
