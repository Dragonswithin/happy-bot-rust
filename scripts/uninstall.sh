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
if [[ -e "$store" && ! -d "$store" ]] || [[ -L "$store" ]]; then fail "Unmanaged $store."; fi
if [[ -d "$store" ]]; then
    exec 9>>"$store/install.lock"
    flock -n 9 || fail 'An update is in progress.'
fi

cli=$prefix/bin/happy-bot
if [[ -x "$cli" ]] && timeout 10 "$cli" status >/dev/null 2>&1; then
    for service in searxng immich radicale homeassistant; do
        timeout 300 "$cli" "$service" remove >/dev/null 2>&1 || true
    done
fi

lock=${XDG_RUNTIME_DIR:-}/happy-bot-rust-ui.lock
if [[ -n ${XDG_RUNTIME_DIR:-} && -r $lock ]]; then
    pid=$(head -n 1 -- "$lock")
    if [[ "$pid" =~ ^[1-9][0-9]*$ && $(readlink "/proc/$pid/exe" 2>/dev/null) == */libexec/happy-bot-ui ]]; then
        kill "$pid" 2>/dev/null || true
    fi
fi

marked() { [[ -f "$1" && ! -L "$1" ]] && grep -qx "$2" "$1"; }
if [[ -e "$units/$unit" || -L "$units/$unit" ]]; then
    if marked "$units/$unit" 'X-HappyBotRust=yes'; then
        systemctl --user disable --now "$unit" >/dev/null 2>&1 || true
        rm -f -- "$units/$unit"
    else
        echo "Left $units/$unit: another installation owns it." >&2
    fi
fi
# Reminder, routine and library units (routines/units.rs, library/schedule.rs) and
# the managed engines (models/starter.rs, pictures/unit.rs) carry this marker.
for file in "$units"/happy-bot-{local-chat,pictures}.service "$units"/happy-bot-{reminder,routine,wikipedia,library}-*; do
    marked "$file" 'X-HappyBot=yes' || continue
    case "$file" in
        *.timer|*.path|*local-chat.service|*pictures.service)
            systemctl --user disable --now "$(basename -- "$file")" >/dev/null 2>&1 || true ;;
    esac
    rm -f -- "$file"
done
systemctl --user daemon-reload >/dev/null 2>&1 || true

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
    echo "Happy Bot removed. Your settings remain in $settings (use --purge to remove them too)."
fi
