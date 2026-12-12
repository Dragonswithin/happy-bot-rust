#!/usr/bin/env bash
# KRunner API rehearsal with a private bus, index, notifier and clipboard.
set -euo pipefail
umask 077
root=$(cd "$(dirname "$0")/../.." && pwd)
kde=$(cd "${1:-$root/../happy-bot-kde}" && pwd)
build=$(cd "${CARGO_TARGET_DIR:-$root/target}/debug" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
export HOME=$tmp/home XDG_CONFIG_HOME=$tmp/config XDG_CACHE_HOME=$tmp/cache
export XDG_DATA_HOME=$tmp/data XDG_STATE_HOME=$tmp/state XDG_DATA_DIRS=/usr/share
export PATH=$tmp/bin:$build:$PATH QT_QPA_PLATFORM=offscreen
unset HAPPY_BOT_DAEMON_URL DBUS_SESSION_BUS_ADDRESS WAYLAND_SOCKET SWAYSOCK
mkdir -p "$HOME/Documents" "$tmp"/{bin,config,cache,data,state}
cp -R "$build/desktop/share/krunner" "$XDG_DATA_HOME/"
echo 'synthetic' > "$HOME/Documents/Runner document.txt"
cat >"$tmp/bin/wl-copy" <<'END'
#!/bin/sh
cat >> "$HOME/copied"
END
cat >"$tmp/bin/notify-send" <<'END'
#!/bin/sh
printf '%s\n' "$@" >> "$HOME/notifications"
END
cat >"$tmp/bin/xdg-open" <<'END'
#!/bin/sh
printf '%s\n' "$@" "$XDG_ACTIVATION_TOKEN" >> "$HOME/opened"
END
chmod +x "$tmp"/bin/*
cd "$tmp"
"$kde/scripts/test_session.sh" bash -eu -c '
    export XDG_SESSION_TYPE=wayland XDG_CURRENT_DESKTOP=KDE WAYLAND_DISPLAY=synthetic
    if command -v krunner >/dev/null; then krunner --list | grep -i happy-bot; fi
    python3 -IB "$1/tests/assistant/model.py" & model=$!
    daemon=""
    trap "kill $model; if [[ -n \$daemon ]];then kill \$daemon;fi;wait" EXIT
    for ((i=0;i<150;i++));do [[ -s config/happy-bot/config.json ]] && break;sleep 0.03;done
    happy-bot-daemon --foreground --port 0 & daemon=$!
    python3 -IB "$1/tests/plasma/runner.py"
' bash "$root"
