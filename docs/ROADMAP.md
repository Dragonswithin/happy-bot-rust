# Happy Bot rewrite roadmap

**Stage 1 is in progress.** The first useful milestone is to type a filename, see matches from an
existing index and open the intended file without a model call. The Rust daemon currently handles
two reads. The KDE project still supplies the application and the behavior to preserve.

This plan follows [the six stages in the architecture](ARCHITECTURE.md#port-order) and the
[KDE product decisions](https://github.com/Dragonswithin/happy-bot-kde/blob/82f87f383e1e76928f44fd1be10903361851c947/docs/ROADMAP.md#decisions).
The work packages, early desktop prototype and test matrix below are recommendations from the
[12 December review](REVIEW.md). The [inventory](PORTING-INVENTORY.md) tracks the whole port.
The [verification record](VERIFICATION.md) describes the current evidence. There is no release
date or supported-desktop claim yet.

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
A missing platform feature must leave the rest of the assistant usable. Windows follows Linux
acceptance. Apple platforms are outside the current target.

## Work sequence

| Stage | State at review | Exit evidence |
|---|---|---|
| 1. Session and settings | In progress | Reliable private discovery and compatible read-only adoption of existing configuration |
| 2. Instant search and open | Planned next user workflow | File opens from a real input field without starting an assistant turn |
| 3. Configured assistant | Planned | A configured model and tools stream, cancel, ask, remember and respect privacy and cost limits |
| 4. Desktop actions | Discovery scaffold only | Authorized changes independently verified in throwaway desktops |
| 5. Features and shared application | KDE reference only | One complete setup, app and Plasma experience with optional integrations |
| 6. Distribution and migration | Early Linux binary experiments only | Clean install, upgrade and rollback pass on the supported Linux matrix, then native Windows work |

### Stage 1. Complete the read path

Use [R1–R8 and R14](REVIEW.md) as the defect list. Keep this first batch independent of the UI decision.

- [ ] Add differential tests for valid settings rejected by Rust. Start with the 10, 20 and 50 million
  document limits, stale model profiles, duplicate legacy bullets and nullable accounts. Check the
  entire redacted response, health, CLI and unchanged original bytes.
- [ ] Separate missing from rejected settings. Remove sensitive values from errors. Define the
  client-visible degraded state and guard against writes and actions during load failure.
- [ ] Recover valid usage in partially corrupt ledgers. Define behavior for a missing or unreadable
  active record, preserve cap precision and test blocked I/O through shutdown and restart.
- [ ] Align folder, storage and XDG resolution. Share validated runtime discovery across clients.
  Exercise large UIDs, port collisions, no systemd, stale and ambiguous publication, and concurrent starts.
- [ ] Close the remaining validator gaps. Retain the old Python fixture baseline. Add an independently
  reproducible second baseline for KDE `82f87f3` and its UI. Run both in CI.
- [ ] Distinguish configured roles from ready services. Reading health must not start a model,
  contact a provider, start a tool server, move a store or modify configuration.

**Ready to proceed** when copied profiles preserve choices, invalid data cannot unlock actions,
known cost and privacy limits survive, and both CLI and desktop clients reconnect after a restart.

### Stage 2. Make the field useful

1. **Search transport.** Implement the search-facing part of Model Context Protocol (MCP) and
   the `file_search` role with the configured server, tool, query field and fixed arguments.
   Check enabled state, read-only classification, allowlist and Local Only. Bound results, timeouts
   and child lifetimes. Cancel or ignore stale searches. Never start inference for a keystroke.
2. **Existing indexes.** Exercise a synthetic MCP index first. Add Baloo and an existing plocate
   database independently. Preserve the explicit simple filename search fallback for people with
   no index. Keep document embeddings opt-in. Return a useful setup state when no source is ready.
3. **Results.** Implement `GET /search`, `GET /quick`, `GET /quick/recent`, `POST /open` and
   `POST /quick/activate` with typed actions, stable identities, deduplication, limits and safe
   paths. Preserve the distinction between file, application, setting, command and Ask rows.
   Expose `search` and `open` through the CLI. Never pass user text to a shell as an opener.
4. **Panel and shared client.** Test the real Plasma input and anchored popup. In parallel with
   feature development, prototype a launchable application on a non-Plasma desktop using the
   same client. This early prototype is proposed to catch focus and platform issues while the
   API is still small. It does not settle the toolkit choice.
5. **Acceptance.** Seed the tax-return PDF scenario along with similar names, non-ASCII paths,
   spaces and a removed result. Observe the exact file opened, focus before and after, and zero
   model calls. Cover fast Enter, selection while results merge, click, keyboard navigation,
   Escape and provider failure. Run without a configured chat model or network connection.

**Decision before finalizing keyboard tests.** The older specification says Enter asks. The newer
launcher behavior preselects the top hit and Enter opens it. The recommendation is to follow
the newer behavior and settle the no-hit fallback explicitly. See [R10](REVIEW.md) for the
separate empty, recent, finder and chat cases.

### Stage 3. Restore the assistant and its data

- [ ] Implement the configured provider adapters, model discovery, compatibility tests, manual
  order, routing profiles, vision and context limits, Local Only, optional handoff, streaming
  usage and cache prices. Exercise compatible chat, Responses and Anthropic Messages with
  deterministic providers. Keep actual external calls opt-in.
- [ ] Implement `POST /ask`, streaming events, `/cancel` and `/approve`. Accept control requests
  while streaming. Cover disconnects, concurrent clients, retries, cancellation during a tool call,
  duplicate actions, plan confirmation, time stamps, choices, suggestions and source citations.
- [ ] Port MCP stdio and HTTP transports, discovery, catalog, role configuration, on-demand tools,
  tool serving and plugin boundaries. Test a configured web search, cited answers and a local
  restriction that blocks outbound requests. Distinguish untrusted tool output from instructions.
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
- [ ] Port file and document operations, software discovery, package actions, developer tools,
  shell classification, notes, tasks, reminders, timers, routines, audit and undo. Require a complete
  preview for multi-file operations. Keep privileged actions behind an external broker.
- [ ] Add clipboard, selection, notifications, audio, media, power, screens, network, Bluetooth,
  autostart and hardware readback. Add window and workspace control, browser actions, AT-SPI,
  permissioned capture and input. Test password privacy, stale window references and loss of focus.
- [ ] Keep Plasma panel operations, KWin scripts, KDE Connect and other desktop-specific behavior
  behind capability checks. Provide an equivalent where the desktop supports it and a clear
  explanation elsewhere. Never claim success from a helper's exit code alone.

**Exit evidence.** Verify a requested effect and absence of unrelated changes. Include denial,
rollback, interruption and a disconnected service. Check display and Wi-Fi actions on disposable
hardware with an independent recovery path. Keep unsafe or unsupported cases marked explicitly.

### Stage 5. Complete the user experience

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
- [ ] Port the [KDE CPU alert rules](https://github.com/Dragonswithin/happy-bot-kde/blob/11cf125968a2257c3f2f70ecffd0edfc561bc50e/docs/USAGE.md#cpu-temperature-alerts)
  and its synthetic load tests. Rust already preserves the notification switch, recommended,
  custom and ignored modes, notes and offsets. It has no background hardware monitor yet.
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

- [ ] Select supported distribution versions, architectures, desktop sessions, runtime floor and
  delivery format from measured results. Compare user-local and native packages with a bundled
  option. Verify access to host indexes, D-Bus, approved tools and portals for any sandboxed option.
- [ ] Provide one installation and upgrade flow covering the app, CLI, session service,
  optional Plasma surface, icons, desktop entry, help and dependencies. Support removal without
  silent deletion of user data. Test a user with no administrator privileges.
- [ ] Rehearse backup, exclusive ownership, upgrade, interruption, restoration, downgrade and
  uninstall on consistent copies. Compare conversations, tasks, model files, accounting,
  permissions, index results and SQLite sidecars. Keep a working rollback path.
- [ ] Build a versioned release artifact in a controlled environment. Test the actual artifact
  in each supported session. Publish the tested combinations and feature limitations.
- [ ] After Linux acceptance, implement Windows paths, startup, discovery, desktop actions,
  accessibility and native entry points. Run a separate native Windows build, migration and
  acceptance matrix. The current cross-target check is a compile guard.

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
advertising that architecture. Test the oldest targeted runtime and a current one. The successful
older-glibc experiment applies to today's small Rust binaries. Repeat it with the final GUI and
native dependencies.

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
[KDE feature backlog](https://github.com/Dragonswithin/happy-bot-kde/blob/82f87f383e1e76928f44fd1be10903361851c947/docs/FEATURES.md)
has separate status markers. Track built behavior separately from future work. In particular,
the Phase 15 web reader with passage-linked answers and two-page comparison has a design,
but the corresponding end-to-end workflow was not found in the inspected routes and UI.
The special first-run model benchmark, later NPU work, publication channels and translations
are recorded as deferred or needing fresh evidence. Keep them visible without claiming parity
from a roadmap heading alone.
