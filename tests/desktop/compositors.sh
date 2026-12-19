#!/usr/bin/env bash
# Run the search window on other Wayland desktops, in containers.
#
#   tests/desktop/compositors.sh [KDE_CHECKOUT] [COMPOSITOR...]
#
# Builds two images (tests/desktop/compositors/*.Containerfile): Fedora 44
# for GNOME's mutter, COSMIC's cosmic-comp and Sway, and Arch for Hyprland.
# The current commit is exported (git archive), built inside each image as
# an unprivileged user, and tests/desktop/smoke.sh runs with
# --compositor=NAME (tests/desktop/compositor.py) for each compositor, by
# default all four. Containers are privileged, as in CI, so the compositors
# start. Hyprland also gets the host's DRM render and card nodes, which its
# nested backend needs. Work files live in a private folder under /var/tmp,
# removed on exit. Nothing is installed on the host. Exits non-zero if any
# compositor fails.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
kde=$(cd "${1:-$root/../happy-bot-kde}" && pwd)
shift || true
wanted=("${@:-mutter cosmic sway hyprland}")
read -r -a wanted <<<"${wanted[*]}"
engine=$(command -v docker || command -v podman)
work=$(mktemp -d /var/tmp/happy-bot-compositors.XXXXXXXX)
trap 'rm -rf -- "${work:?}"' EXIT
mkdir -p "$work"/{src,home,cargo}
git -C "$root" archive HEAD | tar -x -C "$work/src"
cp -R "$kde" "$work/kde"
for image in fedora arch; do
    "$engine" build -q -f "$root/tests/desktop/compositors/$image.Containerfile" \
        -t "happy-bot-compositors:$image" "$root/tests/desktop/compositors" >/dev/null
done
devices=()
for node in /dev/dri/renderD128 /dev/dri/card*; do
    [[ -e "$node" ]] && devices+=(--group-add "$(stat -c %g "$node")")
done
status=0
for name in "${wanted[@]}"; do
    image=fedora
    [[ "$name" == hyprland ]] && image=arch
    if ! "$engine" run --rm --privileged --user 1000:1000 "${devices[@]}" \
        -e HOME=/w/home -e CARGO_HOME=/w/cargo-$image -e CARGO_TARGET_DIR=/w/target-$image -e LANG=C.UTF-8 \
        -v "$work:/w" -w /w/src "happy-bot-compositors:$image" bash -c '
            set -euo pipefail
            [[ -x $CARGO_TARGET_DIR/debug/happy-bot ]] || {
                cargo build --workspace --locked -q
                desktop/build.sh >/dev/null
            }
            tests/desktop/smoke.sh /w/kde --compositor="$1" | grep -E "^(PASS|SKIP) [a-z]+:"
        ' _ "$name"; then
        echo "FAIL $name"
        status=1
    fi
done
exit "$status"
