#!/usr/bin/env bash
# Private PID namespace. None of the host's devices, applications or buses is available.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${CARGO_TARGET_DIR:-$root/target}/debug
bwrap --die-with-parent --new-session --unshare-all --uid 1000 --gid 1000 \
    --ro-bind /usr /usr --ro-bind-try /lib /lib --ro-bind-try /lib64 /lib64 \
    --dev /dev --tmpfs /tmp --tmpfs /sys --proc /proc --dir /etc --dir /work --chdir /work \
    --ro-bind "$bin/happy-bot" /bin/happy-bot \
    --ro-bind "$bin/happy-bot-daemon" /bin/happy-bot-daemon \
    --ro-bind "$root/tests/system.py" /test.py \
    --clearenv --setenv HOME /tmp/home --setenv PATH /tmp/bin:/bin:/usr/bin \
    --setenv WAYLAND_DISPLAY wayland-fixture --setenv XDG_RUNTIME_DIR /tmp/runtime \
    --setenv LANG C.UTF-8 /usr/bin/python3 -IB /test.py
