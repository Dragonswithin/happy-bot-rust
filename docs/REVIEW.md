# Happy Bot rewrite review · 12 December 2026

> Happy Bot KDE was deleted on 2026-12-21. Commands below that name `../happy-bot-kde`,
> `tests/wire`, `tests/visual` or `tests/regenerate_fixtures.py` are a historical record and no longer run.

**Historical review of Rust `4024ce6`.** See the [current status and finding tracker](SEARCH.md#review-follow-up)
for fixes, remaining work and test results. The subsequent build can search and open files
in the shared Wayland window and Plasma panel. The full KDE application is still needed.

At the reviewed commit the Rust prototype could start a private session daemon and show
its status. It had no field, search or open action. The descriptions and line numbers below
refer to that revision.

This review covers the Rust code and smoke tests at `4024ce6` and the
KDE reference at `82f87f3`.
The two checkpoints include the pending changes from both working trees. The review adds documentation.
The findings below preserve what was observed before implementation.

- [Roadmap and Linux support targets](ROADMAP.md) gives the order of work and the release criteria.
- [Verification record](VERIFICATION.md) distinguishes executed checks, temporary experiments and missing evidence.
- [Porting inventory](PORTING-INVENTORY.md) lists the 179 HTTP operations, 29 client commands,
  216 tool names and 29 guest scenarios to account for.
- [Architecture](ARCHITECTURE.md) records the design, data contracts, toolkit question and direct dependencies.

## Original order of work

1. **Protect existing settings.** Add failing process tests for R1 and R2 first. Correct the document
   limit, sanitize errors, and make a rejected configuration unmistakable to clients. Keep writes,
   inference and retention jobs disabled on a failed load.
2. **Make accounts, storage and shutdown reliable.** Address R3–R6 using copied ledgers, isolated
   session directories and synthetic inputs. Add R7 and R8 to the Python comparison.
3. **Prove the first useful workflow.** Once those reads are trustworthy, connect the configured
   read-only index to an actual field and open a selected file. Test the same request outside Plasma.
   Resolve the Enter behavior in R10 when writing the acceptance tests.

R1–R8 describe current read-path differences and risks. R9–R14 cover product decisions, reference
behavior and missing release evidence. A priority of **P1** means the issue could change privacy,
cost, data handling or access to the app. **P2** means it breaks compatibility, reliability or testing.
A planned feature has an owning stage in the roadmap. Its absence alone is not a regression.

## What worked at the review checkpoint

| Component | Observed behavior | Limit of the evidence |
|---|---|---|
| [Daemon](../crates/daemon/src/session.rs) | Requires `--foreground`. Binds IPv4 loopback, checks host, origin and bearer credentials, returns JSON with cache and length headers, handles SIGINT and SIGTERM. | Only authenticated `GET /health` and `GET /settings` dispatch. The stream/control exercise is compiled for tests only. |
| [Discovery](../crates/daemon/src/runtime.rs) | Locks an owned directory, publishes private token and state files, checks prior owners and preserves replaced files on exit. | Uses Linux `/proc` and a UID-derived default port. Ambiguous prior state deliberately stops startup. |
| [Core settings](../crates/core/src/settings.rs) | Reads v1/v2 JSON once, applies defaults and legacy conversion, ranks model aliases, keeps arbitrary role arguments and masks recognized secrets. | No reload or writer. Editing a copied file while the process ran left the original snapshot active through the next read. See R1–R8. |
| [Linux discovery](../crates/platform/src/linux.rs) | Reports identity, configured UI, folders, terminal candidates, broker metadata and per-model spending flags. | Presence of a role, binary or broker path does not establish that a service works or an action is allowed. |
| [CLI](../crates/cli/src/main.rs) | `happy-bot status` reads discovery files and prints authenticated health with redirects and proxies disabled. | Reads only `/health`. A successful exit can include a settings failure. |
| UI bridge | The KDE component reads the Rust responses. Its floating shortcut recovers from a simulated hide with a hidden host. | The test imports KDE files. Rust ships no panel, setup, shared UI or desktop entry. The packaged first-launch case failed independently in R11. |
| Windows | Workspace type-check for `x86_64-pc-windows-gnu` passed. | Both executables deliberately return failure there. The platform implementation reports no capabilities. No native execution was tested. |

## Code findings at the review checkpoint

References beginning with `KDE` use the reference revision above. Python module paths are relative
to `src/happy_bot/`. QML names are relative to `plasmoid/io.github.dragonswithin.happybot/contents/ui/`.
Treat all example inputs as disposable test data. The [verification record](VERIFICATION.md) describes
the isolation needed before running them.

### R1 · P1 · A supported setting replaces the entire active snapshot with defaults

**Reproduced.** With the following JSON, the reference accepts all fields. Rust reports a document
limit error in `/health.settings_error`. Meanwhile `/settings` returns `ok: true` with `local_only=false`,
`approval_policy="danger"` and `history_days=30`. The CLI exits successfully. The original JSON stayed
unchanged and this daemon has no model, action or history writer.

```json
{
  "semantic_search": { "max_chars": 10000000 },
  "history_days": 0,
  "approval_policy": "everything",
  "agent": { "local_only": true }
}
```

[validation.rs:475–495](../crates/core/src/settings/validation.rs) uses the 5,000,000 character
**default** as the upper bound. KDE `document_text.py:54–55` sets a 50,000,000 ceiling.
`semantic_search.py:83–85` checks it and `MeaningSearch.qml:59–60` offers 10, 20 and 50 million.
All three failed. [settings.rs:69–89](../crates/core/src/settings.rs) falls back on any error and
[lib.rs:83–96](../crates/core/src/lib.rs) always reports a successful settings read. The general fallback
also exists in the reference. The narrower limit causes otherwise valid profiles to reach it.

**Fix and verify.** Accept the full range. Test 9,999, 10,000, 5,000,000, every higher UI choice
and 50,000,001. Compare all unrelated fields and file bytes. Distinguish absent, valid and rejected
settings in the client contract. A rejected file needs an actionable warning, an explicit recovery
path and a guard against default-based writes or actions. Preserve the existing read contract for
older clients where possible. Decide whether to add a strict status option for scripts.

### R2 · P1 · Invalid credential values appear in diagnostics

**Reproduced.** A synthetic numeric `models.demo.api_key` was echoed verbatim in the Serde diagnostic
returned by health. The same happened to a numeric model header. `status` prints the health string.
Use a valid synthetic model with `provider="openai_compatible"`, `base_url="https://example.invalid/v1"`
and `model="demo"`, then replace one credential with a numeric marker. The Python validator names
the field and expected type without including its value. Valid credential strings were masked correctly.

[settings.rs:31–59](../crates/core/src/settings.rs) passes through unspecialized decoder messages.
[schema.rs:8–17](../crates/core/src/schema.rs) only masks recognized fields during serialization.
Secret-bearing structs also derive `Debug`. No logging of those structs was observed. Serializing
`Config` as a future disk format would replace stored secrets with nulls.

**Fix and verify.** Use field-aware errors with safe paths and expected types. Test wrong types in
model, server, voice, picture, photo, mail, DAV and home credentials. Check health, CLI output and
diagnostics for the absence of the marker. Separate the private storage format from the redacted
client response before adding saves. Test preserve, clear, edit and destination-change cases using
KDE `settings.py:760` onward, including server command, environment and header changes.

### R3 · P1 · One malformed ledger entry hides a current spending cap

**Reproduced.** Set a priced synthetic model's input price and monthly cap to 1. Give it current
local-month cost 2. Both daemons mark it unavailable. Add an unrelated prior month with another
model's `cost` set to `"oops"`. Python still marks the capped model unavailable. Rust now omits the
unavailable flag. This affects the picker today. No billable request was made.

[linux.rs:133–163](../crates/platform/src/linux.rs) parses the whole ledger into one typed map and
returns an empty map on error. [lib.rs:103–115](../crates/core/src/lib.rs) treats missing cost as zero.
KDE `spend.py:131–142` looks up the relevant month and alias first.

**Fix and verify.** Isolate parsing by month and model. Distinguish absent accounting from unavailable
or corrupt accounting and surface the latter. Do not authorize a paid request on unknown usage for
a capped model. Test unrelated malformed records, damaged active records, six-decimal boundaries,
month rollover, the feature-file anchor and the original-file precedence rule. Recheck at dispatch.

### R4 · P1 · Path handling can select a different store or session

**Reproduced.** `storage.models="~//Shelf"` resolved to `/Shelf` in Rust and to the test user's
`HOME/Shelf` in KDE. Rust accepted `"."` and `"relative/.."` as empty storage overrides. KDE rejected
them. Rust also rejected a named-user home expansion that Python accepted in the test environment.
[validation.rs:10–31, 255–272](../crates/core/src/settings/validation.rs) joins a possibly absolute
suffix to the home directory and normalizes before checking for an absolute input. See KDE
`download_storage.py:64` onward. No data was moved.

A second probe set `XDG_CONFIG_HOME=conf` and `XDG_RUNTIME_DIR=rundir` in a temporary working
directory. Rust read its relative config and wrote its discovery files there. The data-root helper
uses the same rule. [platform/lib.rs:45–58](../crates/platform/src/lib.rs) and
[platform/linux.rs:16–21](../crates/platform/src/linux.rs) only filter empty paths. The
[XDG Base Directory specification](https://specifications.freedesktop.org/basedir/latest/)
requires absolute values and says to ignore relative ones.

**Fix and verify.** Centralize root resolution for all clients. Validate before normalizing,
preserve home-relative intent and define a compatible policy for named users. Cover repeated
separators, parent components, Unicode paths, unset, empty and relative XDG variables and relocation
anchors. Compare folder resolution in two working directories. Use disposable user namespaces
for fallback tests. Never resolve a test into a live user's runtime or data directory.

### R5 · P2 · A blocked accounting read prevents prompt shutdown

**Reproduced.** In an isolated data root, use a FIFO as `happy-bot/spend.json`. Request health
and hold the writer open without sending data. Settings still returned successfully. After SIGTERM
the process and state file remained for the 1.5-second observation window. Closing the writer
released the health request and the daemon exited cleanly. This also happened with no models.

[daemon/session.rs:77–101, 138–168](../crates/daemon/src/session.rs) schedules blocking discovery
and waits for the server to drain. [platform/linux.rs:133](../crates/platform/src/linux.rs)
unconditionally reads the ledger. [contract.rs:472](../crates/daemon/tests/contract.rs) tests
another request during a stall, then releases the read before teardown. Config and folder reads
also lack explicit size and latency limits.

**Fix and verify.** Skip accounting when no priced model has a cap. Bound file size and in-flight
work, distinguish unsupported file types from supported storage links, and keep stalled filesystems
out of the shutdown path. A request timeout alone can leave a blocking worker running. Test a
stalled input through termination, cleanup, restart and subsequent reads. Give the client an
explicit degraded result when data cannot be read.

### R6 · P2 · The daemon, CLI and panel can disagree about discovery

**Reproduced.** The default port is `19000 + max(uid − 1000, 0)`. It overflows above UID 47,535.
With mapped UID 60,000 startup exited 1. With `--port 0` the same user and CLI succeeded. On UID 1000
a second bind to the default port failed. Without `XDG_RUNTIME_DIR` Rust's CLI and daemon agreed on
the private fallback in a disposable namespace.

[platform/linux.rs:16–25](../crates/platform/src/linux.rs) and KDE `DaemonClient.qml:35–55`
make different assumptions. The widget infers a UID from `/run/user/N`, otherwise assumes 1000,
and derives a port unless configured. Qt chooses its runtime path. The [smoke test](../tests/plasma/smoke.sh)
injects a CLI-discovered URL, bypassing ordinary endpoint discovery. The CLI validates IPv4 loopback
but does not apply the daemon's file and directory checks or require a matching schema, owner,
PID and returned endpoint. KDE's CLI also supports a configurable URL.

**Fix and verify.** Publish a single discoverable endpoint per logged-in user, retain explicit
loopback configuration and teach every client the same rules before changing port defaults.
Validate private files and response identity consistently. Keep refusal of ambiguous ownership.
Test a busy port, two sessions, high UIDs, custom runtime paths, partial publication, restart,
no `/proc` and a real widget with an empty URL setting. Recovery guidance must preserve any
other running instance.

### R7 · P1 · Legacy upgrades can reject valid accounts and remembered instructions

**Reproduced against the new KDE commit.** Each rejected valid input also triggers R1's fallback.

| Input | KDE behavior | Rust behavior and repair |
|---|---|---|
| A model with `routing_profile={"other":"test"}` or stale identity and a stale nonnumeric timing | Ignores obsolete identity, projects supported fields for a current identity | Typed `Profile` rejects unknown fields or invalid timings before checking identity. Validate the identity first, then project supported fields. |
| Suggested instructions followed by two identical `- demo` lines and no facts field | Keeps the original instructions if legacy splitting fails | Rejects the profile. Make legacy extraction reversible. |
| `pim.dav=null` or `pim.mail=null` | Fills the account defaults | Rejects the entire file. Normalize the account before typed decoding. |
| `version=true` or `1.0` | Accepts these through Python's numeric equality | Rejects both. Decide explicitly how to handle these malformed legacy versions, with a clear diagnostic if rejected. |

Compare [schema.rs:633–675](../crates/core/src/schema.rs) and
[validation.rs:114–165, 219–253](../crates/core/src/settings/validation.rs) with KDE
`settings.py:489–506`, `remembered_facts.py:51–61` and `pim_accounts.py:66` onward.
Use both raw legacy JSON and the normalized settings emitted by the reference. Preserve custom
instructions and model order, and verify unrelated values and file bytes after each load.

### R8 · P2 · Validation gaps allow settings that the reference would refuse

**Reproduced.** Rust accepted the following inputs without a settings error. Normalize
and validate them before the corresponding feature can act. The boundary probes in the
[verification record](VERIFICATION.md) give a regression set, including exact examples.

| Area and source | Differences to cover in a table-driven test |
|---|---|
| Object shapes, [schema.rs](../crates/core/src/schema.rs) | Empty arrays accepted in place of objects for agent, personal, UI, voice, storage, photos, pictures, office, PIM, home, semantic search and model routing profile. Explicit nulls accepted for library and remembered facts. Require object-shaped JSON at the boundary, with targeted exceptions for valid legacy nulls. |
| Models and tools, [validation.rs:50–72, 167–253](../crates/core/src/settings/validation.rs) | A thinking level such as `URGENT!`, 301-character routing hint, and multiline or 201-character tool description. Compare KDE `settings.py` server and model validators. |
| Facts, [validation.rs:132–165](../crates/core/src/settings/validation.rs) | `Straße` and `STRASSE`, and plain `Preferred name: Sam` alongside prompted name `Sam`, survive as duplicates. KDE `remembered_facts.py:35–48` compares displayed text using Unicode case folding. |
| Routines, [validation.rs:284–313](../crates/core/src/settings/validation.rs) | Invalid calendar such as `every blue moon`, control characters in watch paths, slashes in drive labels, newlines or oversized network, device and display names. KDE `routines.py:85–147` calls `user_timers.py:63` for calendar checks when `systemd-analyze` is installed. Define portable validation for sessions without it. |
| Appearance, [appearance.rs](../crates/core/src/settings/appearance.rs) | Unknown, duplicate or more than four clock zones, null sound maps, null sound enabled/theme values and null `robot_sounds`. KDE `ui_settings.py` checks them. |
| Website choices, [appearance.rs:7–37](../crates/core/src/settings/appearance.rs) | `https://bad_name.example/` accepted only by Rust. Both accept `https://faß.de/` but KDE stores `fass.de` and Rust `xn--fa-hia.de`. Preserve the user's intended destination during migration. Test deduplication and pin/hide collisions with KDE `web_preferences.py`. |
| Media and home, [validation.rs:338–395](../crates/core/src/settings/validation.rs) | Negative picture price or cap, relative photo library folder, photo/picture URL with port zero, multiline or oversized Home Assistant token. Compare KDE `pictures.py`, `photo_library.py`, `home_assistant.py` and `network.py`. |
| Accounts, [validation.rs:429–474](../crates/core/src/settings/validation.rs) | Malformed DAV URL, relative certificate, invalid mail address, multiline hosts, users, passwords and drafts folder. Match KDE `pim_accounts.py` before connection tests. |
| Collection limits, [settings.rs:183–205](../crates/core/src/settings.rs) and [validation.rs:475–495](../crates/core/src/settings/validation.rs) | Rust accepted 201 distinct valid book names and 33 copies of one absolute document folder with a valid model. KDE `offline_library.py:62, 100` caps the deduplicated book list at 200. KDE `semantic_search.py:85–93` checks the 32-folder limit before deduplication. |

Compare both acceptance and normalized output. For rejected input check useful, stable,
credential-free messages. Do not require identical parser wording when the error conveys the same
information safely. Document intentional incompatibilities explicitly.

## Product and release findings

### R9 · P1 · There is no usable cross-desktop entry point

The four workspace members are the core, platform, daemon and CLI. No application binary,
applet source, installer, desktop file, session unit or autostart entry ships in Rust. Every current
UI test borrows KDE components. The reference launches `plasmawindowed --statusnotifier` in
`launchers/happy-bot-app`. Its service requires `KDE_FULL_SESSION=true` and belongs to
`plasma-workspace.target`. Copying that deployment would leave other desktops without a daemon.

[DesktopPlatform](../crates/platform/src/lib.rs) and
[Native::installed_backend](../crates/platform/src/linux.rs) currently offer one executable name
per capability. This method has no production action caller. It cannot represent both a native
package manager and Flatpak, a running service with no helper on PATH, or a portal that the user
has declined. A machine with KWin installed can be running a different compositor. Detecting
`wpctl` alone cannot imply support for desktop themes. Likewise, `setup.file_search` and
`setup.web_search` say whether a role was configured. They can be true for a disabled or
unsuitable server. The reference health handler has the same semantics.

**Next evidence.** Build a reusable session client and a launchable app usable without Plasma,
a tray, a global shortcut or a particular service manager. Preserve Plasma's inline field.
Report per-operation readiness and denial separately from configured roles, and test changes as
services come and go. Exercise clean login, double launch, logout and relaunch on the
[desktop matrix](ROADMAP.md#linux-support-targets). Resolve the shared toolkit only after a
working Native and mascot comparison. A minimal non-Plasma prototype is recommended early.

### R10 · P1 · The first feature has conflicting keyboard requirements

The [architecture table](ARCHITECTURE.md#parity-evidence) at `4024ce6` and KDE roadmap
lines 57–58 and 2217 describe Down then Enter to open, with plain Enter asking the assistant.
The later KDE decision at lines 2289–2297 and current `main.qml:279–298, 955–987` preselect
the top non-recent hit. Enter waits for the matching search and opens the selected hit. Down
advances selection. The Ask row invokes the assistant. No hits also leave the Ask row selected.
Recent suggestions start unselected. An empty Enter can open setup or the popup. Ordinary chat
and the dedicated finders are distinct surfaces.

`main.qml:318–326` uses 200 ms for ordinary search and 600 ms for the web finder.
`AssistantSession.qml:738–825, 889–898` requests quick and indexed results separately, discards
stale replies, and uses separate activation and open paths. KDE `tool_roles.py:107–126` checks
the read-only role, allowed tools and Local Only. The guest test `gate_cases.py:40–43` checks a
file path in a `GET /search` response. It never presses a key or observes the file opening.

**Recommendation for Stage 2.** Preserve current launcher-first behavior. Confirm the no-hit
fallback and when a typed request may leave the machine before freezing that contract.
Update both specifications together. Test fast Enter, slow and out-of-order replies, user selection
across result merges, Escape, an empty query, no match, Ask, space-containing and Unicode paths,
missing indexes, denied access and keyboard focus. A search must make zero model requests.
Record which application actually opened which file.

### R11 · P1 · The packaged floating shortcut is missing on the first launch tested

**Reproduced in isolated sessions.** On Plasma libraries 6.8.4 and Qt 6.12.1 the exact installed
reference package created a host window but no `happy-bot-button` layer surface on the first run
with an empty Plasma profile. After terminating only the temporary app and launching it again in
the same profile, the layer surface appeared. This repeated with Rivet and Native under headless
Sway and virtual KWin. Virtual KWin reported a rendering limitation, so this observation concerns
surface requests. It does not establish what a physical screen displays.

In a separate diagnostic copy on Sway, the first run reported form factor 0 and
`standalone=false`. The next run reported 4 (Application), a hidden host and a visible floating
window. Both runs received settings from Rust. `main.qml:216, 390–395` activates the floating loader
only in Application mode. This explains the observed branch. The reason Plasma assigned different
form factors still needs confirmation on a full fresh login.

The checked-in KDE fix for a lost display is a different case. `FloatingButton.qml:248–270` makes
the shortcut independent of the hidden host and retries after a usable screen returns.
`tests/plasma/tst_FloatingShortcut.qml` creates that component directly. It passes with the new
reference and fails with the old one. It cannot catch the first-run loader decision.

**Next evidence.** Preserve a clean-profile double-launch test for the full installed entry point.
Verify a usable app on the first start, visible recovery without restarting, one shortcut, correct
focus and no duplicate host. Exercise login, an already running instance, hidden tray, docking,
sleep, hotplug and scale changes. See the [desktop procedure](VERIFICATION.md#desktop-probes).
Do not require users to restart the app to finish first run.

### R12 · P1 · Approval rules must account for who initiated a request

**Source review.** KDE `ask_stream.py:311–313` uses `permissions.effective_policy` on chat turns.
The new off-by-default Skynet setting suppresses ordinary risk-based approval prompts while retaining
the saved policy. The CLI and hands-free paths also post to `/ask`. Their non-interactive protection
relies on declining an approval event (`cli.py`, `hands_free.py:139–160`). If a prompt is suppressed,
that fallback never runs. A routine, background client and foreground user need an explicit trust
model. The connected-tool serving path has its own policy. No unattended real action was attempted.

KDE `tools/rename_list.py:29–31, 78–102` allows 200 pairs but describes at most four by name.
`AssistantSession.qml:1311–1320` passes the summary to the approval entry and
`TranscriptEntry.qml:417–429` elides after six lines. A person cannot review the entire mapping
from this card. The reference rechecks the list and reports partial progress. Preserve those
properties and provide a scrollable, complete preview including source and destination paths.

The reference also describes password-requiring commands in a visible terminal
(`tools/shell.py:35–60`). The Rust project requires a separate privileged broker. Broker presence
or an elevated group membership is information only.

**Next evidence.** Before implementing actions, specify the initiating surface, consent, risk,
dry run, session grants, cancellation and audit rules. Test each policy for panel, app, CLI
with and without a terminal, routine, voice and external tool client. Use synthetic side effects.
Test denial and cancellation before any change, multiple individual moves, a 200-row plan, a
conflict after approval, partial completion and undo. Keep privileged authorization external.

### R13 · P1 · Safe adoption and rollback have no end-to-end proof

Rust reads a config and a spending ledger. There is no conversation, task, model storage,
document index or settings migration engine. The current reference writes time-stamped user
messages, supports cached model usage and has movable feature locations. File presence alone
is insufficient to establish that an import succeeded.

**Before enabling any writer**, use copied layouts and compare post-restart behavior. Follow
KDE `conversation_archive.py`, `conversation.py`, `settings.py`, `feature_locations.py`,
`semantic_search.py` and `spend.py`, together with the
[adoption rules](ARCHITECTURE.md#adoption-of-existing-data).

- Preserve conversation IDs, ordering, legacy unknown times, attachments, private modes and pins.
  Cover expiry boundaries, no expiry for pins under positive retention, and the special destructive
  behavior of zero days on disposable copies only. A failed config load must never select retention.
- Preserve model aliases, roles, account boundaries, prompt cache prices, per-model spending,
  managed downloads, custom paths, symbolic links and unavailable volumes. Discovering existing
  data must not trigger a download, move or reindex.
- Verify consistent SQLite copies, sidecars, schema and scope hashes, item identities and ranked
  search results. Account for pending reminders, timers, notes, task IDs and undo records.
- Demonstrate an interrupted upgrade, restart and rollback with a single active writer. Preserve
  the older installation's data until the replacement passes the same user workflows.

### R14 · P2 · Green tests currently overstate the scope of compatibility

The [GitHub workflow](../.github/workflows/check.yml) and the matching [GitLab jobs](../.gitlab-ci.yml) run formatting, Clippy, Linux tests and a Windows target check.
No job regenerates the Python comparison, builds an installable artifact, runs the Plasma script,
launches the actual app or exercises another desktop. [contract.rs:158–233](../crates/daemon/tests/contract.rs)
adjusts fields between two generations of fixtures. All 12 historical file hashes now match the
new KDE commit. Keep the old Python snapshot reproducible and add a second explicit baseline
for the latest package and providers. The read-only smoke depends on the newer widget.

The smoke script fixes the Qt runner at `/usr/lib/qt6/bin/qmltestrunner` and assumes debug binaries
in `target/debug`. Linux process tests use external `id`, `date`, `kill` and `mkfifo` utilities.
Minimal systems exposed the missing `kill` dependency. The [verification matrix](VERIFICATION.md)
also showed a host-linked binary failing on two older glibc environments while a build linked
on an older system ran in all twelve.

**Next evidence.** Add reproducible locked build, fixture regeneration, configurable Qt discovery,
private-session component and packaged startup jobs. Check required build/test utilities explicitly.
Test one actual release artifact against the declared runtime floor, plus distro-native builds.
Record skipped desktop or hardware scenarios separately. A passing inventory says the cases are
mapped. Only observed outcomes can close the guest and hardware checks.
