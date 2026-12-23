#!/usr/bin/env bash
# Use a finished Setup in the Windows 11 test machine as a person would.
#
# Usage: tests/windows/package.sh SETUP PICTURES
#   SETUP is a HappyBot-*.exe, such as the one GitHub's job windows-setup keeps.
#   PICTURES is a new folder on this computer for the pictures of the screen.
#
# It returns the machine to its clean copy, so whatever was in it is lost. Setup is
# installed once to get the folder of programs it contains, and removed again. app.py
# then uses the app and setup.py installs, updates, takes back and removes it, both on the
# visible desktop of `tester`. The machine keeps running afterwards, without Happy Bot.
# The clean copy needs the Python of `vm.sh programs`. The exit code is 1 if one failed.
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/../.." && pwd)
(($# == 2)) || { sed -n '/^# Usage/,/^#$/s/^# \{0,1\}//p' "${BASH_SOURCE[0]}" >&2; exit 2; }
setup=$(realpath -e "$1")
mkdir "$2"
vm() { "$here/vm.sh" "$@"; }

vm stop
vm reset
vm start

vm ssh tester 'New-Item -ItemType Directory C:\test\tests, C:\test\desktop, C:\test\cache | Out-Null'
vm copy "$setup" tester:C:/test/
vm copy "$here" tester:C:/test/tests/windows
vm copy "$root/desktop/windows" tester:C:/test/desktop/windows
vm desktop '
    $ErrorActionPreference = "Stop"
    $quiet = "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"
    $programs = "$env:LOCALAPPDATA\Programs\Happy Bot"
    # Not -Wait, which would also wait for the daemon that Setup starts.
    $done = Start-Process (Get-Item C:\test\HappyBot-*.exe) $quiet -PassThru
    $null = $done.Handle  # Without it PowerShell forgets the exit code.
    $done.WaitForExit()
    if ($done.ExitCode) { throw "Setup ended with $($done.ExitCode)" }
    # Without what only an installation has.
    robocopy $programs C:\test\package /E /XD "$programs\setups" /XF unins* /NJH /NJS /NDL /NFL /NP
    if ($LASTEXITCODE -ge 8) { throw "The programs could not be copied" }
    Start-Process "$programs\unins000.exe" ($quiet + "/PURGE") -Wait
    foreach ($try in 1..30) { if (-not (Test-Path $programs)) { break }; Start-Sleep 1 }
    if ((Test-Path $programs) -or (Test-Path "$env:LOCALAPPDATA\Happy Bot")) { throw "Setup left something behind" }
    Get-Content C:\test\package\release.txt
    $global:LASTEXITCODE = 0'

failed=()
echo "== app"
vm desktop 'python -X utf8 -u C:\test\tests\windows\app.py C:\test\package --pictures C:\test\pictures\app' || failed+=(app)
echo "== setup"
vm desktop 'python -X utf8 -u C:\test\tests\windows\setup.py C:\test\package --setup (Get-Item C:\test\HappyBot-*.exe).FullName --cache C:\test\cache --pictures C:\test\pictures\setup' || failed+=(setup)
vm copy tester:C:/test/pictures "$2/"
((${#failed[@]} == 0)) || { echo "Failed: ${failed[*]}"; exit 1; }
echo "All passed"
