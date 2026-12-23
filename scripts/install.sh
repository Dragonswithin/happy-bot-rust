#!/usr/bin/env bash
# Install one immutable user-local build and switch all clients together.
# The build before it stays for `--rollback`; an update removes older ones.
# `--uninstall [--purge] [--dry-run]` runs scripts/uninstall.sh instead.
# Inside an archive from scripts/package.sh (release.txt beside scripts/), the
# default installs its app/ tree instead of building, once this system's Qt and
# libraries are found able to run it.
# `--always-on` is for a computer without a desktop: it installs the two programs
# and scripts/always-on.service, which starts Happy Bot with the user's own service
# manager from the computer's start. Nothing of the window, the panel or Qt is
# built, checked or installed. A computer has one of the two kinds.
set -euo pipefail
umask 077
root=$(cd "$(dirname "$0")/.." && pwd)
id=io.github.dragonswithin.happybot.rust
unit=app-$id.service
prefix=$HOME/.local
store=$prefix/lib/happy-bot-rust
data=${XDG_DATA_HOME:-$prefix/share}
config=${XDG_CONFIG_HOME:-$HOME/.config}
service=$config/systemd/user/$unit
mode=build
start=1
legacy_idle=0
always_on=0

fail() { echo "happy-bot install: $*" >&2; exit 1; }
if [[ " $* " == *" --uninstall "* ]]; then
    rest=()
    for arg in "$@"; do [[ $arg == --uninstall ]] || rest+=("$arg"); done
    exec "$root/scripts/uninstall.sh" "${rest[@]}"
fi
for arg in "$@"; do
    case "$arg" in
        --from-build|--rollback)
            [[ $mode == build ]] || fail 'Choose only one of --from-build and --rollback.'
            mode=${arg#--}
            ;;
        --no-start) start=0 ;;
        --legacy-idle) legacy_idle=1 ;;
        --always-on) always_on=1 ;;
        *) fail 'Usage: scripts/install.sh [--always-on] [--from-build | --rollback] [--no-start] [--legacy-idle] | --uninstall [--purge] [--dry-run]' ;;
    esac
done
if [[ -f "$root/release.txt" && -d "$root/app" ]]; then
    [[ $mode != from-build ]] || fail 'This is a release archive. Run scripts/install.sh without --from-build.'
    [[ $mode == rollback ]] || mode=archive
fi
[[ "$HOME" == /* && "$data" == /* && "$config" == /* ]] || fail 'Use absolute HOME and XDG paths.'
if ((start)); then
    [[ $EUID != 0 ]] || fail 'Run as the user whose Happy Bot this is, not as root.'
    command -v jq >/dev/null || fail 'Install jq to check the running session.'
    if ((always_on)); then
        # Without lingering the user's services end with the last logout.
        systemctl --user is-active --quiet default.target ||
            fail 'Your own service manager does not answer. Log in as this user, for example over SSH, or use --no-start for a staging home.'
        me=$(id -un 2>/dev/null || echo "$EUID")
        [[ $(loginctl show-user "$me" --property=Linger --value 2>/dev/null) == yes ]] ||
            fail "Happy Bot would stop when you log out. An administrator switches lingering on once: sudo loginctl enable-linger $me"
    else
        systemctl --user is-active --quiet graphical-session.target ||
            fail 'A graphical user session is required. Use --always-on on a computer without a desktop, or --no-start for a staging home.'
    fi
fi

# Never take ownership of files from a different installation.
runner=krunner/dbusplugins/happy-bot.desktop
if ((!always_on)) && [[ -e "$data/$runner" || -L "$data/$runner" ]]; then
    [[ -L "$data/$runner" && $(readlink "$data/$runner") == "$store/current/share/$runner" ]] ||
        fail "Another installation owns $data/$runner. Preserve it before switching."
fi
package=share/plasma/plasmoids/$id
if ((always_on)); then
    destinations=("$prefix/bin/happy-bot" "$prefix/bin/happy-bot-daemon")
    sources=(bin/happy-bot bin/happy-bot-daemon)
else
    destinations=("$prefix/bin/happy-bot" "$prefix/bin/happy-bot-daemon" "$prefix/bin/happy-bot-app"
                  "$data/applications/$id.desktop" "$data/plasma/plasmoids/$id"
                  "$data/icons/hicolor/scalable/apps/$id.svg")
    sources=(bin/happy-bot bin/happy-bot-daemon bin/happy-bot-app
             "share/applications/$id.desktop" "$package" "$package/contents/images/happy-bot.svg")
fi
for i in "${!destinations[@]}"; do
    path=${destinations[i]}
    if [[ -e "$path" || -L "$path" ]]; then
        [[ -L "$path" && $(readlink "$path") == "$store/current/${sources[i]}" ]] ||
            fail "Another installation owns $path. Preserve it before switching."
    fi
done
if [[ -e "$service" || -L "$service" ]]; then
    [[ ! -L "$service" && -f "$service" ]] && grep -qx 'X-HappyBotRust=yes' "$service" ||
        fail "Refusing to replace $service."
fi
old_unit=$config/systemd/user/app-io.github.dragonswithin.happybot.service
if [[ -e "$old_unit" || -L "$old_unit" ]]; then
    fail 'The KDE daemon is installed. Migrate its session and scheduled jobs first.'
fi

mkdir -p "$store/releases"
exec 9>>"$store/install.lock"
flock -n 9 || fail 'Another update is in progress.'
for link in current previous; do
    [[ ! -e "$store/$link" || -L "$store/$link" ]] || fail "Unmanaged $store/$link."
done
stage=$(mktemp -d "$store/.stage.XXXXXXXX")
trap 'rm -r -- "$stage"' EXIT
current=
if [[ -L "$store/current" ]]; then current=$(readlink "$store/current"); fi
valid_release() {
    [[ "$1" =~ ^releases/[0-9a-f]{20}$ && -d "$store/$1" && ! -L "$store/$1" ]]
}
release_name() {
    local digest
    digest=$(cd "$1" && find . -type f -print0 | LC_ALL=C sort -z |
        xargs -0 sha256sum | sha256sum) || return 1
    echo "releases/${digest:0:20}"
}
# An archive's UI and widget plugin link the Qt of the distribution it was built
# on. Qt loads a plugin built against the same or an older Qt 6 release only.
# The always-on kind has no UI, so only its two programs have to run here.
archive_runs() {
    local built host missing core
    [[ $(uname -m) == "$(sed -n 's/^arch=//p' "$root/release.txt")" ]] ||
        fail "This archive is for $(sed -n 's/^arch=//p' "$root/release.txt") computers."
    local -a programs=("$1/libexec/happy-bot-ui" "$1/bin/happy-bot-daemon")
    local -a libraries=("${programs[@]}"
        "$1/$package/contents/portable/HappyBot/Bridge/libhappybotbridge.so")
    if ((always_on)); then
        programs=("$1/bin/happy-bot" "$1/bin/happy-bot-daemon")
        libraries=("${programs[@]}")
    elif [[ :${XDG_CURRENT_DESKTOP:-}: == *:KDE:* ]]; then
        libraries+=("$1/$package/contents/ui/HappyBot/Bridge/libhappybotbridge.so")
    fi
    missing=$(ldd "${libraries[@]}" 2>&1 |
        awk '/=> not found/ {print $1}' | sort -u | tr '\n' ' ')
    if ldd "${programs[@]}" 2>&1 | grep -q "version .* not found"; then
        fail 'This archive was built for a newer distribution release. Use the archive for yours.'
    fi
    [[ -z $missing ]] || fail "Install the libraries this build needs: $missing"
    ((!always_on)) || return 0
    core=$(ldd "$1/libexec/happy-bot-ui" | awk '$1 == "libQt6Core.so.6" {print $3}')
    host=$(readlink -f "$core" | sed -n 's/.*libQt6Core\.so\.\([0-9.]*\)$/\1/p')
    built=$(sed -n 's/^qt=//p' "$root/release.txt")
    # Compare major.minor: patch releases of one Qt minor are compatible.
    built=$(cut -d. -f1-2 <<<"$built") host=$(cut -d. -f1-2 <<<"$host")
    [[ -n $host && ${host%%.*} == "${built%%.*}" &&
        $(printf '%s\n' "$built" "$host" | sort -V | head -n 1) == "$built" ]] ||
        fail "This archive needs Qt $built or newer; this system has Qt ${host:-unknown}. Use the archive for your distribution."
}
if [[ -n "$current" ]]; then
    valid_release "$current" || fail 'Invalid current build.'
    # The unit inside a build says which kind it is. The two do not replace each other.
    if grep -qsx 'X-HappyBotAlwaysOn=yes' "$store/$current/share/systemd/user/$unit"; then
        ((always_on)) ||
            fail 'This computer has the always-on Happy Bot. Use scripts/install.sh --always-on, or --uninstall first.'
    elif ((always_on)); then
        fail 'This computer has the desktop Happy Bot. Run --uninstall before installing the always-on one.'
    fi
fi
if [[ "$mode" == rollback ]]; then
    next=$(readlink "$store/previous") || fail 'No previous Rust build.'
    valid_release "$next" || fail 'Previous build missing.'
    [[ "$(release_name "$store/$next")" == "$next" ]] || fail 'Previous build was modified.'
else
    build=${CARGO_TARGET_DIR:-$root/target}/release
    if [[ "$mode" == build ]]; then
        cd "$root"
        if ((always_on)); then
            cargo build --release --locked -p happy-bot -p happy-bot-daemon
        else
            cargo build --release --workspace --locked
            PROFILE=release desktop/build.sh
        fi
    fi
    mkdir "$stage/app"
    if ((always_on)); then
        # Only what a computer without a desktop needs: the two programs and its unit.
        [[ "$mode" != archive ]] || build=$root/app/bin
        [[ -r "$root/scripts/always-on.service" ]] || fail 'Missing scripts/always-on.service.'
        mkdir -p "$stage/app/bin" "$stage/app/share/systemd/user"
        install -m 0755 "$build/happy-bot" "$build/happy-bot-daemon" "$stage/app/bin/"
        install -m 0644 "$root/scripts/always-on.service" "$stage/app/share/systemd/user/$unit"
        [[ "$mode" != archive ]] || archive_runs "$stage/app"
    elif [[ "$mode" == archive ]]; then
        cp -R "$root/app/." "$stage/app/"
        archive_runs "$stage/app"
    else
        cp -R "$build/desktop/." "$stage/app/"
        install -m 0755 "$build/happy-bot" "$build/happy-bot-daemon" "$stage/app/bin/"
    fi
    # A distribution update of a dynamically linked AWS-LC breaks the binaries
    # (no stable ABI). .cargo/config.toml forces the static source build.
    for file in "$stage/app/bin/"{happy-bot,happy-bot-daemon}; do
        if ldd "$file" 2>/dev/null | grep -q 'libcrypto-awslc'; then
            fail "$file links the system AWS-LC. Rebuild from the checkout."
        fi
    done
    if ((!always_on)); then
        for file in App.qml HappyBot/Bridge/{qmldir,libhappybotbridge.so} Native/Theme.qml; do
            [[ -r "$stage/app/$package/contents/portable/$file" ]] || fail "Portable UI missing $file"
        done
    fi
    next=$(release_name "$stage/app")
    if valid_release "$next"; then
        diff -qr "$stage/app" "$store/$next" || fail 'Installed build differs from its digest.'
    else
        mv -T "$stage/app" "$store/$next"
    fi
fi
needed=("${sources[@]}" "share/systemd/user/$unit")
programs=(bin/happy-bot bin/happy-bot-daemon)
if ((always_on)); then
    grep -qx 'X-HappyBotAlwaysOn=yes' "$store/$next/share/systemd/user/$unit" ||
        fail 'That build is not an always-on one.'
else
    needed+=(libexec/happy-bot-ui "$package/metadata.json" "$package/contents/ui/"{App.qml,main.qml}
        "$package/contents/ui/HappyBot/Bridge/"{qmldir,libhappybotbridge.so})
    programs+=(bin/happy-bot-app libexec/happy-bot-ui)
fi
for file in "${needed[@]}"; do
    [[ -r "$store/$next/$file" ]] || fail "Incomplete build, missing $file"
done
for file in "${programs[@]}"; do
    [[ -x "$store/$next/$file" ]] || fail "Build cannot run $file"
done

# Hold this through both the service restart and the panel/app handoff.
# Daemon writes, active turns and UI editors have the shared side. No draft
# text is read by the installer or written to the lock file.
old_ui=
preflight() {
    local runtime=${XDG_RUNTIME_DIR:-} pid health lock
    [[ -n "$current" && "$current" != "$next" ]] || return 0
    if ((!start)); then
        if [[ -n "$runtime" && -f "$runtime/happy-bot/daemon.json" ]]; then
            pid=$(jq -er '.pid | numbers' "$runtime/happy-bot/daemon.json") ||
                fail 'Cannot check this runtime. Use a separate staging home and runtime.'
            if [[ /proc/$pid/exe -ef "$store/$current/bin/happy-bot-daemon" ]]; then
                fail 'Use --no-start only in a staging home. The installed daemon is running.'
            fi
        fi
        return 0
    fi
    [[ "$runtime" == /* && -d "$runtime" && -O "$runtime" ]] || fail 'Cannot check the running session.'
    lock=$runtime/happy-bot-rust-update.lock
    [[ ! -L $lock && ( ! -e $lock || ( -f $lock && -O $lock ) ) ]] || fail 'Unrecognized update lock.'
    exec 8>>"$lock"
    flock -n 8 || fail 'Update deferred. Finish active requests, save drafts and close Happy Bot editors first.'
    if ((!always_on)) && [[ -r "$runtime/happy-bot-rust-ui.lock" ]]; then
        pid=$(head -n 1 -- "$runtime/happy-bot-rust-ui.lock")
        if [[ $pid =~ ^[1-9][0-9]*$ && -e /proc/$pid/exe ]]; then
            [[ /proc/$pid/exe -ef "$store/$current/libexec/happy-bot-ui" ]] ||
                fail 'Another Happy Bot window is running. Close it before switching builds.'
            old_ui=$pid
        fi
    fi
    pid=$(systemctl --user show "$unit" -p MainPID --value) || fail 'Cannot check the running service.'
    if [[ $pid =~ ^[1-9][0-9]*$ ]]; then
        [[ /proc/$pid/exe -ef "$store/$current/bin/happy-bot-daemon" ]] ||
            fail 'The running session belongs to a different build.'
        health=$(env -u HAPPY_BOT_DAEMON_URL "$store/$current/bin/happy-bot" status) ||
            fail 'Cannot check the running session for work in progress.'
        jq -e --argjson pid "$pid" '.pid == $pid and .status == "idle" and
            (.active_turns // 0) == 0 and .pending_work != true' <<<"$health" >/dev/null ||
            fail 'Update deferred. Wait for Happy Bot to finish its current work.'
    elif [[ "$pid" != 0 ]]; then
        fail 'Cannot identify the running session.'
    fi
    # The always-on kind has no window that could hold unsaved work.
    if (( !always_on && !legacy_idle )) && { [[ -n $old_ui ]] || [[ $pid != 0 ]]; } &&
        ! grep -q 'Bridge.UpdateGuard' "$store/$current/$package/contents/ui/AssistantPage.qml"; then
        fail 'This older build cannot report unsaved work. Finish all turns and drafts before retrying with --legacy-idle.'
    fi
    # A changed build in the same login must not replay login routines.
    local marker=$runtime/happy-bot/login-routines-ran
    if [[ $pid != 0 && ! -e $marker ]]; then (set -C; : > "$marker"); fi
}
preflight

switch_release() {
    local release=$1 tmp
    mkdir -p "$(dirname "$service")"
    tmp=$(mktemp "$service.XXXXXXXX")
    install -m 0644 "$store/$release/share/systemd/user/$unit" "$tmp"
    mv -Tf "$tmp" "$service"
    ln -s "$release" "$stage/current"
    mv -Tf "$stage/current" "$store/current"
    # Older releases predate the optional KRunner plugin. Keep them bootable.
    if [[ -f "$store/$release/share/$runner" ]]; then
        mkdir -p "$(dirname "$data/$runner")"
        [[ -L "$data/$runner" ]] || ln -s "$store/current/share/$runner" "$data/$runner"
    elif [[ -L "$data/$runner" && $(readlink "$data/$runner") == "$store/current/share/$runner" ]]; then
        unlink "$data/$runner"
    fi
}
for i in "${!destinations[@]}"; do
    path=${destinations[i]}
    mkdir -p "$(dirname "$path")"
    [[ -L "$path" ]] || ln -s "$store/current/${sources[i]}" "$path"
done
switch_release "$next"

session_ready() {
    local pid
    pid=$(systemctl --user show "$unit" -p MainPID --value) || return 1
    [[ "$pid" =~ ^[1-9][0-9]*$ && /proc/$pid/exe -ef "$store/current/bin/happy-bot-daemon" ]] &&
        env -u HAPPY_BOT_DAEMON_URL "$prefix/bin/happy-bot" status 2>/dev/null |
            jq -e --argjson pid "$pid" '.pid == $pid and (.status == "idle" or .status == "busy")' >/dev/null
}
start_session() {
    local n
    systemctl --user daemon-reload || return 1
    systemctl --user enable "$unit" || return 1
    # Rechecking an unchanged release should preserve the session's recent files.
    if [[ "$current" == "$next" ]]; then
        if session_ready; then return 0; fi
        [[ $(systemctl --user show "$unit" -p MainPID --value) == 0 ]] || return 1
    fi
    systemctl --user restart "$unit" || return 1
    for ((n=0; n<100; ++n)); do
        if session_ready; then return 0; fi
        sleep .1
    done
    return 1
}
if ((start)) && ! start_session; then
    if [[ -n "$current" && "$current" != "$next" ]]; then
        switch_release "$current"
        start_session || fail 'Previous build restored but the daemon failed to start.'
        fail 'Update failed. The previous Rust build is running again.'
    fi
    fail 'Check happy-bot status for recovery information.'
fi
if [[ -n "$current" && "$current" != "$next" ]]; then
    ln -s "$current" "$stage/previous"
    mv -Tf "$stage/previous" "$store/previous"
fi
echo "Installed Happy Bot $next"
if ((always_on)); then
    echo "It runs without a desktop, from this computer's start. Check it with: happy-bot doctor"
fi
if ((start && !always_on)) && [[ ${XDG_CURRENT_DESKTOP:-} == *KDE* && ${XDG_SESSION_TYPE:-} == wayland ]]; then
    "$root/scripts/plasma-panel.sh" "$current" "$next"
fi

# Like the original installer (happy-bot-app --restart), run the app after an
# install so its tray icon and floating Happy Bot are there, on the new release.
# It gets its own transient user unit, so this shell does not own it.
start_app() {
    local n
    if [[ -n "$old_ui" && /proc/$old_ui/exe -ef "$store/$current/libexec/happy-bot-ui" ]]; then
        kill "$old_ui" 2>/dev/null || true
        for ((n=0; n<50; ++n)); do [[ -e /proc/$old_ui/exe ]] || break; sleep .1; done
        [[ ! -e /proc/$old_ui/exe ]] || return 1
    fi
    systemd-run --user --collect --quiet --unit="app-$id-ui-$(date +%s%N)" \
        "$prefix/bin/happy-bot" app start
}
if ((start && !always_on)) && [[ ${XDG_SESSION_TYPE:-} == wayland ]]; then
    start_app || echo 'Could not start the Happy Bot app. Run: happy-bot app start' >&2
fi

# A rollback reaches one build back, so older ones would only pile up. Keep a
# build that a program still has open: the panel reads its widget's files until
# it restarts, which an update without panel changes does not cause. Keep one
# whose files no longer match its name too, because someone changed it.
prune_releases() {
    local path release previous open count=0
    previous=$(readlink "$store/previous") || previous=
    open=$(grep -hosE '/releases/[0-9a-f]{20}/' /proc/[0-9]*/maps | sort -u) || true
    for path in "$store"/releases/*; do
        release=releases/${path##*/}
        if [[ "$release" == "$next" || "$release" == "$previous" ]] ||
            ! valid_release "$release" || [[ "$open" == *"/$release/"* ]] ||
            [[ $(release_name "$path") != "$release" ]]; then
            continue
        fi
        # The exit trap deletes the stage. Unlike deleting in place, a move
        # cannot leave half a build under a valid name.
        mv -T "$path" "$stage/old-${path##*/}" || return 1
        count=$((count + 1))
    done
    ((count == 0)) || echo "Removed older builds: $count"
}
if [[ $mode != rollback ]]; then
    prune_releases || echo 'Could not remove older builds.' >&2
fi
