#!/usr/bin/env bash
# Check that the floating Happy Bot returns above windows after its Settings window closes.
#
# Usage: tests/desktop/floating-layer.sh [BUILD_DIR]   (default: target/debug, after desktop/build.sh)
#
# Starts a throwaway session: a private D-Bus, a virtual nested KWin (kwin_wayland
# --virtual), a session service from BUILD_DIR and the floating app (happy-bot-ui
# start with XDG_CURRENT_DESKTOP=KDE) in a temporary HOME and XDG tree. A KWin
# script reports the button's stacking layer (KWin's Layer enum: 1 below, 2 normal,
# 3 above) at start, while Settings is open and after KWin closes Settings. The
# button must be above windows at start and after closing, and below Settings while
# it is open (PositionedWindow.qml `behind`). This guards the double-buffered
# layer-shell layer change, which applied only on a commit the resting button never
# made (19 December 2026). Needs kwin_wayland, qdbus6, dbus-run-session and the
# user journal, where KWin writes script output (journalctl --user); prints
# PASS, or the layer seen and exits 1. Everything it starts, including services
# activated on its private bus, is stopped on exit.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
build=$(cd "${1:-${CARGO_TARGET_DIR:-$root/target}/debug}" && pwd)
for tool in kwin_wayland qdbus6 dbus-run-session; do
    command -v "$tool" >/dev/null || { echo "SKIP: $tool is not installed"; exit 0; }
done
tmp=$(mktemp -d /var/tmp/happy-bot-layer.XXXXXXXX)
trap 'rm -rf -- "$tmp"' EXIT
export HB_BUILD=$build HB_TMP=$tmp
mkdir -p "$tmp"/{home,config/happy-bot,data,run,cache}
chmod 700 "$tmp/run"
# Set before the bus starts: services it activates (the portals, ksecretd) inherit
# this throwaway home, never the user's own.
export HOME=$tmp/home XDG_CONFIG_HOME=$tmp/config XDG_DATA_HOME=$tmp/data
export XDG_RUNTIME_DIR=$tmp/run XDG_CACHE_HOME=$tmp/cache XDG_CURRENT_DESKTOP=KDE
export XDG_SESSION_TYPE=wayland QT_QPA_PLATFORM=wayland WAYLAND_DISPLAY=hb-layer
unset DISPLAY
# The private bus and the portals it starts log to $tmp/session.log.
dbus-run-session -- bash -euo pipefail 2>"$tmp/session.log" <<'SESSION'
T=$HB_TMP
printf '%s\n' '{"ui":{"robot_style":"pip","first_run_skipped":true,"floating_docked":true}}' \
    > "$XDG_CONFIG_HOME/happy-bot/config.json"
pids=()
# Activated services outlive dbus-run-session; stop everything on this private bus.
stop() {
    kill "${pids[@]}" 2>/dev/null || true
    local env p
    for env in /proc/[0-9]*/environ; do
        p=${env#/proc/}
        p=${p%/environ}
        [[ $p != "$$" ]] && tr '\0' '\n' <"$env" 2>/dev/null |
            grep -qxF "DBUS_SESSION_BUS_ADDRESS=$DBUS_SESSION_BUS_ADDRESS" &&
            kill "$p" 2>/dev/null || true
    done
    wait 2>/dev/null || true
}
trap stop EXIT
kwin_wayland --virtual --width 1280 --height 720 --socket hb-layer --no-lockscreen \
    >"$T/kwin.log" 2>&1 &
pids+=($!)
for ((i=0; i<150; ++i)); do
    qdbus6 org.kde.KWin /Scripting >/dev/null 2>&1 && break
    sleep .1
done
"$HB_BUILD/happy-bot-daemon" --foreground --port 0 >"$T/daemon.log" 2>&1 &
pids+=($!)
for ((i=0; i<100; ++i)); do [[ -s $XDG_RUNTIME_DIR/happy-bot/daemon.json ]] && break; sleep .1; done
"$HB_BUILD/desktop/libexec/happy-bot-ui" start >"$T/ui.log" 2>&1 &
pids+=($!)
n=0
kwin() {
    n=$((n + 1))
    printf '%s\n' "$1" > "$T/s$n.js"
    local id
    id=$(qdbus6 org.kde.KWin /Scripting org.kde.kwin.Scripting.loadScript "$T/s$n.js" "s$n")
    qdbus6 org.kde.KWin "/Scripting/Script$id" org.kde.kwin.Script.run >/dev/null
    sleep .5
    qdbus6 org.kde.KWin /Scripting org.kde.kwin.Scripting.unloadScript "s$n" >/dev/null
}
# KWin writes script output to the user journal; a token per run tells it apart.
token=hb-layer-$(basename "$T")-$$
layer() {
    kwin "for (const w of workspace.windowList()) if (w.resourceClass == 'happy-bot-ui') print('$token $1 ' + w.layer);"
    journalctl --user --since "-2min" -o cat 2>/dev/null | grep -o "$token $1 [0-9]*" | tail -n 1 | awk '{print $3}' || true
}
wait_layer() {
    local want=$2 got=
    for ((i=0; i<20; ++i)); do
        got=$(layer "$1")
        [[ $got == "$want" ]] && return 0
        sleep .5
    done
    echo "FAIL: $1 layer ${got:-none}, expected $want"
    return 1
}
wait_layer start 3
"$HB_BUILD/happy-bot" app settings >/dev/null
wait_layer settings-open 1
kwin "for (const w of workspace.windowList()) if (w.caption.indexOf('Settings') >= 0) w.closeWindow();"
wait_layer settings-closed 3
echo 'PASS floating Happy Bot above windows at start and after Settings closes'
SESSION
