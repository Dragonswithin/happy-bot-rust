# Happy Bot Rust project instructions

Read docs/ARCHITECTURE.md, docs/ROADMAP.md and the archived KDE product decisions in docs/kde/DECISIONS.md before planning or coding. The product is one install and setup, with a panel search field beside the Plasma launcher. Use the user's configured model, web tool and existing search index. Keep the UI bridge configurable and reusable. Develop on Rust stable for mainstream Linux distributions first, then Windows.

Ken selected the Rust build for his live Happy Bot on 2026-12-12. At working checkpoints and for testing, update his installed Rust build after isolated checks, without asking again. Follow docs/INSTALL.md. Verify the installed build, the running session service, search and the Plasma field. Refresh the panel when its loaded code changes. Relaunch any test window still using the old UI, preserving user work. Preserve the previous working build for rollback. Do not reinstall the Python app, purge data or change unrelated services.

Exercise compatibility on synthetic inputs or temporary copies in isolated HOME and XDG directories. Use tests/bus-session.sh for private D-Bus and nested Plasma runs. Limit live checks to the installed Happy Bot and test files you create. Keep logs, screenshots and transcripts outside the repository.

Keep the daemon a per-user logged-in session service. Prefer user-local install paths when packaging is scheduled. Keep privileged actions behind an external broker. Preserve private conversation storage, permissions and configured retention.

Happy Bot KDE, the Python original, was deleted on 2026-12-21. Keep the interface consistent with the design carried over from it, including layout, icons, spacing and keyboard behavior. All UI surfaces, nested dialogs and loaded controls inherit Native mode and mascot accent. Verify keyboard focus, contrast, checked and disabled states, including live theme switching. Exercise the actual entry point and nested forms with a non-default mascot and Native. Extend focused QML coverage and run tests/plasma/ui.sh, which includes the theme coverage check, for UI changes.

Document every direct dependency. Before pushing, run cargo fmt --check, cargo clippy --workspace --all-targets --locked -- -D warnings, cargo test --workspace --locked, cargo build --workspace --locked and tests/plasma/smoke.sh. Make small described commits. The Rust checkout owns rewrite work.
