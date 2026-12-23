<#
Runs a PowerShell command on the visible desktop of the Windows 11 test machine.

    desktop.ps1 COMMAND      the command as Base64 of its UTF-16 text

A login over SSH has no screen, no sound and no keyboard. `vm.sh desktop` therefore runs
this as the administrator `setup`, and it starts the command as a task in the desktop
session of `tester`, who is a standard user and always logged in. The command's own
console stays hidden, so it is no window that a check could find. Everything it prints is
passed on while it runs, and so is its exit code.

Each run has a folder of its own in C:\ProgramData\HappyBotTest\runs, which is deleted
at the end.
#>
param([Parameter(Mandatory)][string]$Command)
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$id = [guid]::NewGuid().ToString('N')
$name = "HappyBotTest $id"
$folder = "$env:ProgramData\HappyBotTest\runs\$id"
New-Item -ItemType Directory -Force $folder | Out-Null
icacls $folder /grant 'tester:(OI)(CI)M' | Out-Null

$text = [Text.Encoding]::Unicode.GetString([Convert]::FromBase64String($Command))
# Windows PowerShell reads a script as UTF-8 only if it starts with this mark.
[IO.File]::WriteAllText("$folder\command.ps1", @"
[Console]::OutputEncoding = [Text.UTF8Encoding]::new(`$false)
Set-Location `$env:USERPROFILE
# The global one, which programs set. An own one would hide it.
`$global:LASTEXITCODE = 0
try {
    & {
$text
    }
}
catch { [Console]::Error.WriteLine("`$_"); exit 1 }
exit `$global:LASTEXITCODE
"@, [Text.UTF8Encoding]::new($true))
# cmd passes the output of every program on as it is. PowerShell would rewrite it.
Set-Content "$folder\run.cmd" -Encoding ascii @"
@echo off
powershell -NoProfile -ExecutionPolicy Bypass -File "$folder\command.ps1" >"$folder\out.txt" 2>&1 <nul
rem The target comes first, because "0>" would mean channel 0.
>"$folder\code.part" echo %errorlevel%
move /y "$folder\code.part" "$folder\code.txt" >nul
"@

# After a start it takes a moment until the desktop is there.
$until = (Get-Date).AddMinutes(3)
while (-not (Get-Process explorer -IncludeUserName -ErrorAction Ignore | Where-Object UserName -like '*\tester')) {
    if ((Get-Date) -gt $until) { throw 'tester has no desktop.' }
    Start-Sleep 2
}

$run = @{
    TaskName  = $name
    Action    = New-ScheduledTaskAction -Execute conhost.exe -Argument "--headless cmd /d /c `"$folder\run.cmd`""
    Principal = New-ScheduledTaskPrincipal -UserId tester -LogonType Interactive -RunLevel Limited
    Settings  = New-ScheduledTaskSettingsSet -ExecutionTimeLimit (New-TimeSpan -Hours 3) -Priority 5
}
Register-ScheduledTask @run | Out-Null
try {
    Start-ScheduledTask $name
    $from = 0
    $until = (Get-Date).AddSeconds(30)
    $screen = [Console]::OpenStandardOutput()
    do {
        Start-Sleep -Milliseconds 300
        # Asked first, so that nothing written before the end is missed.
        $ended = Test-Path "$folder\code.txt"
        if (Test-Path "$folder\out.txt") {
            $out = [IO.File]::Open("$folder\out.txt", 'Open', 'Read', 'ReadWrite')
            [void]$out.Seek($from, 'Begin')
            $out.CopyTo($screen)
            $from = $out.Position
            $out.Close()
            $screen.Flush()
        }
        elseif ((Get-Date) -gt $until) { throw 'Windows did not start the task.' }
        elseif ($ended) { break }
        if (-not $ended -and (Get-ScheduledTask $name).State -eq 'Ready' -and $from) {
            Start-Sleep 1
            if (-not (Test-Path "$folder\code.txt")) { throw 'The command was ended from outside.' }
        }
    } until ($ended)
    $code = [int](Get-Content "$folder\code.txt")
}
finally {
    Stop-ScheduledTask $name -ErrorAction Ignore
    Unregister-ScheduledTask $name -Confirm:$false
    Remove-Item -Recurse -Force $folder -ErrorAction Ignore
}
exit $code
