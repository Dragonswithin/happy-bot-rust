#!/usr/bin/env bash
# Called after a Rust update, or directly to add the bar to a running panel.
set -euo pipefail
store="$HOME/.local/lib/happy-bot-rust"
package=share/plasma/plasmoids/io.github.dragonswithin.happybot.rust
if [[ ${XDG_SESSION_TYPE:-} != wayland || ${XDG_CURRENT_DESKTOP:-} != *KDE* ]]; then
    echo 'Plasma panel setup requires a KDE Wayland session.' >&2
    exit 1
fi
if command -v kbuildsycoca6 >/dev/null; then kbuildsycoca6 >/dev/null; fi
if ! command -v qdbus6 >/dev/null; then
    echo 'Add Happy Bot Search from the Plasma widget list. qdbus6 is unavailable.' >&2
    exit 0
fi
if [[ -n ${1:-} && -n ${2:-} && $1 != "$2" ]] &&
    ! diff -qr "$store/$1/$package" "$store/$2/$package" >/dev/null &&
    systemctl --user is-active --quiet plasma-plasmashell.service; then
    # Plasma caches imported QML and cannot unload a running bridge plugin.
    systemctl --user restart plasma-plasmashell.service
fi

evaluate() {
    qdbus6 org.kde.plasmashell /PlasmaShell org.kde.PlasmaShell.evaluateScript "$1"
}
for ((n=0; n<80; ++n)); do
    if evaluate 'print(panels().length)' >/dev/null 2>&1; then break; fi
    sleep .15
done
result=$(evaluate '
    var appId = "io.github.dragonswithin.happybot.rust";
    var launchers = ["org.kde.plasma.kickoff", "org.kde.plasma.kicker", "org.kde.plasma.kickerdash"];
    var all = panels(), bar = null, panel = null, launcher = null;
    all.forEach(function (p) {
        p.widgets().forEach(function (w) {
            if (w.type === appId) bar = w;
            if (!launcher && launchers.indexOf(w.type) >= 0) {
                panel = p;
                launcher = w;
            }
        });
    });
    if (bar) print("present");
    else if (all.length === 0) print("none");
    else {
        bar = (panel || all[0]).addWidget(appId);
        if (bar && launcher) bar.index = launcher.index + 1;
        print(bar ? "added" : "failed");
    }')
case "$result" in
    added|present) echo "Plasma search field $result." ;;
    none) echo 'No panel found. Open Happy Bot Search from the application menu.' ;;
    *) echo "Could not add the Plasma search field ($result)." >&2; exit 1 ;;
esac
