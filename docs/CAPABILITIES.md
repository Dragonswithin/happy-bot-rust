# Happy Bot Rust capabilities

This is a Linux Wayland preview. The [install guide](INSTALL.md) covers the
per-user service and rollback. The [review follow-up](REVIEW-FOLLOWUP.md)
records fixes from the review of `f879c3d`. This table supersedes status claims
in earlier [checkpoints](PARITY.md).

The live column covers installed software in a normal login. Dates identify
earlier checks. The test column covers disposable profiles, including actual
compositors on virtual displays and local substitutes for external services.
An unverified operation may still be offered in the UI.

| Area | Implemented | Isolated tests | Live verification | Limits |
|---|---|---|---|---|
| Search and open | Plasma field, KRunner, shared window, CLI, selected file index and web role | Baloo, plocate, folders, local web service, keyboard selection, opening a document in Kate, deletion and daemon restarts | Plasma, Baloo, CLI and UI requests | Uses the configured index. A miss requires explicit Ask to contact a model |
| Windows and appearance | Home, chat, setup, settings, Native and mascot themes, floating button | Reference QML, keyboard, two scales, virtual KWin, Sway, Mutter, COSMIC and Hyprland | Plasma app and field | Global shortcuts, tray and window control depend on the desktop. An idle panel and floating button need the KWayland build |
| Models and chat | Provider selection, streaming, tools, approvals, attachments, Stop, model setup and tuning | Three provider protocols, scripted tools, delayed extraction, mock local engine and downloads | Earlier hosted chat checkpoint | Provider availability, model quality and real provisioning vary. Incomplete replies retain the stop reason |
| Spending | Counts, costs and monthly caps | Missing usage, measured zero, ledger write failures, concurrent requests and picture limits | No billing tests | A capped paid request pauses when a previous cost is unknown. A sample cannot raise the saved limit. The last request can exceed the remaining balance. Check the provider for actual charges |
| Settings and storage | Private profiles, revisions, feature locations, history, backup, import, Markdown and undo | Concurrent edits and moves, restart, failed writes, reused paths and long answers | Startup with an existing profile | Keep separate backups. A program rollback leaves data changes intact. Older clients without revisions have weaker conflict detection |
| Photos and pictures | Folder index, Immich, generator, previews and explicit saves | Folder changes, temporary sessions, gallery actions and a local generator | Earlier Immich reads | External setup and paid generation unverified. Turning off retention keeps new picture sessions temporary. Explicitly saved files stay |
| Routines and reminders | Scheduled jobs, login, Bluetooth, battery and display events, notifications and diagnostics | Service manager failures and retries, private D-Bus signals, display changes, bad tasks and daylight saving changes | Session service only | Requires the relevant user manager, devices and event sources. Real transitions and notification delivery unverified |
| [System info and sensor alerts](PARITY.md#system-info-and-thermal-alerts) | Expand a temperature, other sensor or drive health reading to adjust, disable or reset alerts | Synthetic temperatures, fans, voltages, SMART preferences, notification capture, live refresh, simultaneous edits and restart | Installed application and existing preferences | Device-dependent readings. No hardware trip points or real drive permissions changed |
| Mail, calendar and contacts | Configured accounts, reply drafts and confirmations, DAV events and address books | Local mail and DAV fixtures, recipient selection, cancelled events and account removal | Earlier calendar reads | No real mail sent. An unconfigured calendar offers setup |
| Voice | Dictation, read aloud, hands-free controls and samples | Synthetic microphone, stalled capture, repeated Stop, player, speech engines and wizard | Speakers, headset microphone, Piper and whisper.cpp on 19 December 2026 | Live Speech Dispatcher and hands-free remain unverified |
| Tools and optional services | Connected servers, offline library, desktop actions, home and office tools | Local tool servers, permission checks, simulated devices, desktop programs and service failures | Earlier library and office reads | Real device changes, fresh service provisioning, GUI automation and package changes need separate validation |
| [Applications as tools](ARCHITECTURE.md#applications-as-tools) | Installed applications with their own tool server, found and added from Settings. Menu, KDE and GTK commands of any open application, listed and run by name | A stand-in application that keeps a document between turns, private files, replacement approval, restart. Mock menus and actions. All 13 Craft apps, Kate, KCalc, Konsole, Dolphin and Meld in a private nested desktop | 21 December 2026: the installed daemon started all 13 Craft apps and listed their tools. Three open windows without commands got the fallback answer | A step edits files in a separate session, not in a Craft window that is already open. Pictures an app returns are not shown to the model. Electron and some GNOME applications publish no commands. Flatpak tool servers untested |
| Distribution | Per-user install, update, rollback, removal, archives and release checks | Collision refusal, active work, failed updates, archive rehearsal and offline optimized tests | Plasma on one Linux desktop | No cross-distribution release certification. Windows 11 only in a [test machine](WINDOWS.md#steps) |
| [Always on, without a desktop](INSTALL.md#a-small-computer-that-is-always-on) | The session as one user's own service from the computer's start: what a phone needs works, what needs a screen says so, and setup is done from a terminal | A container without display, session bus or desktop program (`tests/always-on.sh`): start, pairing with `happy-bot phone pair`, a question, a file, a restart. Contract tests of every refusal and the install rehearsal | None | No real small computer, no real boot with lingering and no real phone yet |

## What the counts measure

- `python3 scripts/port-status.py --brief` finds 179 method and path pairs,
  29 CLI groups and 214 static tool names from the original. This rewrite adds
  `app_commands` and `run_app_command`. The two remaining fixture names,
  `index__search` and `web__search`, depend on configured servers. The
  [connected-app test](../tests/assistant/connected.py) calls each and checks its destination.
- The wire and screen comparisons against the Python daemon were retired with
  Happy Bot KDE on 2026-12-21. Their last results are in [PARITY.md](PARITY.md).
  The [Wayland plan](WAYLAND.md) lists additional desktop checks.

The [inventory](PORTING-INVENTORY.md) defines the reference surface. The
[roadmap](ROADMAP.md) lists the remaining release criteria.
