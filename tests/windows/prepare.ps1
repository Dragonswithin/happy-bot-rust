# Finish the freshly installed Windows 11 test machine, then switch it off.
#
# autounattend.xml runs this once as the administrator `setup`, from the answers
# ISO that vm.sh builds. It expects key.pub and password.txt beside it. It
# enables OpenSSH with that one key and no passwords, makes the standard user
# `tester` log in at every start (GUI tests need a desktop session), keeps the
# machine away from Docker containers of the tester's computer, and stops sleep and
# unplanned update restarts from interrupting a test run.
#
# It writes C:\ProgramData\HappyBotTest\prepare.log. On an error it leaves the
# machine running with the message on screen, so vm.sh's wait ends in a timeout
# that points there instead of keeping a half-finished clean copy.
$ErrorActionPreference = 'Stop'
$log = New-Item -ItemType Directory -Force "$env:ProgramData\HappyBotTest"
Start-Transcript "$log\prepare.log" | Out-Null
try {
    powercfg /change standby-timeout-ac 0
    powercfg /change monitor-timeout-ac 0
    powercfg /hibernate off
    # No sign-in after sleep: keys sent by a test do not reach the lock screen.
    powercfg /setacvalueindex SCHEME_CURRENT SUB_NONE CONSOLELOCK 0
    powercfg /setactive SCHEME_CURRENT

    # The server is a Windows feature that Setup leaves out; it is downloaded.
    # The network can take a moment after the first login.
    $feature = 'OpenSSH.Server~~~~0.0.1.0'
    for ($try = 1; (Get-WindowsCapability -Online -Name $feature).State -ne 'Installed'; $try++) {
        try { Add-WindowsCapability -Online -Name $feature | Out-Null }
        catch { if ($try -ge 10) { throw }; Start-Sleep 15 }
    }
    $ssh = "$env:ProgramData\ssh"
    New-Item -ItemType Directory -Force "$ssh\keys" | Out-Null
    # sshd refuses key files that ordinary users could change. The folder gets its access
    # list first and the files inherit it. With /T on existing files icacls would leave them
    # without any entry, because (OI)(CI) counts for folders only, and sshd could not read them.
    icacls "$ssh\keys" /inheritance:r /grant '*S-1-5-18:(OI)(CI)F' '*S-1-5-32-544:(OI)(CI)F' | Out-Null
    foreach ($user in 'setup', 'tester') { Copy-Item "$PSScriptRoot\key.pub" "$ssh\keys\$user" }
    @'
AuthorizedKeysFile __PROGRAMDATA__/ssh/keys/%u
PasswordAuthentication no
Subsystem sftp sftp-server.exe
'@ | Set-Content -Encoding ascii "$ssh\sshd_config"
    New-Item -Force 'HKLM:\SOFTWARE\OpenSSH' | Out-Null
    Set-ItemProperty 'HKLM:\SOFTWARE\OpenSSH' DefaultShell "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe"
    Set-Service sshd -StartupType Automatic
    Start-Service sshd
    Remove-NetFirewallRule -Name 'OpenSSH-Server-In-TCP' -ErrorAction SilentlyContinue
    New-NetFirewallRule -Name 'HappyBotTest-SSH' -DisplayName 'Happy Bot test SSH' -Direction Inbound -Protocol TCP -LocalPort 22 -Action Allow | Out-Null
    # Docker containers on the tester's computer answer at their own addresses, also those
    # published only on its loopback address. Nothing in this machine needs them.
    New-NetFirewallRule -Name 'HappyBotTest-Containers' -DisplayName 'Happy Bot test: no containers of the host' -Direction Outbound -RemoteAddress 172.16.0.0/12 -Action Block | Out-Null
    # Some checks listen on every address. The question whether they may would cover the desktop.
    Set-NetFirewallProfile -All -NotifyOnListen False
    # Defender would ask the same way whether it may send unknown programs to Microsoft.
    Set-MpPreference -SubmitSamplesConsent NeverSend

    # Updates are installed on purpose by update.ps1, never in the middle of a run.
    $policy = 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate\AU'
    New-Item -Force $policy | Out-Null
    Set-ItemProperty $policy NoAutoUpdate 1 -Type DWord

    $login = 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon'
    Set-ItemProperty $login AutoAdminLogon '1'
    Set-ItemProperty $login DefaultUserName 'tester'
    Set-ItemProperty $login DefaultDomainName $env:COMPUTERNAME
    Set-ItemProperty $login DefaultPassword (Get-Content -Raw "$PSScriptRoot\password.txt")
    Remove-ItemProperty $login AutoLogonCount -ErrorAction SilentlyContinue
    # Skip the welcome animation and privacy questions of a first login.
    New-Item -Force 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\OOBE' | Out-Null
    Set-ItemProperty 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\OOBE' DisablePrivacyExperience 1 -Type DWord
    Set-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System' EnableFirstLogonAnimation 0 -Type DWord

    Stop-Transcript | Out-Null
    Stop-Computer -Force
}
catch {
    Write-Host "The test machine could not be finished: $_" -ForegroundColor Red
    Stop-Transcript | Out-Null
    Read-Host 'Press Enter to close'
    exit 1
}
