#!/usr/bin/env bash
# Rehearse a user-local install and rollback without mounting a login session.
# The last part rehearses the install for a computer without a desktop
# (`scripts/install.sh --always-on`): what it installs, that the session starts with
# no display, and that starting it asks for lingering and for nothing of a desktop.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
build=${CARGO_TARGET_DIR:-$root/target}/release
dist=$(mktemp -d)
trap 'rm -rf -- "$dist"' EXIT
case $# in
    0) archive=$("$root/scripts/package.sh" "$dist") ;;
    1) archive=$(realpath -e -- "$1") ;;
    *) echo 'Usage: tests/install.sh [RELEASE_ARCHIVE]' >&2; exit 2 ;;
esac
bwrap --unshare-all --uid 12001 --gid 12001 --die-with-parent --new-session --ro-bind /usr /usr \
    --ro-bind-try /lib /lib --ro-bind-try /lib64 /lib64 --ro-bind /bin /bin \
    --ro-bind /etc /etc --dev /dev --proc /proc --tmpfs /tmp --dir /run \
    --ro-bind "$root/scripts" /src/scripts --ro-bind "$build" /build \
    --ro-bind "$archive" /archive.tar.gz \
    --clearenv --setenv HOME /tmp/home --setenv PATH /tmp/home/.local/bin:/usr/bin:/bin \
    --setenv LANG C.UTF-8 --setenv CARGO_TARGET_DIR /tmp/target \
    --setenv XDG_CONFIG_HOME /tmp/config --setenv XDG_DATA_HOME /tmp/data \
    --setenv XDG_STATE_HOME /tmp/state --setenv XDG_CACHE_HOME /tmp/cache \
    --setenv XDG_RUNTIME_DIR /tmp/runtime --chdir /src /bin/bash -euo pipefail -s <<'CHECK'
umask 077
mkdir -p "$HOME/.local/bin" /tmp/{runtime,config/happy-bot,cache,data,state,target/release}
cd /tmp/target/release
cp -R /build/desktop .
cp /build/happy-bot{,-daemon} .
config=$XDG_CONFIG_HOME/happy-bot/config.json
printf '%s\n' '{"history_days":0,"ui":{"robot_style":"rivet"}}' > "$config"
cp "$config" /tmp/profile
installer=/src/scripts/install.sh
store=$HOME/.local/lib/happy-bot-rust
id=io.github.dragonswithin.happybot.rust
icon=$XDG_DATA_HOME/icons/hicolor/scalable/apps/$id.svg
if "$installer" --from-build --rollback --no-start 2>/dev/null; then exit 1; fi
if "$installer" --rollback --no-start 2>/dev/null; then exit 1; fi
printf 'existing client\n' > "$HOME/.local/bin/happy-bot"
if "$installer" --from-build --no-start 2>/dev/null; then exit 1; fi
grep -qx 'existing client' "$HOME/.local/bin/happy-bot"
unlink "$HOME/.local/bin/happy-bot"
mkdir -p "$(dirname "$icon")"
printf 'other icon\n' > "$icon"
if "$installer" --from-build --no-start 2>/dev/null; then exit 1; fi
grep -qx 'other icon' "$icon"
unlink "$icon"
runner=$XDG_DATA_HOME/krunner/dbusplugins/happy-bot.desktop
mkdir -p "$(dirname "$runner")"
printf 'other runner\n' > "$runner"
if "$installer" --from-build --no-start 2>/dev/null; then exit 1; fi
grep -qx 'other runner' "$runner"
unlink "$runner"
mkdir -p "$XDG_CONFIG_HOME/systemd/user"
old=$XDG_CONFIG_HOME/systemd/user/app-io.github.dragonswithin.happybot.service
touch "$old"
if "$installer" --from-build --no-start 2>/dev/null; then exit 1; fi
unlink "$old"
"$installer" --from-build --no-start
cmp /build/desktop/share/krunner/dbusplugins/happy-bot.desktop "$runner"
first=$(readlink "$store/current")
"$installer" --from-build --no-start
[[ $(readlink "$store/current") == "$first" && ! -L "$store/previous" ]]
printf '\n# next checkpoint\n' >> desktop/share/applications/io.github.dragonswithin.happybot.rust.desktop
"$installer" --from-build --no-start
second=$(readlink "$store/current")
[[ "$first" != "$second" && $(readlink "$store/previous") == "$first" ]]
"$installer" --rollback --no-start
[[ $(readlink "$store/current") == "$first" && $(readlink "$store/previous") == "$second" ]]
cmp "/build/desktop/share/applications/$id.desktop" "$XDG_DATA_HOME/applications/$id.desktop"
grep -Fxq "Icon=$id" "$XDG_DATA_HOME/applications/$id.desktop"
cmp "/build/desktop/share/plasma/plasmoids/$id/contents/images/happy-bot.svg" "$icon"
diff -qr "/build/desktop/share/plasma/plasmoids/$id" "$XDG_DATA_HOME/plasma/plasmoids/$id"
systemd-analyze --user verify "$XDG_CONFIG_HOME/systemd/user/app-$id.service"
happy-bot-daemon --foreground --port 0 &
pid=$!
trap 'kill "$pid" 2>/dev/null || true; wait "$pid" || true' EXIT
for ((i=0; i<100; ++i)); do
    [[ -s "$XDG_RUNTIME_DIR/happy-bot/daemon.json" ]] && break
    sleep .03
done
happy-bot status | jq -e --argjson pid "$pid" \
    '.pid == $pid and .status == "idle" and .ui.robot_style == "rivet"' >/dev/null
# Keep a healthy process running and simulate the user manager rejecting a
# different build. The installer must validate the restored process and files.
export TEST_PID=$pid FIRST=$first
cat > "$HOME/.local/bin/systemctl" <<'SH'
#!/bin/bash
set -eu
[[ $1 == --user ]]
case $2 in
    is-active|daemon-reload|enable) ;;
    disable)
        echo "$*" >> /tmp/disables
        [[ ${4:-} != "${FAIL_UNIT:-none}" ]]
        ;;
    restart)
        readlink "$HOME/.local/lib/happy-bot-rust/current" >> /tmp/restarts
        [[ $(readlink "$HOME/.local/lib/happy-bot-rust/current") == "$FIRST" ]]
        ;;
    show) echo "$TEST_PID" ;;
    *) exit 2 ;;
esac
SH
chmod +x "$HOME/.local/bin/systemctl"
# The app, panel and active turns take this lock. Neither an update nor
# rollback can replace the service or the previous release under an editor.
(
    exec 7>>"$XDG_RUNTIME_DIR/happy-bot-rust-update.lock"
    flock -s 7
    for mode in --from-build --rollback; do
        if "$installer" "$mode" 2>/tmp/error; then exit 1; fi
        grep -q 'Update deferred' /tmp/error
        [[ ! -e /tmp/restarts && $(readlink "$store/current") == "$first" ]]
        [[ $(readlink "$store/previous") == "$second" ]]
    done
    if "$installer" --from-build --no-start 2>/tmp/error; then exit 1; fi
    grep -q 'installed daemon is running' /tmp/error
)
# Simulate a daemon upgrade from a release without login markers.
rm -f "$XDG_RUNTIME_DIR/happy-bot/login-routines-ran"
if "$installer" --from-build 2>/tmp/error; then exit 1; fi
grep -q 'previous Rust build is running again' /tmp/error
[[ $(stat -c %a "$XDG_RUNTIME_DIR/happy-bot/login-routines-ran") == 600 ]]
[[ $(cat /tmp/restarts) == "$(printf '%s\n%s' "$second" "$first")" ]]
[[ $(readlink "$store/current") == "$first" && $(readlink "$store/previous") == "$second" ]]
cp "/build/desktop/share/applications/$id.desktop" desktop/share/applications/
"$installer" --from-build
[[ $(wc -l </tmp/restarts) == 2 ]]
echo 'changed' >> "$store/$second/share/applications/$id.desktop"
if "$installer" --rollback --no-start 2>/dev/null; then exit 1; fi
[[ $(readlink "$store/current") == "$first" ]]
cmp "$config" /tmp/profile

# Uninstall keeps settings and data, removes only what carries Happy Bot's marks.
units=$XDG_CONFIG_HOME/systemd/user
printf '[Unit]\nX-HappyBot=yes\nX-HappyBotRust=yes\n' > "$units/happy-bot-reminder-a.timer"
printf '[Unit]\nX-HappyBot=yes\n' > "$units/happy-bot-routine-legacy.timer"
# Even a working foreign client must never be asked for its status or to remove services.
mv "$HOME/.local/bin/happy-bot" /tmp/rust-link
printf '#!/bin/sh\ntouch /tmp/foreign-called\n' > "$HOME/.local/bin/happy-bot"
chmod +x "$HOME/.local/bin/happy-bot"
if "$installer" --uninstall 2>/dev/null; then exit 1; fi
[[ ! -e /tmp/foreign-called && -L "$store/current" ]]
mv -Tf /tmp/rust-link "$HOME/.local/bin/happy-bot"
# With the session stopped, failures must be visible and retryable.
kill "$pid"
wait "$pid"
trap - EXIT
immich=happy-bot-immich.service
mkdir -p "$units/default.target.wants"
printf '[Unit]\nX-HappyBot=yes\nX-HappyBotRust=yes\n' > "$units/$immich"
ln -s "$units/$immich" "$units/default.target.wants/$immich"
if FAIL_UNIT=$immich "$installer" --uninstall 2>/tmp/error; then exit 1; fi
grep -q "$immich" /tmp/error
[[ -L "$store/current" && -f "$units/$immich" ]]
printf '[Unit]\nDescription=Not ours\n' > "$units/happy-bot-routine-b.timer"
mkdir -p "$XDG_CONFIG_HOME/autostart" "$XDG_DATA_HOME/happy-bot"
printf '[Desktop Entry]\nX-HappyBotRust=true\n' > "$XDG_CONFIG_HOME/autostart/$id.desktop"
touch "$XDG_DATA_HOME/happy-bot/kept"
"$installer" --uninstall --dry-run | grep -q "Would keep settings"
[[ -L "$store/current" && -f "$units/happy-bot-reminder-a.timer" ]]
if "$installer" --uninstall --bogus 2>/dev/null; then exit 1; fi
"$installer" --uninstall | grep -q 'Your settings remain'
[[ ! -e "$store" && ! -e "$units/app-$id.service" && ! -e "$units/happy-bot-reminder-a.timer" ]]
[[ -e "$units/happy-bot-routine-legacy.timer" && ! -e "$units/$immich" && ! -L "$units/default.target.wants/$immich" ]]
grep -qx -- "--user disable --now $immich" /tmp/disables
[[ -f "$units/happy-bot-routine-b.timer" && ! -e "$XDG_CONFIG_HOME/autostart/$id.desktop" ]]
for path in "$HOME"/.local/bin/happy-bot{,-daemon,-app} "$XDG_DATA_HOME/applications/$id.desktop" \
    "$XDG_DATA_HOME/plasma/plasmoids/$id" "$icon" "$runner"; do
    [[ ! -e "$path" && ! -L "$path" ]]
done
cmp "$config" /tmp/profile
[[ -f "$XDG_DATA_HOME/happy-bot/kept" ]]
if "$installer" --uninstall --purge 2>/dev/null; then exit 1; fi
cmp "$config" /tmp/profile
"$installer" --from-build --no-start
/src/scripts/install.sh --uninstall --purge | grep -q 'including its settings'
[[ ! -e "$XDG_CONFIG_HOME/happy-bot" && -f "$XDG_DATA_HOME/happy-bot/kept" ]]

# A release archive installs the same tree as a build, on a matching Qt only.
mkdir /tmp/unpacked && tar -C /tmp/unpacked -xzf /archive.tar.gz
packed=$(echo /tmp/unpacked/happy-bot-rust-*)
grep -qx "arch=$(uname -m)" "$packed/release.txt"
if "$packed/scripts/install.sh" --from-build --no-start 2>/dev/null; then exit 1; fi
cp -R "$packed" /tmp/newer
sed -i 's/^qt=.*/qt=6.999.0/' /tmp/newer/release.txt
if /tmp/newer/scripts/install.sh --no-start 2>/tmp/error; then exit 1; fi
grep -q 'needs Qt 6.999 or newer' /tmp/error
[[ ! -e "$store/current" ]]
archive_installer=$packed/scripts/install.sh
XDG_CURRENT_DESKTOP=KDE "$archive_installer" --no-start
[[ $(readlink "$store/current") == "$first" ]]
# Upgrade a previous image using exactly the delivered archive. Its own
# installer must be able to roll back in both directions and remove itself.
printf '\n# assembly fixture\n' >> "/tmp/newer/app/share/applications/$id.desktop"
cp "$packed/release.txt" /tmp/newer/
/tmp/newer/scripts/install.sh --no-start
alternate=$(readlink "$store/current")
[[ $alternate != "$first" ]]
"$archive_installer" --no-start
[[ $(readlink "$store/current") == "$first" && $(readlink "$store/previous") == "$alternate" ]]
"$archive_installer" --rollback --no-start
[[ $(readlink "$store/current") == "$alternate" ]]
"$archive_installer" --rollback --no-start
[[ $(readlink "$store/current") == "$first" ]]
diff -qr "$packed/app" "$store/current"
"$archive_installer" --uninstall >/dev/null
[[ ! -e "$store" && ! -L "$HOME/.local/bin/happy-bot" && ! -e "$units/app-$id.service" ]]

# Updates remove older builds, except what a rollback can reach, what a program
# still has open and what someone changed.
rm -r /tmp/unpacked /tmp/newer
(
    export HOME=/tmp/other/home XDG_CONFIG_HOME=/tmp/other/config XDG_DATA_HOME=/tmp/other/data
    export XDG_RUNTIME_DIR=/tmp/other/runtime
    mkdir -p "$HOME" "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_RUNTIME_DIR" /tmp/other/session
    store=$HOME/.local/lib/happy-bot-rust
    update() {
        echo "# build $1" >> "desktop/share/applications/$id.desktop"
        "$installer" --from-build --no-start > /tmp/output
        release=$(readlink "$store/current")
    }
    kept() { diff <(ls "$store/releases") <(printf '%s\n' "${@#releases/}" | sort); }
    update 1
    used=$release
    XDG_RUNTIME_DIR=/tmp/other/session "$store/$used/bin/happy-bot-daemon" --foreground --port 0 &
    pid=$!
    trap 'kill "$pid" 2>/dev/null || true' EXIT
    for ((i=0; i<100; ++i)); do
        [[ -s /tmp/other/session/happy-bot/daemon.json ]] && break
        sleep .03
    done
    update 2
    changed=$release
    echo 'my notes' > "$store/$changed/notes"
    update 3
    plain=$release
    update 4
    fourth=$release
    kept "$used" "$changed" "$plain" "$fourth"
    if grep -q 'Removed' /tmp/output; then exit 1; fi
    update 5
    fifth=$release
    kept "$used" "$changed" "$fourth" "$fifth"
    grep -qx 'Removed older builds: 1' /tmp/output
    # A rollback removes nothing, so it can be taken back.
    "$installer" --rollback --no-start
    [[ $(readlink "$store/current") == "$fourth" && $(readlink "$store/previous") == "$fifth" ]]
    kept "$used" "$changed" "$fourth" "$fifth"
    kill "$pid"
    wait "$pid"
    trap - EXIT
    update 6
    kept "$changed" "$fourth" "$release"
    grep -qx 'my notes' "$store/$changed/notes"
)

# A computer without a desktop gets the two programs and a unit of its own, and
# nothing of the window or the panel. The session starts without a display.
(
    export HOME=/tmp/small/home XDG_CONFIG_HOME=/tmp/small/config XDG_DATA_HOME=/tmp/small/data
    export XDG_RUNTIME_DIR=/tmp/small/runtime PATH=/tmp/small/home/.local/bin:/usr/bin:/bin
    mkdir -p "$HOME/.local/bin" "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_RUNTIME_DIR"
    store=$HOME/.local/lib/happy-bot-rust
    small=$XDG_CONFIG_HOME/systemd/user/app-$id.service
    cp /build/happy-bot{,-daemon} /tmp/target/release/
    "$installer" --always-on --from-build --no-start > /tmp/small/output
    grep -q 'runs without a desktop' /tmp/small/output
    first=$(readlink "$store/current")
    diff <(cd "$store/$first" && find . -type f | sort) \
        <(printf '%s\n' ./bin/happy-bot ./bin/happy-bot-daemon "./share/systemd/user/app-$id.service")
    cmp /src/scripts/always-on.service "$small"
    grep -qx 'X-HappyBotRust=yes' "$small"
    grep -qx 'WantedBy=default.target' "$small"
    grep -q -- '--foreground --always-on$' "$small"
    if grep -q 'graphical-session' "$small"; then exit 1; fi
    systemd-analyze --user verify "$small"
    [[ -L $HOME/.local/bin/happy-bot && -L $HOME/.local/bin/happy-bot-daemon ]]
    [[ ! -e $HOME/.local/bin/happy-bot-app && ! -L $HOME/.local/bin/happy-bot-app ]]
    [[ $(find "$XDG_DATA_HOME" -mindepth 1 | wc -l) == 0 ]]
    # The two kinds do not replace each other, in either direction.
    if "$installer" --from-build --no-start 2>/tmp/error; then exit 1; fi
    grep -q 'has the always-on Happy Bot' /tmp/error
    [[ $(readlink "$store/current") == "$first" ]]
    # The archive installs the same two programs, on a computer without Qt as well.
    mkdir /tmp/small/unpacked && tar -C /tmp/small/unpacked -xzf /archive.tar.gz
    packed=$(echo /tmp/small/unpacked/happy-bot-rust-*)
    cmp "$packed/scripts/always-on.service" /src/scripts/always-on.service
    sed -i 's/^qt=.*/qt=6.999.0/' "$packed/release.txt"
    "$packed/scripts/install.sh" --always-on --no-start >/dev/null
    [[ $(readlink "$store/current") == "$first" && ! -L "$store/previous" ]]
    # It runs with no display and no session bus, and Phone access is off until asked for.
    env -u WAYLAND_DISPLAY -u DISPLAY -u DBUS_SESSION_BUS_ADDRESS \
        happy-bot-daemon --foreground --always-on --port 0 &
    pid=$!
    trap 'kill "$pid" 2>/dev/null || true; wait "$pid" || true' EXIT
    for ((i=0; i<100; ++i)); do
        [[ -s "$XDG_RUNTIME_DIR/happy-bot/daemon.json" ]] && break
        sleep .03
    done
    happy-bot status | jq -e --argjson pid "$pid" '.pid == $pid and .status == "idle"' >/dev/null
    happy-bot phone status | jq -e '.enabled == false and .state == "off"' >/dev/null
    # No model is set up in this home, so the check as a whole needs attention.
    happy-bot doctor > /tmp/small/output 2>/dev/null || true
    grep -q '^ok   Desktop  Happy Bot runs without a desktop here' /tmp/small/output
    if grep -q 'Typing into other apps' /tmp/small/output; then exit 1; fi
    if happy-bot screenshot 2>/tmp/error >/dev/null; then exit 1; fi
    grep -q 'runs without a desktop' /tmp/error
    # File search is chosen from a terminal, because there is no settings window.
    mkdir -p "$HOME/Documents"
    echo 'synthetic' > "$HOME/Documents/Tide table.txt"
    happy-bot role choices file_search | jq -e '[.choices[].id] | index("builtin:folders") != null' >/dev/null
    happy-bot role use file_search builtin:folders | jq -e '.ok == true and (.settings | not)' >/dev/null
    happy-bot search tide | jq -e '.hits[0].title == "Tide table.txt"' >/dev/null
    # Starting it needs the user's own service manager and lingering, and nothing else.
    export TEST_PID=$pid
    cat > "$HOME/.local/bin/systemctl" <<'SH'
#!/bin/bash
set -eu
[[ $1 == --user ]]
case $2 in
    is-active) [[ $4 == default.target ]] ;;
    daemon-reload|enable|disable) echo "$*" >> /tmp/small/calls ;;
    restart) echo "$*" >> /tmp/small/calls ;;
    show) echo "$TEST_PID" ;;
    *) exit 2 ;;
esac
SH
    printf '#!/bin/bash\necho "${LINGER:-no}"\n' > "$HOME/.local/bin/loginctl"
    chmod +x "$HOME/.local/bin/systemctl" "$HOME/.local/bin/loginctl"
    if "$installer" --always-on --from-build 2>/tmp/error; then exit 1; fi
    grep -q 'loginctl enable-linger' /tmp/error
    [[ ! -e /tmp/small/calls ]]
    LINGER=yes "$installer" --always-on --from-build >/dev/null
    grep -qx -- "--user enable app-$id.service" /tmp/small/calls
    if grep -q restart /tmp/small/calls; then exit 1; fi
    # An update that the service manager does not carry out is taken back, as on a desktop.
    printf 'x' >> /tmp/target/release/happy-bot
    if LINGER=yes "$installer" --always-on --from-build 2>/tmp/error; then exit 1; fi
    grep -q 'previous Rust build is running again' /tmp/error
    [[ $(readlink "$store/current") == "$first" ]]
    kill "$pid"
    wait "$pid"
    trap - EXIT
    LINGER=yes "$installer" --uninstall > /tmp/small/output
    grep -q 'Your settings remain' /tmp/small/output
    [[ ! -e "$store" && ! -e "$small" && ! -L $HOME/.local/bin/happy-bot && ! -L $HOME/.local/bin/happy-bot-daemon ]]
    # A desktop install is not turned into the other kind either.
    rm "$HOME/.local/bin/systemctl" "$HOME/.local/bin/loginctl"
    cp /build/happy-bot /tmp/target/release/
    "$installer" --from-build --no-start >/dev/null
    if "$installer" --always-on --from-build --no-start 2>/tmp/error; then exit 1; fi
    grep -q 'has the desktop Happy Bot' /tmp/error
)
echo 'PASS collision refusal, install, update, rollback, failed update recovery, unit, installed session, uninstall, release archive, removal of older builds and the always-on install'
CHECK
