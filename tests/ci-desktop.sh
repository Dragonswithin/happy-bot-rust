#!/usr/bin/env bash
# Run the desktop smoke tests on a disposable build worker, after
# cargo build and desktop/build.sh. "wayland" checks theme coverage and runs
# the portable window on Sway; "plasma" runs the Plasma package and the
# assistant suite, also at QT_SCALE_FACTOR=2. Tests run from a private staged
# copy, as nobody when started as root, and the copy is removed on exit.
set -euo pipefail
umask 077
cd "$(dirname "$0")/.."
case "${1:-}" in
    wayland|plasma) ;;
    *) echo 'Usage: tests/ci-desktop.sh wayland|plasma' >&2; exit 2 ;;
esac
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
# Sway refuses to run as root. Give the test user only a private, staged copy.
bin="${CARGO_TARGET_DIR:-target}/debug"
mkdir -p "$tmp"/{home,target/debug}
cp -R tests "$tmp/"
cp "$bin"/{happy-bot,happy-bot-daemon} "$tmp/target/debug/"
cp -R "$bin/desktop" "$tmp/target/debug/"
if [[ "$1" == wayland ]]; then
    plasmoids="$tmp/target/debug/desktop/share/plasma/plasmoids"
    test -f "$plasmoids/io.github.dragonswithin.happybot.rust/contents/portable/Native/SearchField.qml"
    python3 -IB tests/plasma/theme_coverage.py "$plasmoids"
    action=(tests/desktop/smoke.sh --wayland)
else
    action=(tests/plasma/smoke.sh)
fi
runner=()
if (( EUID == 0 )); then
    chown -R nobody "$tmp"
    runner=(setpriv --reuid=nobody --regid="$(id -g nobody)" --clear-groups)
fi
cd "$tmp"
export PATH=/usr/local/bin:/usr/bin:/usr/sbin:/bin
if [[ "$1" == wayland ]]; then
    command -v plocate
    command -v plocate-build
fi
"${runner[@]}" env -i HOME="$tmp/home" PATH="$PATH" LANG=C.UTF-8 "${action[@]}"
if [[ "$1" == wayland ]]; then
    "${runner[@]}" env -i HOME="$tmp/home" PATH="$PATH" LANG=C.UTF-8 tests/assistant/smoke.sh portable
else
    "${runner[@]}" env -i HOME="$tmp/home" PATH="$PATH" LANG=C.UTF-8 tests/assistant/smoke.sh
    # The smaller logical desktop forces the saved Home grid to reserve
    # scrollbar room. A single run at the default scale misses this layout.
    "${runner[@]}" env -i HOME="$tmp/home" PATH="$PATH" LANG=C.UTF-8 QT_SCALE_FACTOR=2 "${action[@]}"
fi
