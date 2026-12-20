#!/usr/bin/env bash
# Stage a self-contained copy of the UI under the Cargo output directory.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
build=${CARGO_TARGET_DIR:-$root/target}/${PROFILE:-debug}
cmake -S "$root/desktop" -B "$build/qt" -DCMAKE_BUILD_TYPE=Release "$@"
cmake --build "$build/qt" --parallel
# Install to a clean staging tree. Files removed from the applet must never
# leak into the next immutable release or a test of the portable build.
stage=$(mktemp -d "$build/ui.XXXXXXXX")
trap 'rm -rf -- "$stage"' EXIT
cmake --install "$build/qt" --prefix "$stage"
if [[ -d "$build/desktop" ]]; then
    mv -T "$build/desktop" "$stage/old-desktop"
    rm -rf -- "$stage/old-desktop"
fi
mv -T "$stage" "$build/desktop"
