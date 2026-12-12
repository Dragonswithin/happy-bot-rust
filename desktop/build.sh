#!/usr/bin/env bash
# Stage a self-contained copy of the UI under the Cargo output directory.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
build=${CARGO_TARGET_DIR:-$root/target}/${PROFILE:-debug}
cmake -S "$root/desktop" -B "$build/qt" -DCMAKE_BUILD_TYPE=Release
cmake --build "$build/qt" --parallel
cmake --install "$build/qt" --prefix "$build/desktop"
