#!/usr/bin/env bash
# Evidence for the always-on mode: Happy Bot without a desktop, in a throwaway container.
#
# Builds the workspace, then runs the contract tests of the mode
# (crates/daemon/tests/contract/phone_always_on.rs) inside `docker run --rm`. The
# container has no display, no session bus, no desktop program and no network. The build
# is mounted read-only at its own path, and each test makes its isolated home in the
# container's own /tmp. `the_evidence` is the run to look at: the built daemon starts with
# --always-on, Phone access is switched on and a scripted phone is paired with
# "happy-bot phone pair" in a terminal of its own, asks one question that a scripted
# model answers and finds one file. Then the daemon is stopped and started again, and
# the same phone is let in and answered without pairing again. The other tests show that
# what needs a desktop says so, and that the rest works.
#
# Usage: tests/always-on.sh
#   HAPPY_BOT_ALWAYS_ON_IMAGE  the image, by default archlinux:latest. Its C library has
#                              to be at least as new as the one the build links, and it
#                              needs /bin/sh and util-linux's `script`.
#   CARGO_TARGET_DIR           as for cargo.
#
# The container is removed when it ends, also after a failure or Ctrl+C. An image that
# this script had to pull is removed again. It builds no image, leaves nothing running
# and touches no installed Happy Bot.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
target=${CARGO_TARGET_DIR:-$root/target}
image=${HAPPY_BOT_ALWAYS_ON_IMAGE:-archlinux:latest}
fail() { echo "always-on: $*" >&2; exit 1; }
command -v docker >/dev/null || fail 'Docker is needed for the container.'
command -v jq >/dev/null || fail 'jq is needed to find the test program.'
docker info >/dev/null 2>&1 || fail 'Docker does not answer for this user.'
[[ $target == /* ]] || fail 'Use an absolute CARGO_TARGET_DIR.'

cd "$root"
cargo build --workspace --locked
tests=$(cargo test -p happy-bot-daemon --locked --test contract --no-run --message-format=json |
    jq -r 'select(.reason == "compiler-artifact" and .target.name == "contract") | .executable // empty' |
    tail -n 1)
[[ -x $tests && $tests == "$target"/debug/* ]] || fail 'The contract tests were not built.'
for program in happy-bot happy-bot-daemon; do
    [[ -x "$target/debug/$program" ]] || fail "Missing $target/debug/$program."
done

name=happy-bot-always-on-$$
pulled=0
cleanup() {
    docker rm -f "$name" >/dev/null 2>&1 || true
    if ((pulled)); then docker rmi "$image" >/dev/null 2>&1 || true; fi
}
trap cleanup EXIT
if ! docker image inspect "$image" >/dev/null 2>&1; then
    docker pull -q "$image" >/dev/null
    pulled=1
fi

echo "always-on: a container from $image without network; the build is mounted read-only"
# shellcheck disable=SC2016
docker run --rm --name "$name" --network none --user "$(id -u):$(id -g)" \
    --read-only --tmpfs /tmp:exec,mode=1777 \
    --mount "type=bind,src=$target/debug,dst=$target/debug,readonly" \
    --env "HAPPY_BOT_CLI=$target/debug/happy-bot" --env TMPDIR=/tmp --workdir /tmp \
    "$image" /bin/sh -c '
        for name in WAYLAND_DISPLAY DISPLAY DBUS_SESSION_BUS_ADDRESS XDG_CURRENT_DESKTOP XDG_RUNTIME_DIR; do
            eval "value=\${$name:-}"
            [ -z "$value" ] || { echo "always-on: $name is set in the container" >&2; exit 1; }
        done
        for program in Xorg Xwayland kwin_wayland plasmashell gnome-shell sway notify-send; do
            if command -v "$program" >/dev/null 2>&1; then
                echo "always-on: the image has $program, so it is no computer without a desktop" >&2
                exit 1
            fi
        done
        "$0" --list >/dev/null 2>&1 || {
            echo "always-on: this image cannot run the build. Its C library may be older than the build needs." >&2
            exit 1
        }
        echo "always-on: inside $(. /etc/os-release && echo "$PRETTY_NAME"), $(ldd --version | head -n 1), as user $(id -u), no display, no session bus"
        exec "$0" phone_always_on:: --nocapture --test-threads=1
    ' "$tests"
[[ -z $(docker ps -aq --filter "name=^$name\$") ]] || fail 'The container is still there.'
echo "always-on: the container is gone, and nothing is left running"
