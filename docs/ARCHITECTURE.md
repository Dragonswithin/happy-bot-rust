# Happy Bot on Linux and Windows

The session read path and first instant-search workflow run today. See the
[search guide and evidence](SEARCH.md) for the current boundary, the
[roadmap](ROADMAP.md) for work in order and the [original review](REVIEW.md)
for the issues that led to these decisions.

One desktop-session daemon owns the user's configuration and exposes authenticated HTTP on IPv4 loopback. The panel, application and CLI are clients. Model aliases, endpoints and tools belong to the user's settings. Reading status never starts an engine, contacts a provider, starts an MCP child or modifies settings.

The same daemon also runs without a desktop, as `happy-bot-daemon --foreground --always-on` ([install](INSTALL.md#a-small-computer-that-is-always-on)). It is then started by the user's own service manager from the computer's start, for a user with lingering, and is still one user's service on loopback with the same private runtime directory. `session/always_on.rs` holds the mode. With it the session starts nothing that watches or serves a desktop, tells a paired phone `desktop: false`, answers what needs a screen with one plain sentence ([PHONE.md](PHONE.md#without-a-desktop)), offers a model no tool that needs a desktop (`tools/desktop_only.rs`) and declines at once what the asking phone may not approve. Reminders and hardware alerts go to paired phones, because the computer shows and plays nothing. The CLI is the way to set it up.

## Interface

The Linux UI requires native Wayland. One application window serves Plasma, GNOME, Sway, COSMIC
and Hyprland. Prioritize Plasma and GNOME. Exercise Sway throughout development, then verify
COSMIC and Hyprland separately. The [desktop test plan](WAYLAND.md) tracks panel or launcher
integration, shortcuts and window control per compositor. Keep these adapters optional and
the session service independent of display access.

The development build stages one Qt Quick UI for the shared window and the Plasma 6 applet.
The applet handles inline focus and an anchored popup on a horizontal panel. A vertical panel
opens the same search page as the app. The staged desktop entry runs `happy-bot app`.
The CLI checks for a Wayland display, and the Qt host explicitly selects the Wayland plugin.
Both surfaces use the original mascot and action artwork, the saved Home layout and the
same finder. The app and panel use Plasma controls on KDE. Other sessions use the portable Qt build. A [preview installer](INSTALL.md)
switches the user-local build and checks the logged-in daemon. Plasma can assign the field's shortcut.
The shared app uses a per-runtime Qt lock and a tray icon where supported. A second launch
activates the first process through the authenticated Rust daemon. Other desktops still
need shortcut integration and testing. Automatic migration and packaging remain open.

The C++17 plugin sends one JSON request through a pipe to `happy-bot ui-request`. The
Rust CLI rediscovers the private runtime on every call. The UI never needs the bearer token.
The client verifies the published session and the PID in the reply. See the [session and
search contracts](SEARCH.md#session-and-search-contracts) for configuration and limits.

### Native mode and the toolkit decision

The shared UI uses Qt Quick Controls. The Plasma applet loads Kirigami, Plasma
components, LayerShellQt and KSvg. On other Wayland sessions the build uses the
same QML views with Qt controls, a small set of layout and theme adapters and
the very same mascot drawings. Set `HAPPY_BOT_PORTABLE=1` on KDE to exercise
that path. The assistant uses one field across Home, search and chat. The
panel's own inline field uses the same selection controller. A search miss
shows Ask and waits for a click or a deliberate selection. In an existing
conversation Enter sends a follow-up.

Native follows the toolkit palette. Mascot mode tints controls and surfaces using
the selected character. Test the settings window through the application entry
point with a non-default mascot and switch to Native while a page is open. Test
both packages with `tests/assistant/smoke.sh`, passing `portable` for the
portable controls.

## Platform boundary

One platform crate owns OS-dependent discovery and actions. The core knows JSON settings and wire types. The daemon coordinates capabilities. Each capability reports availability independently so missing KDE services cannot disable the portable application. The Linux adapter resolves user paths, session identity, folders, terminals and broker metadata. It also queries existing indexes, checks local targets and discovers application entries. Future actions use typed requests on their owning trait and return independently verifiable results. Windows reports unavailable for each capability it lacks. No Windows support claim precedes a Windows build and native acceptance run.

`crates/platform` keeps the rules both systems share in `files` (what may be found and opened), `quick` (instant results), `locations` (relocated stores) and `discovery`. Each system supplies `launch`, `catalog`, `disk`, `process` and `session` with the same functions. In the daemon, `session/desktop/`, `routines::schedule` and `stop` hold the parts that differ, and `absent` answers on Windows for Linux-only modules. The [Windows port](WINDOWS.md) records what works there.

| Capability | Linux adapter and fallback | Windows implementation phase |
|---|---|---|
| Window control | KWin scripting, AT-SPI and consented input portal | Win32 windows and UI Automation |
| Desktop settings | KDE settings, PipeWire, NetworkManager, KScreen, with independent backend detection | Settings APIs and endpoint volume |
| Notifications | Desktop notifications over the session bus | Windows notifications |
| Clipboard | Desktop clipboard through Wayland integration | Win32 clipboard |
| File search | Configured index via MCP, Baloo or existing plocate database | Configured index or Windows Search |
| Packages | Detect apt, dnf, zypper, pacman and Flatpak independently | winget |
| Background service | Logged-in user's service manager, or the same manager from the computer's start for a user with lingering (always-on mode) | Per-user logon startup |
| Phone link | [Phone access](PHONE.md) with the phone's own app, and KDE Connect where it is set up | Capability stub until supported integration is verified |

Privileged operations use the external broker. Availability alone never authorizes a command.

## Adoption of existing data

Read the Python v1/v2 config at XDG_CONFIG_HOME/happy-bot/config.json, falling back to ~/.config. Normalize in memory and redact credentials in the client view. Missing settings use the reference defaults. Invalid settings put the session in recovery. Only authenticated health remains available. Keep the file intact and explain the cause without exposing rejected values. After correcting the file, restart the daemon. Runtime discovery uses XDG_RUNTIME_DIR/happy-bot or the Python UID fallback.

| Store | Adoption and verification before write support |
|---|---|
| Conversations | Reuse the existing per-conversation files under XDG_DATA_HOME/happy-bot/conversations, defaulting to ~/.local/share. Preserve IDs, timestamps, 0600 modes and history_days expiry. Reopen a copied archive and compare message order and retention boundaries. |
| Temporary chats and pictures | With history_days set to zero, keep chats and picture prompts in memory. Qt reads 0600 previews under XDG_RUNTIME_DIR/happy-bot/picture-previews. Clear previews on session exit, at next start after interruption and when the user clears conversations. Explicit picture saves and Markdown exports remain. Turning saving back on applies to new sessions. Full backups include only persisted chat revisions. |
| Document index | Reopen the existing file-index directory and SQLite databases. Preserve scope hashes over the Python JSON encoding of model and sorted folders, schema, and SQLite sidecars. Verify the same document IDs and results on a consistent backup before enabling a writer. |
| Models and downloads | Follow existing feature locations, symlinks, configured large-download storage and saved model paths. Verify the same files and aliases on a copied layout. Avoid downloading, moving or rebuilding data on discovery. |
| Spending | Resolve the accounting feature-file anchor and read the current month's per-model cost for health. |
| Windows | On later import, copy a consistent archive, preserve identifiers and map Linux paths once. Only prompt for unresolved paths. Keep the original available for rollback. |

Any future schema change first backs up the store, validates a migrated copy, and atomically switches on success. The configured assistant writes settings, history, explicit preferences and costs. File
selections stay in memory. The browser reader queries private snapshots only for enabled
sources. History clears advance a cutoff and leave the browser and Plasma data intact.

## Port order

1. Session transport and settings reads. Port the read side of daemon_http, daemon_routes, runtime_paths, cli, settings, ui_settings, model_routing, spend and their settings-group projections. Pin the protocol with tests against Python responses.
2. Instant file search and open. Port instant_search, search_routes, search_choices, file_index_server, krunner_bridge, quick_results, desktop_actions and the index-facing portion of mcp_client. Read existing indexes. Test keyboard selection and zero model traffic in the panel.
3. Configured inference and tools. Port providers, network, agent_loop, ask_stream, model and tool-server routes, mcp_* transports, permissions, shell_risk, shell_read*, redaction and tool_storage. Add streaming, cancel and approval tests. Port conversation*, remembered_facts, attachments and usage accounting with copied stores.
4. Platform actions. Port tools, _atspi*, accessibility, kwin_bridge, input_portal, desktop_context, system_*, file operations, package discovery, user timers, routines, tasks and undo. Verify observable changes in a throwaway desktop.
5. Optional services and product surfaces. Port the remaining domain families with their routes: semantic search and indexing, offline library, web and photo search, pictures, voice, PIM, office, home, local engines, catalog, feature storage, and hardware monitoring. Port setup, app control, icon activity, quick actions and shared surfaces to the chosen UI. Verify first run, migration, accessibility and appearance.
6. Package across mainstream Linux distributions, then implement the Windows adapters and native tray/shortcut. Run the platform gate separately on each supported target.

### Stage 5 – Keep the floating shortcut reachable after display changes

Carry forward the KDE fix from 2026-12-12. KWin closed the shortcut's surface when its display disconnected. Qt then waited for the hidden application host to appear before showing the shortcut again. The process kept running with no visible way to open it.

Give the shortcut an independent window lifetime. When its surface closes, wait for a display with usable dimensions and show it there without opening the chat or taking focus. Keep the saved position and docking preference, fitting the shortcut to the available screen. In the KDE reference, `FloatingButton.qml` sets `transientParent: null` and skips Qt's zero-sized placeholder screen.

For the native UI acceptance test, disconnect the only display, wait several seconds, reconnect it and repeat. Also unplug one display with another connected. In both docked and free-floating modes, verify that exactly one shortcut returns, responds to a click and survives closing the chat. The app and daemon must keep their original process IDs. Use `tests/plasma/ui/tst_FloatingDock.qml` as the reference for the hidden host case.

## Applications as tools

The assistant can operate an installed application in two ways. Both appear to a model as listing what the application can do and running one of those things, and both use the ordinary approval rules.

**Applications with their own tool server.** `app_servers` recognizes a stdio server whose command is `<program>-cli … mcp` (or its Flatpak form) and whose program has an application menu entry. It is decided from the command each time and never stored, so existing settings and older releases keep working. `app_servers::find` offers such applications to `/tools/scan`, `/tools/discover` and `/tools/import`, after asking each command line only for `--help` in a read-only sandbox without network.

- `app_servers::session` keeps one process for each server while it is in use, for up to 30 idle minutes. An application holds its document in memory, so one process for each call would lose it. Calls to one application run one at a time. If the process ends, the next reply says that unsaved work is gone.
- `tools::sandbox::application` gives it the user's files and session, as when the user opens it, without Linux capabilities, other environment variables or Happy Bot's private stores. Local Only removes the network. An application that can confine its file access is confined to the home folder.
- Opening an existing file does not need approval. Saving over one does, and so does any other step that names an existing file (`app_servers::consent`). Applications do not say where a step will write, so a save that names no file, or one sent through a general command or script tool, asks as well. Every other stdio server still runs once per call in the read-only search sandbox (`search::stdio`).

**Every other application.** `app_commands` and `run_app_command` (`tools::app_commands`) merge the window's menus, read while closed from the accessibility tree (`atspi::menu_commands`), with the actions KDE and GTK applications publish on the session bus (`app_bus`). `app_bus` asks only connections the application already owns, so it never starts a service. Names are resolved again when a command runs, and an ambiguous or unavailable one is refused. Destructive labels need approval by the same words as a button press. The bus does not say which window an action belongs to, so window actions are left out when an application has several windows.

## Parity evidence

The first row has development evidence. The other rows describe future Rust integration scenarios for the owning phase. Use a controlled provider and seeded tool fixtures for deterministic checks. Repeat the real action in an isolated installed desktop for release acceptance.

The maintainer resolved [R10](REVIEW.md) for the rewrite, and confirmed it on 19 December 2026. Enter opens the selected result,
initially the first match. A miss offers Ask. Only an explicit Ask may send a model request.

| Panel request and Python reference | Rust scenario and independently observed result | Stage |
|---|---|---|
| tax return 2025 pdf (gate.files.instant-results) | `tests/desktop/smoke.sh` covers selection and zero model connections. Private Plasma testing verified the selected path and page count in Okular. See [evidence](SEARCH.md#verification). | 2 |
| Find the fence quote notes (gate.files.find-notes) | agent_file_search: configured index invoked and returned file opens | 3 |
| News today about X (gate.web.news) | web_answer: configured search invoked and result links retained | 3 |
| Firefox left, Konsole right (gate.windows.left-and-right) | tile_windows: read both window rectangles back | 4 |
| Volume 30% and dark mode (gate.settings.volume-and-dark) | desktop_settings: read back volume and appearance independently | 4 |
| Disk usage in Downloads (gate.files.disk-space) | disk_usage: answer agrees with seeded file sizes | 4 |
| Join Wi-Fi / external monitor only (roadmap hardware scenarios) | wifi_connect and monitor_select: inspect active network and outputs in a disposable environment | 4 |
| Rename screenshots by date (gate.files.rename-screenshots) | rename_preview: compare preview, approval, cancellation and resulting filenames | 4 |
| Summarise clipboard (gate.clipboard.summarise) | clipboard_roundtrip: compare resulting clipboard text to the seeded source | 4 |
| Click Save / type my address (gate.gui.click-save, gate.gui.type-address) | accessible_save and focused_input: verify persisted file and focused field contents | 4 |

Port ASSISTANT-TESTS inventory IDs, tool mappings, fixture seeds, variants and graders as data. Fail the inventory test if a shipped operation lacks a case. Run quick on representative routed cases, full on clear/typo/conversational variants with routed and pinned models. Preserve frozen build identity, first attempts and continuation results. Simulated measure repeats clear requests and reports outcome rates by request and tool. The release gate runs real tools in a throwaway desktop, five attempts per request, requiring four observed successes. Run the configured local model first, then the separately authorized hosted pass with synthetic inputs. Stage 1 runs deterministic contract tests only.

| Existing matrix lane | Rust test entry and evidence |
|---|---|
| inventory | Registry-to-catalog test enumerates each shipped operation and verifies an inventory ID. |
| quick / full | Parameterized assistant integration runner takes case, area, variant, router or pinned model, and fixture seed. Keep offered schemas, tool results, and observed state separate. |
| measure | Repeated-fixture runner records per-request and per-tool rates, response latency and the first failing turn. A blocked run stays incomplete. |
| guest gate | Disposable guest driver invokes the Rust daemon over its normal client API. Carry forward the independent probes from gate_cases, gate_desktop_cases and gate_probe. |
| app | The reference smoke covers authenticated reads and simulated shortcut recovery. The desktop suite covers search, focus, themes and the Wayland window. Repeat the manual panel and viewer checks against an installed build. |
| handoff / device | Opt-in configured helper and physical-device tests use synthetic facts, receipts and device readback. Report unavailable devices separately. |
| resume / continue-matrix | Persistence tests freeze the source and fixture seed, keep the original failure, and link each retry to its build. |

## Reference verification

Happy Bot KDE, the Python original, was deleted on 2026-12-21. Its replies are frozen in `tests/reference` and are no longer regenerated; [the archived decisions](kde/DECISIONS.md) record its product choices.

Run the workspace tests with `cargo test --workspace --locked`. The process tests bind ephemeral ports in separate temporary homes. The primary oracle runs Python handlers in a detached worktree of 533964562a3097875a1f2b68d3f54aa0d8f5198a. A fixed fake home and executable path provide folder and terminal discovery. Tests normalize only process identity and ephemeral address. The second oracle pins KDE `82f87f3` including the Skynet and provider additions. Both were captured from those commits and are kept as frozen fixtures. They include the old model order, remembered facts, customized feature-storage paths, budget availability and all credential classes. Runtime-specific values are checked separately. The invalid-field table pins the Python diagnostic text for representative semantic errors. A syntax error includes the file and parser diagnostic.

After `cargo build --workspace --locked` and `desktop/build.sh`, run `tests/plasma/smoke.sh` on a KDE test host with Qt 6's qmltestrunner, the widget's Plasma, Kirigami, KSvg and LayerShellQt modules and jq. The harness copies the staged widget into a temporary directory and runs on a private session bus (`tests/bus-session.sh`). It obtains the ephemeral address through the Rust CLI and checks authenticated health and settings reads. `tst_FloatingShortcut.qml` loads a docked shortcut using the Rust daemon's settings, simulates surface loss while the host is hidden and clicks the restored shortcut. Stage 5 must repeat this with real display changes on the ported UI.

## Direct dependency ledger

- serde_json reads legacy JSON and produces the existing wire representation.
- serde derives the typed settings, ledger and reply formats while permitting arbitrary tool argument payloads.
- serde_path_to_error identifies the failing nested field for Python-compatible settings diagnostics.
- nix resolves named Linux home folders, session identity and group membership. It provides descriptor-relative session file operations, process checks, nonblocking file flags, a bounded poll for microphone input and libc localtime_r for the ledger month.
- caseless supplies Unicode case folding for remembered facts, migrated website names and local filename and application matching.
- freedesktop-desktop-entry decodes registered application and settings entries with localized names. Happy Bot delegates application launching to GIO.
- chrono-tz checks saved clock names against the IANA time zone database without consulting user files.
- oncalendar parses routine schedules in memory on all desktops. Its optional scheduler and system time zone lookup are disabled. On Windows `routines/calendar.rs` finds the next time in its normalized text with chrono.
- futures-util adapts bounded turn event channels for the streaming HTTP response and supplies the deterministic concurrency test.
- reqwest with rustls drives asynchronous, cancelable provider calls. The synchronous ureq client remains for short CLI and index requests. Model requests disable redirects and proxies to keep credentials bound to the selected origin.
- The daemon uses chrono-tz for city clocks and regex for bounded instant answer patterns. flate2 reads compressed Plasma emoji dictionaries. emojis supplies names when Plasma is absent and unicode_names2 supplies the Unicode names of symbols.
- qalc (libqalculate) is optional for conversions and advanced calculations. Panel lookups disable exchange rate updates. Only an explicit assistant currency calculation outside Local Only and dry runs can request a rate update. Wayland clipboard and file reveal requests use Qt in the window, wl-copy or Klipper for daemon copies, and FileManager1 through gdbus for reveal.
- The optional Plasma KRunner adapter uses the session's org.kde.krunner1 D-Bus protocol. Python 3 with PyGObject and Gio exercise the wire protocol in `tests/plasma/runner.sh` on a private bus. The installed daemon handles KRunner directly.
- Optional document search uses unicode-normalization for the pinned Potion vocabulary and zip with deflate for DOCX and ODT. The Rust reader validates the tensor layout and checksum and keeps a private SQLite index. It uses roxmltree to read XML, pdftotext and pdftoppm from Poppler for PDFs, and optional Tesseract with English data for OCR. The reference model comparison uses Model2Vec 0.11 only in an isolated test environment.
- The Rust CLI uses url and ureq with rustls for the standalone SearXNG stdio server. Only its explicit web mode contacts this service. The file stdio server shares the platform file checks. The tool lending mode checks the authenticated daemon and the separate serve_tools setting on each call.
- The toml crate reads candidate stdio server entries in a Codex configuration when the user opens tool discovery. JSON files use serde_json. Import uses the identifier computed from all launch arguments and private environment values.
- zbus with its Tokio backend keeps a per-process session D-Bus connection for Quick Settings, notification inhibitors and typed desktop operations. Each device can be unavailable independently. The controls use wpctl, brightnessctl when PowerDevil is absent, nmcli, bluetoothctl, powerprofilesctl, upower, GNOME gsettings, Plasma's colour and configuration tools, and logind when requested.
- The device and settings tools (`system_tools`) run each desktop's own utility as the user and report a missing one as unavailable for that tool only: pactl and wpctl for sound, nmcli for Wi-Fi and VPN, bluetoothctl, kscreen-doctor, kreadconfig6 and kwriteconfig6, the plasma-apply programs and plasma-changeicons, kcmshell6 or systemsettings, qdbus6 for `dbus_call`, CUPS lpstat, lpoptions and cancel, util-linux lsblk with udisksctl, lm_sensors before the first sample, the user's yt-dlp, and wl-copy and wl-paste when Klipper is absent on Wayland. MPRIS players, Klipper and KWin input devices use the zbus session connection. The KDE settings schemas are read from `config.kcfg` with roxmltree.
- Commands in a visible terminal and per-user office installs use Bash and
  the util-linux `script` recorder. The terminal contract test also runs
  `/usr/bin/script`. Fedora 44 packages it separately as `util-linux-script`.
- The daemon persists alarms and reminders with chrono's serde support. notify-send delivers alerts. The bundled KDE sounds use pw-play, paplay or aplay in order, sharing an audio lock with recording.
- zip with deflate also writes the Office Open XML files the office tools make; flate2 compresses Immich database backups; rusqlite keeps the own photo index; roxmltree also reads mail autoconfig documents.
- tokio-rustls (approved 18 December 2026, already locked through reqwest) encrypts IMAP and SMTP with implicit TLS or STARTTLS on the same AWS-LC provider. Certificates come from the system trust bundle, parsed with rustls' bundled PEM reader, and must name the configured host.
- rustls-platform-verifier (Windows only, already locked through reqwest) lets Windows judge the certificates of mail servers, because it has no trust bundle to read. The HTTP clients use it on both systems.
- roxmltree parses bounded CalDAV and CardDAV XML responses with document types disabled. Accounts use the existing HTTPS client. Server-provided links and redirects must remain on the configured origin.
- chrono formats local request times, calendar dates and usage periods. sha2 checks attachment and settings snapshots for changes before use.
- rcgen, hyper-util, h2 (through hyper), qrcodegen, tokio-tungstenite and image serve phone access, on Linux only. Their reasons are in [PHONE.md](PHONE.md#dependencies). aws-lc-rs, already locked as rustls' provider, checks pairing proofs and a phone's confirmation signatures.
- axum routes authenticated loopback requests and supports streaming response bodies.
- tokio drives concurrent HTTP connections, bounded discovery, child process pipes, streaming file writes, deadlines and shutdown.
- tar and zstd extract checksum-pinned Ollama engine archives into private staging directories. The Linux model installer uses the existing user service manager and a loopback-only engine. The optional accelerated backend is selected from the published builds. No system package installation is performed.
- url normalizes saved website shortcuts, including internationalized hostnames, and decodes search queries and local file URLs.
- base64 encodes the random credential in the existing URL-safe, unpadded token format.
- getrandom supplies OS entropy for per-instance bearer credentials.
- subtle supplies a dedicated constant-time equality primitive for bearer credentials. Rust std, axum and tokio do not provide one.
- windows holds Microsoft's Rust bindings for the Windows API (MIT or Apache-2.0, Windows builds only). The platform
  crate uses them for owner-only access lists, file identity and replacement, job objects, process start times,
  known folders, name comparison, the list of file types Windows considers dangerous and the login entry. It also
  reaches the shell (applications, opening, recent files, the Recycle Bin), Windows Search and the list of networks
  through COM, shows notifications, plays sounds, and reads monitors, drives, Bluetooth devices and the battery.
  windows-core belongs to it and is named directly because the `implement` macro, which writes the object that
  watches every deletion, needs it.
- lopdf (MIT, approved 22 December 2026, Windows builds only, without its default features) joins PDF files and saves
  single pages, which Windows cannot do. It runs in the short-lived program that makes documents, never in the daemon.
  Linux uses Poppler's programs for the same tools.
- mxc-sdk (MIT, approved 22 December 2026, Windows builds only, through the feature `commands`) is Microsoft's library for
  Windows' process isolation, which protects commands as bubblewrap does on Linux. The version is exact, because the
  hostile checks in `tests/windows/protection` prove that one. `.cargo/config.toml` keeps its reporting component out.
- rustix supplies page size, CPU ticks and Linux process descriptors so a
  confirmed quit request cannot be redirected by PID reuse during a stop.
- tempfile isolates test homes and private, short-lived database copies.
- rusqlite with bundled SQLite reads copies of opted-in browser and desktop history.
  Its hooks bound query runtime. The bundle avoids a distribution-specific SQLite ABI.
- ureq provides bounded session probes, client requests and HTTP MCP calls. Only the Linux daemon needs its rustls support for HTTPS indexes. The locked TLS backend uses AWS-LC. `.cargo/config.toml` sets `AWS_LC_SYS_USE_SYSTEM=0` so the pinned AWS-LC is always compiled and linked statically. A detected system `libcrypto-awslc` has no stable ABI, and a distribution update broke installed builds on 16 December 2026. The installer refuses binaries that link it. A source build needs a C toolchain, CMake and Perl.

- Voice typing and Read aloud use no new crate. They start `pw-record`, `parecord` or `arecord`, `pw-play`, `paplay` or `aplay`, `piper`, `whisper-cli` and `speech-dispatcher --spawn` when installed, speak SSIP on Speech Dispatcher's socket and run the reviewed Piper, pywhispercpp and Vosk packages in private uv environments. The pinned uv wheel and models are checked by size and SHA-256, Piper voices by the catalog's MD5.

The daemon uses both workspace libraries. The CLI reuses platform discovery. The platform crate shares the core broker type. Both Linux surfaces use Qt Quick.

### Desktop prototype and integration tests

- CMake 3.20 or newer and a C++17 compiler build the small Qt host and QML plugin. Qt 6 Core provides the request pipe and process lifecycle. Qt Qml loads the shared components. Qt Widgets supplies the application host for widget-based styles, with Qt GUI and the native Wayland platform plugin.
- Qt Quick, Controls, Layouts, Shapes, Templates, Window, Dialogs, QtQml Models and Qt SVG render the shared interface. Debian packages the SVG image plugin separately as `qt6-svg-plugins`; without it every icon is blank. Qt GUI supplies theme icons, standard paths and the clipboard. The portable controls use `QtQuick.Controls.impl.IconImage`, so check compatibility with the distribution's Qt version. Install a freedesktop icon theme such as Breeze or Adwaita. Qt WebEngine is optional for embedded library articles.
- The KDE package also uses QtCore, Plasma 6 components, Kirigami, KCMUtils, KSvg and LayerShellQt. Python 3 with the standard library runs `desktop/stage-portable.py` at build time to substitute the cross-desktop components and export the SVG groups. The runtime uses the Rust client, a small Qt host and a QML plugin.
- The Windows package brings Qt 6.12.1 (LGPL-3.0, shared libraries) and the icons it uses from Breeze 6.33 (LGPL-3.0 or later), both pinned by checksum in `desktop/windows/package.py`. Building it needs CMake, Visual Studio's C++ tools and Python 3.11. It copies Visual Studio's C++ runtime beside the app. `licenses` in the package holds the notices for all of these and for every Rust library (`desktop/windows/notices.py`).
- Inno Setup 7.1.1 (free also for commercial use under its own license, part of its code ends up in Setup) makes the Windows Setup from that package. `desktop/windows/installer.py` fetches it pinned by checksum.
- KWayland 6 commits changes to a resting Plasma layer-shell window. Install `kwayland` on Arch, [kwayland-devel on Fedora](https://packages.fedoraproject.org/pkgs/kwayland/kwayland-devel/) or [kwayland-dev on Debian](https://packages.debian.org/trixie/libdevel/kwayland-dev) for Plasma development. Distribution archives require this at build time. The portable plugin has no KWayland dependency. Without the development files a local build can request a redraw but a resting button may stay on the wrong layer and an idle panel may miss the first focus change. Both checks use virtual KWin and a private bus. KWin must report active compositing, which can require access to a render node in the test environment. The stacking test also uses Python dbus and PyGObject. The panel focus test uses Plasma Shell, kactivitymanagerd, qdbus6, dbus-update-activation-environment and util-linux flock.
- The MIT-licensed QML and SVG artwork came from Happy Bot KDE at `b5f724f` and are maintained here. `tests/plasma/ui.sh` runs the QML suite carried over from it (`tests/plasma/ui`) and `tests/plasma/theme_coverage.py` against the staged package.
- The Linux desktop adapter delegates to the configured Baloo or plocate tools, or to the configured MCP server. Stdio isolation requires bubblewrap. Local open uses xdg-open or GIO. Application and settings results depend on GIO and KDE System Settings respectively. The explicit home-folder fallback has no external index dependency.
- The user-local installer and launcher use Bash and GNU coreutils. The installer uses findutils and SHA-256 for build identity, diffutils for comparisons, grep for the unit marker and util-linux `flock` to serialize updates. Live checks use systemd's user manager, Linux `/proc` and jq. On Plasma, `kbuildsycoca6` refreshes application entries when available and `qdbus6` adds the field. The always-on install asks `loginctl` whether the user has lingering. The installer rehearsal uses bubblewrap, user namespaces and `systemd-analyze`.
- Optional desktop helpers include qdbus6 for Plasma configuration, notify-send for
  alerts, busctl and UDisks for SMART, smartctl for supported bridges, lspci and
  nvidia-smi for graphics and journalctl for the previous shutdown reason. Per-drive
  polling uses systemd-run through the system manager and its polkit authorization.
  Package nudges only read existing caches through pacman, apt or dnf.
- Picture making uses only existing crates. Plasma's `plasma-apply-wallpaperimage`
  sets a picture or package as the wallpaper, and `qdbus6` runs the Plasma shell
  script that reads it back or starts a slideshow. `wl-copy` puts a picture on the
  clipboard. The optional local generator is stable-diffusion.cpp's MIT-licensed
  `sd-server` and one open model, downloaded only when the user sets it up, at the
  release, sizes and SHA-256 digests in the bundled `feeds/picture_models.json` from
  Happy Bot KDE. A Vulkan loader and driver select the Vulkan build.
- Release verification uses util-linux `unshare` and iproute2 for a network namespace with only loopback, PyYAML for the publication dependency check, and GNU tar and gzip for the distribution archives. Contract tests running as UID 0 use `setpriv` to respect ordinary file permissions on fixtures. The picture billing contract runs the image service on a benchmark address assigned to loopback inside another network namespace. It uses util-linux `unshare`, Bash and iproute2 even for debug tests. `tests/release-gate.py` runs a deliberately failing disposable project. `tests/install.sh` can test the exact archive selected for publication. `tests/always-on.sh` runs the always-on contract test in a throwaway Docker container without a desktop (`archlinux:latest` unless `HAPPY_BOT_ALWAYS_ON_IMAGE` names another image with a C library at least as new as the build's). It needs Docker, jq and the `script` program of util-linux inside the image.
- Bash, Git, Python 3, D-Bus and `tests/bus-session.sh` run the desktop tests. The Qt 6 test runner needs QtTest. The Plasma smoke also uses jq and the widget's modules. The review reproductions in `tests/review/regression.py` run with Python 3.11 or newer, the standard library and bubblewrap under a private non-root identity. The optional Wayland test needs Sway, swaymsg, wtype and grim. The screenshot check samples the close button only inside the private Sway session. `plocate-build` creates a disposable database when available. Session, index, library and shell tool integration tests require bubblewrap and user namespaces, and project search tests require ripgrep. GitHub runs the Linux and Plasma containers privileged for those namespaces. CI uses util-linux `setpriv` for root-owned containers. See [the desktop plan](WAYLAND.md) for manual checks. The desktop tool contract scenarios run a private dbus-daemon with PyGObject mock services and Node.js for the KWin and Plasma scripts, and skip without them.
