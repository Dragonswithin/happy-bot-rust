#!/usr/bin/env bash
# Run cargo for Windows inside a container, for quick checks and test programs.
#
# Usage: tests/windows/cross.sh CARGO-ARGUMENTS...
#   tests/windows/cross.sh clippy --workspace --all-targets --locked -- -D warnings
#   tests/windows/cross.sh test --no-run --manifest-path tests/windows/protection/Cargo.toml
#
# The target is x86_64-pc-windows-gnu; GitHub's native job covers MSVC. Output
# and the container's crate cache stay in target/windows, apart from the host's
# build. The programs run in the test machine (tests/windows/vm.sh), not here.
set -euo pipefail
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
image=happy-bot-windows-cross
docker image inspect "$image" >/dev/null 2>&1 ||
    docker build -q -t "$image" - <"$root/tests/windows/cross.Dockerfile" >/dev/null
mkdir -p "$root/target/windows/cargo"
exec docker run --rm --init --user "$(id -u):$(id -g)" --cpus 16 \
    -v "$root:/src" -w /src \
    -e HOME=/tmp -e CARGO_HOME=/src/target/windows/cargo -e CARGO_TARGET_DIR=/src/target/windows \
    -e CARGO_BUILD_TARGET=x86_64-pc-windows-gnu -e CARGO_TERM_COLOR=never \
    "$image" cargo "$@"
