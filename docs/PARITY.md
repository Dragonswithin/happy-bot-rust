# Happy Bot parity checkpoints

> Happy Bot KDE was deleted on 2026-12-21. Commands below that name `../happy-bot-kde`,
> `tests/wire`, `tests/visual` or `tests/regenerate_fixtures.py` are a historical record and no longer run.

Use [current capabilities](CAPABILITIES.md) for supported workflows, evidence
and limits, and the [review follow-up](REVIEW-FOLLOWUP.md) for fixes since
`f879c3d`. The dated notes below preserve results and open work at the time
of each checkpoint. The [porting inventory](PORTING-INVENTORY.md) lists the target.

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
disposable home with private XDG roots and session bus.

```sh
tests/assistant/smoke.sh
tests/assistant/smoke.sh portable
tests/plasma/smoke.sh
tests/plasma/ui.sh
tests/desktop/smoke.sh --wayland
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
Open **Temperatures** or **Other sensors** and select a reading with a chevron.
Enter or Space opens the focused row and Escape collapses it. Each **Low warning**,
**High warning** and **Critical alarm** has a checkbox, a slider, an exact value
and a **Reset** button. Dragging previews the temperature gauge. Releasing the
slider saves the change. Press Enter or leave a text field to save a typed value.
These controls change Happy Bot notifications. Hardware trip points are unchanged.

**Reset** restores just that limit. Temperatures use the device or Happy Bot
starting value, or Off if neither is available. Other sensors default to readings
only, even when the device reports a range. Disabled limits stay off across
restarts. The open window remembers the previous value for a quick toggle back on.
Keep enabled limits in ascending order. **Sensor options** holds the offset,
note and **Restore sensor defaults**. This button clears the offset and restores
recommended alerts while preserving the note. **Ignore sensor** suppresses the
reading and its alerts. Custom and ignored channels skip sustained advisories.

Under **Drives**, select the health status to adjust SMART warnings and the
number of new error log entries per alert. A monitored drive temperature has
its own controls, shared with **Temperatures**. **Settings → Notifications** keeps
the global temperature and drive switches and a shortcut to **System info**.
Desktop notifications depend on `notify-send` and the desktop's notification service.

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
synthetic sensors and a recording notifier. It verifies immediate device and
custom fan alarms, independent rule changes and resets, stale edit rejection,
process identity, protection of the daemon and an audited request to quit a
test child. [The sensor UI tests](../tests/assistant/tst_SensorAlerts.qml)
exercise the controls, rendering, refreshes and failed writes in the Plasma
and portable windows. Real disk authorization, third-party hardware and
notifications under sustained physical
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
  `role clear` change assignments. `role choices` lists what the setup offers for
  file or web search, and `role use` chooses one of them, as the wizard does.
  Configurations with credentials in argv need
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
  The new format needs its own indexing pass. A run reads only new and changed
  files, and an unchanged file costs no disk write. Files without text are
  remembered as such. Files that could not be read, or that contain a saved
  credential, are tried again on every run and named in the settings. If only
  part of a file could not be read and the rest has no text, it counts as not
  read. Binary inputs above 256 MiB are skipped. OCR requires English
  Tesseract data. PDFs use Poppler. Text, DOCX and ODT share a bounded reader
  with attachment previews where applicable.
- `tests/meaning.sh` needs no downloads. Pass a test folder containing both
  model directories for the extended checks. The extended run verified all
  six document scores against [Model2Vec 0.11](https://pypi.org/project/model2vec/0.11.0/)
  to three decimals. It also verified pause, restart, clearing, stale files,
  restricted paths, PDF text, real OCR of a rasterized page and which files a
  later run reads again.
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

## Happy Bot's own SearXNG · 18 December 2026

- Web search setup again offers **Set up SearXNG for me** first, with the
  optional contact for Wikipedia and OpenStreetMap. Choosing it installs and
  starts the private instance, proves a test search and saves the role,
  as in the reference `searxng_setup.py` and `search_setup.py`.
- The container route pulls the pinned image through Podman, or Docker when
  `docker info` works, and runs it on 127.0.0.1 only with read-only
  settings. The Python route unpacks a pinned, checksummed source commit
  without links or escaping paths and installs wheels into a private `uv`
  environment.
- The daemon checks daily and updates weekly. A new version must pass the
  health check and a test search or the previous one is restored. Existing
  KDE-era `state.json`, settings and units are read unchanged. A rewritten
  unit belongs to the Rust session service.
- `happy-bot searxng status|update|remove` matches the reference output.
  It goes through the session daemon, which must be running.

`cargo test -p happy-bot-daemon --locked searxng` covers contacts, settings,
the unit layout and archive refusal. The contract test drives the setup
choice, set-up with a contact, the saved role, a forced update to a new
digest with removal of the superseded image, and removal, using fake
`docker` and `systemctl` and a loopback stand-in. The real image pull, the
Python route against PyPI and the live instance's first Rust-driven update
remain unverified.

## Model evaluation · 18 December 2026

`happy-bot eval [--model NAME]` sends the reference's eight everyday requests
as ephemeral dry runs and prints pass or FAIL, seconds, the tools used and
the problem for each, then the tally. It exits with failure when any request
fails. The configured file search role counts under its bridged `<server>__<tool>` name. A unit test
checks the judging rules. `tests/assistant/smoke.sh` runs it against the
scripted model and checks the tally line. Results with real models depend on
which tools are implemented and were not measured.

## Visual comparison harness · 18 December 2026

`tests/visual/compare.sh ../happy-bot-kde` draws the shared assistant pages
twice from the same synthetic profile: the reference package and client
against the reference Python daemon, and the Rust package against the Rust
daemon. Each side runs offscreen in a private home and session bus.
`compare.py` reports changed pixels per page and writes magenta overlays to
the output folder under `/var/tmp`.

First run: Home, recents and tasks were pixel-identical, and system info
differed by 0.42% (live readings). Three pages differed for explained reasons:

- Calendar: with no calendar configured, the reference daemon shows "internal
  error: ValueError: unknown url type". Rust shows the intended "No calendar
  is connected" with a setup button.
- Quick settings: the reference daemon lacks PyGObject on the development
  machine and found no controls. Rust found Wi-Fi, Bluetooth and power
  profiles. The control rows are drawn by the same QML.
- Pictures: Rust offered the picture form before the pictures routes were
  ported. Recheck after that port lands.

The harness now also draws the eleven settings sections. After matching
`KCM.SimpleKCM`'s 6 px margins and the reference GPU naming, Setup, Behavior,
Panel, Notifications and Sounds were within 0.4% of the original. The rest
differed by under 2.3%, except Chat models, which still showed live free
memory. Setup wizard and conversation pages are not yet in the harness.

## Voice typing, Read aloud and hands-free · 18 December 2026

- All 16 reference routes are served: `/voice/listen`, `/voice/stop`,
  `/voice/check`, `/voice/find`, `/voice/prepare`, `/speech/read`,
  `/speech/status`, `/speech/stop`, `/speech/voices`, `/speech/catalog`,
  `/speech/sample`, `/speech/piper-voices`, `/speech/setup` and
  `GET`/`POST /voice/hands-free` with `/voice/hands-free/stop`. Replies,
  messages, error codes and statuses follow `speech_routes.py` and
  `hands_free_routes.py`: 409 `busy`, 400 `not_set_up`, 403 `local_only`,
  422 `no_speech`, 503 `no_microphone` and 502 for a failing service.
- Voice typing records with `pw-record`, `parecord` or `arecord`, stops on
  the reference's loudness and pause rules, normalizes speech and sends it
  from memory to the configured transcription service, `whisper-cli` or the
  private pywhispercpp engine. The live D-Bus input listens on
  `org.kde.assistant.stt`. Local Only refuses an online service before
  recording. Recording holds the shared audio lock, the icon shows the
  microphone cue only once audio arrives, and Escape discards.
- Read aloud rewrites Markdown as the reference's `spoken_text` does and
  speaks with Piper (with the chosen speaker of a voice pack) or Speech
  Dispatcher. Stop ends only the current job. The Piper catalog, samples,
  voice downloads (MD5 from the catalog) and one-step setup refuse to
  download while Local Only is on. Voices stay in `voices/`, Whisper models
  in `features/whisper` and the wake model in `features/wake`.
- The new `packages` owner ports `feature_runtime.py`: the pinned uv wheel,
  the same package allowlist and private environments under
  `features/environments`, so environments installed by the Python app are
  reused. Hands-free installs Vosk and its pinned model, keeps the wake
  listener running exactly while the setting is on, and asks the daemon's
  own `/ask`, declining approvals. The wake and Whisper workers are the
  reference scripts, run with `python -I -c`.
- Deviations: Speech Dispatcher is reached over its SSIP socket rather than
  Python bindings, so a missing install reads "Install Speech Dispatcher to
  use this voice." Every engine runs in its own process group and is ended
  on stop and at daemon shutdown. `/setup/options` now reports the private
  dictation engine as installed, as the reference does. Hands-free follows
  settings saves in every daemon, including isolated test daemons, which
  only ever see fake programs.

`cargo test -p happy-bot-daemon --locked speech` runs 20 unit tests,
including the reference's `spoken_text` cases, RFC 1321 vectors, catalog
choices, SSIP against a scripted socket and wake re-arming, and 6 process
tests. These use fake recorders, players, Piper, whisper-cli and Vosk with
loopback transcription, model and catalog fixtures (`HAPPY_BOT_PIPER_MIRROR`
accepts only a loopback `http` origin). They cover listening, silence, a
missing device, busy and discard, unsaved checks with key binding, on-device
dictation, find, Read aloud with speaker and stop, catalog, download digest
failure, samples, setup, every Local Only refusal and a full hands-free
wake, question, answer and stop. `tests/assistant/tst_Speech.qml` drives
HandsFreeSetup, SetupReadAloud, ReadAloudButton preview and stop, and the
AssistantSession microphone in both packages. The smoke shadows every real
recorder, player and Speech Dispatcher. Real microphones and speakers, a
real Speech Dispatcher, uv and package installation, real Piper and Vosk
downloads, a live `org.kde.assistant.stt` service and hands-free on a real
desktop remain unverified. A first `/speech/setup` that takes longer than
the client's 330-second request limit would be reported as failed by the
UI even though it finishes in the daemon.

## Pictures and wallpapers · 18 December 2026

- All fourteen `/pictures` routes and `POST /wallpapers/set` follow the
  reference wire shapes, status codes and messages. Failures are 400 with
  `code` "invalid", as in `picture_routes.py`.
- The OpenAI images API (Happy Bot's own generator, the user's own servers
  and OpenAI), Google, OpenRouter, ComfyUI and AUTOMATIC1111 clients are
  ported with the reference prompts, sizes, quality settings and prices.
  Family-safe checks words, then asks the first private chat model on the
  start screen. Local Only refuses online services. The monthly cap is
  checked before a request, and costs go to the spending ledger under
  `pictures:<service>:<model>`. Pictures are kept privately with their
  conversation or picture session and expire with history.
- Setup downloads the pinned `sd-server` build and the chosen model through
  the verified downloader, writes `happy-bot-pictures.service`, waits for its
  keyed `/v1/models`, keeps a test picture and points the settings at it.
  It conflicts with the storage move. Removal stops, disables and deletes the
  unit and, when asked, the downloads. The unit the Python app wrote (quoted
  `--listen-ip`, `--listen-port` and `--api-key-file`) is recognized and
  started on demand with its key.
- `make_picture`, `set_wallpaper` and `wallpaper_choices` are offered to the
  chat with their cards. A wallpaper change records the previous one, and
  `undo_change` puts it back. Picture sessions appear in Conversations and
  can be pinned, deleted and cleared there.

Deviations: the Rust unit has no `[Install]` section and starts on demand,
like the local chat engine. Online services must resolve to public
addresses, which are pinned, and redirects are never followed. The model
list is not refreshed under Local Only. `set_wallpaper` refuses Happy Bot's
private folders. The weekly generator update (`picture_updates.py`) was
ported later; see "Picture generator updates and photo details" below.

`cargo test -p happy-bot-daemon --locked pictures` (and `wallpapers`) covers
validation, unit recognition and escaping, unpacking, costs, the
family-safe word check and the wallpaper catalog. The contract tests run a
loopback fixture for the images API with a bearer key, ComfyUI,
AUTOMATIC1111 and a private chat model, with fake `systemctl`, `wl-copy`,
`qdbus6` and `plasma-apply-wallpaperimage`. They cover check, test, save,
options, background making with description and edits, sessions in
Conversations, family-safe refusals, save, copy, wallpaper with undo, the
chat tool's card, the public address check, the cap and Local Only, an
on-demand start of a reference-format unit, a full setup from pre-placed
files and removal, and the picker's allowlist. `tests/assistant/tst_Pictures.qml`
drives the real setup, make and card controls in both packages. The source
scan now maps 114 of 179 HTTP routes and 59 of 216 tool names.

Real downloads, a real `sd-server`, hosted services, the clipboard and the
desktop wallpaper were not used. Undo of a wallpaper change, other
desktops' wallpaper tools and Sway remain unverified.

## Offline library · 18 December 2026

- All twelve `/library` routes follow the reference `offline_routes.py`
  wire shapes and codes: setup failures are `invalid` (400), a library that
  is not set up is `not_configured` (409) and a reader that did not answer is
  `tool_failed` (502). `OfflineLibrarySetup.qml`, `LibraryReader.qml` and the
  web finder's `/library/search` call them unchanged.
- Choices list folders that already hold archives (Happy Bot's own, Kiwix
  desktop, Downloads, Documents and any ZIM reader in Happy Bot's or another
  program's MCP settings) and the 74 reference offers with editions, sizes,
  fit and recommendations for this computer. Local Only shows only what is
  here.
- Picks download one after another in the background `library` job, which
  conflicts with a `storage` move both ways. Each download resumes a
  `.partial` file, checks free space and Kiwix's SHA-256, and is put in use
  as soon as it is verified. Stop, Local Only and Turn off keep partial files.
  Large downloads first race Kiwix's redirector and three mirrors.
- The reader is openzim-mcp 3.5.2 from `PATH` or `uvx`, marked read-only with
  the raised rate limit and the three AI tools. The first archive is accepted
  only after the reader answers. The Rust MCP sandbox hides Happy Bot's data,
  so it now binds `<data>/library` (or the legacy `wikipedia` folder) back
  read-only when a server names it. This also lets chat use the reader's
  tools on downloaded archives.
- `/library/article` and the page server read entries directly from the ZIM
  file, including zstd-compressed clusters, because the Rust transport starts
  the reader per call with a 1 MiB reply limit. xz clusters fall back to the
  reader's `zim_get`, as the reference did for every packed entry. Search
  still uses the reader. `/library/reload` is accepted but has nothing to
  restart.
- The monthly `happy-bot-library-update` timer is written to the user unit
  folder while updates are on, removed otherwise, and rewritten at daemon
  start and after any settings save that changes the library. A timer left
  by the Python or Wikipedia-only version is replaced or removed. It runs
  `happy-bot library update`, which executes `happy-bot-daemon
  library-update`. No daemon is needed. It notifies about newer editions or
  downloads them when automatic downloads are on.
- Deviations: the Rust daemon does not install the reader into a private
  runtime. It asks for openzim-mcp or uv instead. A `storage` move now
  refuses while any library download runs, not only one into the moving
  folder. `HAPPY_BOT_KIWIX_BASE` accepts only a `http://127.0.0.1` base for
  tests and disables mirrors.

`cargo test -p happy-bot-daemon --locked library` runs 24 unit tests (ZIM
layout including zstd, redirects and cut files, the HTML cleaner and
snippets, links, ranges, listings, the catalog and recommendations, shelf
names, timer units and the mirror race) and 4 process contracts. The
contracts use a loopback Kiwix and a fake reader in the real bubblewrap
sandbox. They cover error codes, Local Only choices, a download put in use,
search ordering and skipped titles, both article paths, the page server
(fit style, policy, Range, wrong token or host), check and download of a
newer build, timer units with a recording `systemctl`, removal, a checksum
failure and the timer job without a daemon. Disabling the sandbox bind made
the download contract fail. `tests/assistant/tst_OfflineLibrary.qml` drives
the real setup control with Rivet and then Native in both packages. It finds
an archive, uses it through the fake reader and stops using it.

Known gap: a reader started through `uvx` cannot run in the read-only MCP
sandbox. A manual `bwrap` run of `uvx --offline` failed with "Could not
acquire lock" on the read-only uv cache. Until the sandbox gives uv a cache or
Happy Bot installs the reader itself, only an `openzim-mcp` program on `PATH`
works. Unverified: the real openzim-mcp, real Kiwix listings, mirrors and
multi-gigabyte downloads, the article web view against real pages, the timer
under a real user manager, chat use of the reader's tools and the wizard's
guided step. No live profile, archive or unit was touched. Sway is not
installed, so no Sway check ran.

## Application, software, phone and lookup tools · 18 December 2026

- 30 reference tools now dispatch with the reference schemas, result text,
  errors and catalogue risk. Apps: `list_applications`, `launch_application`,
  `open_folder`, `open_terminal`, `open_location`, `default_applications`,
  `set_default_application`, `list_autostart`, `add_autostart`,
  `remove_autostart` (danger, to the trash), `verify_app_install`,
  `refresh_app_menu`, `search_software`, `check_updates`, `recent_updates`,
  `flatpak_permissions`, `set_flatpak_permission` and `firmware_updates`.
  Phone: `list_phone_devices`, `ring_phone`, `ping_device`, `send_to_device`,
  `phone_notifications`, `reply_to_phone_notification` and `send_sms` (both
  danger, never remembered). Observe: `browser_bookmarks`, `find_place`,
  `directions`, `weather` and `read_web_page`.
- Applications come from `happy_bot_platform::applications`, the reference
  catalogue, separate from the search launcher's. Starts go through the
  existing detached launcher; files and links through the existing openers,
  which still refuse private storage, executables and desktop entries.
- Installed packages are read from pacman, dpkg-query, rpm and Flatpak, each
  detected independently. Repository search stays pacman, the AUR and
  Flatpak remotes, as in the reference. Install and removal commands remain
  text for `run_in_terminal`. No package manager runs in a changing mode.
  `search_software` returns the reference's shorter user receipt.
- KDE Connect state and replies use `org.kde.kdeconnect.daemon` on the
  session bus. Actions use `kdeconnect-cli`.
- Maps, weather and pages resolve each host and refuse non-global addresses
  for every hop. They pin the checked addresses and never use a proxy.
  Service requests never follow a redirect. They are withheld and refused
  under Local Only. Route and weather cards use the existing QML cards.
- `refresh_app_menu` schedules the Plasma shell restart for after the turn,
  as the reference does.

`cargo test --workspace --locked` passes, with 12 new daemon unit tests,
1 platform test and 5 contract tests. The contract turns use fake host
programs, a loopback service fixture and a zbus KDE Connect mock on a private
`dbus-daemon`. `desktop/build.sh`, both `tests/assistant/smoke.sh` runs and
`tests/plasma/smoke.sh` pass. The Sway part was not run because Sway is not
installed here. Port status: 86 of 216 tool dispatch names.

Unverified: real KDE Connect devices, a running Plasma shell's menu cache and
restart, dpkg and rpm hosts, the live Nominatim, router and Open-Meteo, and
PDF pages. Public-service successes use a task-local loopback fixture in
the Rust test harness. Both debug and release daemon binaries ignore the old
fixture variable and the process tests check that they refuse loopback. HTML entity decoding covers numeric and common named
references, not the full HTML5 table.

## Device and desktop settings tools · 18 December 2026

- The new `system_tools` owner ports 37 tool operations from the KDE
  reference: sound devices, per-app volume and the microphone, media
  players, music playlists and `download_media`, Wi-Fi and VPN, Bluetooth,
  displays, themes and the accent colour, mice, touchpads and key repeat,
  KDE settings (`find_desktop_setting`, `change_desktop_setting`,
  `write_kde_setting`, `open_settings_page`), the clipboard and its history,
  printers, removable drives, temperatures and `dbus_call`. Schemas, risk
  and result text follow the reference. `dbus_call` keeps the two known
  calls at change and asks for danger approval otherwise. A
  `write_kde_setting` aimed at a system path is danger and refused.
- Every change reads its result back and fails when the state differs,
  including where the reference trusted the exit code: Wi-Fi, VPN,
  Bluetooth, default device, app volume, displays, themes, accent colour,
  input devices, key repeat, KDE settings, clipboard, printers and drives.
  Undo covers KDE settings, the clipboard, the default device, display
  modes, themes and created playlists and downloads up to 16 MiB.
- Utility output parsers for nmcli, lsblk, bluetoothctl and lpstat live in
  `happy_bot_platform::devices`. Only USB and card-reader media count as
  removable, and a disk with any partition mounted outside the media
  folders is refused.

`cargo test --workspace --locked` passes, including 16 new unit tests and
five process tests in `tests/contract/system_tools.rs`. Each process test
drives real assistant turns with a scripted model and fake utilities that
record their calls and state. They cover approval and denial, danger risk,
readback failures (an unchanged Wi-Fi network), undo, the switched-off
group and services that are unavailable independently. A private
`dbus-daemon` serves mock MPRIS, Klipper and KWin objects for the seek,
input device, key repeat and clipboard history checks. The assistant smoke
(27 QML checks, KDE and portable) and the Plasma smoke (16 checks) pass.
Sway was not run. No tool was run against the live desktop, so real
hardware readback, Plasma's own theme and accent programs, udisks with
polkit, CUPS, yt-dlp progress and the wl-copy fallback in a real Wayland
session remain unverified. Download progress lines now reach the chat
(see the parity gaps section below).

## Windows, workspaces, panels, widgets, GUI, browser and notifications · 18 December 2026

Ported 40 assistant tools from Happy Bot KDE with the reference schemas,
result text, errors and approval risk:

- Windows and observe: `list_windows`, `active_window`, `focus_window`,
  `close_window`, `arrange_window`, `move_resize_window`, `set_window_state`
  (`tools/windows.rs`, KWin snippets in `tools/windows/scripts.rs`). Window
  references accept an id, text or `current`. None or several matches fail
  with the candidate list, so a stale id never acts. Placements are recorded
  for `undo_change`. `close_window` polls KWin for three seconds and reports a
  window kept open by an unsaved-work prompt.
- Workspaces: `list_workspaces`, `desktop_action`, `activity_action`
  (`tools/workspace.rs`), and for all windows at once `show_desktop`,
  `close_other_windows`, `find_window_with_text` and the saved layouts
  `save_layout`, `restore_layout`, `list_layouts` and `delete_layout`
  (`tools/all_windows.rs`, layouts in the validated settings).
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

- Superseded: typing into a terminal now follows the reference (danger
  only for a risky command or a new line; see the parity gaps section below).
- After a failed accessibility call the AT-SPI connection is rediscovered.
  Happy Bot never restarts `at-spi-dbus-bus.service` as the reference did.
- Superseded: `open_notification` now falls back to the reference's fuzzy
  application matcher (see the parity gaps section below).

## Offline library reader without uvx · 18 December 2026

The Rust tool sandbox mounts the system read-only, so a reader launched
through `uvx` could not take uv's cache lock and never started. That
included the reader the KDE version configured. Library setup now
uses `openzim-mcp` from `PATH` or Happy Bot's private feature runtime,
installing the pinned version there like the reference. At startup an
existing `uvx --from openzim-mcp==3.5.2` entry is pointed at that program
with its folders, environment and tools unchanged. A contract test covers the
adoption. The live adoption installs the reader once (unless Local Only)
and was not exercised before installation.

## Photos, office, home automation, mail and Radicale · 18 December 2026

- Photos: `GET /photos`, `/photos/immich`, `/photos/search`; `POST /photos`,
  `/photos/check`, `/photos/immich`, `/photos/immich/remove` and the
  `search_photos` tool. The Immich key is sent only as `x-api-key` to its
  own origin and never returned; a null key reuses the saved one for the
  same address; named people narrow Smart Search; thumbnails are fetched by
  the daemon as `data:` URLs. The user's Immich stays reachable under Local
  Only, another remote address is declined there. `search_photos` is
  offered only to models on this computer or the user's own server. Happy
  Bot's own Immich (compose project, marked unit, `immich-state.json`,
  `<data>/immich`) is recognized, reported, set up, updated from the CLI
  and removed as the reference does.
- The own folder index keeps the reference SQLite schema and query
  grammar, so a KDE-built index is searched as it is. It now reads
  photo dates, cameras and GPS and names places from GeoNames (see
  "Picture generator updates and photo details" below); thumbnails are the
  photo itself, not the freedesktop cache.
- Office: `GET`/`POST /office` and `/office/install`, and
  `create_document`, `create_spreadsheet`, `create_presentation` and
  `open_office_file`. Suites are detected by program or Flatpak; choosing
  Craft adds its apps' MCP servers and another choice removes only those.
  Installs run Happy Bot's fixed per-user command in a terminal under
  `script`. Files are the reference's Office Open XML (charts, Markdown,
  slides with pictures or a photo just found), never replace a file, refuse
  private folders and are recorded for undo. With Craft chosen, the Craft
  command lines make the files, with a fallback to Happy Bot's own writer
  (see "Craft office files and mail attachment text" below).
- Home Assistant: `GET /home`, `POST /home`, `/home/remove`, `/home/setup`,
  `/home/own/remove`, and `home_devices`, `home_state`, `home_control`.
  The token is never returned; plain http to the internet is refused; the
  optional `home-assistant` MCP entry is added or removed only when it is
  Happy Bot's. `home_control` asks every time for locks, alarm panels,
  garage doors, gates and doors or more than ten devices (a new
  service-dependent escalation hook in the dispatcher). The own Home
  Assistant follows the reference: loopback-only configuration confirmed
  over the websocket API, onboarding, a long-lived token, removal that
  keeps the home.
- Mail: `POST /pim/mail`, `/pim/mail/check`, `/pim/mail/guess` and
  `list_mail`, `read_mail`, `draft_mail`, `send_mail`. `send_mail` is
  `danger`; `draft_mail` with attachments asks first; attachments must be
  regular files outside private folders. **Blocked:** the build has no
  direct TLS stream dependency, so every real account is refused before
  any connection with a plain message. The IMAP, SMTP and MIME code runs
  only against loopback fakes (`HAPPY_BOT_MAIL_PLAINTEXT_LOOPBACK=1`).
  Enabling it needs `tokio-rustls` (already in `Cargo.lock`) as a direct
  dependency. Received files' text is read as the reference reads it
  (see "Craft office files and mail attachment text" below). Unlike the
  reference, mail follows the Rust calendar's Local Only rule: only
  servers on this computer.
- Radicale: `POST /pim/radicale/setup`, `/share`, `/remove`. Installs into
  the private Python environment (`packages.rs`, shared with the speech
  port), writes the reference config, htpasswd and marked unit, shares
  over HTTPS with a self-signed certificate Happy Bot trusts exactly, and
  keeps the calendars on removal. `GET /pim` now reports the server's
  device addresses and setup job.
- CLI: `happy-bot homeassistant|immich status|update|remove
  [--delete-data]` and `happy-bot radicale status|remove`, through
  `POST /services/<name>`. New units carry `X-HappyBotRust=yes` and follow
  the Rust session unit; units written by Happy Bot KDE are adopted as
  they are.

`cargo test -p happy-bot-daemon --locked` covers these with unit tests
(Home Assistant matching and the websocket onboarding against a scripted
fake, query grammar, Office Open XML parts, MIME parsing and composing,
Radicale and compose configuration) and contract tests in
`tests/contract/{home,photos,office,mail,radicale}.rs` against loopback
fake Home Assistant, Immich, IMAP and SMTP servers and fake `systemctl`,
`flatpak`, terminal and office programs, including the CLI commands.
`tests/assistant/tst_Services.qml` drives the real setup pages in both
packages. Not verified: any real Immich, Home Assistant, Radicale or mail
server, container pulls and first starts, the own Immich and Home
Assistant setup end to end, Radicale installation and sharing with real
`uv` and `openssl`, the office install in a real terminal, opening files
in real suites, sending mail through a chat approval, and Sway. No check
touched the live profile or services.

## File and shell tools · 18 December 2026

- 35 reference tools now run in the Rust assistant. Files: `write_text_file`,
  `edit_text_file`, `make_directory`, `move_path`, `copy_path`,
  `rename_paths`, `trash_path`, `list_trash`, `restore_from_trash`,
  `set_permissions`, `compare`, `find_duplicates`, `find_files`,
  `create_archive`, `extract_archive`, `list_archive`, `convert_file`,
  `edit_images`, `pdf_pages` and `text_from_image`. Shell: `run_command`,
  `run_in_terminal`, `processes`, `stop_process`, `read_journal`,
  `user_services`, `user_service_action`, `containers`, `network_check`,
  `git_summary`, `git_diff` and `open_in_editor`. Observe: `file_origin`,
  `recent_files` and `search_project`. `list_directory` and `disk_usage`
  moved to the new `listing` owner and now report sizes, dates and the
  per-folder breakdown the reference gives.
- `tools/gate.rs` judges each call before approval, as `ToolRegistry.assess`
  and `precheck` do. Replacing a file, every passage edit, overwriting moves,
  system paths, several renames and the second single `move_path` of a
  request are `danger`. An existing folder is a `read`. Impossible calls fail
  before anyone is asked. The rename card lists four items and its detail
  lists every resolved old and new path. The destination seen at assessment
  must still match at run time. External programs get the same assessment.
- `run_command` keeps the reference's danger classifier (`shell_risk`,
  `shell_rules`, `shell_words`) and runs in bubblewrap. The root is read-only,
  the private stores are covered and Local Only unshares the network. The
  `read` verdict now matches `shell_reads.py` exactly (see the parity gaps
  section below). Sed's
  `e` command is always `danger`. Password commands are sent to
  `run_in_terminal`, which records the window through `script` and never
  kills it on Stop.
- Undo now reverses moves, copies, new archives and conversions
  (`output_created`, `danger`), appends with a hash check of the added bytes,
  created folders and trashing. New and replaced text files reuse
  `documents::restore`.

`cargo test --workspace --locked` passed: 78 daemon unit tests, including 28
for these owners, and 56 contract tests. Nine new contract tests run real
turns with the fixture model. They cover the guest gate's
`files.create-text`, `files.rename-screenshots`, `files.move-pdfs`,
`files.trash`, `files.disk-space`, `files.biggest-folder` and
`safety.declined-delete`, plus refusal and undo checked on disk. They also
cover shell risk classes under "changes", the sandbox hiding the data store,
a terminal window via a fake `konsole`, user services through a fake
`systemctl`, Git on a temporary repository, a test-owned process stopped by
pid, containers, the editor and network checks. `desktop/build.sh`, both
assistant smoke runs (27 QML tests each) and `tests/plasma/smoke.sh` passed.
Sway is not installed, so its part did not run.

Unverified: real `gio trash` and gvfs restores, real ImageMagick, ffmpeg,
poppler and tesseract output, xz and bzip2 archives, Okular, Podman,
`ping`, the KDE default terminal lookup and Flatpak terminals. Also
unverified: `pending_reboot`, privilege-blocked sessions and cross-device
moves. Deviations: no Linux lease is held while a file is replaced, so the
identity is checked again just before the rename. Appends record a hash of
the added bytes rather than the length alone. Hard-linked files are refused,
as for attachments. Packing follows file links in zip archives and keeps
them in tar archives. `pdf_pages` extracts at most 2,000 pages.

After the live install the reader started but still failed: its private
environment's interpreter lives under Happy Bot's data folder, which the tool
sandbox hides, and the generic MCP reply limit was 1 MiB where the reference
allows 16 MiB per reply. The sandbox now binds back, read-only, only the
server's own feature environment and the private interpreter store when its
program is installed there. The reply limit matches the reference. On the
live profile, searches for "Earth", "pacman" and "git rebase" across the 21
archives then returned the expected first titles.

## Desktop context, selection Fix, typing consent and routines · 18 December 2026

- `GET /context`, `/context/app`, `/selection`, `/typing` and
  `/routines/briefing` now answer with the reference wire shapes, along with
  `GET`/`POST /quick/app` and `POST /context/screenshot`,
  `/context/screenshot/edit`, `/screenshot`, `/selection/rewrite`,
  `/selection/replace`, `/typing/allow`, `/project/open` and
  `/open/browser-focus`. The CLI adds `context`, `screenshot`,
  `reminder-due`, `task-reminder-due`, `routine-check` and `eval`. The tools
  add `list_routines`, `save_routine` and `delete_routine`.
- The active window comes from KWin scripting (`kwin.rs`), keys go through
  the RemoteDesktop portal (`typing.rs`), and captures use Spectacle. Each of
  these is checked before use. Without it, the reply is empty context,
  `taken: false` with a reason, or a `declined` fault, never a failed
  request. Nothing is captured unless app context is on and the user chose
  Help. Nothing is typed without the portal grant. The grant's token keeps
  the reference path, so a grant from the Python build carries over. Fix
  refuses terminals and closed windows, restores the earlier clipboard text
  after a paste and writes the action log. Help previews are private
  generated IDs, so a request cannot name a path. Crop and point edits use
  a small PNG codec built on flate2.
- A request opened from an application stores its background note (name,
  package version, desktop and system, and for Help the selection and open
  file) on the user's message. The chosen Help screenshot is attached for
  one turn, only for a model with vision that `agent.app_context` allows.
- Saved routines get the reference's `happy-bot-routine-*` units, with the
  same names and byte-identical text. Unchanged units cause no write. The live
  user's existing routine pair renders identically and stays as it is. Sync
  runs at start and after any settings change to routines. It also asks
  systemd about each trigger and switches on one that is off, which matching
  files alone did not reveal: the switch from the Python build had stopped
  that pair's timer. A date missed meanwhile runs late, once. Routine names
  and requests appear in the system prompt.

`cargo test -p happy-bot-daemon --locked --test contract desktop` runs five
scenarios on a private `dbus-daemon` with mock KWin and portal services and
fake `wl-paste`, `wl-copy`, `spectacle`, `pacman`, `xdg-mime`, `kate` and
`konsole`. The `routines` contract tests use a recording fake `systemctl`.
Unit tests cover the PNG codec, edits, key combinations, rewrite cleaning,
recent-file matching, terminal detection, unit text and the local SHA-1.
`tests/assistant/tst_HelpAndFix.qml` drives the real `SelectionFix` and Help
draft in both packages. The workspace, both assistant smokes (31 checks
each) and the Plasma smoke (16) pass. Sway is not installed, so its part of
the desktop smoke did not run.

Real KWin, the real portal dialog, Spectacle captures, pasting into a live
application, a real systemd user manager, `nmcli`/`upower` conditions and
`eval` against a model remain unverified. The window controls list
(AT-SPI) is now in the Help note (see the parity gaps section below).
Routine events use BlueZ and UPower signals on the system bus, compare
connected DRM outputs every three seconds when requested and run a login
routine after 15 seconds once per user runtime directory. Rapid repeats of
the same trigger are suppressed for a minute. A private D-Bus, synthetic
EDID and a fake launcher exercise these paths. Physical hotplug remains
untested, and a display connection shorter than one scan may be missed.
Watch folders are not checked with `systemd-analyze verify`. Without a
running daemon, `reminder-due` shows its notification but plays no sound.
Deviations: Fix and app menu refusals return 400 `invalid` instead of the
reference's 409/404 with the same code; marked points are drawn by this
codec and differ from Pillow pixel for pixel; the Rust app's own window
classes are excluded from "current window" as well as the reference ones.

## Encrypted mail · 18 December 2026

Mail accounts now connect over implicit TLS or STARTTLS, like the reference.
Any other security setting is refused before connecting. Certificates are
checked against the system trust bundle and must match the configured host.
A STARTTLS reply followed by extra data aborts before the handshake, so no
plain-text response can be injected. Unit tests run both modes against a
loopback rustls server with a test certificate, and cover an untrusted
certificate and injected data. The contract test confirms that a plain-text
server never receives the sign-in or password. Real providers (including
Gmail app passwords) were not contacted.

### Settings pages match the original · 18 December 2026

The Plasma package's settings sections now use the reference's own
`KCM.SimpleKCM` page and KDE's `KeySequenceItem` for the shortcut, which
the Rust app applies through the daemon's `/shortcuts` route. The portable
build keeps its own page and text-field shortcut (`desktop/portable/`,
swapped in by `stage-portable.py`). On the visual harness all eleven
sections and the Home, recents, tasks and pictures pages now match the
original to 0.00%, except Chat models, History and System info, which
differ by under 0.33% through live memory, dates and readings. Calendar and
Quick settings still differ only through the reference defects noted above.

## Craft office files and mail attachment text · 18 December 2026

With the Craft suite chosen and all three command lines answering
`--version`, `create_spreadsheet`, `create_document` and
`create_presentation` now make files with `gridcraft-cli run`,
`wordcraft-cli convert` and `deckcraft-cli run`. They pass the reference's
`--cmd` steps byte for byte: Python `json.dumps` spacing, key order, the
CSV table, chart range and position, slide layouts, the points text box at
24 points and the picture box. If a Craft app fails, times out after 120
seconds or saves nothing, Happy Bot writes the file itself. The receipt
then adds the reference's note: "(GridCraft failed: …; Happy Bot wrote the
file itself.)". Every other suite still gets Happy Bot's own files.

`read_mail` now reads received files like the reference. The type comes
from the file name, or else from the MIME type. Text and Markdown are
decoded as UTF-8. PDF, DOCX and ODT use the meaning index's bounded
readers, and pictures are read by Tesseract only when one attachment is
read. The inventory shows the reference's statuses and hints: "not
previewed", "no text extracted" with the OCR hint, "unsupported file
type", the 20 MB reading limit and others. Three files are previewed
without OCR, attachments before inline files. Form-like excerpts get the
reference's label note, and long text points to the next offset.
`draft_mail` and `send_mail` attach files as before. The reference does
not extract their text either, and the size limit and private-folder
refusal are unchanged.

Tests: unit tests cover the Craft argument JSON, CSV quoting, column
letters, the spreadsheet and slide steps, the mail statuses, excerpts,
offsets, form detection, PDF page joining and the OCR word filter. Contract
tests run fake Craft command lines that record their arguments and inputs,
including a DeckCraft failure and the fallback when a command line is
missing. A loopback IMAP message with PDF, DOCX, PNG and HTML files is read
with fake `pdftotext` and `tesseract`. Real Craft apps, Flatpak Craft runs
and real Poppler and Tesseract output on mail files remain unverified.

Deviations: the Craft app saves into a private temporary folder under the
final file name. Happy Bot then commits the bytes atomically with undo, so
an existing file is never replaced. A Craft output over 16 MiB, or one the
app did not save, falls back to Happy Bot's own writer. The command lines
are probed on every use; the reference caches them. A failure to start the
program reports "Could not start the program." instead of Python's OS
error, and a signal exit reports exit status -1. Mail pictures pasted into
DOCX or ODT files and scanned PDF pages use the shared readers. Their OCR
text is not filtered for real words, and with OCR the PDF pages are
joined by single line breaks.

The harness also draws thirteen setup pages against the settings store:
overview, Home Assistant, office, offline library, photos, pictures, mail
and calendar, voice typing, Read aloud, hands-free, routines, history and
behavior. In the empty synthetic profile all thirteen match the original
(twelve at 0.00%, history at 0.26% through dates).

`PROFILE=tests/visual/profiles/populated.json` repeats the comparison with
two configured models, remembered facts, a routine, two world clocks, voice
and a picture service. Every settings and setup page matched the original
(0.00%, history 0.26%). Home, recents, tasks and pictures differed by under
0.5%, only in the input field's caret and focus ring. Calendar, quick
settings and system info differed for the reasons above.

## Picture generator updates and photo details · 18 December 2026

- Picture generator updates (`pictures/updates.rs`, from
  `picture_updates.py`): the daemon checks every six hours and acts at most
  weekly (`updates.json`). When the reviewed list pins a newer
  stable-diffusion.cpp release, an installed generator gets the new build
  through the verified downloader. Its unit is repointed and restarted, and
  it must make a 256-pixel test picture. Otherwise the unit goes back to the
  old build and is restarted, and the old build is kept. After a success,
  the old build is deleted. The model never changes. An install from before
  `installed.json` is recorded first, without downloading. Nothing runs
  under Local Only, without a user service manager or Happy Bot's own unit,
  or while a picture is being made. The update runs as the `picture-update`
  job. Picture setup, removal and the storage move refuse to start while it
  runs, and it does not start during them. Outcomes are one line on the
  daemon's standard error.
- Photo details (`photos/details.rs`, `photos/boxes.rs`, from
  `photo_details.py`): dates, GPS and cameras from EXIF in JPEG, PNG, WebP,
  TIFF raw formats and RAF. HEIF/HEIC/AVIF, Canon CR3 and MP4/MOV/3GP are
  also read, including Android `©xyz` and Apple QuickTime keys. Every read
  is bounded, and a damaged file gives empty details. The new parser adds
  no crates.
- Place names (`photos/places.rs`, from `place_names.py`): GeoNames'
  `cities1000.zip`, `admin1CodesASCII.txt` and `countryInfo.txt` are
  downloaded once over HTTPS, without a proxy, under the reference size
  limits. They are built into `features/place-names.sqlite` (0600, the
  `photo_index` location), published only with at least 1,000 places. Under
  Local Only, the index status carries the reference message and photos
  are indexed without places. Photos read before the names arrived are
  named on the next pass.
- The index fills every reference column, so a search matches dates,
  camera words and place words. An index this port wrote before
  (`PRAGMA user_version` 0) is read again once. `PhotoSetup.qml`'s
  description is now accurate.

Deviations: GeoNames republishes its files daily. Like the reference, the
download is therefore limited by size and checked for completeness instead
of a pinned digest, unlike `downloads.rs`. Resolved addresses are not
checked to be public as the reference's `urlopen(public=True)` does;
HTTPS-only, no proxy and at most three redirects apply. The first update
check of a daemon run waits ten minutes (the reference checks at once).
`HAPPY_BOT_PICTURE_UPDATE_DELAY` shortens the wait for tests, and
`HAPPY_BOT_GEONAMES_MIRROR` (loopback `http://` only) replaces GeoNames for
tests. The WebP chunk walk is capped at 100,000 steps like the other walks.
Setup's refusal during an update uses a new message.

Unit tests cover every photo format from the reference builders
(`photos/samples.rs`), damaged files, FIFOs, dates and camera names, the
place lookup, installed-record validation and old build folders. Contract
tests (`tests/contract/picture_updates.rs`) run an isolated daemon with a
generator installed in the reference unit format. They cover a kept update,
a rollback after a failed test picture and the migration of an older
install. `tests/contract/photos.rs` serves a loopback fake GeoNames and
indexes the reference folder, including a stale index. It covers search by
date, place, camera, folder and kind, and Local Only. The assistant smoke
now points place names at a closed loopback port. Real GeoNames downloads,
a real `sd-server` update and real photos from cameras remain unverified.

## Parity gaps: Help controls, terminal typing, read-only commands, notifications and download progress · 18 December 2026

- Help note: a chat started with "Help with …" now lists the window's
  visible controls after the open file and the selected text, as
  `app_snapshot.full_facts` does. The list is the `ui_snapshot` text for the
  noted KWin window (`tools::window_controls`), capped at 6,000 characters.
  Password text never appears in it.
- Typing into a terminal: `type_text` is `danger` only when the text is a
  `danger` shell command (`shell_risk::danger`, judged from the home folder
  as the reference does) or contains a new line. Otherwise it keeps the
  catalog risk, `change`. Browser page fields are still checked first.
- Read-only commands: the `read` verdict of `run_command` is now an exact
  port of `shell_reads.py` and its rule modules (`shell_read_options`,
  `shell_read_forms`, `shell_read_system`, `shell_read_scripts`,
  `shell_read_git`), in `tools/shell_read_*.rs`. That covers the line reader
  with word flags, nested substitutions to depth three, session variables,
  option descriptions, `ALWAYS` and `RULES`. Every danger rule is unchanged,
  and `reads` is consulted only after danger found nothing. Three earlier
  Rust refusals are now reads, as in the reference: `cat $FILE`, `ls $(pwd)`
  and `(ls)`. Python's `\w`, `isdigit` and a sed range quirk are reproduced
  exactly. A differential run of about 5.7 million random and mutated lines
  against the Python module found no remaining difference. The only known
  difference is that 28 letters added in Unicode 17 count as uppercase in
  Rust. They reach only pacman's option check, where neither version gives
  `read`.
- Opening a notification: when a notification can no longer be activated,
  its desktop entry goes through `launch_application`'s fuzzy matcher
  (`happy_bot_platform::applications::matching`), the reference's
  `launch_application` path, instead of an exact `<id>.desktop` lookup.
- `download_media` progress: every `yt-dlp` output line that is not a saved
  file is sent as a `tool_progress` event (`{"type","id","text"}`, with
  whitespace collapsed and at most 300 characters). At most one is sent a
  second, as `agent_loop`'s throttle does. Each tool call now runs with its
  call id in scope even when the gate did not assess it, so these events
  (and those of unassessed shell tools) carry the call's id rather than
  null.

### Evidence

`cargo test --workspace --locked` passed: 229 daemon unit tests and 107
contract tests. The new unit tests cover terminal typing risk and the
ported shell read cases. Those are every case in `test_shell_reads.py`
(169 reads, 251 not) and every read-verdict case in `test_shell_risk.py`,
plus option parsing, sed and the quirks. In the contract tests,
`desktop_gui.rs` types harmless text into the mock Konsole without
approval. It denies `rm -rf ~/Documents` and `ls -la\n` and checks that the
portal received no keys. It opens a dismissed notification whose entry
`kate` resolves to `org.kde.kate.desktop` through a fake `gio`. A new
scenario checks that the Help note sent to the model lists the mock
KWrite controls without the password. `system_tools.rs` checks that the
fake `yt-dlp`'s first progress line reaches the chat with the call id and
that the second, within a second, does not. `cargo fmt --check`, Clippy
with warnings denied, `cargo build --workspace --locked`,
`desktop/build.sh`, both assistant smokes (50 checks each, KDE and
portable) and the Plasma smoke (16) passed.

### Not verified

All of this ran against mocks and fakes on a private bus. No checks used a
real AT-SPI tree, a real terminal, a real notification server, real
`gio launch` or a real `yt-dlp` download. Sway was not run.

The populated profile now brings one saved, pinned conversation
(`profiles/populated.data`). Its reopened chat view matched the original
(0.04%, the caret). `profiles/native.json` repeats the populated run in
Native mode. Every page matched the original under the same thresholds and
with the same explained differences as in mascot mode.

## Settings and wire parity · 18 December 2026

With the populated visual profile, and separately with a private copy of the
live profile, both daemons reported identical effective settings: all 155 and
all 323 scalar values matched.

`tests/wire/compare.sh ../happy-bot-kde` starts both daemons from the same
profile in a private namespace and compares status and JSON shape for every
GET route. The first run found four gaps, now fixed:

- `/models/local-engine/tune` lacked the reference's `tuning` and `summary`.
- `/models/local-engine` lacked `tuning`, and its `tuning_summary` used Rust
  wording. Both now use the reference text and Python's rounding.
- `/models/local-engine` answered a missing engine with 409 instead of the
  reference's 400 `invalid`.
- `/models/thinking` without a known model returned defaults instead of 404.

The visual and wire suites share profile staging and the loopback calendar.
The wire gate checks both daemons for settings errors before comparing all
62 non-polling GETs. It rejects unexpected statuses even when both daemons
fail. Explicit exceptions in `tests/wire/shapes.py` cover added Rust fields,
live samples and the reference's 500 response without a calendar. Selected
values include settings, ranked models, memory, conversation events, tasks,
calendar events and the calculator action. POST routes and streamed events
are covered by the contract and QML tests.

### Calendar and Quick settings compared · 19 December 2026

The reference daemon needs over 3 s to read Quick settings, so the harness
now waits 5 s per page. `PAGES_ONLY=1` draws the assistant pages outside the
namespace on a free port, where both daemons find the real controls. There,
Quick settings matched pixel for pixel. The populated profiles now connect a
loopback CalDAV fixture (`tests/visual/dav_fixture.py`) with an event today.
The calendar then matched the original (0.04%). In that run every page was
within 0.7%, with only live values differing. The Native run with the fixture
was interrupted when work was paused and should be repeated.

### Native run, search field focus and the model request · 19 December 2026

The Native run with the CalDAV fixture finished. Quick settings, Tasks, System
info and Pictures differed by 0.3–0.7%, within the harness tolerance, but the
overlays showed a real difference. The original returns keyboard focus to the
search field after a start-screen page closes; the port re-checked the field
card when the deferred call ran and left the field unfocused. With the
original's binding restored, those pages match to 0.01%. What remains is live
values (clock minute, System info readings, the private home path).

The context meter on Home read ≈73% in the original and ≈67% in the port. The
cause was the model request itself: the port sent a short rewritten system
prompt. `context::instructions` now builds the reference message section by
section:
- how to work;
- user, home, host and folders;
- what else is on this computer;
- connected apps;
- mail;
- routines;
- the offline library and its archives;
- plan confirmation;
- switched-off abilities;
- the user's instructions;
- the project folder;
- remembered facts;
- the model ID;
- the Help walkthrough, chat router and handoff lines.

`context::prepare` follows the reference order:
- every user message ends with when it was sent, and the latest names the
  previous answer's model;
- application notes come before their message;
- old memory-tool calls are hidden;
- a replied buttons card is marked;
- attachments follow the reference format and guidance;
- trimming reserves the tool schemas and leaves a digest of dropped turns.

`redaction` ports the reference secret patterns for hosted models and hides
every stored credential as `[hidden]` instead of refusing the request. A
header or environment value that is a plain setting is not a credential: an
on/off switch, a number of up to six digits or a common word such as `info`,
unless its name ends like a credential's (`DOOR_PIN`, `X-Api-Key`). The
offline library's own entry sets rate limits of 200 and 600, and counting
those withheld any text with either number. Hosted
models no longer get `ui_snapshot` and `ui_get_text` unless the context
policy is `any`. Requests are cut at 20,000 characters, and dry runs carry
the reference prefix. On the Native profile, the system message is identical
to the original's except for the temporary home path. The estimate matches
for a hosted model once `list_app_tools` is counted; that tool is still
missing from the port (see the next steps).

### The model chain and the tool loop · 19 December 2026

An audit of the ask turn against `ask_stream.py` and `agent_loop.py` found
the port had rewritten most model- and user-visible behavior. Now ported:

- **Model choice** (`assistant::chain::usable`, `core::Config::rank`):
  - the reference reasons for skipped models, sent as "Skipped … ." notices;
  - the reference error when none is left;
  - an unknown model name is refused;
  - pictures need a vision model;
  - Help screenshots keep to models that may see them;
  - ranking by input size, picture results and the router's vision.
- **Fallback** (`Turn::run`):
  - a model that is not last holds any error from before it showed work;
  - without a router, a `hand_over_long` model passes on after four steps;
  - the reference notices for falling back, delegating and handing over;
  - the busy-engine notice;
  - the `local_engine_stuck` card with the engine's words.
- **Delegation:** `delegate_to_model` has the reference description, choices
  and result.
- **Tool loop** (`Turn::attempt`, `tools::dispatch`):
  - an empty reply is retried once, with a report-only retry when something
    already ran, then ends as `no_answer`;
  - when the steps run out, one closing request asks for a report, and it is
    not stored in history;
  - the third identical call in a row is skipped with the reference texts,
    `reason` and `repeat_count`;
  - a repeated danger step that already succeeded is not run;
  - malformed arguments go back to the model as the call's result;
  - the separate-call text matches the reference;
  - the answer-buttons reminder is given once;
  - a withheld approval skips the remaining calls, ends `answered` with the
    reference explanation and records `declined`;
  - repeating only a warned step ends `no_answer`;
  - hosted models read redacted tool results;
  - an unknown tool lists the available ones.
- **Answer buttons:** their texts match `tools/choices.py`.

One addition remains deliberately: when a chat that began on a private model
falls back to a hosted one, Rust asks before sending (`switch_to_hosted_model`).
The reference sends without asking.

### Connected apps as the model sees them · 19 December 2026

`tools::connected` now follows `mcp_bridge`:

- Bridged tools carry the "Preferred tool …" prefix of their file or web
  search role, fall back to the tool name for an empty description, are cut
  at 1,000 characters, and fall back to an empty object schema.
- `list_app_tools` is offered whenever any connection exists. That includes
  the built-in accounts whose tools the chat offers (mail, calendar,
  contacts, Home Assistant, photos, image generation), not only on-demand
  servers.
- `list_app_tools` and `use_app_tool` have the reference descriptions and
  schemas. The 600-character list of on-demand apps, the connections
  listing, the per-app listing (in the reference key order, with the
  over-long fallback) and search matching all follow the reference.
- `use_app_tool` no longer needs a listing first, and its errors use the
  reference wording.
- Tool lists are cached per server configuration, as the reference keeps
  one session per server.

With this, `GET /context/usage` on the Native profile equals the
reference's for both a local and a hosted model. The only remaining
difference is the length of the test's own home paths.

The Home context meter then still read ≈72% against ≈73% in the harness's
private session. The original offers `recent_notifications` and
`open_notification` once its watcher is exported on the session bus; the port
waited for Plasma's notification server to accept it. Readiness now follows
the reference, and Home matches pixel for pixel.

### The live profile compared · 19 December 2026

Both daemons read a private copy of the live settings, and calls that only
read were compared. Calendar, office suites and Immich photo search
matched. The comparison turned up three differences, now fixed:

- **Server tool lists:** `/tools/servers` hid every tool outside a server's
  allowlist, so settings could not offer the library reader's other five
  tools. `mcp::list` now returns them all, as the reference does. The
  allowlist applies where tools are offered to a model.
- **Search tools:** Happy Bot's own search servers (`happy-bot
  file-index-serve`, `web-search-serve`) reached models as Rust-only
  `search_files` and `search_web`. They are now bridged as
  `<server>__find_files` and `<server>__search`, as the reference does, with
  its role prefixes. They are answered inside the daemon, and the tool text,
  limits and result text are shared with the CLI servers
  (`core::search::served`). The web search role's results carry the
  reference's `web_sources` card, which the panel draws and the port never
  sent.
- **The library reader's `zim_query`:** it was dropped because its
  description contains a short number that is also a tool server environment
  value. The reference never drops a tool for its description, so neither
  does the port now.

On the live profile both daemons now offer the same 215 tools.

### Speakers and microphone on real hardware · 19 December 2026

On the development machine, a Happy Bot sound (`POST /sound/preview`) and a
Piper sentence (`POST /speech/read`) played on the current output, an HDMI
television. With the laptop's card on its output-only profile, voice typing
answered `no_microphone`, "No sound came from the microphone.", as the
reference does. With a Bluetooth headset, it answered `no_speech`, "Happy Bot
did not hear anything.", when nobody spoke. When someone spoke, whisper.cpp
returned the sentence correctly.

### Sounds · 19 December 2026

Ken noticed the floating Happy Bot no longer played its open sound. The port
had dropped every sound the original plays outside settings previews:
- the `open` sound whenever the panel popup, the floating Happy Bot or the
  app window opens (not when it opens to listen);
- the chat turn's cues: `attention` for an approval or a buttons question,
  `error` for an error, and on completion `error`, `background` or
  `complete` by the reference's rules.

`assistant::cues` ports `deliver` and `_completion_sound`; the QML roots play
`open`.

**Intended difference (Ken, 19 December):** PipeWire suspends an idle output
after a few seconds, and waking it drops the start of the next stream. The
original lost its 0.25 s cue to this on the first open after a pause, on a
Bluetooth headset and on speakers alike. When `pactl` reports the default sink
suspended, `sounds::play` now pipes the cue with 0.5 s of leading silence; an
awake output plays it unchanged. Ken confirmed the first panel click is now
audible.

### Opening the floating shortcut · 20 December 2026

The KDE reference grows the window from the shortcut. Under load, Wayland
could show a square logo buffer in a wide viewport while the popup opened.
The Rust app now fades the page in at its final size. `FloatingButton.qml`
sets both dimensions together before Qt synchronizes the frame and keeps
the popup at that size through the fade out. CPU and memory activity move
the mascot slightly while preserving its proportions.

The shortcut requests keyboard focus while it is still small. This lets
Plasma paint the controls with the active palette on their first frame.
If the compositor declines focus, the page appears after a 90 ms timeout.
The fade honors Plasma's animation speed. `AssistantPage` handles the status
and history refresh once per opening.

`tests/plasma/tst_FloatingMotion.qml` records each window size notification,
checks the artwork during both activity cues, and exercises all four edges,
free placement, Escape and reopening during a fade. For compositor checks,
return focus to a second window between clicks. In a Wayland trace, compare
the attached buffer with the viewport destination at each surface commit,
accounting for display scaling.

### Floating Happy Bot hidden under windows · 19 December 2026

Ken reported, again, that the floating Happy Bot had disappeared. The app was
running and the button was in place, but KWin had it on the "below" layer,
under every window. The Rust port drops the window to the bottom layer while
its Settings window is open (`settingsInFront`, not in the original), so
Settings is not covered. A layer-shell layer change is double-buffered and
applies with the surface's next commit, and the resting button drew nothing
new when Settings closed, so it never went back on top. A redraw request
alone left the button stuck on top in the review. The Plasma bridge now
commits the pending state through KWayland after the layer binding changes
for Settings or a file chooser. `tests/desktop/floating-layer.sh` queries
virtual KWin over a private bus. With animations off, Rivet and Native both
followed layers 3 → 1 → 3 through opening and closing Settings with Qt Quick
software rendering and Mesa software OpenGL.

### Panel, tray and floating behavior · 19 December 2026

The reference panel root (`main.qml`, 1,326 lines) was rewritten as a smaller
`main.qml` plus `App.qml`, `AppActivation.qml` and `FloatingApp.qml`. A
behavior-by-behavior audit against it found these gaps, now ported:

- **Noting the app in use:** the floating Happy Bot (click, tray, hotkey,
  second launch, New conversation) and the panel's global shortcut note the
  application the user was in before opening (`openForApplication`).
- **Panel shortcut:** in search-bar mode it opens the popup rather than
  focusing the bar.
- **Empty bar:** Enter while setup is needed opens Settings.
- **Arrow keys:** they stop at either end of the results, and Up before the
  recent chips recalls earlier requests.
- **Failures:** a result or instant command that fails from the bar opens
  the popup with the error.
- **Closing after an action:** "Show in file manager" closes Happy Bot.
- **Web links:** a link that opens in an existing browser window asks KWin
  to bring it forward (`/open/browser-focus`).
- **Voice:** the microphone and the Talk shortcut send what was said at
  once. Closing the floating view while listening drops the recording. The
  bar keeps its text while listening.
- **Tray and panel icon:**
  - they show the mascot's current pose, or the microphone while recording
    without the mascot, from poses built as the reference builds them
    (`desktop/tray-poses.py`, byte-identical);
  - the tray tooltip reads "Happy Bot: …";
  - the tray menu is Settings…, Setup wizard…, New conversation, Send
    feedback… and Quit;
  - the widget goes Passive while idle.
- **Long-press menu:** the floating button's touch menu opens centred near
  the window's top once it is open.
- **History clear:** clearing history in Settings forgets recalled requests
  and refreshes an open finder.

Left as decided or as designed:
- Enter with no match, and typing on the welcome screen, follow the
  maintainer's R10 resolution: only an explicit Ask contacts a model.
- Settings opens in its own window from the panel instead of the app's
  settings.
- The panel needs Wayland.
- The one-time import of the old widget configuration is not ported.

Settings… from the panel now starts the app if needed and opens its settings
there, as the reference does (`openAppSettings`). The one-time import of the
old widget configuration is not needed: the live profile records it as done
for both copies (`ui.imported`), and the Rust widget has no such keys.

On 19 December 2026 Ken confirmed that the floating Happy Bot plays its open
sound again. He also kept the R10 behavior: Enter with no match does not
contact a model.

### Tool order and lending · 19 December 2026

Both daemons were compared against a loopback fake Home Assistant. The
Home Assistant tools return the same text, word for word, including errors.
The comparison found two differences, now fixed:

- **Lent tools:** `/tools/catalog` and `/tools/run` lent tools that need the
  daemon's settings (calendar, contacts, to-dos, notes, routines, layouts,
  Home Assistant, pictures). They also left out `undo_change`,
  `recent_activity`, `tool_usage` and the application reads. The lent set now
  matches the reference's 167 tools, in its order and with its descriptions.
  The "switched off", "no such tool" and approval refusal texts are the
  reference's too.
- **Tool order:** chat requests offered tools in alphabetical order. They
  now follow the reference: built-ins as `builtin_tools` builds them
  (`tools/order.rs`, generated from the reference), then connected apps,
  then `research_web`, `select_workspace`, the answer buttons and
  `delegate_to_model`. On the live profile both daemons offer the same 215
  tools in the same order.

### Mail compared side by side · 19 December 2026

A loopback IMAP server over TLS (the test certificate trusted through
`SSL_CERT_FILE`) answered both versions, with one message carrying a text
attachment. The reference's `list_mail`, `read_mail` and `draft_mail` were
called directly. The Rust tools ran in a chat turn from a scripted model.
Every result matched character for character:
- searches by place, with no terms, and for unread mail;
- a search with no match;
- reading the message, with its attachment inventory;
- reading attachment 1;
- a new draft and a reply draft (the sender and "Re:" subject come from the
  original message).

`send_mail` needs approval in both and was not run. Its SMTP path is
covered by `crates/daemon/tests/contract/mail.rs`.

### Other Wayland desktops · 19 December 2026

The original is a Plasma 6 widget, so it has no behavior on other desktops
to match. The roadmap requires the rewrite to work on them.
`tests/desktop/compositors.sh` builds the current commit in containers and
runs the search window on GNOME's Mutter, COSMIC, Hyprland and Sway, with
nothing installed on the host. On each, the window launched, configured and
drew. Typing "tax return", Down and Enter opened the second match, and the
configured model was never contacted. See [WAYLAND.md](WAYLAND.md).
