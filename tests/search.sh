#!/usr/bin/env bash
# Run real CLI, disposable MCP, plocate and optional KDE index processes in a
# private session with no network, home, old index, live socket or system bus.
# Installed applications are hidden, since each can offer tools of its own.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${CARGO_TARGET_DIR:-$root/target}/debug
bwrap --die-with-parent --new-session --unshare-all \
    --ro-bind /usr /usr --tmpfs /usr/share/applications --ro-bind-try /lib /lib --ro-bind-try /lib64 /lib64 \
    --ro-bind /etc /etc --proc /proc --dev /dev --tmpfs /tmp --dir /run --dir /var \
    --dir /guest --dir /guest/home --dir /guest/data --dir /guest/config \
    --dir /guest/cache --dir /guest/state --chdir /guest \
    --ro-bind "$bin/happy-bot" /bin/happy-bot \
    --ro-bind "$bin/happy-bot-daemon" /bin/happy-bot-daemon \
    --ro-bind /usr/bin/bash /bin/bash --ro-bind /usr/bin/sh /bin/sh \
    --ro-bind "$root/tests/search.py" /test.py \
    --ro-bind "$root/tests/bus-session.sh" /session.sh \
    --clearenv --setenv HOME /guest/home --setenv PATH /bin:/usr/bin \
    --setenv XDG_CONFIG_HOME /guest/config --setenv XDG_DATA_HOME /guest/data \
    --setenv XDG_CACHE_HOME /guest/cache --setenv XDG_STATE_HOME /guest/state \
    --setenv LANG C.UTF-8 --setenv QT_QPA_PLATFORM offscreen --setenv QT_QUICK_BACKEND software \
    /session.sh python3 -IB /test.py
