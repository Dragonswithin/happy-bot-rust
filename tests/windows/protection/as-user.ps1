<#
Runs the protection checks as an ordinary user, on a computer that is thrown away.

GitHub's runners work as an administrator, but Happy Bot's commands run as a
standard user, and Windows may answer the two differently. This script creates
such a user with a random password, runs the built test program as that user, one
check after another, and passes its output and exit code on. The user is deleted
at the end. CARGO_TARGET_DIR must be a folder that every user may read.

Only for GitHub's native job. The test machine has a standard user of its own.
#>
$ErrorActionPreference = 'Stop'
$name = 'hbordinary'
$built = cargo test --locked --manifest-path "$PSScriptRoot\Cargo.toml" --no-run --message-format=json |
    ForEach-Object { $_ | ConvertFrom-Json } |
    Where-Object { $_.executable -and $_.target.kind -contains 'test' }
if ($LASTEXITCODE -or -not $built) { throw 'The checks were not built.' }

$password = ConvertTo-SecureString ([guid]::NewGuid().ToString() + 'aA1!') -AsPlainText -Force
New-LocalUser $name -Password $password -AccountNeverExpires | Out-Null
try {
    Add-LocalGroupMember -SID 'S-1-5-32-545' -Member $name
    # PowerShell passes its own environment on, with the administrator's folders in it.
    $folder = "$env:SystemDrive\Users\$name"
    $folders = @{
        USERNAME     = $name
        USERPROFILE  = $folder
        HOMEPATH     = "\Users\$name"
        APPDATA      = "$folder\AppData\Roaming"
        LOCALAPPDATA = "$folder\AppData\Local"
        TEMP         = "$folder\AppData\Local\Temp"
        TMP          = "$folder\AppData\Local\Temp"
        # This user has no login of its own here, so Windows shows it no screen
        # contents and starts no program for it after a download, protected or not.
        PROTECTION_MAY_LACK = 'saw the screen,bits'
    }
    $logs = New-Item -ItemType Directory (Join-Path $env:RUNNER_TEMP 'ordinary') -Force
    $run = @{
        FilePath               = $built.executable
        ArgumentList           = '--test-threads', '1', '--nocapture'
        WorkingDirectory       = $env:CARGO_TARGET_DIR
        Credential             = [pscredential]::new($name, $password)
        LoadUserProfile        = $true
        Environment            = $folders
        RedirectStandardOutput = "$logs\out.txt"
        RedirectStandardError  = "$logs\err.txt"
        PassThru               = $true
    }
    $process = Start-Process @run
    $null = $process.Handle  # Without it PowerShell forgets the exit code.
    if (-not $process.WaitForExit(900000)) {
        $process.Kill($true)
        Write-Host 'The checks took more than 15 minutes.'
    }
    Get-Content "$logs\out.txt", "$logs\err.txt"
    $code = $process.ExitCode
}
finally {
    Remove-LocalUser $name
}
exit $code
