#!/usr/bin/env bash
# Run on a disposable build worker. KDE_REFERENCE can name a local mirror.
set -euo pipefail
umask 077
cd "$(dirname "$0")/.."
case "${1:-}" in
    wayland|plasma) ;;
    *) echo 'Usage: tests/ci-desktop.sh wayland|plasma' >&2; exit 2 ;;
esac
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
kde="$tmp/kde"
revision=$(python3 -IB -c 'import json; print(json.load(open("tests/reference/kde.json"))["commit"])')
git clone -q --no-checkout --no-hardlinks -- \
    "${KDE_REFERENCE:-https://github.com/Dragonswithin/happy-bot-kde.git}" "$kde"
git -C "$kde" checkout -q --detach "$revision"
if [[ "$1" == wayland ]]; then
    python3 -IB tests/regenerate_fixtures.py "$kde" --check
    python3 -IB -m unittest discover -s "$kde/tests" -p test_theme_coverage.py
fi

# Sway refuses to run as root. Give the test user only a private, staged copy.
bin="${CARGO_TARGET_DIR:-target}/debug"
mkdir -p "$tmp"/{home,target/debug}
cp -R tests "$tmp/"
cp "$bin"/{happy-bot,happy-bot-daemon} "$tmp/target/debug/"
cp -R "$bin/desktop" "$tmp/target/debug/"
if [[ "$1" == wayland ]]; then
    # The upstream test discovers controls relative to its own tests folder.
    # Exercise the packaged application as well as the reference checkout.
    cp "$kde/tests/test_theme_coverage.py" "$tmp/tests/"
    ln -s target/debug/desktop/share/plasma/plasmoids "$tmp/plasmoid"
    test -f "$tmp/plasmoid/io.github.dragonswithin.happybot.rust/contents/portable/Native/SearchField.qml"
    python3 -IB -m unittest discover -s "$tmp/tests" -p test_theme_coverage.py
    action=(tests/desktop/smoke.sh "$kde" --wayland)
else
    action=(tests/plasma/smoke.sh "$kde")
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
    "${runner[@]}" env -i HOME="$tmp/home" PATH="$PATH" LANG=C.UTF-8 tests/assistant/smoke.sh "$kde" portable
else
    "${runner[@]}" env -i HOME="$tmp/home" PATH="$PATH" LANG=C.UTF-8 tests/assistant/smoke.sh "$kde"
    # The smaller logical desktop forces the saved Home grid to reserve
    # scrollbar room. A single run at the default scale misses this layout.
    "${runner[@]}" env -i HOME="$tmp/home" PATH="$PATH" LANG=C.UTF-8 QT_SCALE_FACTOR=2 "${action[@]}"
fi
