<#
Installs Git, Python and Node for all users of the Windows 11 test machine.

The attack checks run them inside the isolation, app.py and setup.py need Python, and
the tools for repositories need Git. `vm.sh programs` runs this as the administrator
`setup` and restarts the machine, because a login keeps the PATH it started with.

Each installer comes from its project's own server and must have the SHA-256 that the
project publishes. To change a version, change its address and checksum together. What
is installed already stays as it is.
#>
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'  # The progress bar makes downloads slow.
$programs = @(
    @{
        Test   = "$env:ProgramFiles\Git\cmd\git.exe"
        Url    = 'https://github.com/git-for-windows/git/releases/download/v2.56.1.windows.2/Git-2.56.1.2-64-bit.exe'
        Sha256 = '4666c08263a3d9e2b2631cc27a4b4b4fac67ce9815470b8fe10219dc09bd8b1f'
        Quiet  = '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP-'
    }
    @{
        Test   = "$env:ProgramFiles\Python315\python.exe"
        Url    = 'https://www.python.org/ftp/python/3.15.3/python-3.15.3-amd64.exe'
        Sha256 = 'fe13ff24929b14629d05df373260205465162c847e940ecd00afe7a30b182403'
        Quiet  = '/quiet InstallAllUsers=1 PrependPath=1 Include_test=0'
    }
    @{
        Test   = "$env:ProgramFiles\nodejs\node.exe"
        Url    = 'https://nodejs.org/dist/v26.15.1/node-v26.15.1-x64.msi'
        Sha256 = '23756b66f3818ec4a8eeb205eb7088c9559b126444cb1f63351bbe9dce78ff82'
        Quiet  = '/qn /norestart'
    }
)
$folder = "$env:TEMP\happybottest-programs"
New-Item -ItemType Directory -Force $folder | Out-Null
try {
    foreach ($program in $programs) {
        if (-not (Test-Path $program.Test)) {
            $file = Join-Path $folder ([uri]$program.Url).Segments[-1]
            Invoke-WebRequest $program.Url -OutFile $file -UseBasicParsing
            $found = (Get-FileHash $file -Algorithm SHA256).Hash
            if ($found -ne $program.Sha256) { throw "$($program.Url) has SHA-256 $found, not $($program.Sha256)" }
            $run = if ($file -like '*.msi') { 'msiexec.exe', "/i `"$file`" $($program.Quiet)" } else { $file, $program.Quiet }
            $done = Start-Process $run[0] $run[1] -Wait -PassThru
            # 3010 is success that wants a restart, which follows anyway.
            if ($done.ExitCode -notin 0, 3010) { throw "$file ended with $($done.ExitCode)" }
        }
        "$($program.Test) $((Get-Item $program.Test).VersionInfo.ProductVersion)"
    }
}
finally { Remove-Item -Recurse -Force $folder }
