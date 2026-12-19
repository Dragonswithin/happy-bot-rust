# Happy Bot parity checkpoints

The [porting inventory](PORTING-INVENTORY.md) lists the full target. Each checkpoint
below describes paths that run against Rust. Loading a QML page does not establish
that the underlying operation works. Keep KDE as the visual and behavior reference.

## Configured assistant · 12 December 2026

- The Plasma field, compact icon, results, Home, chat, model chooser, setup and
  settings use the reference QML and artwork with a new bridge. The standalone
  app uses the same pages and a normal Wayland window. A Qt-only build supplies
  replacements for KDE imports. Desktop-specific icon themes, frames and fonts can
  differ. The panel and shared finder require an explicit choice to ask on a miss.
- The CLI and UI share authenticated streaming, Stop, approvals, attachments,
  pinned conversation history, retention and the cost ledger. Supported provider
  protocols include OpenAI-compatible chat, Responses and Anthropic Messages.
  Providers are exercised with synthetic streams. Real accounts, billing,
  throughput and model-specific behavior still need opt-in testing.
- The daemon supports private settings changes, model configuration, discovery,
  tests, context estimates, configurable search and a subset of tools. Only
  implemented tools are offered. The reference schemas in the source tree are a
  compatibility target. Local Only limits external access. Review all write
  actions before approving. A local model failure cannot silently hand the turn
  to a hosted model.
- Opening settings does not guarantee every control works. Remaining work includes
  local provisioning, web preferences, app and panel control, system monitoring,
  programs, tasks and calendar, voice, photos, pictures, library, desktop actions,
  MCP management, optional services and full migration. The reference guest
  scenarios and desktop release gates are outstanding.

### Reproduce with a private session

Build the workspace and UI as in the [README](../README.md). Run these inside a
disposable home with private XDG roots and session bus. The argument points to a
checkout of the KDE reference.

```sh
tests/assistant/smoke.sh ../happy-bot-kde
tests/assistant/smoke.sh ../happy-bot-kde portable
tests/plasma/smoke.sh ../happy-bot-kde
tests/plasma/reference.sh ../happy-bot-kde
tests/desktop/smoke.sh ../happy-bot-kde --wayland
```

At the first assistant checkpoint, the two assistant runs passed 15 checks each,
the panel passed 16 and the desktop suite passed 22 plus four Sway checks. The
reference QML suite ran 473 checks against the staged pages. A separate nested
KWin and Plasma session exercised the panel beside the launcher, typing, opening a
file and returning to Home. Checks include the shared application, live Native
and mascot changes, keyboard focus, nested settings, a mock provider, refusal of
a hosted handoff and a recording opener. These results cover the tested states
only. In particular, first-run setup on a clean distribution, non-KDE desktop
integration and a full visual comparison of each page are still open.

## Web finder and desktop session · 12 December 2026

The finder accepts explicit web searches, opens HTTP and HTTPS results, displays
site icons from available local caches, and lets the user pin, hide and restore
sites. A pin stores the homepage. Optional browser suggestions use temporary
copies of history databases from Firefox, Chromium and Ladybird families.
Clearing suggestions invalidates delayed saves, including across a restart.
Removing a recent entry leaves source databases untouched. The synthetic
contract tests use Firefox, Chromium bookmarks and KDE activity fixtures.
More variations of the browsers' schemas and real profile sizes need coverage.

The shared app listens for a second launch and for settings, setup and saved
chat requests. On Plasma it can start on the floating button. The regular
Wayland host remains available with `happy-bot app window`. A private KWin
session exercised the floating button, Home, typing into the finder, opening
Settings over the finder, resizing the bar from 11 to 17 grid units, switching
to an icon, returning to the field and reading back `Meta+H`. The compositor
in that test had global shortcuts disabled. The result establishes assignment
and readback only. Login startup and physical display changes still need checks.
The shared tray icon depends on tray support in the session.

### System info and thermal alerts

The background sampler starts with the Wayland session. **System info** shows
processor, memory, network, disk and graphics readings where available.
**Settings → Notifications → Adjust sensor readings and alarms** supports
per-channel limits, offsets, notes and Ignore. Desktop notifications depend on
`notify-send` and the desktop's notification service.

A high reading alone does not establish overheating. The [Linux driver
documentation](https://docs.kernel.org/hwmon/k10temp.html) distinguishes
cooling control (`Tctl`) from die temperature (`Tdie`). The sampler applies
driver thresholds only to their own channels. In Recommended mode it leaves
unknown CPU limits unset. It preserves hardware alarms and sensor faults.
The heat expression uses the chosen channel's high or critical threshold.

AMD lists 100 °C as the maximum operating temperature for the
[Ryzen AI Max 385](https://www.amd.com/en/products/processors/laptop/ryzen/ai-300-series/amd-ryzen-ai-max-385.html)
and [Ryzen AI Max+ 395](https://www.amd.com/en/products/processors/laptop/ryzen/ai-300-series/amd-ryzen-ai-max-plus-395.html).
These are the two [Framework Desktop model options](https://frame.work/product_specs/framework-desktop-mainboard-amd-ryzen-ai-max-300-series)
covered by the model check. A matching `k10temp` or `zenpower` die channel with
no reported upper limit gets one normal-priority advisory after a continuous
minute **above** 100 °C. A sample at the limit or a long gap breaks the streak.
No model-based limit is assigned to a board probe, control value or chiplet.
Absence of a notification cannot establish a safe operating temperature.

`cargo test -p happy-bot-daemon --locked system::` exercises the model rules,
overrides, sample gaps, repeated SMART reports, activity cues and dismissal.
`tests/system.sh` runs the Rust daemon and CLI with a private process namespace,
synthetic sensors and a recording notifier. It verifies one immediate device
alarm, suppression after changing the rule, rejection of a stale process,
protection of the daemon and an audited request to quit a test child. Real disk
authorization, third-party hardware and notifications under sustained physical
load remain unverified. No stress test or system-wide permission change is
part of the automated suite.

## Answers, controls and organizer · 12 December 2026

- The panel, Home and Calculate use the Rust evaluator for arithmetic, units,
  dates and times. Characters and calculator answers can be copied. The Qt
  host owns the clipboard under Wayland. Offline calculations can use qalc
  when present. Ordinary typing does not fetch exchange rates.
- Quick Settings reads available controls from the session. The command path
  shares actions for sound, brightness, media, network, Bluetooth, night light,
  appearance and session controls. Older replies cannot overwrite a newer
  change. A missing service may leave a control unavailable. Verify actual
  effects on each supported desktop before release.
- The daemon delivers alarms while logged in. Private reminders and Markdown
  tasks survive a daemon restart. Checklist edits preserve groups and nested
  tasks, update due reminders and advance recurring items. The notes and task
  tools share checked writes and reversible edits. A later edit invalidates
  the corresponding undo.
- The calendar supports four world clocks, DAV discovery and selection, events,
  contacts and version-checked changes. The test server runs on loopback.
  Remote calendar recurrence expansion depends on the server. Mail and local
  calendar server provisioning remain separate work.

In separate nested Plasma sessions, the original widget and the rewrite used
the same private daemon, model fixture, mascot and keyboard input. With the
launcher and panel field in the same order, the panel answer, Home preview and
Calculate view had matching geometry. The field copied 42. Both versions
showed 87 on Calculate. The Rust field also retained focus and copied 87 on
the next Enter. Popup placement follows the actual field. A transient scroll
bar can reserve extra space until the page closes.

The checkpoint passed 473 reference QML checks, 16 panel checks, 24 assistant
checks in each of the two builds, 22 desktop checks and the Sway launch and
recovery checks. `tests/assistant/smoke.sh` runs the real task form, changes a
control, exercises out-of-order replies and checks account isolation against a
DAV fixture. Test captures and logs stay outside this checkout.

## File and web sources, documents and connected tools · 12 December 2026

- Plasma exports a session KRunner service from the daemon. It shares quick results,
  the user's file index and the one-use activation checks. Selecting Ask starts a
  new turn and sends its response to a notification. Prompts that need confirmation
  are declined in that path. In a disposable Plasma login, the actual KRunner
  plugin copied 42 after typing `6*7` and pressing Enter. `tests/plasma/runner.sh`
  checks the allowed sender, a replay, stale activation, file identity, a Wayland
  activation token and a notification from a loopback model.
- Setup lists connected sources, common agent configurations and built-in indexes.
  Selecting a source probes it before saving. Invalid SearXNG choices leave the
  prior settings untouched. Use `happy-bot tools discover`, `tools list`, `tools
  import`, `tools set` and `tools remove` to manage connections. `role set` and
  `role clear` change assignments. Configurations with credentials in argv need
  attention before import. Only use trusted tools. A read-only declaration comes
  from the person configuring the server.
- Direct and on-demand tools are available to explicit assistant requests.
  Tool sharing with other programs needs `agent.serve_tools`. Sharing excludes
  chat state, undo and private memory. A program cannot use a chat's approval
  to run another action. `tests/search.sh` and `tests/assistant/smoke.sh` cover
  Local Only, redaction, changed configurations, allowlists and blocked calls.
- Document search remains separate from filename search. The selected folders,
  exclusions and OCR preference control the local index. It reuses the original
  [Potion 2M](https://huggingface.co/minishlab/potion-base-2M) and
  [Potion 8M](https://huggingface.co/minishlab/potion-base-8M) weights after
  size and digest checks. Rust stores passages in `file-index/rust.sqlite`,
  separate from legacy databases. A changed file is excluded until refreshed.
  The new format needs its own indexing pass. Binary inputs above 256 MiB are
  skipped. OCR requires English Tesseract data. PDFs use Poppler. Text, DOCX
  and ODT share a bounded reader with attachment previews where applicable.
- `tests/meaning.sh` needs no downloads. Pass a test folder containing both
  model directories for the extended checks. The extended run verified all
  six document scores against [Model2Vec 0.11](https://pypi.org/project/model2vec/0.11.0/)
  to three decimals. It also verified pause, restart, clearing, stale files,
  restricted paths, PDF text and real OCR of a rasterized page.
- Pending checks include provider package installation in fresh distributions,
  a clean SearXNG deployment, expired account credentials, large folders and
  non-English documents. Keep plugin execution and cross-desktop behavior
  separate from transport and QML test results.

## Storage locations · 18 December 2026

- `GET /storage`, `POST /storage`, `/storage/check`, `/storage/cancel` and
  `/storage/ssds` follow the reference wire shapes. The setup pages'
  `DownloadFolder.qml` reads, checks and changes the chat model, archive and
  picture folders, or all three at once. A refused folder now shows its
  reason, because the reply also carries it in `error`.
- Large downloads move in the background. A rename is used on one volume and
  a staged copy across volumes. Happy Bot's own chat and picture units are
  stopped, repointed and restarted. Settings, the library reader's folder and
  its tool-server argument change only after every file has moved. Failure
  or Stop reverses finished steps and restores unit text. Old copies are
  deleted last.
- Feature stores (history, search index, voices, generated pictures, service
  data, spending) are scheduled in `feature-locations.json`. A store with no
  data is created at the destination at once. Existing data moves before
  the next daemon start, under trusted per-user symlinks that search and file
  tools treat as private.
- The SSD check lists writable non-rotating volumes and measures the median
  of five passes of 2,048 direct 16 KiB reads in a fresh 64 MiB random file.

`cargo test -p happy-bot-daemon --locked storage` covers rename, undo,
conflicts, links, special files and unit repointing, plus route contracts for
checks, a failed and a completed models move, library repointing and a
feature move across a restart. `tests/assistant/tst_Storage.qml` drives the
real control in both packages: it reads the picture folder, shows the
private-folder refusal, moves a file and reports the result. A manual
isolated run moved 300 MiB from tmpfs to an SSD with a matching SHA-256 and
private modes. A Stop that arrived after the copy still restored the original.
Real engine units, removable and network drives, out-of-space failures,
the SSD check on several drives and the first-run wizard on a clean desktop
remain unverified. No move ran against the live profile.

## Windows, workspaces, panels, widgets, GUI, browser and notifications · 18 December 2026

Ported 40 assistant tools from Happy Bot KDE with the reference schemas,
result text, errors and approval risk:

- Windows and observe: `list_windows`, `active_window`, `focus_window`,
  `close_window`, `arrange_window`, `move_resize_window`, `set_window_state`
  (`tools/windows.rs`, KWin snippets in `tools/window_scripts.rs`). Window
  references accept an id, text or `current`. None or several matches fail
  with the candidate list, so a stale id never acts. Placements are recorded
  for `undo_change`. `close_window` polls KWin for three seconds and reports a
  window kept open by an unsaved-work prompt.
- Workspaces: `list_workspaces`, `desktop_action`, `activity_action`,
  `show_desktop`, `close_other_windows`, `find_window_with_text` and the
  saved layouts `save_layout`, `restore_layout`, `list_layouts` and
  `delete_layout` (`tools/workspace.rs`, layouts in the validated settings).
- Plasma: `list_panels`, `change_panel` (`tools/panels.rs`) and
  `list_widgets`, `add_widget`, `configure_widget`, `remove_widget`
  (`tools/widgets.rs`, weather stations in `tools/weather.rs`). Every change
  is read back from the shell. An added widget can be undone. Undo removes
  it, so it needs approval like `remove_widget`.
- GUI: `ui_snapshot`, `ui_press`, `ui_set_text`, `ui_get_text`,
  `press_keys`, `type_text` (`tools/gui.rs`) on a new AT-SPI client
  (`atspi.rs`, `atspi/snapshot.rs`, `atspi/actions.rs`, `atspi/web.rs`), and
  `selected_text`, `take_screenshot`, `record_screen`, `pick_color`
  (`tools/screen.rs`). Keys use the shared RemoteDesktop portal adapter
  (`typing.rs`), which asks for consent once.
- Browser: `browser_tabs`, `switch_tab`, `close_tabs`, `read_page`,
  `fill_form` (`tools/browser.rs`) through the browser's accessibility tree,
  as in the reference. No extension or debugging port is used.
- Notifications: `recent_notifications`, `open_notification`
  (`tools/notifications.rs`) over a Plasma notification watcher and private
  runtime record (`notices.rs`). They are offered only while the watcher is
  registered.

Safety follows the reference. Per-call classification (`desktop::classify`)
makes these calls `danger` before approval: a press on a destructive label,
Delete combinations, Enter in a terminal, typing into a browser page field
(or where the field cannot be checked) and risky notification buttons.
Only an approved web-typing call carries the dispatcher's internal marker.
Password fields are never read or typed into, and `fill_form` never submits.

`kwin.rs` and `typing.rs` are verbatim copies of the desktop-context branch,
so the merge is trivial. Both are marked `allow(dead_code)` in `linux.rs`
until every helper has a caller.

### Evidence

`cargo test --workspace --locked` passed: 63 daemon unit tests, 12 of them
new, and 50 contract tests, 3 of them new. The new scenarios in
`crates/daemon/tests/contract/desktop_windows.rs` and `desktop_gui.rs` run
each tool through a real assistant turn with a scripted model. They use a
private `dbus-daemon` with no service activation, mock services
(`fixtures/desktop/services.py`), the unchanged KWin and Plasma scripts
executed in Node (`fixtures/desktop/kwin.js`) and fake `qdbus6`, `spectacle`
and `wl-paste`. Each assertion reads the mock state back:

- `gate.windows.left-and-right` places Firefox at 0,0 960×1036 and Konsole
  at 960,0 960×1036.
- `gate.windows.close-named` marks Kate closed and reports KWrite still open
  behind its prompt.
- `gate.desktop.new-desktop` appends "Office" and keeps the current desktop.
- `gate.gui.click-save` checks the file written by the Save action.
- `gate.gui.type-address` covers portal consent, the saved grant and the
  focused field's text.

The scenarios also cover the stale-id refusal, undo of a window state,
switching desktops and activities, layout save and restore with the
geometry read back, approved and denied deletions, a panel move and a
rejected one, widget settings that were and were not kept and undo of an
added widget. They check snapshot refs, a denied destructive press,
password privacy, a refused browser password field after approval, tabs
switched and closed with the tab strip read back, page text and form
filling. Notification grouping, dismissed counts, a denied risky button,
the default action, the colour picker, selected text and a saved
screenshot complete the run. `cargo fmt --check`, Clippy with warnings
denied, `cargo build --workspace --locked`, `desktop/build.sh`, both
`tests/assistant/smoke.sh` runs (KDE and portable) and
`tests/plasma/smoke.sh` passed with the reference checkout.

### Not verified

All tool evidence comes from mocks. Nothing ran against the live KWin,
Plasma shell, AT-SPI bus, portal or notification server, and no nested
`kwin_wayland` session was used. Repeat on a disposable Plasma session with
real Firefox, Kate and KWrite before claiming these workflows. GNOME,
COSMIC and Hyprland return each capability's unavailable error. Sway is not
installed here, so the Sway-only parts were skipped. The GitHub `cargo test`
container lacks dbus-daemon, Node.js and PyGObject, so the three scenarios
log a skip there. Weather station lookup (`qml` with Plasma's weather
engine) and `record_screen` were checked only by unit tests and code review.

### Deviations

- Typing into a terminal is always `danger`. The reference raised it only
  for a risky command or a newline, but its shell classifier is not ported.
- After a failed accessibility call the AT-SPI connection is rediscovered.
  Happy Bot never restarts `at-spi-dbus-bus.service` as the reference did.
- `open_notification` falls back to `gio launch` with the notification's
  exact desktop entry. The reference used its fuzzy application matcher,
  which is not ported.
