# Happy Bot

Happy Bot is a desktop assistant for a single search field beside the Plasma launcher and a shared
application on other Linux desktops. This repository contains the Rust rewrite. Linux comes first,
with Windows platform stubs for future work.

**Stage 1 is in progress.** The Rust daemon serves authenticated loopback reads of health and
settings. The CLI runs `happy-bot status`. Keep using the [KDE project](https://github.com/Dragonswithin/happy-bot-kde)
for the working application, search, chat, setup and desktop actions.

| Start here | What it covers |
|---|---|
| [Rewrite review](docs/REVIEW.md) | Current behavior, 14 prioritized findings and the first fixes to make |
| [Roadmap](docs/ROADMAP.md) | Six stages, Linux desktop targets and acceptance criteria |
| [Porting inventory](docs/PORTING-INVENTORY.md) | The reference API, commands, tools and guest scenarios |
| [Verification record](docs/VERIFICATION.md) | Test results, Linux compatibility experiments and remaining gaps |
| [Architecture](docs/ARCHITECTURE.md) | Session design, data adoption, interface decision and dependencies |

## Build and test

Use Rust stable 1.99 or newer. Run these commands from the repository root.

```sh
cargo fmt --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --locked
python3 tests/regenerate_fixtures.py ~/Projects/happy-bot-kde --check
tests/plasma/smoke.sh ~/Projects/happy-bot-kde
```

Use a disposable reference clone containing both commits below. Keep development and tests in
isolated HOME and XDG directories. No live installation is required.

- Cargo tests use two sets of frozen responses. The separate Python check builds the older
  reference responses from `5339645` in a detached worktree and verifies source hashes. Omit
  `--check` only to regenerate the snapshot intentionally.
- The smoke test was verified with KDE `82f87f3`, which includes floating shortcut recovery.
  It needs Qt 6 qmltestrunner, Plasma 6 components, jq and the reference private D-Bus wrapper.
  It runs a temporary daemon on an ephemeral port and exercises the original client and shortcut.

See [LICENSE](LICENSE) for the MIT terms.
