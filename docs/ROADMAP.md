# Happy Bot rewrite roadmap

**The Rust preview is in use on Plasma.** The [capability table](CAPABILITIES.md)
distinguishes working paths, tests with simulated services, live checks and outstanding
verification. The [porting inventory](PORTING-INVENTORY.md) tracks entry points.
[Parity checkpoints](PARITY.md) and the [December handoff](HANDOFF.md) preserve
earlier results.

This plan follows [the six stages in the architecture](ARCHITECTURE.md#port-order) and the
[KDE product decisions](kde/DECISIONS.md).
The [original review](REVIEW.md), [inventory](PORTING-INVENTORY.md) and
[verification record](VERIFICATION.md) preserve the starting point at `4024ce6`.
No desktop has passed the release gate.

## Definition of a replacement

A person installs Happy Bot once and follows one setup flow. They choose their own model,
existing file index and web search tool. They can skip features, test a choice before saving it,
change it later and keep searching locally when a provider is unavailable. No hard-coded provider,
machine path, new mandatory index or separately assembled services.

On Plasma the field stays beside the launcher. On other desktops the same assistant needs a
reliable entry point through the application menu, with a shortcut and tray integration where
available. One Rust session service owns the data and authorization rules. A minimal Plasma
integration may handle panel geometry, input and focus. Search, settings, routing and action
logic belong in the shared implementation. The final product must work without the old Python
daemon or a sibling source checkout.

A release must preserve private data, approval choices and rollback. Every reference workflow
needs a passing test, an explicit capability limit on that desktop, or an agreed change in scope.
A missing platform feature must leave the rest of the assistant usable. Windows was planned after
Linux acceptance. Ken chose to start it on 22 December 2026, and the [Windows port](WINDOWS.md)
runs beside the open Linux items. Apple platforms are outside the current target.

**The KDE interface is the visual reference.** As each screen returns, compare it with the
matching KDE screen using the same fixture, window size, scale and appearance. Match layout,
artwork, text, spacing, navigation, focus and interaction states. Include the panel, finder,
home, floating shortcut, conversations, setup, settings, approvals and nested dialogs. Check
Native and at least one non-default mascot, including live changes. Keep shared screens usable
without KDE libraries. Record any differences and missing controls before calling a screen done.

## Work sequence

| Stage | Development status | Exit evidence |
|---|---|---|
| 1. Session and settings | Read path verified on synthetic profiles | Reliable private discovery and compatible read-only adoption of existing configuration |
| 2. Instant search and open | Working development build | File opens from a real input field without starting an assistant turn |
| 3. Configured assistant | Chat and tools run with configured providers. See the provider tests and billing limits | A configured model and tools stream, cancel, ask, remember and respect privacy and cost limits |
| 4. Desktop actions | Tested primarily with simulated devices and services | Authorized changes independently verified in throwaway desktops |
| 5. Features and shared application | Shared UI and optional workflows run in test profiles. Live account and desktop checks remain | One complete setup, app and Plasma experience with optional integrations |
| 6. Distribution and migration | User-local installation and rollback exercised on Plasma and in isolated profiles | Clean install, upgrade and rollback pass on the supported Linux matrix, then native Windows work |

### Stage 1. Session and settings

The read path is ready for instant search. The [finding tracker](SEARCH.md#review-follow-up)
records intentional differences and remaining checks.

- [x] Compare redacted settings and health to both Python baselines, including large document
  limits, stale profiles, duplicate legacy instructions, nullable accounts and unchanged files.
- [x] Distinguish missing settings from rejected ones. Invalid settings permit recovery only.
  Keep the source intact, report a safe reason and block settings, searches and actions.
- [x] Preserve valid costs in partially corrupt ledgers. Mark a capped model unavailable if its
  own cost is unknown. Check precision, nonregular inputs, timeout, shutdown and restart.
- [x] Use common private discovery from the CLI, app and panel. Exercise high UIDs, an occupied
  port, no service manager, a custom runtime, stale files, concurrent starts and daemon restart.
- [x] Cover the R8 validation cases and add a second baseline for KDE `82f87f3`. Keep `5339645`
  reproducible. Include both in the CI definition.
- [x] Distinguish a configured service from an eligible one. Health never probes an index,
  calls a provider, starts a tool server or changes the settings file.

### Stage 2. Search and open

- [x] Implement the read-only `file_search` role for stdio and HTTP MCP with configured
  arguments, eligibility checks, Local Only, bounded requests and stale-reply handling.
- [x] Use existing Baloo and plocate indexes. Allow a bounded home-folder walk only when
  explicitly configured. Keep embeddings optional. Exercise an unavailable index and a miss.
- [x] Expose `/search`, `/quick`, `/quick/recent`, `/open` and `/quick/activate` and CLI
  `search` and `open`. Check identities, revalidate paths and keep file requests out of a shell.
- [x] Share the search controls between the Plasma panel and the standalone Wayland window.
  Test horizontal and vertical panels, keyboard and pointer selection, a late result, fast Enter,
  a deleted file, appearance changes, an invalid profile and daemon restart.
- [x] Open the selected synthetic tax-return PDF through a real viewer and verify the exact
  path and page count. Separately count connections at the configured model during search.
- [x] Restore the KDE panel field, mascot and Native icon, compact grouped results, recent
  chips, selected-result actions and the separate Ask row. Compare both panels on the
  same data. Check Escape in the menu separately from Escape in the field.
- [x] Restore calculator answers, conversion, opted-in site suggestions, recents, removal and
  the corresponding Home, panel and finder interactions. Exercise the Wayland clipboard.
- [x] Share the configured index, clipboard results and explicit Ask with KRunner. Check
  sender identity, expired results and duplicate activation on a private session bus.
- [x] Add the optional document index, model download integrity, controls, matching,
  stale document checks and an offline fixture for both Potion models.
- [ ] Finish the remaining finder sources. Repeat installed-session checks in the
  [Wayland matrix](WAYLAND.md).

**Keyboard decision.** Enter opens the selected result, initially the first match. Down and
Enter open the second of two matches. An empty query requires deliberate selection of a recent
file. A miss or failure never sends a query to a model. The user must choose Ask.
That action starts an explicit assistant request.

### Stage 3. Restore the assistant and its data

**First checkpoint.** Choose Ask explicitly in the existing interface, see a streamed answer
from the configured model and stop it while search remains usable. Verify with a deterministic
local provider, including a denied outbound request, a spending limit and a disconnected
client. Keep ordinary search free of model calls. Track history, tools and setup separately.

- [ ] Implement the configured provider adapters, model discovery, compatibility tests, manual
  order, routing profiles, vision and context limits, Local Only, optional handoff, streaming
  usage and cache prices. Exercise compatible chat, Responses and Anthropic Messages with
  deterministic providers. Keep actual external calls opt-in.
- [x] Implement `POST /ask`, streaming events, `/cancel` and `/approve`. Accept control requests
  while streaming.
- [ ] Complete coverage of disconnects, concurrent clients, retries, cancellation during a tool call,
  duplicate actions, plan confirmation, time stamps, choices, suggestions and source citations.
- [x] Extend MCP with discovery, catalog, role configuration, on-demand tools and tool
  serving. Test a configured web search and Local Only refusal.
- [ ] Finish plugin support and verify cited answers. Distinguish untrusted tool output from instructions.
- [ ] Implement approved settings writes with a separate private storage format and redacted
  projection. Reopen copied chats, facts, attachments, per-turn timestamps, spending and model
  aliases. Preserve `0600` files, private directories, pinned history, retention and opt-out.
- [ ] Specify which clients may run unattended. Keep risk classification independent of the model,
  do not infer consent from the absence of a prompt, and preserve audit and cancellation paths.
  Resolve the reference policy conflict in [R12](REVIEW.md) before enabling real actions.

**Exit evidence.** A user can select a model, obtain a cited answer, cancel, decline an action,
resume a private conversation and verify limits after restart. The app, panel and CLI agree on
the result. No secrets appear in responses, errors, logs or exports.

### Stage 4. Restore actions one capability at a time

- [ ] Replace the first-match executable check with operation-specific adapters for the active
  session. Track available, unavailable, denied and temporarily disconnected states. Recheck after
  service, permission or display changes. Retain all suitable package backends.
- [x] Implement the checklist, notes, persistent reminders and undo for supported edits. Add
  DAV calendars and contacts, calendar changes with version checks and world clocks.
- [x] Connect Quick Settings to per-session adapters. Exercise stale state, confirmation
  and unsupported controls. Add model-specific thermal policy and process identity checks.
- [ ] Port further file and document operations, software discovery, package actions, developer tools,
  shell classification, timers, routines and the remaining audit and undo operations. Require a complete
  preview for multi-file operations. Keep privileged actions behind an external broker.
- [ ] Add clipboard, selection, notifications, audio, media, power, screens, network, Bluetooth,
  autostart and hardware readback. Add window and workspace control, browser actions, AT-SPI,
  permissioned capture and input. Test password privacy, stale window references and loss of focus.
- [x] Make installed applications usable by the assistant the way the Craft suite is.
  Applications whose own command line serves tools (`<app>-cli mcp`) are found from the
  application menu, added together from Settings, and keep their document open between steps.
  Other applications get the same two steps, list the commands and run one by name, from
  their menus and the actions KDE and GTK applications publish. Neither moves the pointer,
  opens a menu or takes focus. See
  [the owners](ARCHITECTURE.md#applications-as-tools).
- [ ] Extend that to what it does not reach yet:
  - Work in the Craft window the user already has open. Today a step edits the file in a
    separate session, because the switch that shares a window belongs to ArtCraft Launcher.
  - Give a model with vision the pictures an application returns, such as a rendered slide.
  - Applications that publish neither menus nor actions: most Electron and some GNOME ones.
    They still need `ui_snapshot` and the keyboard.
  - Check a Flatpak application's tool server on a real installation.
- [ ] Keep Plasma panel operations, KWin scripts, KDE Connect and other desktop-specific behavior
  behind capability checks. Provide an equivalent where the desktop supports it and a clear
  explanation elsewhere. Never claim success from a helper's exit code alone.

**Exit evidence.** Verify a requested effect and absence of unrelated changes. Include denial,
rollback, interruption and a disconnected service. Check display and Wi-Fi actions on disposable
hardware with an independent recovery path. Keep unsafe or unsupported cases marked explicitly.

### Stage 5. Complete the user experience

Status, 19 December 2026: each open item below has a Rust implementation that matches
the original in the visual, wire and side-by-side checks. The items stay open until
they pass on real accounts and desktops, as [How to call a stage complete](#how-to-call-a-stage-complete)
requires. Ken skipped the real mail, Home Assistant and non-Plasma desktop checks on
19 December; GNOME, COSMIC, Hyprland and Sway were run in containers
([Wayland plan](WAYLAND.md)).

- [x] Read the saved Home grid, tile placement and greeting. Open the finder from Home in
  the shared window and from the Plasma logo. Preserve a working Back button. Preview the
  selected appearance while clearly disabling unavailable actions.
- [x] Compare the KDE and Rust file finders and Home after Back using the same file hits,
  eight tiles, input placement, Pip and Native. Run these checks at normal and double
  scale. Keep keyboard search available when the saved field is hidden.
- [ ] Restore the editable Home layout, model picker, conversation drawer, attachment
  and voice buttons, full Quick settings and actions for each tile. Compare the restored
  behavior with the KDE home, pinned popup and floating app independently.
- [ ] Deliver one onboarding flow for fresh and existing accounts. Include test-before-save,
  offline paths, retry and plain-language diagnostics. Preserve export, import and reset boundaries.
- [ ] Complete the shared application and Plasma integration, focus transfer, app activation,
  shortcuts, quick settings, recents, finder pages, task and conversation views, activity,
  approval warnings, floating shortcut and accessible controls. Verify first launch independently
  of display recovery. Include the floating shortcut scenarios in the [architecture](ARCHITECTURE.md).
- [ ] Verify Native mode and non-default mascots across every surface, including loaded controls,
  nested forms, disabled and checked states, focus, legibility, live switching, keyboard-only use,
  touch and screen readers. Run and extend the KDE theme coverage checks.
- [ ] Restore optional document and passage search, offline library, web search and reading,
  browser integration, photo search, image creation and editing, OCR, voice input, speech output,
  hands-free operation, maps, Office, mail, calendar, contacts, phone and home integrations.
- [ ] Restore local engines, provider presets, downloads, hardware-aware setup, draft tuning,
  catalog updates, storage placement, feature service management, diagnostics and recovery.
  Optional services must remain optional in a minimal installation.
- [x] Port the [KDE CPU alert rules](kde/USAGE.md#cpu-temperature-alerts)
  and its synthetic load tests. See [the monitoring record](PARITY.md#system-info-and-thermal-alerts).
  The Wayland session sampler applies the notification switch, recommended, custom and
  ignored modes, notes and offsets.
  Keep uncalibrated readings visible without assigning a universal 90/100 °C alarm. Use each
  channel's own limits, hardware flags and faults. Prefer a die reading among equal sources.
  Never compare AMD `Tctl`, chiplets or board probes to a die limit. With a matching Ryzen AI
  Max 385 or Max+ 395 and a `Tdie` reading without an upper limit, check for one normal
  advisory after a continuous minute **above** 100 °C. Test cooling, sampling gaps, missing
  channels, an unknown model, disabled notifications and immediate device alarms separately.

**Toolkit decision remains open.** Compare Slint with its Qt backend against Qt Quick Controls
and Kirigami backed by Rust. Demonstrate the same launcher, keyboard flow and nested settings
dialog on Plasma and a non-KDE desktop. Compare Native fidelity, accessibility, runtime libraries,
rendering and packaging. Review the distribution terms described in the
[toolkit decision](ARCHITECTURE.md#native-mode-and-the-toolkit-decision) before adoption.

### Stage 6. Ship Linux, then expand

- [x] Install the search preview for the logged-in user. Verify the active service, existing
  index and field beside Kickoff in one [Plasma pilot](INSTALL.md#plasma-pilot). Rehearse
  switching two Rust builds and restoring a failed update in an isolated home.

- [ ] Select supported distribution versions, architectures, desktop sessions, runtime floor and
  delivery format from measured results. *19 December 2026: Ken chose per-distribution
  archives. The daemon and CLI need only the C library, but the UI and the widget's QML
  plugin, loaded inside plasmashell, link the distribution's Qt, which rules out one bundled
  build or a Flatpak. `scripts/package.sh` and the release workflow build Arch, Fedora 44 and
  Debian 13 archives. The distribution versions and runtime floor are still to be measured.* Compare user-local and native packages with a bundled
  option. Verify access to host indexes, D-Bus, approved tools and portals for any sandboxed option.
- [ ] Provide one installation and upgrade flow covering the app, CLI, session service,
  optional Plasma surface, icons, desktop entry, help and dependencies. Support removal without
  silent deletion of user data. Test a user with no administrator privileges. *The installer
  installs from a checkout build or a release archive, and `--uninstall [--purge]` removes
  without deleting conversations or, by default, settings; `tests/install.sh` rehearses both
  as an unprivileged user.*
- [ ] Rehearse backup, exclusive ownership, upgrade, interruption, restoration, downgrade and
  uninstall on consistent copies. Compare conversations, tasks, model files, accounting,
  permissions, index results and SQLite sidecars. Keep a working rollback path.
- [ ] Build a versioned release artifact in a controlled environment. Test the actual artifact
  in each supported session. Publish the tested combinations and feature limitations.
- [ ] Port to Windows 11: paths, startup, discovery, protected commands, native entry points and
  installer first, then desktop actions and accessibility. Run a separate native Windows build,
  migration and acceptance matrix. The [Windows port](WINDOWS.md) tracks its steps and evidence.

## Linux support targets

**Linux desktop support is Wayland-only.** Prioritize Plasma and GNOME, keep Sway in the
development checks to catch KDE assumptions, then test COSMIC and Hyprland. Use the
[Wayland desktop plan](WAYLAND.md) to track the shared search window, panel or launcher,
global shortcuts and window control independently on every compositor. X11 sessions and
Xwayland fallback are out of scope. No desktop has passed the full release gate yet.

| Environment | First representative combinations | What must work or degrade clearly |
|---|---|---|
| Plasma 6 / KWin | Fedora KDE, Kubuntu, openSUSE, Arch or CachyOS | Field beside launcher, anchored popup, keyboard, KWin features, Baloo, panel restart, floating app and display recovery |
| GNOME / Mutter | Ubuntu, Fedora Workstation and Debian | Fresh launch without an extension, setup, shortcut grant and denial, search with no KDE software, open and notifications |
| Sway | A minimal wlroots session, including a host without a systemd user manager | Detect KDE dependencies, missing portals, absent panel, keyboard focus and direct app activation |
| COSMIC / cosmic-comp | Pop!_OS or another COSMIC session | Launcher and panel, shortcuts, scale changes and available window controls |
| Hyprland | A tiling Wayland session with and without a bar | Focus and workspace changes, activation, shortcut conflicts and unavailable window controls |
| Additional desktops | Cinnamon, LXQt, Xfce and MATE only where a usable native Wayland session is available | Desktop menu, file opening, clipboard, focus, missing services and restart |
| Packaging variants | Debian and Ubuntu LTS families, Fedora and an enterprise-compatible RPM family, openSUSE Leap and Tumbleweed, Arch derivatives, an immutable host | Native libraries, runtime paths, service activation, missing helpers, update, migration and rollback |

Prioritize x86-64 first given the evidence available. Add ARM64 build and device checks before
advertising that architecture. Test the oldest targeted runtime and a current one. The original
older-glibc experiment covered the Stage 1 binaries. Repeat it with the final GUI, TLS backend
and native dependencies.

### Portable behavior to verify

| Boundary | Proposed implementation and fallback |
|---|---|
| Entry point | Always install an application-menu entry and support launching the app directly. Check tray availability before use. Negotiate shortcuts where supported and show a usable fallback on denial. See [Qt tray availability](https://doc.qt.io/qt-6/qsystemtrayicon.html) and the [GlobalShortcuts portal](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.GlobalShortcuts.html). |
| Session lifetime | One logged-in user service. Use a user service manager when available, with [XDG login autostart](https://specifications.freedesktop.org/autostart/latest/) or app activation as appropriate. Prevent duplicate ownership. Do not install a boot service. |
| Files and URLs | Prefer session-native launch and the [OpenURI portal](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.OpenURI.html) where available. Use its file method for a local file and the URI method for a web address. Check cancellation and unsupported types. |
| Desktop actions | Detect the running desktop and service interfaces. Probe each operation, handle revocation, and keep search and chat working when an integration is missing. |
| Settings and storage | Use private, absolute [XDG directories](https://specifications.freedesktop.org/basedir/latest/), consistent client discovery and migrated user overrides. Maintain one owner and an explicit rollback plan. |

## How to call a stage complete

1. Fix the build, source revision, scenario data and provider selection. Keep first attempts and
   corrected reruns distinguishable. Verify deterministic transports, validators and UI contracts in CI.
2. Compare the [operation inventory](PORTING-INVENTORY.md). The larger wording matrix measures
   reliability, including model-specific mistakes. Keep the reference's first-run, quick, full,
   measurement and resume evidence separate. Avoid request-specific shortcuts in production.
3. Prove reference actions, no-op controls and incorrect-action controls in a disposable desktop.
   Port the 29 guest cases to the normal client API. Use five attempts per request, with at least
   four independently observed successes for each. Track timing, unwanted changes and failures.
4. Use configured local models first. Keep any billed hosted pass, external handoff and physical
   device checks separate and explicitly authorized. A blocked case stays open.
5. Run packaging, assistive technology, appearance, login, display and rollback checks on the
   declared platform matrix. Repeat on the exact release candidate.

### Scope still open in the reference

The KDE roadmap combines historical decisions, completed phases and future ideas. The
[KDE feature backlog](kde/FEATURES.md)
has separate status markers. Track built behavior separately from future work. In particular,
the Phase 15 web reader with passage-linked answers and two-page comparison has a design,
but the corresponding end-to-end workflow was not found in the inspected routes and UI.
The special first-run model benchmark, later NPU work, publication channels and translations
are recorded as deferred or needing fresh evidence. Keep them visible without claiming parity
from a roadmap heading alone.
