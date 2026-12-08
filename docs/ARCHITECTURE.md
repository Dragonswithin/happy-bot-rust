# Happy Bot on Linux and Windows

One desktop-session daemon owns the user's configuration and exposes authenticated HTTP on IPv4 loopback. The panel, application and CLI are clients. Model aliases, endpoints and tools belong to the user's settings. Reading status never starts an engine, contacts a provider, starts an MCP child or modifies settings.

## Interface

Use Slint for the shared application, wizard and settings because its Rust API supports both desktop targets. Keep a small Plasma QML package for the inline panel field, focus negotiation, anchored popup and Plasma styling. Keep request interpretation, state and tool orchestration in Rust. Elsewhere a tray icon and registered shortcut open the same bar in the application. Use the desktop shortcut portal where supported and Windows RegisterHotKey. Package the UI, daemon and adapters as one product. Carry the selected mascot palette or Native mode through every dialog, loader and control. Gate the UI port on actual focus, keyboard navigation, live theme switching and KDE-native controls on Plasma. The first stage runs the existing QML client.

## Platform boundary

One platform crate owns OS-dependent discovery and actions. The core knows JSON settings and wire types. The daemon coordinates capabilities. Each capability reports availability independently so missing KDE services cannot disable the portable application. The Linux adapter resolves user paths, session identity, folders, terminals and broker metadata for the first read path. Future actions use typed requests on their owning trait and return independently verifiable results. Windows initially reports unavailable for each capability. No Windows support claim precedes a Windows build and native acceptance run.

| Capability | Linux adapter and fallback | Windows implementation phase |
|---|---|---|
| Window control | KWin scripting, AT-SPI and consented input portal | Win32 windows and UI Automation |
| Desktop settings | KDE settings, PipeWire, NetworkManager, KScreen, with independent backend detection | Settings APIs and endpoint volume |
| Notifications | Desktop notifications over the session bus | Windows notifications |
| Clipboard | Desktop clipboard and available Wayland/X11 integration | Win32 clipboard |
| File search | Configured index via MCP, Baloo or existing plocate database | Configured index or Windows Search |
| Packages | Detect apt, dnf, zypper, pacman and Flatpak independently | winget |
| Background service | Logged-in user's service manager | Per-user logon startup |
| Phone link | KDE Connect session service | Capability stub until supported integration is verified |

Privileged operations use the external broker. Availability alone never authorizes a command.

## Adoption of existing data

Read the Python v1/v2 config at XDG_CONFIG_HOME/happy-bot/config.json, falling back to ~/.config. Normalize in memory and redact credentials in the client view. Missing settings use the reference defaults. Invalid settings leave the original file intact and surface the reason in health. Runtime discovery uses XDG_RUNTIME_DIR/happy-bot or the Python UID fallback.

| Store | Adoption and verification before write support |
|---|---|
| Conversations | Reuse the existing per-conversation files under XDG_DATA_HOME/happy-bot/conversations, defaulting to ~/.local/share. Preserve IDs, timestamps, 0600 modes and history_days expiry. Reopen a copied archive and compare message order and retention boundaries. |
| Document index | Reopen the existing file-index directory and SQLite databases. Preserve scope hashes over the Python JSON encoding of model and sorted folders, schema, and SQLite sidecars. Verify the same document IDs and results on a consistent backup before enabling a writer. |
| Models and downloads | Follow existing feature locations, symlinks, configured large-download storage and saved model paths. Verify the same files and aliases on a copied layout. Avoid downloading, moving or rebuilding data on discovery. |
| Spending | Resolve the accounting feature-file anchor and read the current month's per-model cost for health. |
| Windows | On later import, copy a consistent archive, preserve identifiers and map Linux paths once. Only prompt for unresolved paths. Keep the original available for rollback. |

Any future schema change first backs up the store, validates a migrated copy, and atomically switches on success. Stage 1 owns only its runtime files.

## Port order

1. Session transport and settings reads. Port the read side of daemon_http, daemon_routes, runtime_paths, cli, settings, ui_settings, model_routing, spend and their settings-group projections. Pin the protocol with tests against Python responses.
2. Instant file search and open. Port instant_search, search_routes, search_choices, file_index_server, krunner_bridge, quick_results, desktop_actions and the index-facing portion of mcp_client. Read existing indexes. Test keyboard selection and zero model traffic in the panel.
3. Configured inference and tools. Port providers, network, agent_loop, ask_stream, model and tool-server routes, mcp_* transports, permissions, shell_risk, shell_read*, redaction and tool_storage. Add streaming, cancel and approval tests. Port conversation*, remembered_facts, attachments and usage accounting with copied stores.
4. Platform actions. Port tools, _atspi*, accessibility, kwin_bridge, input_portal, desktop_context, system_*, file operations, package discovery, user timers, routines, tasks and undo. Verify observable changes in a throwaway desktop.
5. Optional services and product surfaces. Port the remaining domain families with their routes: semantic search and indexing, offline library, web and photo search, pictures, voice, PIM, office, home, local engines, catalog, feature storage, and hardware monitoring. Port setup, app control, icon activity, quick actions and shared surfaces to the chosen UI. Verify first run, migration, accessibility and appearance.
6. Package across mainstream Linux distributions, then implement the Windows adapters and native tray/shortcut. Run the platform gate separately on each supported target.

## Parity evidence

Each row names a Rust integration scenario for the owning phase. Use a controlled provider and seeded tool fixtures for deterministic checks. Repeat the real action in an isolated installed desktop for release acceptance.

| Panel request | Rust scenario and independently observed result | Stage |
|---|---|---|
| tax return 2025 pdf | instant_file_open: matching index IDs while typing, zero model calls, Down/Enter or click opens selected file, plain Enter submits | 2 |
| Find the fence quote notes | agent_file_search: configured index invoked and returned file opens | 3 |
| News today about X | web_answer: configured search invoked and result links retained | 3 |
| Firefox left, Konsole right | tile_windows: read both window rectangles back | 4 |
| Volume 30% and dark mode | desktop_settings: read back volume and appearance independently | 4 |
| Disk usage in Downloads | disk_usage: answer agrees with seeded file sizes | 4 |
| Join Wi-Fi / external monitor only | wifi_connect and monitor_select: inspect active network and outputs in a disposable environment | 4 |
| Rename screenshots by date | rename_preview: compare preview, approval, cancellation and resulting filenames | 4 |
| Summarise clipboard | clipboard_roundtrip: compare resulting clipboard text to the seeded source | 4 |
| Click Save / type my address | accessible_save and focused_input: verify persisted file and focused field contents | 4 |

Port ASSISTANT-TESTS inventory IDs, tool mappings, fixture seeds, variants and graders as data. Fail the inventory test if a shipped operation lacks a case. Run quick on representative routed cases, full on clear/typo/conversational variants with routed and pinned models. Preserve frozen build identity, first attempts and continuation results. Simulated measure repeats clear requests and reports outcome rates by request and tool. The release gate runs real tools in a throwaway desktop, five attempts per request, requiring four observed successes. Run the configured local model first, then the separately authorized hosted pass with synthetic inputs. Stage 1 runs deterministic contract tests only.

## Direct dependency ledger

- serde_json reads legacy JSON and produces the existing wire representation.
- http parses HTTP authorities for model locality checks without DNS or networking.
- chrono resolves the local calendar month for the existing spending ledger without executing a desktop command.
- nix obtains Linux UID and user/group membership through system APIs.
- tiny_http provides the loopback HTTP server and request framing.
- getrandom supplies OS entropy for per-instance bearer credentials.
- subtle compares bearer credentials in constant time for equal-length inputs.
- tempfile publishes private files by atomic rename and isolates test homes.
- ctrlc handles termination signals so owned discovery files are removed on shutdown.
- ureq provides an HTTP-only client for the CLI and real-socket contract tests.

The daemon uses both workspace libraries. The CLI reuses platform discovery. Slint and future platform backends enter the manifest when their port begins.
