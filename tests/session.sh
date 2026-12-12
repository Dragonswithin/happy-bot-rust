#!/usr/bin/env bash
# Private PID, mount and network namespaces. Neither /proc nor a session manager
# is mounted. Never try the UID-based fallback against the host's /tmp.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${CARGO_TARGET_DIR:-$root/target}/debug
for uid in 1000 60000; do
    bwrap --die-with-parent --new-session --unshare-all --uid "$uid" --gid "$uid" \
        --ro-bind /usr /usr --ro-bind-try /lib /lib --ro-bind-try /lib64 /lib64 \
        --dev /dev --tmpfs /tmp --dir /etc --dir /work --chdir /work \
        --ro-bind "$bin/happy-bot" /bin/happy-bot \
        --ro-bind "$bin/happy-bot-daemon" /bin/happy-bot-daemon \
        --ro-bind "$root/tests/session.py" /test.py \
        --clearenv --setenv HOME /tmp/home --setenv PATH /bin:/usr/bin \
        --setenv LANG C.UTF-8 /usr/bin/python3 -IB /test.py
done
