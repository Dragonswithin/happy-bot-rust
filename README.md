# Happy Bot

Happy Bot is a desktop assistant for a single search field on the Plasma panel. This repository contains the Stage 1 Rust rewrite for Linux, with Windows platform stubs. The desktop UI and full assistant remain in the KDE reference project. The Rust daemon currently serves authenticated loopback reads of health and settings. The CLI's `status` command reads health.

## Build and test

Use Rust stable 1.99 or newer. Run these commands from the repository root.

```sh
cargo fmt --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --locked
tests/plasma/smoke.sh ~/Projects/happy-bot-kde
```

The final command uses Qt 6 qmltestrunner, Plasma 6 components, jq and the reference project's private D-Bus wrapper. It starts a temporary daemon on an ephemeral port and exercises the unmodified Plasma client. Keep development and testing in disposable session directories.

See [architecture and parity tests](docs/ARCHITECTURE.md) for the migration plan and [LICENSE](LICENSE) for the MIT terms.

Regenerate the clean Python oracle with `python3 tests/regenerate_fixtures.py ~/Projects/happy-bot-kde`, or add `--check` to verify the frozen responses and source SHA-256 hashes. The manifest pins the upstream commit. Earlier Stage 1 expectations additionally cover newer working-tree fields. Both suites run under Cargo.
