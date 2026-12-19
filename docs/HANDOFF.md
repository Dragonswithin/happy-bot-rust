# Happy Bot parity handoff · 18 December 2026

Ken resumed the rewrite on 18 December 2026 with the goal of full UI and
feature parity with Happy Bot KDE. The Rust build is still a preview.

## Where things stand

| Location | State |
| --- | --- |
| Public repository | [Dragonswithin/happy-bot-rust](https://github.com/Dragonswithin/happy-bot-rust) is `origin`. The local GitLab project stays as the `gitlab` remote. Push both at checkpoints |
| Installed Rust release | `f0a41d3cae05c21d86d4`, built from `9f4130c`. Rollback `3b5a288d7f9ddbc0b720` links the old system AWS-LC and no longer starts |
| KDE reference | `b5f724f`, clean. No rewrite edits |

On 16 December 2026 a distribution update of `libcrypto-awslc` broke the
installed daemon and client with an undefined symbol. The service restarted
in a loop until 18 December. `.cargo/config.toml` now builds AWS-LC from source
and the installer refuses binaries that link the system copy. After the
reinstall, the service and KRunner shared one PID, the field sat beside
Kickoff, and the CLI and UI pipe both found and then rejected a removed
non-ASCII test file.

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

Storage locations are implemented and tested (see [PARITY.md](PARITY.md)).
The source scan maps **99 of 179 HTTP routes, 18 of 29 CLI groups and 56 of
216 tool names**. Sway is not installed on the development machine, so the
desktop smoke's Sway part cannot run there. Its 22 QML checks pass.

## Remaining product work

- Keep the native Wayland constraint. Prioritize Plasma and GNOME, use Sway
  to expose KDE assumptions, then test COSMIC and Hyprland. Check panel
  integration, shortcuts, focus and window controls separately. Do not add X11.
- Match each KDE screen in the same synthetic state. Preserve shared search,
  Native mode, mascot accents, keyboard behavior, focus, contrast and nested
  forms. Current Plasma comparisons and Sway tests cover only part of the
  desktop matrix.
- Major gaps include selection and Fix, desktop context, screenshots and
  typing consent, voice input and read-aloud, offline library, pictures and
  photos, routines, mail and local service setup, office, home automation and
  many desktop and file tools. Use the inventory and the source scan for the
  complete list. Keep tool permissions, Local Only and explicit confirmation
  in both chat and external tool access.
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
