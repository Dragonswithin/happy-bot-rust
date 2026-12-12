#!/usr/bin/env bash
# Optional model weights are mounted read-only. The test never downloads anything.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${CARGO_TARGET_DIR:-$root/target}/debug
weights=()
if [[ -n ${1:-} ]]; then
    weights+=(--ro-bind "$(realpath "$1")" /weights)
fi
bwrap --die-with-parent --new-session --unshare-all --uid 1000 --gid 1000 \
    --ro-bind /usr /usr --ro-bind-try /lib /lib --ro-bind-try /lib64 /lib64 \
    --ro-bind /etc /etc --dev /dev --tmpfs /tmp --tmpfs /sys --proc /proc --dir /work --chdir /work \
    --ro-bind "$bin/happy-bot" /bin/happy-bot --ro-bind "$bin/happy-bot-daemon" /bin/happy-bot-daemon \
    --ro-bind "$root/tests/meaning.py" /test.py "${weights[@]}" \
    --clearenv --setenv HOME /work/home --setenv PATH /bin:/usr/bin \
    --setenv XDG_RUNTIME_DIR /work/run --setenv XDG_CONFIG_HOME /work/config --setenv XDG_DATA_HOME /work/data \
    --setenv LANG C.UTF-8 /usr/bin/python3 -IB /test.py
