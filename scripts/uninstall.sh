#!/usr/bin/env bash
# Remove the user-local Rust install made by scripts/install.sh, keeping the user's data.
#
# Run as `scripts/install.sh --uninstall [--purge] [--dry-run]`, the original
# installer's interface, or directly. It mirrors the reference uninstaller
# (happy-bot-kde scripts/install.sh) for what this build installs:
#   1. While the session service still answers, ask it to remove the optional
#      services Happy Bot set up (`happy-bot searxng|immich|radicale|homeassistant
#      remove`). SearXNG goes entirely; the others keep their data, as in the original.
#   2. Quit the app (the pid in $XDG_RUNTIME_DIR/happy-bot-rust-ui.lock).
#   3. Stop and delete the session unit, and every user unit Happy Bot wrote
#      (local chat, picture generator, reminders, routines, library updates).
#      Only files carrying Happy Bot's marker line are touched.
#   4. Take the search field off every Plasma panel when a Plasma shell answers.
#   5. Delete the links install.sh made (only links into the store), the login
#      entry the app wrote, and the store with every kept release.
# Settings in $XDG_CONFIG_HOME/happy-bot stay unless --purge is given; saved
# conversations and downloads in $XDG_DATA_HOME/happy-bot always stay. A link or
# unit owned by another installation is left alone and reported.
set -euo pipefail
id=io.github.dragonswithin.happybot.rust
unit=app-$id.service
prefix=$HOME/.local
store=$prefix/lib/happy-bot-rust
data=${XDG_DATA_HOME:-$prefix/share}
config=${XDG_CONFIG_HOME:-$HOME/.config}
units=$config/systemd/user
settings=$config/happy-bot
purge=0
dry=0

fail() { echo "happy-bot uninstall: $*" >&2; exit 1; }
for arg in "$@"; do
    case "$arg" in
        --purge) purge=1 ;;
        --dry-run) dry=1 ;;
        *) fail 'Usage: scripts/install.sh --uninstall [--purge] [--dry-run]' ;;
    esac
done
[[ "$HOME" == /* && "$data" == /* && "$config" == /* ]] || fail 'Use absolute HOME and XDG paths.'
[[ $EUID != 0 ]] || fail 'Run as your desktop user.'

runner=krunner/dbusplugins/happy-bot.desktop
package=share/plasma/plasmoids/$id
destinations=("$prefix/bin/happy-bot" "$prefix/bin/happy-bot-daemon" "$prefix/bin/happy-bot-app"
              "$data/applications/$id.desktop" "$data/plasma/plasmoids/$id"
              "$data/icons/hicolor/scalable/apps/$id.svg" "$data/$runner")
sources=(bin/happy-bot bin/happy-bot-daemon bin/happy-bot-app
         "share/applications/$id.desktop" "$package" "$package/contents/images/happy-bot.svg"
         "share/$runner")
login=$config/autostart/$id.desktop

marked() { [[ -f "$1" && ! -L "$1" ]] && grep -Fxq "$2" "$1"; }
# The legacy installer uses the same command names, config and generic unit
# marker. Never infer Rust ownership from the presence of any of those.
if [[ ! -e "$store" && ! -L "$store" ]]; then
    (( !purge )) || fail 'No Rust installation owns these settings.'
    echo 'No Rust installation found. Nothing changed.'
    exit 0
fi
[[ -d "$store" && ! -L "$store" && ! -L "$store/releases" ]] || fail "Unmanaged $store."
exec 9<>"$store/install.lock"
flock -n 9 || fail 'An update is in progress.'
current=$(readlink "$store/current") || fail 'Missing Rust release.'
[[ "$current" =~ ^releases/[0-9a-f]{20}$ && -d "$store/$current" && ! -L "$store/$current" ]] ||
    fail 'Invalid Rust release.'
release=$store/$current
marked "$release/share/systemd/user/$unit" 'X-HappyBotRust=yes' || fail 'Unknown release owner.'
digest=$(cd "$release" && find . -type f -print0 | LC_ALL=C sort -z |
    xargs -0 sha256sum | sha256sum) || fail 'Could not check the current release.'
[[ "releases/${digest:0:20}" == "$current" ]] || fail 'The installed release was modified.'
for i in 0 1 2; do
    path=${destinations[i]}
    if [[ -e "$path" || -L "$path" ]]; then
        [[ -L "$path" && $(readlink "$path") == "$store/current/${sources[i]}" ]] ||
            fail "Another installation owns $path. Nothing changed."
    fi
done
legacy=$units/app-io.github.dragonswithin.happybot.service
[[ ! -e "$legacy" && ! -L "$legacy" ]] || fail 'The KDE session is also installed. Nothing changed.'
if [[ -e "$units/$unit" || -L "$units/$unit" ]]; then
    marked "$units/$unit" 'X-HappyBotRust=yes' || fail "Another installation owns $unit."
fi

if ((dry)); then
    echo "Would remove the SearXNG Happy Bot set up for web search, and stop its Immich, Radicale and Home Assistant (their data stays)"
    echo "Would stop the Happy Bot app and remove its menu, icon and login entries"
    echo "Would stop and disable $unit and remove its unit file"
    echo "Would remove the local chat, picture, reminder, routine and offline library units Happy Bot created"
    echo "Would remove the search field from every panel"
    echo "Would remove $store and the commands in $prefix/bin"
    if ((purge)); then echo "Would remove settings in $settings"; else echo "Would keep settings in $settings"; fi
    exit 0
fi
rust_unit() {
    marked "$1" 'X-HappyBotRust=yes' ||
        { marked "$1" 'X-HappyBot=yes' && marked "$1" "PartOf=$unit"; }
}
# Ask only the running daemon of this release, and only for units that
# belong to it. Record the files before the daemon can remove any of them.
cli=$release/bin/happy-bot
online=0
if pid=$(timeout 10 "$cli" status 2>/dev/null | jq -er '.pid' 2>/dev/null); then
    [[ "$pid" =~ ^[1-9][0-9]*$ && /proc/$pid/exe -ef "$release/bin/happy-bot-daemon" ]] ||
        fail 'Another Happy Bot session is running. Nothing changed.'
    online=1
fi
owned=()
for file in "$units"/happy-bot-{local-chat,pictures,immich,homeassistant,radicale,searxng}.service \
            "$units"/happy-bot-{reminder,routine,wikipedia,library}-*.{timer,path,service}; do
    [[ -f "$file" && ! -L "$file" ]] || continue
    if rust_unit "$file"; then
        owned+=("$file")
    else
        echo "Left $file because Rust ownership could not be verified." >&2
    fi
done
# Stop and unlink enabled units even if the daemon is offline. Do not leave
# dangling wants links on systems whose manager no longer sees the unit.
disable_unit() {
    local file=$1 name=${1##*/} link
    systemctl --user disable --now "$name" >/dev/null ||
        fail "Could not stop and disable $name. The Rust installation was kept for retry."
    for link in "$units"/*.wants/"$name" "$units"/*.requires/"$name"; do
        [[ -L "$link" && "$link" -ef "$file" ]] || continue
        unlink "$link"
    done
}
for file in "${owned[@]}"; do
    disable_unit "$file"
    case "${file##*/}" in
        happy-bot-immich.service|happy-bot-radicale.service|happy-bot-searxng.service|happy-bot-homeassistant.service) ;;
        *) continue ;;
    esac
    service=${file##*/happy-bot-}
    service=${service%.service}
    if ((online)); then
        timeout 300 "$cli" "$service" remove >/dev/null ||
            fail "Could not remove $service. The Rust installation was kept for retry."
    else
        echo "Stopped $service offline. Its data remains on disk." >&2
    fi
done

lock=${XDG_RUNTIME_DIR:-}/happy-bot-rust-ui.lock
if [[ -n ${XDG_RUNTIME_DIR:-} && -r $lock ]]; then
    pid=$(head -n 1 -- "$lock")
    if [[ "$pid" =~ ^[1-9][0-9]*$ && /proc/$pid/exe -ef "$release/libexec/happy-bot-ui" ]]; then
        kill "$pid" 2>/dev/null || true
    fi
fi
if marked "$units/$unit" 'X-HappyBotRust=yes'; then
    disable_unit "$units/$unit"
    unlink "$units/$unit"
fi
for file in "${owned[@]}"; do
    if rust_unit "$file"; then
        unlink "$file"
    fi
done
systemctl --user daemon-reload >/dev/null || fail 'The user manager could not reload the remaining services.'

if [[ ${XDG_CURRENT_DESKTOP:-} == *KDE* ]] && command -v qdbus6 >/dev/null; then
    qdbus6 org.kde.plasmashell /PlasmaShell org.kde.PlasmaShell.evaluateScript "
        panels().forEach(function (p) {
            p.widgets().forEach(function (w) { if (w.type === '$id') w.remove(); });
        });" >/dev/null 2>&1 || true
fi

for i in "${!destinations[@]}"; do
    path=${destinations[i]}
    [[ -e "$path" || -L "$path" ]] || continue
    if [[ -L "$path" && $(readlink "$path") == "$store/current/${sources[i]}" ]]; then
        unlink "$path"
    else
        echo "Left $path: another installation owns it." >&2
    fi
done
if marked "$login" 'X-HappyBotRust=true'; then rm -f -- "$login"; fi
if [[ -d "$store" ]]; then rm -rf -- "$store"; fi
if command -v kbuildsycoca6 >/dev/null; then kbuildsycoca6 >/dev/null 2>&1 || true; fi

if ((purge)); then
    rm -rf -- "$settings"
    echo 'Happy Bot removed, including its settings.'
else
    echo "Happy Bot removed. Your settings remain in $settings."
fi
