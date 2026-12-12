# Happy Bot

Happy Bot is a Rust rewrite of the [KDE desktop assistant](https://github.com/Dragonswithin/happy-bot-kde).
The goal is one install and one setup for the user's model, web tool and existing file index.

**The first search workflow works.** The Plasma panel field and the shared Wayland window
can find a file in a configured index and open the selected result. Enter opens the first
match unless you select another. A miss offers Ask and never sends anything automatically.
Click the mascot or Native wand to open Home. It reads the saved tile layout. Unavailable
actions are disabled. Use **Find a file** or start typing to see the finder.

The [user-local preview](docs/INSTALL.md) runs as a logged-in user service. It has been
tested on one installed Plasma system. Keep the KDE version if you rely on chat, setup,
conversation history, automation or hardware alerts. All five are still missing from Rust.

Linux desktop development targets **native Wayland only**. Plasma and GNOME come first.
Sway checks for KDE assumptions. COSMIC and Hyprland have separate tests. The daemon and
command line work without a display. Windows is a later target.

| Start here | What it covers |
|---|---|
| [Current status and search guide](docs/SEARCH.md) | What works, verification, limitations and the next work |
| [Install and update the preview](docs/INSTALL.md) | User service, panel, checkpoint tests and rollback limits |
| [Roadmap](docs/ROADMAP.md) | Six stages, priorities and release criteria |
| [Wayland test plan](docs/WAYLAND.md) | Per-desktop evidence for the window, panel, shortcuts and window control |
| [Architecture](docs/ARCHITECTURE.md) | Session design, data adoption, interface decision and dependencies |
| [Original review](docs/REVIEW.md) and [verification](docs/VERIFICATION.md) | Baseline findings and reproduction steps at `4024ce6` |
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

Use an **isolated test environment** and a disposable KDE checkout with both reference
commits. See the [test prerequisites and results](docs/SEARCH.md#verification).

```sh
kde=../happy-bot-kde
python3 -IB tests/regenerate_fixtures.py "$kde" --check
tests/session.sh
tests/search.sh "$kde"
tests/desktop/smoke.sh "$kde" --wayland
tests/plasma/smoke.sh "$kde"
```

See [LICENSE](LICENSE) for the MIT terms.
