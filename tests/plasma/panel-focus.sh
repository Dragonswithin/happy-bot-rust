#!/usr/bin/env bash
# Run the actual applet on a still panel. A QML test window by itself
# already has keyboard focus and cannot reproduce the first-click failure.
set -euo pipefail
umask 077
root=$(cd "$(dirname "$0")/../.." && pwd)
build=$(cd "${1:-${CARGO_TARGET_DIR:-$root/target}/debug}" && pwd)
kde=$(cd "${2:-$root/../happy-bot-kde}" && pwd)
activity=$(command -v kactivitymanagerd || true)
for candidate in /usr/{lib,libexec}/kactivitymanagerd; do
    if [[ -x $candidate ]]; then activity=$candidate; break; fi
done
[[ -x $activity ]] || { echo 'Missing kactivitymanagerd' >&2; exit 1; }
tmp=$(mktemp -d)
trap 'rm -rf --one-file-system -- "$tmp"' EXIT
export PATH="$build:$PATH" HAPPY_BOT_CLIENT="$build/happy-bot" XDG_DATA_DIRS=/usr/share
export QT_QPA_PLATFORM=wayland QT_QUICK_BACKEND=software QT_FORCE_STDERR_LOGGING=1
export XDG_CURRENT_DESKTOP=KDE XDG_SESSION_TYPE=wayland KDE_FULL_SESSION=true KDE_SESSION_VERSION=6
export DBUS_SYSTEM_BUS_ADDRESS="unix:path=$tmp/no-system-bus"
unset HAPPY_BOT_DAEMON_URL DBUS_SESSION_BUS_ADDRESS WAYLAND_SOCKET SWAYSOCK
for mascot in true false; do
    dir=$tmp/$mascot
    mkdir -p "$dir"/{home,config/happy-bot,data/plasma/plasmoids,cache,state}
    cd "$dir"
    export HOME=$dir/home XDG_CONFIG_HOME=$dir/config XDG_CACHE_HOME=$dir/cache
    export XDG_DATA_HOME=$dir/data XDG_STATE_HOME=$dir/state
    printf '{"agent":{"local_only":true},"ui":{"robot_mascot":%s,"robot_style":"rivet","mascot_animations":false,"first_run_skipped":true}}\n' \
        "$mascot" > config/happy-bot/config.json
    cat > config/plasma-org.kde.plasma.desktop-appletsrc <<'PANEL'
[Containments][2]
formfactor=2
lastScreen=0
location=4
plugin=org.kde.panel

[Containments][2][Applets][3]
plugin=org.kde.plasma.kickoff

[Containments][2][Applets][4]
plugin=io.github.dragonswithin.happybot.rust

[Containments][2][General]
AppletOrder=3;4
PANEL

    # In the private copy, emit the same signal as a press, after layout
    # and any animation settle. Observe the field and the panel separately.
    package=plasma/plasmoids/io.github.dragonswithin.happybot.rust
    cp -R "$build/desktop/share/$package" "data/$package"
    ui=data/$package/contents/ui/main.qml
    grep -qx '}' <(tail -1 "$ui")
    sed -i '$d' "$ui"
    cat >> "$ui" <<'TEST'
    Timer {
        running: root.barMode && !!root.fullRepresentationItem
        interval: 3000
        onTriggered: {
            console.warn("PANEL-FOCUS start", root.barFocused, root.Window.active)
            root.fullRepresentationItem.focusRequested()
            checkFocus.start()
        }
    }
    Timer {
        id: checkFocus
        interval: 500
        onTriggered: {
            console.warn("PANEL-FOCUS result", root.barFocused, root.fullRepresentationItem.inputFocused,
                         root.Window.active, root.barGuard.needed)
            root.dismissBar()
        }
    }
}
TEST

    if ! "$kde/scripts/test_session.sh" bash -euc '
        children=()
        cleanup() { for pid in "${children[@]}"; do kill "$pid" 2>/dev/null || true; done; }
        trap cleanup EXIT
        export WAYLAND_DISPLAY=hb-panel
        dbus-update-activation-environment WAYLAND_DISPLAY
        kwin_wayland --virtual --width 1280 --height 800 --socket hb-panel --no-lockscreen >kwin.log 2>&1 &
        children+=($!)
        happy-bot-daemon --foreground --port 0 >daemon.log 2>&1 &
        children+=($!)
        for ((i=0; i<150; ++i)); do
            [[ -S $XDG_RUNTIME_DIR/hb-panel && -s $XDG_RUNTIME_DIR/happy-bot/daemon.json ]] && break
            sleep .05
        done
        "$1" >activity.log 2>&1 &
        children+=($!)
        # Let the initial activity finish starting before Plasma loads the panel.
        for ((i=0; i<100; ++i)); do
            if qdbus6 org.kde.ActivityManager /ActivityManager/Activities \
                    org.kde.ActivityManager.Activities.CurrentActivity 2>/dev/null | grep -q .; then
                break
            fi
            sleep .05
        done
        ((i < 100)) || { echo "Timed out waiting for the private activity"; exit 1; }
        sleep .7
        # KWin can register the bus name and accept requests even after its
        # rendering backend fails to start. Such a run cannot verify focus.
        check_compositor() {
            [[ $(qdbus6 org.kde.KWin /Compositor org.kde.kwin.Compositing.active) == true ]] ||
                { echo "Virtual KWin needs an active compositor. Check render device access."; exit 1; }
        }
        check_compositor
        QT_LOGGING_RULES="qml.warning=true" plasmashell --no-respawn >plasma.log 2>&1 &
        children+=($!)
        for ((i=0; i<200; ++i)); do
            grep -q "PANEL-FOCUS result" plasma.log && break
            sleep .1
        done
        grep -q "PANEL-FOCUS start false false" plasma.log
        grep -q "PANEL-FOCUS result true true true true" plasma.log
        flock -w 2 "$XDG_RUNTIME_DIR/happy-bot-rust-update.lock" true
        check_compositor
    ' _ "$activity" >session.log 2>&1; then
        if [[ -f plasma.log ]]; then grep -F PANEL-FOCUS plasma.log >&2 || true; fi
        tail -n 12 ./*.log >&2
        exit 1
    fi
    echo "PASS first focus and update guard on an idle panel (robot_mascot=$mascot)"
done
