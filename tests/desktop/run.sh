#!/usr/bin/env bash
# Only called by smoke.sh after creating the throwaway home and session.
set -euo pipefail
[[ "$HOME" = "$PWD/home" && "$XDG_CONFIG_HOME" = "$PWD/config" && -d "$PWD/qml" ]]
dir="$HOME/Documents/Finance"
printf '%s\n' "$dir/2024 Tax Return.pdf" "$dir/2025 Tax Return – Café.pdf" \
    "$dir/Tax return instructions.txt" >paths
while IFS= read -r file; do touch "$file"; done <paths
touch "$dir/Tax estimates.rtf"
cat >bin/xdg-open <<'OPEN'
#!/bin/sh
printf '%s\n' "$@" >>"$HOME/opened"
OPEN
chmod +x bin/xdg-open

index=folders
if command -v plocate >/dev/null && command -v plocate-build >/dev/null; then
    index=locate
    export HAPPY_BOT_PLOCATE_DB="$PWD/index.db"
    plocate-build -p -l 0 paths "$HAPPY_BOT_PLOCATE_DB"
    cp index.db original.db
fi
echo "Testing the $index backend"
cat >config/happy-bot/config.json <<JSON
{"agent":{"local_only":true},"ui":{"robot_style":"rivet","first_run_skipped":true},
 "tool_servers":{"s":{"command":"happy-bot","args":["file-index-serve","--index","$index"],"read_only":true}},
 "roles":{"file_search":{"server":"s","tool":"find_files"}}}
JSON
cp config/happy-bot/config.json original.json
if happy-bot app 2>message || ! grep -q "requires a Wayland session" message; then
    echo 'Expected an explanation when no compositor is present.' >&2
    exit 1
fi
happy-bot-daemon --foreground --port 0 &
daemon=$!
trap 'kill -TERM "$daemon" || true; wait "$daemon" || true' EXIT
for ((i=0; i<150; ++i)); do
    [[ -s "$XDG_RUNTIME_DIR/happy-bot/daemon.json" ]] && break
    sleep 0.03
done
happy-bot status >/dev/null
"$1" -import "$PWD/ui" -input "$PWD/qml"
cmp paths "$HOME/opened"
cmp original.json config/happy-bot/config.json
if [[ "$2" == --wayland || "$2" == --compositor=* ]]; then
    kill -TERM "$daemon"
    wait "$daemon"
    trap - EXIT
    if [[ "$2" == --wayland ]]; then python3 -IB wayland.py
    else python3 -B compositor.py "${2#--compositor=}"; fi
fi
if [[ "$index" == locate ]]; then cmp index.db original.db; fi
