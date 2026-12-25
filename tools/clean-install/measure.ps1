# Measures how long Kryv takes to open and its memory, and checks that a visible secret hides the window from
# screenshots. For the machine of vm-create.ps1:
#   vm-run.ps1 -Setup FILE -Script measure.ps1
param(
    [Parameter(Mandatory)] [string] $Setup,
    [string] $Old,
    [Parameter(Mandatory)] [string] $Output
)
$Rehearsal = $false
. "$PSScriptRoot\steps.ps1"

# The application and the processes of its page, in MB. The private part is what nobody else shares.
function Get-Memory([Diagnostics.Process] $app) {
    $all = Get-CimInstance Win32_Process
    $ids = @($app.Id)
    for ($added = $ids; $added; ) { $ids += $added = @($all | Where-Object { $_.ParentProcessId -in $added -and $_.ProcessId -notin $ids } | ForEach-Object ProcessId) }
    $page = Get-Process -Id $ids -ErrorAction SilentlyContinue | Where-Object Id -ne $app.Id
    $app.Refresh()
    '{0:0} MB of its own and {1:0} MB in {2} processes of WebView2' -f ($app.PrivateMemorySize64 / 1MB), (($page | Measure-Object PrivateMemorySize64 -Sum).Sum / 1MB), @($page).Count
}

# Saves a picture of the screen, and tells one from another.
function Get-Picture([Diagnostics.Process] $app, [string] $name) {
    Start-Sleep -Milliseconds 700
    Save-Screen $name
    (Get-FileHash -LiteralPath (Get-ChildItem $Output -Filter "*-$name.png").FullName).Hash
}

function Press([Diagnostics.Process] $app, [string] $button) {
    $window = [Windows.Automation.AutomationElement]::FromHandle([Windows]::AppWindow($app.Id))
    $named = New-Object Windows.Automation.PropertyCondition ([Windows.Automation.AutomationElement]::NameProperty), $button
    $found = $window.FindFirst('Descendants', $named)
    Assert ($null -ne $found) "there is no '$button'"
    $toggle = $null
    if ($found.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern, [ref] $toggle)) { $toggle.Toggle() }
    else { $found.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke() }
}

New-Item -ItemType Directory $work | Out-Null
$env:KRYV_HOME = "$work\home"
try {
    Test-Step 'silent install' { Invoke-Program $Setup '/S' }
    Test-Step 'time to open' {
        $times = foreach ($turn in 1..6) {
            $clock = [Diagnostics.Stopwatch]::StartNew()
            Start-Process "$program\kryv-app.exe"
            while (-not ($app = Get-App | Where-Object { [Windows]::AppWindow($_.Id) -ne 0 })) { Start-Sleep -Milliseconds 5 }
            $window = $clock.ElapsedMilliseconds
            while (-not (@(Get-PageText $app) -match 'Create your vault')) { Start-Sleep -Milliseconds 5 }
            "$window/$($clock.ElapsedMilliseconds)"
            if ($turn -lt 6) { Close-App }
        }
        "ms until the window/until the page can be read, the first one just after installing: $($times -join ', ')"
    }
    $app = Get-App
    Start-Sleep -Seconds 5
    Test-Step 'memory with the window open' { Get-Memory $app }
    Test-Step 'the window is in a screenshot only without secrets' {
        $with = Get-Picture $app 'nothing-secret'
        Press $app 'Show'
        $without = Get-Picture $app 'secret-shown'
        Assert ($with -ne $without) 'the window is still in the screenshot'
        Press $app 'Hide'
        $null = Get-Picture $app 'secret-hidden-again'
    }
    Close-App
} catch {
    $script:failed++
    Write-Result "FAIL  the test itself: $_"
} finally {
    Write-Result "$(if ($script:failed) { "$($script:failed) steps FAILED" } else { 'No step failed' })"
    Set-Content -LiteralPath "$Output\done.txt" $script:failed
}
