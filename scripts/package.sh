#!/usr/bin/env bash
# Pack a release build into a versioned archive for one Linux distribution.
#
# Usage: scripts/package.sh [OUTPUT_DIR]   (default: $CARGO_TARGET_DIR/dist or target/dist)
#
# Reads the release build that `cargo build --release --workspace --locked` and
# `PROFILE=release desktop/build.sh` leave under ${CARGO_TARGET_DIR:-target}/release,
# and writes happy-bot-rust-VERSION-OS-ARCH.tar.gz with this layout:
#   happy-bot-rust-VERSION-OS-ARCH/
#     app/            the same release tree scripts/install.sh assembles from a build
#     scripts/        install.sh, uninstall.sh, plasma-panel.sh and always-on.service
#     release.txt     version, commit, os, os_like, os_version, arch and qt (key=value)
#     README.md       how to install, update, roll back and uninstall
# Running scripts/install.sh inside the unpacked folder installs that app tree.
# The Qt user interface and the Plasma widget's QML plugin link the build
# host's Qt, so an archive suits the distribution it was built on; release.txt
# records which, and the installer refuses an older Qt. Prints the archive path.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
build=${CARGO_TARGET_DIR:-$root/target}/release
out=${1:-${CARGO_TARGET_DIR:-$root/target}/dist}
fail() { echo "happy-bot package: $*" >&2; exit 1; }

for file in happy-bot happy-bot-daemon desktop/libexec/happy-bot-ui; do
    [[ -x "$build/$file" ]] || fail "Missing $build/$file. Build the release first."
done
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -n 1)
commit=$(git -C "$root" rev-parse --short=12 HEAD 2>/dev/null || echo unknown)
[[ -z $(git -C "$root" status --porcelain --untracked-files=no 2>/dev/null) ]] || commit+=-modified
os_id=$(. /etc/os-release && echo "${ID:-linux}")
os_like=$(. /etc/os-release && echo "${ID_LIKE:-}")
os_version=$(. /etc/os-release && echo "${VERSION_ID:-rolling}")
# Arch is rolling; its container image stamps VERSION_ID with the image date.
[[ $os_id != arch ]] || os_version=rolling
arch=$(uname -m)
core=$(ldd "$build/desktop/libexec/happy-bot-ui" | awk '$1 == "libQt6Core.so.6" {print $3}')
qt=$(readlink -f "$core" | sed -n 's/.*libQt6Core\.so\.\([0-9.]*\)$/\1/p')
[[ -n $qt ]] || fail 'Could not read the Qt version the UI links.'

name=happy-bot-rust-$version-$os_id${os_version:+-$os_version}-$arch
name=${name//-rolling/}
mkdir -p "$out"
stage=$(mktemp -d "$out/.stage.XXXXXXXX")
trap 'rm -rf -- "$stage"' EXIT
top=$stage/$name
mkdir -p "$top/app/bin" "$top/scripts"
cp -R "$build/desktop/." "$top/app/"
install -m 0755 "$build/happy-bot" "$build/happy-bot-daemon" "$top/app/bin/"
install -m 0755 "$root/scripts/"{install,uninstall,plasma-panel}.sh "$top/scripts/"
install -m 0644 "$root/scripts/always-on.service" "$top/scripts/"
printf '%s\n' "version=$version" "commit=$commit" "os=$os_id" "os_like=$os_like" \
    "os_version=$os_version" "arch=$arch" "qt=$qt" > "$top/release.txt"
cat > "$top/README.md" <<EOF
# Happy Bot (Rust) $version for $os_id $os_version, $arch

Built from commit $commit against Qt $qt. Install it on this distribution, as your
desktop user, in a Wayland session:

    scripts/install.sh                       # install or update
    scripts/install.sh --rollback            # return to the previous build
    scripts/install.sh --uninstall [--purge] # remove; --purge also removes settings

On a computer without a desktop, add --always-on to the first two commands. That
installs only the two programs and a service of your own that starts with the computer.

See docs/INSTALL.md in https://github.com/Dragonswithin/happy-bot-rust for details.
EOF
archive=$out/$name.tar.gz
tar -C "$stage" --owner=0 --group=0 --numeric-owner --sort=name -czf "$stage/archive" "$name"
mv -f "$stage/archive" "$archive"
echo "$archive"
