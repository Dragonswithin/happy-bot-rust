# Search build and review follow-up · 12 December 2026

The Rust daemon, CLI, standalone Wayland window and Plasma field now work together for
**instant file search and open**. This is the first usable workflow in the rewrite. A
[user-local preview installer](INSTALL.md) is available for testing. Keep using KDE for
first-run setup, chat, model execution, web answers, persistent history, desktop automation
and hardware monitoring. No one needs to change a running installation to try the tests.

## Try it in isolation

Run the [build and test commands](../README.md#build-and-test) in a disposable environment.
`tests/desktop/smoke.sh ../happy-bot-kde --wayland` creates a private D-Bus session, home
and Sway compositor. It creates sample files and, if available, a temporary plocate database.
It types into the real app, checks the selected file with a recording opener and measures
connections at a local model endpoint. It discards the profile when finished.

For a manual run use a **throwaway Wayland login** with private HOME, XDG directories and
session bus. Keep the reference installation out of this profile. Put the workspace's
`target/debug` first on PATH for both the daemon and the app. The test profile can use the
following `$XDG_CONFIG_HOME/happy-bot/config.json` with an existing plocate index.

```json
{
  "agent": {"local_only": true},
  "ui": {"robot_style": "rivet"},
  "tool_servers": {
    "files": {
      "command": "happy-bot",
      "args": ["file-index-serve", "--index", "locate"],
      "read_only": true
    }
  },
  "roles": {"file_search": {"server": "files", "tool": "find_files"}}
}
```

Use `kde` for Baloo or `folders` for explicit, bounded filename search. These saved KDE
server definitions select Rust adapters directly. The rewrite does not require a Python
process or a second `file-index-serve` service. `HAPPY_BOT_PLOCATE_DB` on the daemon can
point to an absolute path to a synthetic database. There is no automatic crawl after an
index error.

Within that test login, run `happy-bot-daemon --foreground --port 0`. In a second shell
with the same environment, `happy-bot status` shows the selected backend.
`happy-bot search --limit 8 "tax return"` lists hits. `happy-bot open "/absolute/path"`
hands an eligible local path to the test desktop's opener. `happy-bot app` opens the shared
window. The staged desktop file and Plasma package live under `target/debug/desktop/share`.

- Type to search. Enter opens the first match. Up and Down change selection. A late result
  preserves a manual selection. An early Enter waits for both result sources.
- Click a match to open it. Escape clears the search. On a horizontal Plasma panel, clicking
  away also clears the text. A vertical panel uses an icon and a focused search page.
- Empty input shows up to six recently opened files or folders from this daemon session when
  `history_days` is positive. Select a row explicitly. Zero disables recents.
- A miss or a failed index never sends text to a model. Explicit Ask explains that chat is
  unavailable. Ctrl+L focuses search and Ctrl+, opens the appearance preview in the app.
  Theme previews are temporary. No settings editor is connected yet.

## Session and search contracts

- One per-user process publishes `daemon.json` and `token` with mode 0600 under the private
  0700 `$XDG_RUNTIME_DIR/happy-bot` or `/tmp/happy-bot-UID` fallback. Relative XDG roots
  are ignored. An automatic port collision or high UID can select an ephemeral port. A busy
  explicitly requested port fails. Clients check ownership, mode, schema, liveness and reply
  identity. `--url`, `HAPPY_BOT_DAEMON_URL` and the panel's `daemonUrl` can pin the published
  IPv4 loopback URL. The panel's `barWidth` is measured in Plasma grid units.
- Authenticated `GET /health` distinguishes `settings_source` values `defaults`, `file` and
  `invalid`. A missing file uses defaults. Invalid settings yield `status=recovery`, a safe
  diagnostic and a nonzero CLI exit. All other authenticated routes return 503. Correct
  the file and restart the session daemon. A valid `GET /settings` returns a redacted view.
- Health reports whether a role is configured and eligible. `checked=false` means no
  connectivity check was made. Only a search may start the configured file tool. With a
  remote file index and Local Only off, text can go to that index as the user types. **Zero
  model calls does not mean zero index requests.** There is no web or inference fallback.
- `GET /search?q=…&limit=…` uses the saved `file_search` role and limits results to 20.
  External MCP uses the selected tool, query field and fixed arguments. The enabled server
  must be read-only and the tool allowed. Stdio needs bubblewrap. Happy Bot masks its
  private directories, separates credentials from command arguments and disables networking
  in Local Only. The tool can still read other user-accessible files. Configure trusted tools.
  Local Only restricts HTTP to loopback with no proxy or redirects. HTTP supports JSON and
  event-stream responses. The daemon limits concurrent searches, response size and duration.
- `GET /quick` currently offers registered applications, KDE settings entries and six folder
  shortcuts. `GET /quick/recent` returns session recents. `POST /quick/activate` rechecks
  typed actions. `POST /open` rechecks the selected path and the identity supplied by the
  UI. Open uses `xdg-open` or GIO. The default handler may continue after the request
  returns. An accepted launch alone cannot prove that the viewer showed the document.
- Built-in filename search filters hidden and development directories under the home folder.
  Local results exclude Happy Bot's private stores, special files, executable files, desktop
  entries and multiply linked files. This conservative check can exclude legitimate hard
  links. Non-UTF-8 paths are outside this interface. Recheck network mounts and the interval
  between path validation and a viewer opening it before expanding the supported scope.

## Review follow-up

The [original findings](REVIEW.md) refer to Rust `4024ce6`. This table tracks what changed.

| Finding | Current evidence and remaining work |
|---|---|
| R1, R2 | Fixed the document-limit rejection and recovery path. Malformed credentials and unreadable or oversized settings leave bytes intact. Process tests check the diagnostic, blocked routes and corrected restart. |
| R3, R5 | Current-month costs are checked per model with Python-compatible six-place rounding. Missing months or aliases mean new usage. Malformed active costs make affected capped models unavailable. Tests cover pipes, shutdown, restart and healthy reads. Repeat on stalled real mounts before release. |
| R4, R6 | Storage, XDG resolution and session discovery are shared. Tests exercise UIDs 1000 and 60000, four competing starts, occupied ports, malformed state, no `/proc` and no session manager. Check simultaneous logins on installed desktops. |
| R7, R8 | Both Python baselines, migrations and 62 rejected inputs are checked. Rust requires an integer version 1 or 2, even where Python accepts `true` or `1.0`. Calendar checks run in memory. Verify uncommon systemd calendar expressions before enabling timers. |
| R9, R10 | The shared window and keyboard decision are implemented. See the [desktop matrix](WAYLAND.md) for evidence and pending shortcut, panel and window-control checks. Ask is a placeholder until Stage 3. |
| R11 | Fresh-profile KDE shortcut failure reproduced with working virtual rendering. The separate display-recovery component test passes. Keep both tests for the future floating UI. |
| R12 | Open. Define foreground, unattended and external approval boundaries and a complete action preview before enabling assistant tools. Search allows only its configured read-only role and explicit open operations. |
| R13 | Open. The preview installs and rolls back Rust builds. One Plasma pilot used a separate, reversible handover from Python. Automatic migration is pending. Test copied conversations, sidecars, indexes, retention, upgrade and rollback before enabling writes. |
| R14 | The CI definition adds a locked build, both oracles, theme coverage, Sway and a recent Fedora Plasma client check. The scripts ran locally. Remote runner execution, installed release artifacts and the guest acceptance matrix still need evidence. |

## Verification

The development checks below used synthetic data, private runtimes and disposable profiles.
For separate evidence from the installed build see the [Plasma pilot](INSTALL.md#plasma-pilot).
The tested Rust
search changes run through `d759e03`. CI and sensor preference checks followed in `9298d0e`
and `17e8cf2`. The two frozen Python oracles remain at `5339645` and `82f87f3`.
The newer KDE maintenance fix is recorded separately below.

| Linux user space, x86-64 | Qt | Observations |
|---|---|---|
| CachyOS / Arch derivatives | 6.12.1 | Rust stable 1.99.1, debug and release. Plasma 6.8.4, native Sway and the additional desktop probes in the matrix. |
| Debian 12 | 6.4.2 | Built Rust and Qt, passed workspace tests, Qt controls and native Sway search with plocate. Python 3.11 is too old to regenerate the KDE fixtures. |
| Debian 13 | 6.8.2 | Same search checks plus both oracles. The older Plasma 6.3.5 environment could not load the **reference** `ConversationDrawer.qml` due to `Flickable.acceptedButtons`. Check the original widget separately from the Rust app. |
| Ubuntu 24.04 | 6.4.2 | Native build, workspace tests, Qt controls and Sway with plocate passed. |
| Fedora 44 | 6.11.3 | Native build, workspace tests, Qt controls, Sway with plocate and the Plasma 6.8.4 reference smoke passed. |

Distro tests used isolated filesystem trees and the host kernel. They used distro compilers
and Qt libraries, extracted packages and one Rust stable toolchain. Some package scripts
and capabilities were omitted. Headless sessions emitted graphics, account lookup and
unavailable-service warnings. These runs establish build and functional evidence for the
tested combinations only. The [earlier binary matrix](VERIFICATION.md#linux-process-matrix)
predates the GUI and TLS dependency. Recheck the whole shipped artifact on every target.

- The [workspace suite](../crates/daemon/tests/contract.rs) passed 41 Rust tests in total.
  Formatting, Clippy with warnings denied, debug and release builds, rustdoc, desktop-file
  validation and the Windows GNU compile check passed. No Windows build was run natively.
- [Session](../tests/session.sh) and [index](../tests/search.sh) tests require Python 3,
  bubblewrap and user namespaces. Real Baloo and plocate, explicit folder search, synthetic
  stdio, HTTP and SSE passed. Test credentials containing quotes and backslashes, nested
  arguments and bearer tokens are refused before a request. Check the output for skipped
  helpers on machines without them.
- [Desktop checks](../tests/desktop/smoke.sh) need the Qt 6 QML test runner, QtTest,
  D-Bus and the KDE session wrapper. Supply `QMLTESTRUNNER` for nonstandard installations.
  All 14 checks passed with the default and KDE desktop styles. `--wayland` additionally
  needs Sway, swaymsg and wtype. The app survived two daemon restarts and recovery, opened
  only the intended paths and made zero connections to the configured model.
- [Reference checks](../tests/plasma/smoke.sh) also need jq, Plasma, Kirigami and LayerShellQt.
  All six checks passed at both `82f87f3` and `b5f724f`. Fixture comparison needs Python 3.12+,
  Git and a disposable clone. [The CI helper](../tests/ci-desktop.sh) accepts `KDE_REFERENCE`
  for a local mirror. Use `wayland` or `plasma` after building the corresponding targets.
- [KDE CPU alerts](https://github.com/Dragonswithin/happy-bot-kde/blob/11cf125968a2257c3f2f70ecffd0edfc561bc50e/docs/USAGE.md#cpu-temperature-alerts)
  now distinguish cooling control and die readings. The old generic CPU fallback caused
  alerts under load. The KDE suite passed in two runs, 1,588 tests in a network-isolated
  namespace and two precheck tests in a separate temporary session where the process did
  not have `NoNewPrivileges` set. The initial run also lacked a launcher in the guest home.
  The two focused QML suites passed 36 checks. Rust currently preserves these preferences.
  The [monitoring work](ROADMAP.md#stage-5-complete-the-user-experience) carries the behavior
  forward. No CPU stress test or live hardware measurement was made.

The next feature is [configured assistant execution](ROADMAP.md#stage-3-restore-the-assistant-and-its-data).
Keep file search independent of chat. Begin with deterministic providers and explicit Ask,
then verify cancellation, approvals, Local Only, spending and history before real model calls.
