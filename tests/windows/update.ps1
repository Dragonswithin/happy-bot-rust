<#
Installs the updates that Microsoft offers for the Windows 11 test machine.

`vm.sh update` runs this as the administrator `setup`, and again after every restart
until nothing is left. Windows refuses to install updates for a remote login, so the
script starts itself once more as a task of the system account (-Install) and passes
on what that writes to update.log in C:\ProgramData\HappyBotTest.

It takes what Windows would install by itself. Drivers and optional previews are left
out. The exit code is 0 when there was nothing to install, 3 when something was
installed and Windows has to restart, 4 when something was installed without that, and
1 after a failure.
#>
param([switch]$Install)
$ErrorActionPreference = 'Stop'
$folder = "$env:ProgramData\HappyBotTest"
$log, $result = "$folder\update.log", "$folder\update.code"

function Say([string]$text) {
    # Shared, because the other half reads it at the same time.
    $file = [IO.File]::Open($log, 'Append', 'Write', 'ReadWrite')
    $line = [Text.Encoding]::UTF8.GetBytes("$(Get-Date -Format HH:mm:ss) $text`n")
    $file.Write($line, 0, $line.Length)
    $file.Close()
}

function Install-Offered {
    $session = New-Object -ComObject Microsoft.Update.Session
    $offered = $session.CreateUpdateSearcher().Search("IsInstalled=0 and IsHidden=0 and BrowseOnly=0 and Type='Software'").Updates
    $wanted = New-Object -ComObject Microsoft.Update.UpdateColl
    foreach ($update in $offered) {
        if ($update.InstallationBehavior.CanRequestUserInput) { Say "Left out, it asks questions: $($update.Title)"; continue }
        if (-not $update.EulaAccepted) { $update.AcceptEula() }
        Say $update.Title
        [void]$wanted.Add($update)
    }
    if (-not $wanted.Count) { Say 'Nothing to install.'; return 0 }
    $download = $session.CreateUpdateDownloader()
    $download.Updates = $wanted
    $code = $download.Download().ResultCode
    # 2 is success. 3 is success for some of them, and the next round tells which.
    if ($code -notin 2, 3) { throw "Windows could not download them (result $code)." }
    Say 'Downloaded.'
    $installer = $session.CreateUpdateInstaller()
    $installer.Updates = $wanted
    $done = $installer.Install()
    for ($i = 0; $i -lt $wanted.Count; $i++) {
        $one = $done.GetUpdateResult($i)
        if ($one.ResultCode -ne 2) { Say ('Failed with 0x{0:X8}: {1}' -f $one.HResult, $wanted.Item($i).Title) }
    }
    if ($done.ResultCode -notin 2, 3) { throw "Windows could not install them (result $($done.ResultCode))." }
    Say $(if ($done.RebootRequired) { 'Installed. Windows has to restart.' } else { 'Installed.' })
    if ($done.RebootRequired) { 3 } else { 4 }
}

if ($Install) {
    $code = 1
    try { $code = Install-Offered } catch { Say "$_" }
    Set-Content $result $code
    exit
}

$name = 'HappyBotTest update'
Remove-Item $log, $result -ErrorAction Ignore
$run = @{
    TaskName  = $name
    Action    = New-ScheduledTaskAction -Execute powershell.exe -Argument "-NoProfile -ExecutionPolicy Bypass -File `"$PSCommandPath`" -Install"
    Principal = New-ScheduledTaskPrincipal -UserId 'S-1-5-18' -LogonType ServiceAccount -RunLevel Highest
    Settings  = New-ScheduledTaskSettingsSet -ExecutionTimeLimit (New-TimeSpan -Hours 2)
}
Register-ScheduledTask @run -Force | Out-Null
try {
    Start-ScheduledTask $name
    $shown = 0
    do {
        Start-Sleep 2
        # Asked first, so that nothing written before the end is missed.
        $ended = (Test-Path $result) -or (Get-ScheduledTask $name).State -eq 'Ready'
        $lines = @(if (Test-Path $log) { Get-Content $log -Encoding UTF8 })
        $lines | Select-Object -Skip $shown
        $shown = $lines.Count
    } until ($ended)
}
finally { Unregister-ScheduledTask $name -Confirm:$false }
if (-not (Test-Path $result)) { 'The task ended without a result.'; exit 1 }
exit [int](Get-Content $result)
