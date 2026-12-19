# Happy Bot parity handoff · 19 December 2026

Ken resumed the rewrite on 18 December 2026 with the goal of full UI and
feature parity with Happy Bot KDE. The Rust build is still a preview.

## Where things stand

| Location | State |
| --- | --- |
| Public repository | [Dragonswithin/happy-bot-rust](https://github.com/Dragonswithin/happy-bot-rust) is `origin`. The local GitLab project stays as the `gitlab` remote. Push both at checkpoints |
| Installed Rust release | `4fb58f0935377eff229e`, built from `a1d9b39`. Rollback `b16f3e0c2452ae2dbaa4` is the previous working checkpoint |
| KDE reference | `b5f724f`, clean. No rewrite edits |

On 16 December 2026 a distribution update of `libcrypto-awslc` broke the
installed daemon and client with an undefined symbol. The service restarted
in a loop until 18 December. `.cargo/config.toml` now builds AWS-LC from source
and the installer refuses binaries that link the system copy. After the
reinstall, the service and KRunner shared one PID, the field sat beside
Kickoff, and the CLI and UI pipe both found and then rejected a removed
non-ASCII test file.

## State on 19 December 2026

The Native, populated and empty visual runs now match the original except
for live values: clock, System info readings, free memory and temporary
paths. Those runs led to porting the model request, the model chain, the
tool loop and the connected-app bridge from the reference, since the port had
rewritten them (see [PARITY.md](PARITY.md), 19 December). Release
`4fb58f0935377eff229e` is installed (see the table above). The app (tray icon and floating Happy Bot) starts at login and
after each install. On a private copy of the live settings, both daemons
offer the same 215 tools in the same order, lend the same 167, and calendar,
office and Immich reads match. Mail (against a TLS IMAP fake) and Home
Assistant (against a fake server) answer character for character as the
original does. Speakers, a Bluetooth headset microphone and the open sound
were checked on the live desktop. A cue now plays after half a second of
silence when the output is asleep, an agreed difference. Ken chose R10: Enter
with no match does not contact a model.

GNOME (mutter), COSMIC, Hyprland and Sway run the search window in containers
(`tests/desktop/compositors.sh`). Ken skipped real accounts and real logins on
those desktops on 19 December. The roadmap's next stage is Stage 6,
distribution: a versioned release artifact and one install, upgrade and
uninstall flow.

## Start the next session here

Read [the project instructions](../AGENTS.md), [architecture](ARCHITECTURE.md)
and `../happy-bot-kde/docs/ROADMAP.md` before planning. See [the checkpoint log](PARITY.md),
[full target](PORTING-INVENTORY.md), [review](REVIEW.md), [roadmap](ROADMAP.md)
and [install instructions](INSTALL.md).

```sh
git status --short --branch
git -C ../happy-bot-kde status --short --branch
python3 -IB scripts/port-status.py --brief
```

On 18 December 2026 eleven parallel ports and a gap-closing wave brought the
source scan to **179 of 179 HTTP routes, 29 of 29 CLI groups and 216 of 216
tool names**. The scan now reports 214 of 216 names because
`search_files` and `search_web` are offered as the original's bridged names
(`<server>__find_files`, `<server>__search`). [PARITY.md](PARITY.md) records what each part implements and
which tests exercise it. Most new behavior was verified only against fakes,
mock D-Bus services and loopback fixtures in private homes.

The visual harness (`tests/visual/compare.sh`, with an empty and a populated
profile, plus a Native-mode profile) draws the shared pages with the original package and Python daemon
and with the Rust package and daemon. Home, recents, tasks, pictures, all
eleven settings sections and thirteen setup pages match the original. The
only differences are live readings and the caret. Calendar differs only because
the reference daemon shows an internal error without a calendar. Quick
settings differs because the reference daemon finds no controls without
PyGObject on this machine.

On the live profile the installer moved the offline library reader off `uvx`
into Happy Bot's private feature runtime. That was the only settings change.
Library search, file search, KRunner and the panel field were checked after
each install. Sway is not installed on the development machine, so the
desktop smoke's Sway part cannot run there. Its QML checks pass.

`tests/wire/compare.sh` compares every GET route's status and JSON shape with
the reference daemon. Settings read from the live profile are identical in
both daemons.

## Unverified on real hardware and accounts

- Mail with a real provider (only a TLS IMAP fake so far).
- Speech Dispatcher and hands-free on a live desktop. Speakers, a Bluetooth
  headset microphone, Piper and whisper.cpp passed on 19 December.
- Window, panel, widget, GUI automation, browser and notification tools
  against a live KWin, Plasma shell, AT-SPI tree and portals.
- Device and settings tools (audio, network, Bluetooth, displays, printers,
  drives) changing the real desktop.
- Immich, Home Assistant and Radicale set up from scratch; Craft office apps;
  the picture generator and SearXNG updating for real (the SearXNG weekly
  update for the live instance is due).
- Package actions on apt, dnf and zypper systems. Real GNOME, COSMIC,
  Hyprland and Sway logins: panels, launchers and global shortcuts (the search
  window passed in containers).

## Remaining product work

- Keep the native Wayland constraint. Prioritize Plasma and GNOME, use Sway
  to expose KDE assumptions, then test COSMIC and Hyprland. Check panel
  integration, shortcuts, focus and window controls separately. Do not add X11.
- Match each KDE screen in the same synthetic state. Extend the visual
  harness to the conversation view, the floating shortcut and nested dialogs,
  and run it with a non-default mascot and Native. Preserve shared search,
  Native mode, mascot accents, keyboard behavior, focus, contrast and nested
  forms on every desktop in the matrix.
- Every reference feature now has a Rust implementation. Exercise each one
  on a real desktop and real accounts (see "Unverified" above) and record
  the result in PARITY.md before calling it done. Keep tool permissions,
  Local Only and explicit confirmation in both chat and external tool access.
- Preserve the existing model, web tool and index choices. Retain the
  model-specific thermal safeguards for Ryzen AI Max. Include sustained-load
  and sensor regression tests when changing monitoring.

## Before the next push or installation

Use isolated HOME, XDG directories and synthetic fixtures. Follow the project
checks including `cargo fmt --check`, `cargo clippy --workspace --all-targets
--locked -- -D warnings`, `cargo test --workspace --locked`,
`cargo build --workspace --locked` and `tests/plasma/smoke.sh` with the KDE
reference. Run the assistant smoke scripts for both KDE and portable Qt, the
reference and theme coverage suites, KRunner, the native Wayland desktop run,
session, system, search, meaning, install and rollback tests. Build both the
release binaries and staged desktop. Keep logs and captures outside Git.

Ken authorized updating his installed Rust build at tested checkpoints.
After resuming, follow [INSTALL.md](INSTALL.md), preserve rollback, check the
service executable, search, KRunner and panel position, and refresh Plasma
only when loaded code changes. Record what actually passed in [PARITY.md](PARITY.md).
