#!/usr/bin/env bash
# Run a headless desktop test command with its own session bus and runtime
# directory. Usage: tests/bus-session.sh COMMAND [ARG...]. The command runs
# under dbus-run-session with a fresh XDG_RUNTIME_DIR and without the caller's
# display, Wayland or accessibility bus. On exit, services the private bus
# activated are stopped and the runtime directory is removed. Callers set
# HOME and the XDG data folders themselves.
set -eu
test_runtime=$(mktemp -d)
stop_leftovers() {
    # Services the private bus activated (the desktop portal, ksecretd) are
    # reparented when dbus-run-session ends and keep running, holding the
    # caller's output pipe open. They are found by the private runtime
    # directory in their environment, which no other process has.
    local proc pid
    for proc in /proc/[0-9]*; do
        pid=${proc#/proc/}
        [ "$pid" = "$$" ] && continue
        if { tr '\0' '\n' < "$proc/environ"; } 2>/dev/null | grep -qxF "XDG_RUNTIME_DIR=$test_runtime"; then
            kill "$pid" 2>/dev/null || true
        fi
    done
}
cleanup() {
    stop_leftovers
    # Activated services can briefly outlive dbus-run-session while the
    # documents portal releases its FUSE mount.
    for _ in {1..50}; do
        mountpoint -q "$test_runtime/doc" || break
        sleep 0.1
    done
    rm -rf --one-file-system -- "$test_runtime"
}
trap cleanup EXIT
# dbus-daemon and the services it activates must inherit the private runtime
# directory too. Changing it only in the test command is too late.
env -u AT_SPI_BUS_ADDRESS -u DISPLAY -u WAYLAND_DISPLAY \
    XDG_RUNTIME_DIR="$test_runtime" dbus-run-session -- "$@"
