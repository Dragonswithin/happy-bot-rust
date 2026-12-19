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
# tst_Services.qml: no container engine or real Immich is ever probed, one
# office suite is a program and one a Flatpak, and one photo is indexed.
for engine in podman docker podman-compose docker-compose; do
    printf '#!/bin/sh\nexit 1\n' > "$tmp/bin/$engine"
done
printf '#!/bin/sh\nexit 0\n' > "$tmp/bin/libreoffice"
printf '#!/bin/sh\ntest "$1" = list && echo org.onlyoffice.desktopeditors\nexit 0\n' > "$tmp/bin/flatpak"
chmod +x "$tmp/bin"/{podman,docker,podman-compose,docker-compose,libreoffice,flatpak}
mkdir -p "$tmp/home/Pictures/Trip"
printf jpeg > "$tmp/home/Pictures/Trip/IMG_0001.jpg"
export HAPPY_BOT_IMMICH_ADDRESSES=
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
