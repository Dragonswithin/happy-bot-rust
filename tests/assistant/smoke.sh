#!/usr/bin/env bash
# Run the assistant QML suite (tests/assistant/tst_*.qml) and its Python
# scenario scripts against the debug Rust daemon and a synthetic model, with
# fake desktop tools on PATH, in a disposable home on a private bus.
#
#   tests/assistant/smoke.sh [ui|portable]    which staged UI tree to load
#
# Requires the debug build and desktop/build.sh. The temporary folder is
# removed on exit.
#
# To see whether a test waits for the layout before it clicks, let every frame
# come late, as on a busy computer (milliseconds, Qt's default is 5):
#   QT_QPA_UPDATE_IDLE_TIME=200 tests/assistant/smoke.sh
set -euo pipefail
umask 077
root=$(cd "$(dirname "$0")/../.." && pwd)
bin=$(cd "${CARGO_TARGET_DIR:-$root/target}/debug" && pwd)
source "$root/tests/qt-runner.sh"
runner=$(find_qt_runner)
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
mkdir -p "$tmp"/{home/Documents,config/happy-bot,cache,data,state,qml,bin}
# An offline library archive that tst_OfflineLibrary.qml puts in use through
# a fake reader, and a dead loopback address standing in for Kiwix.
mkdir -p "$tmp/data/happy-bot/library"
printf zim > "$tmp/data/happy-bot/library/archlinux_en_all_maxi_2026-10.zim"
install -m 0755 "$root/tests/assistant/openzim.py" "$tmp/bin/openzim-mcp"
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
# Speech fakes shadow every real recorder, player and engine, so tst_Speech.qml
# never opens the microphone, plays sound or starts Speech Dispatcher.
python3 -IB -c 'import struct,sys; s=[10]*8000+[4000 if i%20<10 else -4000 for i in range(12800)]+[10]*32000; open(sys.argv[1],"wb").write(struct.pack("<%dh"%len(s),*s))' "$tmp/mic.raw"
mkdir -p "$tmp/data/happy-bot/voices/en_US-fixture-medium"
printf model > "$tmp/data/happy-bot/voices/en_US-fixture-medium/en_US-fixture-medium.onnx"
printf '{"num_speakers": 1}' > "$tmp/data/happy-bot/voices/en_US-fixture-medium/en_US-fixture-medium.onnx.json"
for fake in pw-record parecord arecord pw-play paplay aplay piper whisper-cli speech-dispatcher; do
    case "$fake" in
        pw-record) body="exec cat '$tmp/mic.raw'" ;;
        pw-play) body="sleep 1" ;;
        piper) body='cat >/dev/null; while [ $# -gt 0 ]; do [ "$1" = --output_file ] && out=$2; shift; done; printf RIFF0000WAVE > "$out"; head -c 5000 /dev/zero >> "$out"' ;;
        *) body="exit 1" ;;
    esac
    printf '#!/bin/sh\n%s\n' "$body" > "$tmp/bin/$fake"
    chmod +x "$tmp/bin/$fake"
done
# The clipboard and wallpaper programs tst_Pictures.qml reaches through the
# daemon, recording instead of changing the desktop.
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
cat > "$tmp/bin/plasma-apply-wallpaperimage" <<'FIXTURE'
#!/bin/sh
echo "$1" > "$HOME/wallpaper"
FIXTURE
cat > "$tmp/bin/qdbus6" <<'FIXTURE'
#!/bin/sh
case "$3" in
    org.kde.PlasmaShell.evaluateScript)
        if test -e "$HOME/wallpaper"; then
            read -r shown < "$HOME/wallpaper"
            printf '{"plugin":"org.kde.image","image":"%s","folders":"","interval":""}\n' "$shown"
        else
            echo '{}'
        fi ;;
    *) exit 1 ;;
esac
FIXTURE
chmod +x "$tmp/bin/wl-copy" "$tmp/bin/plasma-apply-wallpaperimage" "$tmp/bin/qdbus6"
# tst_Services.qml: no container engine or real Immich is ever probed, one
# office suite is a program and one a Flatpak, and one photo is indexed.
for engine in podman docker podman-compose docker-compose; do
    printf '#!/bin/sh\nexit 1\n' > "$tmp/bin/$engine"
done
printf '#!/bin/sh\nexit 0\n' > "$tmp/bin/libreoffice"
printf '#!/bin/sh\ntest "$1" = list && echo org.onlyoffice.desktopeditors\nexit 0\n' > "$tmp/bin/flatpak"
chmod +x "$tmp/bin"/{podman,docker,podman-compose,docker-compose,libreoffice,flatpak}
# Two files an answer lists, and the program that opens a clicked one.
touch "$tmp/home/Documents/plain.txt" "$tmp/home/Documents/Café 100% #1.txt"
printf '#!/bin/sh\nexit 0\n' > "$tmp/bin/xdg-open"
chmod +x "$tmp/bin/xdg-open"
mkdir -p "$tmp/home/Pictures/Trip"
printf jpeg > "$tmp/home/Pictures/Trip/IMG_0001.jpg"
export HAPPY_BOT_IMMICH_ADDRESSES=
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
export HAPPY_BOT_KIWIX_BASE=http://127.0.0.1:9/zim
# Place names for the own photo index come from a closed loopback port, never GeoNames.
export HAPPY_BOT_GEONAMES_MIRROR=http://127.0.0.1:9/
unset HAPPY_BOT_DAEMON_URL DBUS_SESSION_BUS_ADDRESS WAYLAND_SOCKET SWAYSOCK
cp "$root/tests/assistant"/{AssistantTestCase,tst_*}.qml "$tmp/qml/"
package="$bin/desktop/share/plasma/plasmoids/io.github.dragonswithin.happybot.rust/contents"
cp -R "$package/${1:-ui}" "$tmp/ui"
cp -R "$package/images" "$tmp/"
cd "$tmp"
"$root/tests/bus-session.sh" bash -eu -c '
    python3 -IB "$1/tests/assistant/model.py" & model=$!
    daemon=""
    trap "kill $model; if [[ -n \${daemon:-} ]];then kill \$daemon;fi;wait" EXIT
    for ((i=0;i<150;i++));do [[ -s config/happy-bot/config.json ]] && break;sleep 0.03;done
    happy-bot-daemon --foreground --port 0 & daemon=$!
    for ((i=0;i<150;i++));do [[ -s "$XDG_RUNTIME_DIR/happy-bot/daemon.json" ]] && break;sleep 0.03;done
    happy-bot status >/dev/null
    # Mark the picture model list fresh so GET /pictures fetches nothing.
    printf "{\"source\":\"bundled\",\"checked_at\":%s}" "$(date +%s)" > "$XDG_RUNTIME_DIR/happy-bot/picture-catalog.json"
    "$2" -import "$PWD/ui" -input "$PWD/qml"
    python3 -IB "$1/tests/assistant/accounts.py"
    python3 -IB "$1/tests/assistant/connected.py"
    python3 -IB "$1/tests/assistant/engine.py"
    python3 -IB "$1/tests/assistant/management.py"
    happy-bot ask --ephemeral --model Demo Hello | grep -q "First café ✓"
    python3 -IB "$1/tests/assistant/evaluation.py"
' bash "$root" "$runner"
