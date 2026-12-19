#!/usr/bin/env bash
# Install one immutable user-local build and switch all clients together.
# `--uninstall [--purge] [--dry-run]` runs scripts/uninstall.sh instead.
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
        *) fail 'Usage: scripts/install.sh [--from-build | --rollback] [--no-start] | --uninstall [--purge] [--dry-run]' ;;
    esac
done
[[ "$HOME" == /* && "$data" == /* && "$config" == /* ]] || fail 'Use absolute HOME and XDG paths.'
if ((start)); then
    [[ $EUID != 0 ]] || fail 'Run as your desktop user.'
    command -v jq >/dev/null || fail 'Install jq to check the running session.'
    systemctl --user is-active --quiet graphical-session.target ||
        fail 'A graphical user session is required. Use --no-start for a staging home.'
fi

# Never take ownership of files from a different installation.
runner=krunner/dbusplugins/happy-bot.desktop
if [[ -e "$data/$runner" || -L "$data/$runner" ]]; then
    [[ -L "$data/$runner" && $(readlink "$data/$runner") == "$store/current/share/$runner" ]] ||
        fail "Another installation owns $data/$runner. Preserve it before switching."
fi
package=share/plasma/plasmoids/$id
destinations=("$prefix/bin/happy-bot" "$prefix/bin/happy-bot-daemon" "$prefix/bin/happy-bot-app"
              "$data/applications/$id.desktop" "$data/plasma/plasmoids/$id"
              "$data/icons/hicolor/scalable/apps/$id.svg")
sources=(bin/happy-bot bin/happy-bot-daemon bin/happy-bot-app
         "share/applications/$id.desktop" "$package" "$package/contents/images/happy-bot.svg")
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
if [[ -n "$current" ]]; then valid_release "$current" || fail 'Invalid current build.'; fi
if [[ "$mode" == rollback ]]; then
    next=$(readlink "$store/previous") || fail 'No previous Rust build.'
    valid_release "$next" || fail 'Previous build missing.'
    [[ "$(release_name "$store/$next")" == "$next" ]] || fail 'Previous build was modified.'
else
    if [[ "$mode" == build ]]; then
        cd "$root"
        cargo build --release --workspace --locked
        PROFILE=release desktop/build.sh
    fi
    build=${CARGO_TARGET_DIR:-$root/target}/release
    mkdir "$stage/app"
    cp -R "$build/desktop/." "$stage/app/"
    install -m 0755 "$build/happy-bot" "$build/happy-bot-daemon" "$stage/app/bin/"
    # A distribution update of a dynamically linked AWS-LC breaks the binaries
    # (no stable ABI). .cargo/config.toml forces the static source build.
    for file in "$stage/app/bin/"{happy-bot,happy-bot-daemon}; do
        if ldd "$file" 2>/dev/null | grep -q 'libcrypto-awslc'; then
            fail "$file links the system AWS-LC. Rebuild from the checkout."
        fi
    done
    for file in App.qml HappyBot/Bridge/{qmldir,libhappybotbridge.so} Native/Theme.qml; do
        [[ -r "$stage/app/$package/contents/portable/$file" ]] || fail "Portable UI missing $file"
    done
    next=$(release_name "$stage/app")
    if valid_release "$next"; then
        diff -qr "$stage/app" "$store/$next" || fail 'Installed build differs from its digest.'
    else
        mv -T "$stage/app" "$store/$next"
    fi
fi
for file in "${sources[@]}" "share/systemd/user/$unit" libexec/happy-bot-ui \
    "$package/metadata.json" "$package/contents/ui/"{App.qml,main.qml} \
    "$package/contents/ui/HappyBot/Bridge/"{qmldir,libhappybotbridge.so}; do
    [[ -r "$store/$next/$file" ]] || fail "Incomplete build, missing $file"
done
for file in bin/happy-bot bin/happy-bot-daemon bin/happy-bot-app libexec/happy-bot-ui; do
    [[ -x "$store/$next/$file" ]] || fail "Build cannot run $file"
done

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
        "$prefix/bin/happy-bot" status 2>/dev/null |
            jq -e --argjson pid "$pid" '.pid == $pid and .status == "idle"' >/dev/null
}
start_session() {
    local n
    systemctl --user daemon-reload || return 1
    systemctl --user enable "$unit" || return 1
    # Rechecking an unchanged release should preserve the session's recent files.
    if [[ "$current" == "$next" ]] && session_ready; then return 0; fi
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
if ((start)) && [[ ${XDG_CURRENT_DESKTOP:-} == *KDE* && ${XDG_SESSION_TYPE:-} == wayland ]]; then
    "$root/scripts/plasma-panel.sh" "$current" "$next"
fi

# Like the original installer (happy-bot-app --restart), run the app after an
# install so its tray icon and floating Happy Bot are there, on the new release.
# It gets its own transient user unit, so this shell does not own it.
start_app() {
    local lock=${XDG_RUNTIME_DIR:-}/happy-bot-rust-ui.lock pid n
    if [[ -n ${XDG_RUNTIME_DIR:-} && -r $lock ]]; then
        pid=$(head -n 1 -- "$lock")
        if [[ "$pid" =~ ^[1-9][0-9]*$ && $(readlink "/proc/$pid/exe" 2>/dev/null) == */libexec/happy-bot-ui ]]; then
            [[ "$current" == "$next" ]] && return 0
            kill "$pid" 2>/dev/null || true
            for ((n=0; n<50; ++n)); do [[ -e /proc/$pid ]] || break; sleep .1; done
        fi
    fi
    systemd-run --user --collect --quiet --unit="app-$id-ui-$(date +%s%N)" \
        "$prefix/bin/happy-bot" app start
}
if ((start)) && [[ ${XDG_SESSION_TYPE:-} == wayland ]]; then
    start_app || echo 'Could not start the Happy Bot app. Run: happy-bot app start' >&2
fi
