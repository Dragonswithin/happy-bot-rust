# Happy Bot Rust project instructions

Read docs/ARCHITECTURE.md and the reference happy-bot-kde docs/ROADMAP.md before planning or coding. The product is one install and setup, with a panel search field beside the Plasma launcher. Use the user's configured model, web tool and existing search index. Keep the UI bridge configurable and reusable. Develop on Rust stable for mainstream Linux distributions first, then Windows.

Never touch the live Python daemon, systemd units, Plasma widget or user data. Exercise compatibility on synthetic inputs or temporary copies, in isolated HOME and XDG directories. Use the reference scripts/test_session.sh for private D-Bus and nested Plasma runs. Keep logs, screenshots and transcripts outside the repository.

Keep the daemon a per-user logged-in session service. Prefer user-local install paths when packaging is scheduled. Keep privileged actions behind an external broker. Preserve private conversation storage, permissions and configured retention.

All UI surfaces, nested dialogs and loaded controls inherit Native mode and mascot accent. Verify keyboard focus, contrast, checked and disabled states, including live theme switching. Exercise the actual entry point and nested forms with a non-default mascot and Native. Extend focused QML coverage and run the reference theme coverage checks for UI changes.

Document every direct dependency. Before pushing, run cargo fmt --check, cargo clippy --workspace --all-targets --locked -- -D warnings, cargo test --workspace --locked, cargo build --workspace --locked and tests/plasma/smoke.sh with the reference checkout. Make small described commits. The Rust checkout owns rewrite work.
