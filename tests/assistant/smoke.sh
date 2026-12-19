#!/usr/bin/env bash
set -euo pipefail
umask 077
root=$(cd "$(dirname "$0")/../.." && pwd)
kde=$(cd "${1:-$root/../happy-bot-kde}" && pwd)
bin=$(cd "${CARGO_TARGET_DIR:-$root/target}/debug" && pwd)
source "$root/tests/qt-runner.sh"
runner=$(find_qt_runner)
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
mkdir -p "$tmp"/{home/Documents,config/happy-bot,cache,data,state,qml,bin}
# A picture model that tst_Storage.qml moves to another folder.
mkdir -p "$tmp/data/happy-bot/features/pictures/models"
printf weights > "$tmp/data/happy-bot/features/pictures/models/model.gguf"
cat > "$tmp/bin/wpctl" <<'FIXTURE'
#!/bin/sh
case "$1" in
    get-volume)
        level=0.42
        if test -e "$HOME/level"; then read -r level < "$HOME/level"; fi
        echo "Volume: $level"
        if test -e "$HOME/muted"; then echo "[MUTED]"; fi ;;
    set-mute)
        if test "$3" = 1; then touch "$HOME/muted"; else rm -f "$HOME/muted"; fi ;;
    set-volume) echo "$3" > "$HOME/level" ;;
    *) exit 1 ;;
esac
FIXTURE
chmod +x "$tmp/bin/wpctl"
# Selection, clipboard and screenshot fixtures for tst_HelpAndFix.qml. They
# shadow the real tools, so the test never reads the session's selection or
# clipboard and never captures the screen.
cat > "$tmp/bin/wl-paste" <<'FIXTURE'
#!/bin/sh
case "$*" in
    *--primary*) printf 'teh selected text.' ;;
    *) cat "$HOME/clipboard" 2>/dev/null || printf 'clipboard text' ;;
esac
FIXTURE
cat > "$tmp/bin/wl-copy" <<'FIXTURE'
#!/bin/sh
cat > "$HOME/clipboard"
FIXTURE
cat > "$tmp/bin/spectacle" <<'FIXTURE'
#!/bin/sh
for last; do :; done
cp "$HOME/screen.png" "$last"
FIXTURE
chmod +x "$tmp/bin/wl-paste" "$tmp/bin/wl-copy" "$tmp/bin/spectacle"
python3 -IB -c '
import struct, sys, zlib
def chunk(kind, body):
    return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))
rows = b"".join(b"\0" + b"".join(bytes([x * 30, y * 60, 200, 255]) for x in range(8)) for y in range(4))
sys.stdout.buffer.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 8, 4, 8, 6, 0, 0, 0))
                        + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))' > "$tmp/home/screen.png"
export HOME="$tmp/home" XDG_CONFIG_HOME="$tmp/config" XDG_DATA_HOME="$tmp/data"
export XDG_CACHE_HOME="$tmp/cache" XDG_STATE_HOME="$tmp/state" XDG_DATA_DIRS=/usr/share
export QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software
export HAPPY_BOT_CLIENT="$bin/happy-bot" PATH="$tmp/bin:$bin:$PATH"
unset HAPPY_BOT_DAEMON_URL DBUS_SESSION_BUS_ADDRESS WAYLAND_SOCKET SWAYSOCK
cp "$root/tests/assistant"/tst_*.qml "$tmp/qml/"
package="$bin/desktop/share/plasma/plasmoids/io.github.dragonswithin.happybot.rust/contents"
cp -R "$package/${2:-ui}" "$tmp/ui"
cp -R "$package/images" "$tmp/"
cd "$tmp"
"$kde/scripts/test_session.sh" bash -eu -c '
    python3 -IB "$1/tests/assistant/model.py" & model=$!
    daemon=""
    trap "kill $model; if [[ -n \${daemon:-} ]];then kill \$daemon;fi;wait" EXIT
    for ((i=0;i<150;i++));do [[ -s config/happy-bot/config.json ]] && break;sleep 0.03;done
    happy-bot-daemon --foreground --port 0 & daemon=$!
    for ((i=0;i<150;i++));do [[ -s "$XDG_RUNTIME_DIR/happy-bot/daemon.json" ]] && break;sleep 0.03;done
    happy-bot status >/dev/null
    "$2" -import "$PWD/ui" -input "$PWD/qml"
    python3 -IB "$1/tests/assistant/accounts.py"
    python3 -IB "$1/tests/assistant/connected.py"
    python3 -IB "$1/tests/assistant/engine.py"
    python3 -IB "$1/tests/assistant/management.py"
    happy-bot ask --ephemeral --model Demo Hello | grep -q "First café ✓"
' bash "$root" "$runner"
