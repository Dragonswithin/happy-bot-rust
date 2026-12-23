# Happy Bot

Happy Bot is a Rust rewrite of the retired Happy Bot KDE desktop assistant ([archived decisions](docs/kde/DECISIONS.md)).
The goal is one install and one setup for the user's model, web tool and existing file index.

**The Wayland application and Plasma panel support search and chat.** Select a file and
press Enter to open it. To send a question to your configured model, choose Ask. Typing
in the finder and missing a file both leave the model idle. The mascot opens Home. Use
Ctrl+, for settings in the shared window or `happy-bot ask --ephemeral "Hello"` in a terminal.

The [user-local preview](docs/INSTALL.md) includes model setup, attachments, history,
voice, scheduled routines and desktop actions. Many integrations have only been tested
with simulated devices or services. Check the [capability table](docs/CAPABILITIES.md)
before relying on a feature. Test in an isolated profile because the app writes settings
and conversations and can perform approved actions.

Linux desktop development targets **native Wayland only**. Plasma and GNOME come first.
Sway checks for KDE assumptions. COSMIC and Hyprland have separate tests. The daemon and
command line work without a display, and an [always-on install](docs/INSTALL.md#a-small-computer-that-is-always-on)
runs them on a computer that has no desktop. The [Windows port](docs/WINDOWS.md) passes its checks in a test machine and is not supported yet.

| Start here | What it covers |
|---|---|
| [Current capabilities](docs/CAPABILITIES.md) | Implementation, test coverage, live checks and limits |
| [Search guide](docs/SEARCH.md) | Instant search, selection and file opening |
| [Install and update the preview](docs/INSTALL.md) | User service, panel, checkpoint tests and rollback limits |
| [Roadmap](docs/ROADMAP.md) | Six stages, priorities and release criteria |
| [Wayland test plan](docs/WAYLAND.md) | Per-desktop evidence for the window, panel, shortcuts and window control |
| [Windows port](docs/WINDOWS.md) | Decisions, steps, test machine and protection trial |
| [Architecture](docs/ARCHITECTURE.md) | Session design, data adoption, interface decision and dependencies |
| [Original review](docs/REVIEW.md) and [verification](docs/VERIFICATION.md) | Baseline findings and reproduction steps at `4024ce6` |
| [Rust review follow-up](docs/REVIEW-FOLLOWUP.md) | Changes and regression checks for the 45 findings at `f879c3d` |
| [Porting inventory](docs/PORTING-INVENTORY.md) | Reference API, commands, tools and guest scenarios |

## Build and test

Use Rust stable 1.99 or newer. The desktop also needs CMake, C++17 and Qt 6.4 or newer
with Qt Quick Controls, SVG image support and Wayland. The commands below stage files
in `target/`. They do not install a widget, start a login service or change a user's settings.

```sh
cargo fmt --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --locked
desktop/build.sh
```

Use an **isolated test environment**. See the [test prerequisites and results](docs/SEARCH.md#verification).

```sh
tests/session.sh
tests/search.sh
tests/desktop/smoke.sh --wayland
tests/plasma/smoke.sh
tests/plasma/ui.sh
tests/always-on.sh    # the always-on mode in a container without a desktop; needs Docker
```

See [LICENSE](LICENSE) for the MIT terms.
