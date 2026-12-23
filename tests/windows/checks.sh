#!/usr/bin/env bash
# Run the Rust checks for Windows in the Windows 11 test machine.
#
# Usage: tests/windows/checks.sh [PART...] [-- TEST-ARGUMENTS...]
#   PART is protection, platform, adapters, daemon, session or cli; all of them
#   without one. TEST-ARGUMENTS go to every test program, such as a name to filter by.
#
# cross.sh builds the test programs, and vm.sh runs them on the visible desktop of
# `tester`, one check at a time, because they share the screen, the keyboard and the sound.
# The machine must be running and have the programs of `vm.sh programs`. Nobody else may use it meanwhile.
#
# The paths of this checkout inside the container (/src) are compiled into the programs.
# Windows reads them as C:\src, so everything goes there, without debug information.
# Nothing may be missing in this machine: the attacks need every control to work, and
# commands, media and sound are required. The exit code is 1 if a part failed.
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/../.." && pwd)
debug=target/windows/x86_64-pc-windows-gnu/debug

parts=()
while (($#)) && [[ $1 != -- ]]; do parts+=("$1"); shift; done
(($# == 0)) || shift
((${#parts[@]})) || parts=(protection platform adapters daemon session cli)

stage=$(mktemp -d "${TMPDIR:-/var/tmp}/happy-bot-checks.XXXXXX")
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/src/$debug/deps" "$stage/src/desktop/plasmoid/contents" "$stage/src/crates/daemon"

echo "Building..."
{
    "$here/cross.sh" test --no-run --locked --workspace
    "$here/cross.sh" test --no-run --locked --manifest-path tests/windows/protection/Cargo.toml
} >"$stage/build.txt" 2>&1 || { cat "$stage/build.txt" >&2; exit 1; }

program() { # what cargo calls it in "Executable ... (path)"
    local found
    found=$(sed -n "s|^ *Executable .*(\($debug/deps/$1-[0-9a-f]*\.exe\))\$|\1|p" "$stage/build.txt")
    [[ -n $found && $found != *$'\n'* ]] || { echo "checks.sh: no single test program $1" >&2; exit 1; }
    echo "$found"
}

declare -A programs
for part in "${parts[@]}"; do
    case $part in
    protection) name=protection ;;
    platform) name=happy_bot_platform ;;
    adapters) name=adapters ;;
    daemon) name=happy_bot_daemon ;;
    session) name=session ;;
    cli) name=happy_bot ;;
    *) echo "checks.sh: unknown part $part" >&2; exit 2 ;;
    esac
    programs[$part]=$(program "$name")
done
for file in "${programs[@]}" "$debug"/happy-bot{,-daemon,-protection-trial}.exe; do
    strip --strip-debug -o "$stage/src/$file" "$root/$file"
done
cp -r "$root/desktop/plasmoid/contents/sounds" "$stage/src/desktop/plasmoid/contents/"

"$here/vm.sh" desktop 'Remove-Item -Recurse -Force C:\src -ErrorAction Ignore; exit [int](Test-Path C:\src)' ||
    { echo "checks.sh: C:\\src is still in use" >&2; exit 1; }
"$here/vm.sh" copy "$stage/src" tester:C:/src

failed=()
for part in "${parts[@]}"; do
    echo "== $part"
    arguments="--test-threads 1 --nocapture"
    for argument in "$@"; do arguments+=" '${argument//\'/\'\'}'"; done
    "$here/vm.sh" desktop "
        \$env:HAPPY_BOT_COMMANDS_REQUIRED = \$env:HAPPY_BOT_MEDIA_REQUIRED = \$env:HAPPY_BOT_SOUND_REQUIRED = '1'
        Set-Location C:\\src\\crates\\daemon
        & 'C:\\src\\${programs[$part]//\//\\}' $arguments" || failed+=("$part")
done
((${#failed[@]} == 0)) || { echo "Failed: ${failed[*]}"; exit 1; }
echo "All passed: ${parts[*]}"
