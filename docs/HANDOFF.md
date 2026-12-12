# Happy Bot parity handoff · 12 December 2026

Ken paused development and deployment. Resume only when he asks. Full UI and
feature parity with Happy Bot KDE remains the goal. The Rust build is still a
preview.

## Where things stand

| Location | Revision | State at pause |
| --- | --- | --- |
| Rust `origin/main` | `46dd43b` | Last fully checked, pushed and installed checkpoint |
| Installed Rust release | `3b5a288d7f9ddbc0b720` | Verified after installation. Rollback release `2208d0ebf0843dda0763` |
| Rust local `main` | `8669cec` plus this handoff | Three local implementation commits awaiting full checks, push and installation |
| KDE reference | `b5f724f` | Clean and in sync with its remote. No rewrite edits |
| Unfinished Storage code | `996b6c2e41cfd3767ab772d398621b679506bc95` | Local Git stash based on `8669cec`, including three new source files |

The installation uses `app-io.github.dragonswithin.happybot.rust.service`.
At the last checkpoint KRunner and the service shared a PID. The Plasma search
field was beside the launcher at 198 × 38. Both the CLI and the UI found an
isolated Café filename through Baloo and rejected it after removal. The previous
KDE installation backup is still preserved. Leave the live profile and unrelated
services alone. No new install, push or panel refresh happened during the pause.

## Start the next session here

Read [the project instructions](../AGENTS.md), [architecture](ARCHITECTURE.md)
and `../happy-bot-kde/docs/ROADMAP.md` before planning. See [the checkpoint log](PARITY.md),
[full target](PORTING-INVENTORY.md), [review](REVIEW.md), [roadmap](ROADMAP.md)
and [install instructions](INSTALL.md).

```sh
git status --short --branch
git log --oneline origin/main..HEAD
git -C ../happy-bot-kde status --short --branch
python3 -IB scripts/port-status.py
git stash show --include-untracked --stat 996b6c2e41cfd3767ab772d398621b679506bc95
```

The clean local implementation maps **94 of 179 HTTP routes, 18 of 29 CLI
groups and 56 of 216 tool names**. This is a source scan. A registered name
can still have incomplete behavior. Track each tested workflow separately.
The installed checkpoint mapped 82 routes, 10 CLI groups and 55 tool names.

### Local commits ready for full checkpoint testing

- `b6ab0df` enables project selection in the model tool list and respects the
  file group switch.
- `2b7cd94` restores hardware-aware model suggestions, explicit recommendation
  refresh, verified engine downloads, model pulls, cancellation, installed
  inventory, digest-checked deletion, local engine settings and tuning. Opening
  the engine settings no longer starts it. Setup uses a managed loopback
  engine. [Ollama v0.40.21](https://github.com/ollama/ollama/releases/tag/v0.40.21)
  package pins come from the reference. The new tar and zstd dependencies are
  locked and documented.
- `8669cec` adds diagnostics, model and settings CLI commands, and version 1
  backups with credential redaction, private creation, duplicate protection and
  rollback on failed settings validation. Transfer size is bounded at 128 MiB.
  Conversation text itself may contain private material.

Formatting, workspace Clippy with warnings denied and the debug build passed
during this work. The focused daemon suite passed 44 tests before tuning was
added. The latest KDE assistant smoke run passed 24 QML tests plus private DAV,
search, connected-tool, model management and backup fixtures. The simulated
Ollama and user manager exercised pull cancellation, offline setup, tuning and
stale deletion. The real engine download, fresh unit provisioning, GPU
performance, hosted billing and a complete current workspace test run remain
unverified. Test freshly provisioned services and failure recovery before
claiming parity. Check diagnostics again when typing, routines and the library
are implemented. No test used the user's AI accounts.

### Resume Storage without losing the partial work

The worktree is intentionally left buildable. To resume the in-progress code
on a clean tree, apply the stash by its exact ID and keep it until the new
commit has passed tests. The stash exists only in this checkout.

```sh
git stash apply 996b6c2e41cfd3767ab772d398621b679506bc95
git status --short --untracked-files=all
```

The 11 saved files include early code for destination validation, filesystem
identity, SSD checks, reversible transfers and trusted data-directory links.
This work has **not been compiled or tested**. Applying it introduces two
missing modules. Continue in `crates/daemon/src/linux/storage/`.

1. Implement `relocate.rs` for models, archives, pictures and the shared
   download folder. Coordinate `Session.jobs`, the chat and picture locks,
   active requests, cancellation and progress. Repoint only verified Happy Bot
   helper paths and library reader arguments. Preserve other arguments and
   credentials. Roll back paths, settings and helper state on failure. Exercise
   cross-volume copy, symlinks, destination races, out-of-space and interruption.
2. Implement `features.rs` for feature locations, including fresh folders,
   scheduled moves, cancellation and startup before any store opens. Validate
   volume identity and ownership. Keep private stores out of search, attachments
   and file tools. Preserve SQLite sidecars and the accounting path. Review
   existing data rules before enabling any migration on a real login.
3. Wire the routes in `linux/api.rs` and startup in `linux.rs`. Check
   `storage_routes.py`, `download_storage.py`, `feature_locations.py`,
   `ssd_check.py` and `DownloadFolder.qml` in the reference checkout. Review
   automatic SSD measurements in the wizard. Use disposable storage for tests.
   Verify the status, progress, cancel and failure states in the actual wizard.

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
