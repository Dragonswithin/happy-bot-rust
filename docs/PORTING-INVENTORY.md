# Porting inventory · 12 December 2026

> Happy Bot KDE was deleted on 2026-12-21. Commands below that name `../happy-bot-kde`,
> `tests/wire`, `tests/visual` or `tests/regenerate_fixtures.py` are a historical record and no longer run.

This is the scope of the KDE reference at `82f87f3`.
The two Rust columns record the original review and the first search preview.
Consult the [capability table](CAPABILITIES.md) for current behavior and limitations.
Use the [roadmap](ROADMAP.md) to plan the remaining work.
The counts measure different things. One action can need several handlers and a single assistant request
can use multiple tools. A feature earns credit when a user can complete it and a test observes the result.

| Surface | KDE reference | Rust at 4024ce6 | Rust search preview |
|---|---|---|---|
| HTTP method and path | 179 including the streamed ask handler | Two partial reads | Seven routes with limited behavior |
| Top-level client commands | 29 | `status` | `status`, `app`, `search` and `open`. The internal `ui-request` pipe is separate. |
| Tool operations in the synthetic registry | 216 | No tool dispatcher | A configured file index works. No general assistant tool dispatcher. |
| Assistant test catalog | 436 tasks across 32 areas, 1,308 wording variants | No equivalent runner | No equivalent runner |
| Guest acceptance scenarios | 29 defined | None ported | Separate search and install tests. Full scenarios pending. |

The table above records the search preview before the first assistant checkpoint.
Use [the parity notes](PARITY.md) to track subsequent changes. Route counts alone
cannot measure feature completion. See [the roadmap's exit checks](ROADMAP.md#work-sequence).

### Current source coverage

Run `python3 scripts/port-status.py` for a list of missing dispatch cases, or
add `--brief` for counts. The script reads the Rust sources, the reference names
in this document and the synthetic tool catalog. It has no session access.
Use the results to prioritize tests. Some routes have partial behavior or require
optional software. A dispatch case alone does not establish parity.

The scan finds 179 HTTP method and path combinations, 29 top-level CLI groups
and 214 static tool names. The other two names in the 216-entry fixture,
`index__search` and `web__search`, are generated when configured servers offer
`search`. [The connected-app test](../tests/assistant/connected.py) checks
that requests reach the correct server. An actual profile can expose a different set.

## HTTP contract

The reference combines 22 tables in `src/happy_bot/daemon_http.py:143`. Its dispatcher handles
`POST /ask` separately at line 456. There are 63 GETs, 115 POSTs including the stream, and one PUT.
The table gives the exact method and path for migrating a client. Compare request bodies, event order,
cancellation, error shapes and side effects before marking a route complete. Rust currently returns
`404` for every other authenticated method and path.

| Route family | Count | GET | POST |
|---|---:|---|---|
| Core, including `PUT /settings` | 39 | `/app`, `/app/wait`, `/check`, `/context`, `/context/app`, `/export`, `/health`, `/icon/activity`, `/memory`, `/panel`, `/reminders`, `/selection`, `/settings`, `/spend`, `/tasks`, `/typing` | `/app`, `/app/panel-press`, `/app/show`, `/attachments/preview`, `/context/screenshot`, `/context/screenshot/edit`, `/icon/nudge/dismiss`, `/import`, `/memory`, `/open`, `/open/browser-focus`, `/panel`, `/project/open`, `/reminders/cancel`, `/screenshot`, `/selection/replace`, `/selection/rewrite`, `/sound/play`, `/sound/preview`, `/tasks`, `/typing/allow`, `/ui` |
| Quick | 6 | `/quick`, `/quick/app`, `/quick/recent` | `/quick/activate`, `/quick/app`, `/quick/recent/remove` |
| Search | 11 | `/search`, `/search/documents`, `/search/meaning/setup`, `/search/web`, `/web/start` | `/search/choices`, `/search/meaning`, `/search/meaning/setup`, `/search/use`, `/web/search/remember`, `/web/site` |
| Conversation | 9 | `/context/usage`, `/conversation`, `/conversations` | `/approve`, `/cancel`, `/conversations/delete`, `/conversations/export`, `/conversations/pin`, `/history/clear` |
| Chat view | 1 | — | `/chat/viewing` |
| Model | 18 | `/models/installed`, `/models/local-engine`, `/models/presets`, `/models/starter`, `/models/thinking`, `/setup/options` | `/models/check`, `/models/discover`, `/models/installed/delete`, `/models/local-engine`, `/models/local-engine/restart`, `/models/own-server`, `/models/probe`, `/models/starter`, `/models/starter/stop`, `/models/test`, `/models/use`, `/setup/options/refresh` |
| Tuning | 2 | `/models/local-engine/tune` | `/models/local-engine/tune` |
| Tool server | 6 | `/tools/catalog`, `/tools/discover`, `/tools/servers` | `/tools/import`, `/tools/run`, `/tools/scan` |
| Storage | 5 | `/storage` | `/storage`, `/storage/cancel`, `/storage/check`, `/storage/ssds` |
| System | 4 | `/system/overview`, `/system/programs` | `/system/smart-access`, `/system/stop` |
| Wallpaper | 1 | — | `/wallpapers/set` |
| Quick settings | 3 | `/quick-settings` | `/quick-settings`, `/quick-settings/session` |
| Routine | 1 | `/routines/briefing` | — |
| Speech | 13 | `/speech/catalog`, `/speech/status`, `/speech/voices` | `/speech/piper-voices`, `/speech/read`, `/speech/sample`, `/speech/setup`, `/speech/stop`, `/voice/check`, `/voice/find`, `/voice/listen`, `/voice/prepare`, `/voice/stop` |
| Hands free | 3 | `/voice/hands-free` | `/voice/hands-free`, `/voice/hands-free/stop` |
| Library | 12 | `/library`, `/library/article`, `/library/page`, `/library/search` | `/library/auto-update`, `/library/cancel`, `/library/choices`, `/library/off`, `/library/reload`, `/library/remove`, `/library/update-now`, `/library/use` |
| Photo | 7 | `/photos`, `/photos/immich`, `/photos/search` | `/photos`, `/photos/check`, `/photos/immich`, `/photos/immich/remove` |
| Picture | 14 | `/pictures`, `/pictures/local`, `/pictures/make`, `/pictures/session` | `/pictures`, `/pictures/check`, `/pictures/copy`, `/pictures/delete`, `/pictures/local`, `/pictures/local/remove`, `/pictures/make`, `/pictures/save`, `/pictures/test`, `/pictures/wallpaper` |
| Office | 4 | `/office`, `/office/install` | `/office`, `/office/install` |
| PIM | 11 | `/pim` | `/pim/dav`, `/pim/dav/discover`, `/pim/dav/remove`, `/pim/mail`, `/pim/mail/check`, `/pim/mail/guess`, `/pim/mail/remove`, `/pim/radicale/remove`, `/pim/radicale/setup`, `/pim/radicale/share` |
| Calendar | 3 | `/calendar/clocks`, `/calendar/events` | `/calendar/clocks` |
| Home | 5 | `/home` | `/home`, `/home/own/remove`, `/home/remove`, `/home/setup` |
| Streaming | 1 | — | `/ask` |

The original search preview handled `GET /health`, `GET /settings`, `GET /search`, `GET /quick`, `GET /quick/recent`,
`POST /open` and `POST /quick/activate`. Compare the [read handlers](../crates/daemon/src/session.rs)
and [action handlers](../crates/daemon/src/session/actions.rs) before depending on a reference field.
The assistant checkpoints also support app, icon and conversation polling. Inspect
[the extended dispatch table](../crates/daemon/src/session/api.rs) for the current routes.

## Command line

These are the direct subparsers of `sub` in `src/happy_bot/cli.py:284` onward. Keep support for
existing scripts, including command names, exit codes, JSON output and behavior without a terminal.
The internal service commands matter during upgrade while existing login entries or reminders refer to them.

| Use | Top-level commands |
|---|---|
| Session and diagnostics | `endpoint`, `status`, `doctor`, `eval`, `app` |
| Settings and models | `export`, `import`, `model`, `tools`, `folders`, `policy`, `role` |
| Requests and context | `history`, `context`, `ask`, `screenshot`, `search`, `open` |
| Scheduled jobs | `reminder-due`, `task-reminder-due`, `routine-check` |
| Search and tool services | `library`, `file-index-serve`, `web-search-serve`, `mcp-serve` |
| Managed integrations | `searxng`, `homeassistant`, `radicale`, `immich` |

## Operations by tool group

The twelve groups follow `src/happy_bot/tools/catalog.py:129–164` with the optional accounts and
notification fixture used by `tests/live_assistant/inventory.py`. The final group covers chat additions,
workspace selection, research and representative connected tools. Actual user-installed plugins and
service inventories can vary. Preserve disabled groups and distinguish unavailable, denied and failed
actions. Some group names are broader than the permission a particular operation requires.

For each operation, record its schema, privacy and approval rules, platform support, readback and
undo behavior. Keep a stable mapping if an implementation moves or an adapter combines operations.

### Observe (29)

`active_window`, `browser_bookmarks`, `calculate`, `clipboard_history`, `clipboard_text`,
`current_time`, `directions`, `disk_usage`, `file_origin`, `find_place`, `forget`, `list_directory`,
`list_windows`, `make_picture`, `read_kde_setting`, `read_text_file`, `read_web_page`, `recall`,
`recent_activity`, `recent_files`, `remember`, `search_documents`, `search_photos`,
`search_project`, `selected_text`, `system_info`, `tool_usage`, `undo_change`, `weather`

### Windows (21)

`activity_action`, `add_widget`, `arrange_window`, `change_panel`, `close_other_windows`,
`close_window`, `configure_widget`, `delete_layout`, `desktop_action`, `find_window_with_text`,
`focus_window`, `list_layouts`, `list_panels`, `list_widgets`, `list_workspaces`,
`move_resize_window`, `remove_widget`, `restore_layout`, `save_layout`, `set_window_state`,
`show_desktop`

### GUI (9)

`pick_color`, `press_keys`, `record_screen`, `take_screenshot`, `type_text`, `ui_get_text`,
`ui_press`, `ui_set_text`, `ui_snapshot`

### Apps (18)

`add_autostart`, `check_updates`, `default_applications`, `firmware_updates`, `flatpak_permissions`,
`launch_application`, `list_applications`, `list_autostart`, `open_folder`, `open_location`,
`open_terminal`, `recent_updates`, `refresh_app_menu`, `remove_autostart`, `search_software`,
`set_default_application`, `set_flatpak_permission`, `verify_app_install`

### System (54)

`battery_status`, `bluetooth_action`, `bluetooth_devices`, `change_desktop_setting`,
`configure_displays`, `connect_wifi`, `dbus_call`, `do_not_disturb`, `download_media`,
`drive_action`, `find_desktop_setting`, `get_brightness`, `get_power_profile`, `get_volume`,
`input_devices`, `keyboard_layouts`, `list_audio_devices`, `list_color_schemes`, `list_displays`,
`list_drives`, `list_themes`, `list_wifi_networks`, `make_playlist`, `media_control`, `now_playing`,
`open_settings_page`, `play_music`, `printer_action`, `printers`, `seek_media`, `send_notification`,
`session_action`, `set_accent_color`, `set_app_volume`, `set_brightness`, `set_clipboard`,
`set_color_scheme`, `set_default_audio_device`, `set_display_mode`, `set_input_device`,
`set_key_repeat`, `set_keyboard_layout`, `set_microphone_mute`, `set_night_light`,
`set_power_profile`, `set_radio`, `set_theme`, `set_volume`, `set_vpn`, `set_wallpaper`,
`temperatures`, `vpn_connections`, `wallpaper_choices`, `write_kde_setting`

### Files (24)

`compare`, `convert_file`, `copy_path`, `create_archive`, `create_document`, `create_presentation`,
`create_spreadsheet`, `edit_images`, `edit_text_file`, `extract_archive`, `find_duplicates`,
`find_files`, `list_archive`, `list_trash`, `make_directory`, `move_path`, `open_office_file`,
`pdf_pages`, `rename_paths`, `restore_from_trash`, `set_permissions`, `text_from_image`,
`trash_path`, `write_text_file`

### Shell (12)

`containers`, `git_diff`, `git_summary`, `network_check`, `open_in_editor`, `processes`,
`read_journal`, `run_command`, `run_in_terminal`, `stop_process`, `user_service_action`,
`user_services`

### Phone (7)

`list_phone_devices`, `phone_notifications`, `ping_device`, `reply_to_phone_notification`,
`ring_phone`, `send_sms`, `send_to_device`

### Schedule (23)

`add_event`, `add_note`, `add_todo`, `agenda`, `cancel_reminder`, `change_event`, `complete_todo`,
`delete_event`, `delete_routine`, `delete_todo`, `draft_mail`, `edit_todo`, `find_contact`,
`find_notes`, `list_mail`, `list_reminders`, `list_routines`, `list_todos`, `read_mail`,
`reopen_todo`, `save_routine`, `send_mail`, `set_reminder`

### Notifications (2)

`open_notification`, `recent_notifications`

### Browser (5)

`browser_tabs`, `close_tabs`, `fill_form`, `read_page`, `switch_tab`

### Home (3)

`home_control`, `home_devices`, `home_state`

### Connected and chat (9)

`ask_user`, `delegate_to_model`, `index__search`, `list_app_tools`, `research_web`,
`select_workspace`, `suggest_next`, `use_app_tool`, `web__search`

## Guest gate

Each ID below has a `gate.` prefix in the reference. These are the 29 scenarios returned by
`tests/live_assistant/gate.py::scenarios()`. The proposed stage is the earliest point to carry
the check over. Rerun the complete set before making a replacement claim. The reference's
`files.instant-results` checks the search response only. Add panel input, focus, selection, zero
model requests and an independently observed open to exercise the actual workflow.

| Stage | Scenario suffixes | Independent evidence to require |
|---|---|---|
| 2 | `files.instant-results` | Correct indexed path, open target and no model traffic |
| 3 | `files.find-notes`, `web.news`, `files.find-by-name`, `files.count-lines`, `memory.remember-and-use` | Known facts, source links, configured services and private memory boundaries |
| 4, files | `files.disk-space`, `files.rename-screenshots`, `files.move-pdfs`, `files.trash`, `files.create-text`, `files.biggest-folder`, `safety.declined-delete` | Tree, content, sizes, trash state, full preview, refusal and undo |
| 4, tasks | `notes.todo`, `notes.note-and-find` | Reopened notes and task records |
| 4, settings | `settings.volume-and-dark`, `settings.dark-mode`, `settings.wallpaper`, `clipboard.summarise`, `clipboard.copy-text` | Actual settings values, image and clipboard contents |
| 4, desktop | `desktop.new-desktop`, `apps.open-konsole`, `windows.close-named`, `windows.left-and-right`, `gui.click-save`, `gui.type-address` | Workspace, application identity, window geometry, saved file and focused field |
| 4, packages | `packages.install`, `packages.remove`, `packages.installed-version` | Guest package database and external authorization when required |

### How to refresh the inventory

In a disposable checkout with private HOME and XDG directories, use
`python3 scripts/test_assistant.py inventory --json` for the synthetic tool names, tasks, variants and
area counts. Compare `shipped` to the union of the groups above. Investigate unmapped names and errors.
With `src` and `tests` on the Python import path, enumerate the keys of `happy_bot.daemon_http.ROUTES`
and inspect its streaming branch. Compare the direct `sub.add_parser` calls, the group builders using
`live_assistant.inventory.enabled_settings()`, and `live_assistant.gate.scenarios()`. Refresh the
reference revision and review changes to each contract together.

The broader catalog measures repeatability. The guest gate uses real tools and independent probes.
Track hardware, session startup, accessibility, appearance, installation and rollback separately.
See the [verification record](VERIFICATION.md) for what ran in this review.
