#!/usr/bin/env bash
# Populate the Cargo cache first. Execute every optimized test with only
# the fixture loopback visible. Namespace setup failures must fail the job.
set -euo pipefail
cargo test --release --workspace --locked --no-run
unshare --map-root-user --net -- bash -euc '
    ip link set lo up
    exec cargo test --release --workspace --locked --offline
'
