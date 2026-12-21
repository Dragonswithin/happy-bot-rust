# Rewrite verification · 12 December 2026

> Happy Bot KDE was deleted on 2026-12-21. Commands below that name `../happy-bot-kde`,
> `tests/wire`, `tests/visual` or `tests/regenerate_fixtures.py` are a historical record and no longer run.

This record covers the [original review](REVIEW.md) at `4024ce6`. See the
[subsequent search and build results](SEARCH.md#verification) and [Wayland tests](WAYLAND.md)
for the current prototype. The [roadmap](ROADMAP.md) describes release acceptance. All input data was synthetic. Tests used private copies, disposable HOME and XDG
directories, and the reference `scripts/test_session.sh` for graphical sessions. Package and service
checks targeted temporary layouts. The live Python daemon, widget, user units and user data were
left alone. No real model, external account, paid inference or user index was exercised.

## Revisions

| Checkpoint | Git commit |
|---|---|
| Rust before the pending smoke changes | `e6fcf1c5155663b866e79362eac9d7228fd6bb97` |
| Rust with the reviewed smoke changes, before the review documents | `4024ce67a5b6f003826d44b2e56688405dfc62ed` |
| KDE pinned Python reference | `533964562a3097875a1f2b68d3f54aa0d8f5198a` |
| KDE including the pending work | `82f87f383e1e76928f44fd1be10903361851c947` |

The Rust executable sources were unchanged between the two Rust checkpoints. All 77 pending
reference files and the four pending rewrite files matched their pre-commit SHA-256 checksums at
the corresponding checkpoints. The reference changes include the floating shortcut, model tuning,
spoken text, accessibility and window handling, request timestamps, Anthropic Messages and cache
accounting, batch rename, follow-up choices, Skynet setting and warning, and assistant tests.

## Standard checks

CachyOS x86-64, kernel `7.3.8-1-cachyos`, Rust stable 1.99.1, Python 3.14.10, Plasma workspace,
KWin and LayerShellQt 6.8.4, Qt 6.12.1. Run in disposable checkouts with the new reference as
the sibling directory. The fixture generator creates a detached worktree in the supplied clone.
Use a clone that includes both reference commits.

```sh
cargo fmt --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --locked
cargo build --workspace --release --locked
cargo check --workspace --locked --target x86_64-pc-windows-gnu
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked
python3 tests/regenerate_fixtures.py ../happy-bot-kde --check
tests/plasma/smoke.sh ../happy-bot-kde
```

All passed with the new reference. The Windows check did not link or execute a Windows program.

| Rust tests | What they prove |
|---|---|
| 18 Linux process tests | Authenticated reads, clean and historical fixtures, 19 semantic error cases, malformed input, arbitrary tool arguments, request rejection, content length, discovery lifecycle, blocked ledger concurrency and file preservation |
| 1 core unit test | Literal endpoint privacy classification without resolving hostnames |
| 1 daemon unit test | A synthetic control request can finish between streamed response frames. Neither test-only route is a production endpoint. |
| No dedicated CLI or platform unit tests | CLI and Linux behavior have some indirect and manual coverage. Broaden failure and non-default environment tests. |

### Reference version matters

| Rust smoke | KDE 5339645 | KDE 82f87f3 |
|---|---|---|
| Original `e6fcf1c` | Read case passed | Read case passed |
| Updated `4024ce6` | Read passed, hidden-host recovery failed at `visible` | Both cases passed |

The six passes reported by the updated Qt runner include setup and teardown for two test functions.
The harness loads the real token reader and daemon client, injects an ephemeral URL, and simulates
surface loss with a docked Rivet shortcut. It does not run the full panel or disconnect a monitor.

[The manifest](../tests/reference/source.json) verifies 230 file hashes against the pinned commit.
The regeneration check recreates five handler results and validates 19 negative cases. Cargo uses
the saved JSON without executing Python. The [historical suite](../crates/daemon/tests/fixtures/REFERENCE.md)
adds five original cases with newer fields. Its 12 recorded source hashes all match `82f87f3`.
The Rust comparator normalizes runtime identity, removes the absent Skynet fields from the older
contract, uses the controlled discovery values for both generations and overlays historical health
fields. Retain the distinction when updating fixtures.

### KDE reference checks

| Check | Observed result |
|---|---|
| Python compilation, Python launchers and Bash syntax | Passed with the appropriate interpreter per file |
| User service file verification | `systemd-analyze --user verify` passed with the launcher staged in a temporary home. No service was activated. |
| `python3 -m unittest discover -s tests` | 1,585 passed, including real GTK and Qt accessibility fixtures in a private session |
| `python3 -m unittest discover -s tests -p test_theme_coverage.py` | Passed |
| Offscreen Qt suite, software rendering, private D-Bus | 473 passed including setup, teardown and 343 test invocations. Zero failed or skipped. |
| Qt 6 `qmllint` over the widget UI | Exit 0 with 1,605 warnings. 1,485 unqualified lookups and 102 missing-property warnings dominate. Triage with the actual runtime context. |
| `python3 scripts/test_assistant.py inventory --json` | 216 operations, 436 tasks, 32 areas and 1,308 wordings. No unmapped operation or inventory error. |

The Qt test run emitted 60 warnings. Examples include undefined bindings at
`ConfigKeyboardShortcuts.qml:33`, `DownloadFolder.qml:61`, `OnlineModelChooser.qml:175` and
`SimpleChatSetup.qml:30`, and a null error at `DaemonSettings.qml:80`. Separate incomplete test
fixtures from real startup errors before suppressing anything. Offscreen window-system, portal,
translation-domain and layer-shell warnings also limit what this run proves.

**Environment sensitivity.** An initial minimal sandbox hid Git metadata and launchers and set
`NoNewPrivileges`, changing the shell test path. The private accessibility bus also expected an
unavailable journal socket. The passing run used a disposable Git clone with staged launchers,
a mapped user, private mount, network and PID namespaces, loopback only, temporary home and runtime,
`ATSPI_DBUS_IMPLEMENTATION=dbus-daemon` and a temporary copy of KWin without file capabilities.
The suite passed normally and again with the settings collector confined to the test runner.
A preliminary collector without a main guard interfered with the accessibility worker. Discard that
instrumented run. No product code was changed to get a pass.

## Linux process matrix

**The same AlmaLinux 8 linked debug and release daemon and CLI ran in all 12 x86-64 userlands.**
The CachyOS builds ran in ten. Both host release binaries required `GLIBC_2.34` and the loader
rejected them on AlmaLinux 8 and Debian 11. Building from the same Rust source against older
libraries removed that barrier in this sample. Choose a deliberate runtime floor and repeat with
the eventual GUI, native libraries and actual packages.

| Userland | glibc | Host build | AlmaLinux 8 build | Separate in-image Rust build and tests |
|---|---|---|---|---|
| AlmaLinux 8.10 minimal | 2.28 | Loader failed | Pass | Pass, GCC 8.5 |
| Debian 11 slim | 2.31 | Loader failed | Pass | Pass, GCC 10.2 |
| AlmaLinux 9.9 minimal | 2.34 | Pass | Pass | — |
| Ubuntu 22.04.5 | 2.35 | Pass | Pass | Pass, GCC 11.4 |
| Debian 12 slim | 2.36 | Pass | Pass | Pass, GCC 12.2 |
| Ubuntu 24.04.5 | 2.39 | Pass | Pass | — |
| openSUSE Leap 16.0 | 2.40 | Pass | Pass | — |
| Debian 13 slim | 2.41 | Pass | Pass | — |
| Fedora 44 minimal | 2.43 | Pass | Pass | Pass, GCC 16.2 |
| Ubuntu 26.04.1 | 2.43 | Pass | Pass | — |
| Arch Linux base | 2.44 | Pass | Pass | — |
| openSUSE Tumbleweed | 2.44 | Pass | Pass | — |

**Method.** Extract each verified amd64 OCI image into a private tree. Start a separate Bubblewrap
namespace with read-only root, private process and network namespaces, disposable `/tmp` and `/run`,
and no desktop services. Bind the same binaries and precompiled Linux tests at their build paths.
All userlands share the host kernel. A dash means that a separate build was not run.

1. Give the daemon private absolute XDG directories and a synthetic config with 12-day retention,
   Rivet, Local Only, an online example model and a fake credential. Start with `--foreground --port 0`.
2. Check discovery, `happy-bot status`, the schema, mascot and unavailable model. Authenticate
   `GET /settings`. Assert the retention, a null key and absence of the credential marker.
3. Send SIGTERM, wait for a successful exit and verify removal of state and token. Repeat for
   both profiles. Run all 20 precompiled Rust tests. The minimal AlmaLinux and Debian slim roots
   lacked an external `kill`. Only the tests used a wrapper around Bash's builtin in those roots.
   The runtime checks used the unchanged binaries. Some older loaders warned about a weak glibc
   symbol in a host test executable. Required symbol failures are recorded separately above.
4. For the five independent source builds, provide the same stable toolchain and offline locked
   Cargo cache, distro GCC, headers and linker, and the external test utilities. Use separate
   writable targets. Run `cargo build --workspace --locked --offline` and
   `cargo test --workspace --locked --offline`. All 20 tests passed in each. AlmaLinux 8 needed
   the external `kill` from util-linux after two teardown failures. Build the portable test artifact
   with `cargo build --release --workspace --locked --offline` in that environment.

<details>
<summary>Image identities for repeating the measurements</summary>

These are platform manifest SHA-256 values. The tags can move.

| Image | amd64 manifest SHA-256 |
|---|---|
| `registry-1.docker.io/library/almalinux:8-minimal` | `e0fc91b1fb11c8f45f62cfd917ae8ab6f8cba4f7d8f762ec500b026db056dd75` |
| `registry-1.docker.io/library/almalinux:9-minimal` | `9e471b79649f4892cf7614652aefca33904523da2f2f4d34f8fdbe1c10ae43e4` |
| `registry-1.docker.io/library/archlinux:base` | `0324bd70c1c4b19f8fbaf4e3e288445ca85fda2b511567e8696e6c395e6c6917` |
| `registry-1.docker.io/library/debian:11-slim` | `70509c95d1857a3704c0a5d92ee2e0adac95f612a9386889d70760bfd7c1ebba` |
| `registry-1.docker.io/library/debian:12-slim` | `311f7a192fd9a92b165a86b32fa3aae9005b11849bfb1db2d4fd784559ee464f` |
| `registry-1.docker.io/library/debian:13-slim` | `ab3b3c8c5159eebfca4376430132d53c4d425f869c765ecbe47177a030da575d` |
| `registry.fedoraproject.org/fedora-minimal:44` | `8098bdab8219281d441dd068242f162d45357c3173794eafb22a71202b4337b4` |
| `registry.opensuse.org/opensuse/leap:16.0` | `f231c3558dd7a29688b10aea717757f970fe3839ffce2b310f78d1c4350738ae` |
| `registry.opensuse.org/opensuse/tumbleweed:latest` | `e73e746efcf4f35c5ed24811bb4847e455bc17ba2fed1de33204ff6318533d97` |
| `registry-1.docker.io/library/ubuntu:22.04` | `b682e31336cc8e0a73ed91ab32b7a95e32591c5ff09994490a20accf9b3600f9` |
| `registry-1.docker.io/library/ubuntu:24.04` | `b7521181b30c566b297c6b60a0a59124213353c05552c67c76285ffef2866486` |
| `registry-1.docker.io/library/ubuntu:26.04` | `59ece4bf6b7ecc5850550e13c2703fd252715fa4b0108bddb402651f68274c4c` |

</details>

This measures process compatibility, including runtime discovery, JSON, authentication and cleanup.
No independent kernel, installer, login target, real desktop service, ARM64, musl or graphics
compatibility follows from a row in this table.

## Settings comparisons

These were one-off diagnostic experiments. The standard suite does not yet contain the full inputs.
Use the cases in [R1–R8](REVIEW.md) to add permanent regression coverage.

**Reference inputs.** In the private reference test run, collect distinct JSON-serializable arguments
to `settings.validate_settings` during test methods, deduplicating by sorted JSON. Replay each in
a fresh private environment. Use the current reference validator and any in-memory reader upgrade,
then compare the redacted settings and idle health with a newly spawned Rust daemon. Ignore process
identity, address and time fields. Compare diagnostics separately. This experiment did not compare
every discovery field, every post-setup side effect or a physical service.

| Outcome for the 289 captured inputs | Count |
|---|---:|
| Both accepted and the compared fields matched | 210 |
| Both rejected with matching text | 42 |
| Both rejected with different diagnostic text | 31 |
| Only Rust accepted | 6 |
| Only the reference accepted | 0 |

The six cases were an invalid tool description, an invalid calendar, three invalid watch paths and
a null event-sound map. Useful reference tests include `test_new_server_settings_default_to_todays_behaviour`,
`test_routines_are_validated`, `test_invalid_watch_path_preserves_settings_and_units` and
`test_invalid_event_edits_are_atomic`. All five historical input examples also matched the current
reference for the compared values. A valid-input mismatch can still lie outside this corpus.

**Additional boundary probes.** Vary one field at a time in defaults and a valid example model,
server, role and routine. Include UI sound subfields and mail/DAV subfields. Try type substitutions,
null, empty containers, duplicates, numeric extremes, whitespace, line breaks and path forms.
Of 1,118 generated trials, 280 were accepted with matching projections, 765 rejected by both,
70 accepted only by Rust and three accepted only by KDE. Those three were version `1.0`,
version `true` and an obsolete routing-profile field. The counts describe generated trials,
including overlapping shapes. They do not estimate how often a user will encounter a defect.

Targeted cases beyond those loops reproduced the high document limits, old instructions, identity
and fact changes, nullable accounts, ledger isolation, website normalization and paths described
in the review. A disabled server or a writable server still set `setup.file_search=true`.
The high-UID, no-runtime, relative-root, occupied-port and stalled-ledger tests used isolated
namespaces. Never unset runtime paths for a daemon on a live desktop just to reproduce a fallback.

## Desktop probes

- Install the reference applet with `kpackagetool6` into a disposable profile and compare its
  contents to the package source. Use `scripts/test_session.sh` inside an isolated namespace.
  Run the Rust daemon on the default local port in that private network with `floating_docked=true`,
  `first_run_skipped=true` and `robot_style="rivet"`. Repeat with `robot_mascot` true and false.
- Launch `plasmawindowed --statusnotifier io.github.dragonswithin.happybot`. Check for the actual
  `happy-bot-button` layer-surface request in the private Wayland trace. Wait eight seconds, stop
  the temporary app and reopen in the same session. Repeat on an empty profile for each combination.
  Both headless Sway 1.10.1 and virtual KWin produced a host on first launch and a layer surface
  only on the next launch. See [R11](REVIEW.md). In a diagnostic copy, Sway reported form factor
  0 on first launch and 4 on the next. A first-launch diagnostic on Xvfb also reported 0.
- Virtual KWin reported no render device. X11-backed nested KWin needed DRI3 that Xvfb did not
  provide. Private sessions also lacked some portal, FUSE, PipeWire and tray services. The normal
  Sway trace provides a separate check of the surface request. A full installed Plasma login,
  physical display recovery and visual rendering remain open.
- A temporary Qt test loaded the real `ConfigAdvanced.qml` against Rust settings in both themes.
  It opened the Skynet warning by keyboard, checked focus and switch state, changed the in-memory
  theme with the warning open, checked the accent change and disabled control, then cancelled
  by keyboard. Both directions passed. No setting was saved. Existing QML tests cover confirmation
  through a fake store. A complete visual contrast and screen-reader audit remains open.

## Unverified at the review checkpoint

There was no Rust search, chat, tool execution, app, installer or migration to exercise. No full
Plasma guest acceptance run, simulated model measurement, authorized hosted pass, external helper,
real account, privileged action, hardware change or native Windows run was attempted. In particular,
the inventory and binary checks leave GNOME, Cinnamon, Xfce, MATE, LXQt and other desktop
support unproven.
