# Happy Bot: Feature Backlog

> Archived from Happy Bot KDE `docs/FEATURES.md` (`82f87f3`) when that project was deleted on 2026-12-21.
> Kept because the Rust docs cite it. Links to KDE source files no longer resolve.

This is the full list of what the assistant should eventually do to be useful,
grouped by area. It is a backlog, not a plan: `docs/ROADMAP.md` stays the
authority for the product goal, architecture, risk policy and phase order, and
an item here is built only after it is placed in a phase there. Everything
below must still fit the roadmap's four properties: one bar, any AI, the
user's existing tools through MCP, and one app.

Status marks:

- **✓** built and passed a phase exit check, or already covered by what was.
- **●** built on 2026-11-23 with automated tests ("checked live" where it
  was also tried on the maintainer's desktop); not yet checked by a person.
- **◐** built in part, or built but not verified; the note says what is missing.
- **⏸** deferred; the note says why (usually an outside dependency, or a
  decision that is the maintainer's).
- Unmarked: not started.

The roadmap's "Built 2026-11-23" findings list where each new feature lives.

## Feature Priorities

The maintainer chose this order on 2026-11-23. The sections below record
progress on each feature.

1. **Undo and trust** (§17): undo the last change, a readable activity
   history, and checking the model's claims against the action log.
2. **Media and phone** (§10, §11): MPRIS playback control and KDE Connect.
3. **Reminders and routines** (§10, §12): timers, reminders, scheduled
   requests and named routines as user systemd timers.
4. **Bar quick results** (§1): apps, settings pages, calculator and
   conversions while typing, with no model call.

## Image And Voice Input (Requested 2026-11-23)

The maintainer first deferred both, then (2026-11-25) gave the GPU service's
Qwen3.6-35B-A3B a vision projector and the NPU service Whisper V3 Turbo for
speech to text, and asked Happy Bot to use them. Text in pictures is still
read with OCR (``text_from_image``) for text-only models.

- ● Local models that take images and speech: the GPU model sees pictures
  (llama.cpp reports vision); FastFlowLM serves Whisper at
  ``/v1/audio/transcriptions``.
- ● Image input: a "Help with …" screenshot goes to models marked "can look at
  pictures" as image parts of the request. Whether a model on this computer
  takes images is now asked of its service when it is added
  (``model_discovery.sees_pictures``), the check warns when a service says so
  but the box is off, and the AI list shows "sees pictures".
- ● Voice input: a microphone in the panel's search bar, the popup and the
  floating Happy Bot, and a "Talk to Happy Bot" shortcut (key chosen in
  System Settings). PipeWire records until the user pauses (or clicks
  again); only audio with speech in it is sent, loudness-normalized 16 kHz
  mono with the language set (as Whisper needs), to the speech-to-text service
  set in the setup wizard's Voice typing step, and the text goes to the AI at once, as
  the maintainer chose. The recording is deleted as soon as it is sent.
  (tested with a fake microphone and service; not yet tried by voice)
- ● Read aloud and Stop on assistant replies. The user chooses Speech Dispatcher or Piper and previews voices in the setup wizard's Read aloud step.

## Ideas Chosen 2026-11-25

From a brainstorm of what fits Happy Bot, the maintainer chose these for the
backlog. Unmarked: not started; each is planned only once placed in a phase
in ``docs/ROADMAP.md``. The search speed-ups were placed as Phase 8 and
"Fix the selected text" as Phase 9, both built the same day. Spoken answers and a wake word were left out: both
need new local inference or always-on listening, which are the maintainer's
call.

Search speed-ups (the panel bar finds and launches; no AI involved):

- ✓ Zero-typing start: focusing the empty bar shows recent applications,
  files, chats and websites as chips. (Built from KDE's own record of what
  was used; websites only with recent websites switched on. Checked in the
  real panel on 2026-11-30, in the popup's "Find a file"; two items with the
  same name show the folder they are in, "ken (home)" and "ken (data)".)
- ✓ Instant commands from the results: "volume 30", "dark mode", "timer 10m",
  "lock" run at once through the existing tools, without asking the AI.
  (Also mute, brightness, night light, Wi-Fi, Bluetooth, Do Not Disturb.
  "volume 40" checked from the real panel on 2026-11-30.)
- ✓ Actions on a result: an application's Update, Uninstall (through the
  user's package manager) and Autostart on or off; a file's Send to phone
  and Ask about this. (An application's Send to phone was dropped by the
  maintainer, as it has no clear meaning. Checked in the real panel on
  2026-11-30: Start at login on and off, and Ask about this, which now leaves
  "Find a file" for the chat field. Update and Uninstall open the package
  manager in a terminal and were not run.)
- ✓ Emoji and special characters: "emoji heart", "euro sign" put the character
  on the clipboard. (Emoji from Plasma's own emoji dictionaries; both
  examples checked in the real panel on 2026-11-30.)

Fix the selected text:

- ✓ Select text in any application, press a key, and choose "Fix grammar",
  "Shorter", "Translate" or "Explain" as answer buttons; a local AI rewrites
  it and "Replace" types the result back through the typing permission.
  (Phase 9: the "Rewrite selected text" shortcut; the AI follows the privacy
  setting for text read from applications; Replace pastes over the
  selection and restores the clipboard. Fix grammar and Replace checked in
  KWrite on 2026-11-30; a replacement keeps the newline and indent around
  the selection.)

Offline library (requested 2026-11-25 as offline Wikipedia, Phase 10; widened on
2026-11-29 to any archive Kiwix publishes):

- ✓ The setup wizard's Offline library step lists about seventy archives in groups
  (encyclopedias and dictionaries, Linux, programming, science, university textbooks,
  how-to and repair, health and emergencies, books, video lessons and scanned books),
  each with what it is and its
  size; any number can be ticked and are downloaded one after another. The ones that
  suit this computer are marked with the reason, and "Download recommended" starts the listed editions directly: Wikipedia and a dictionary, a Linux
  question-and-answer site, the distribution's own wiki (the ArchWiki on Arch and
  CachyOS, Ask Ubuntu on Ubuntu and Debian), and documentation for the programming
  tools installed, as far as they fit in the free space. "Search the web" searches
  every archive in use, listing their pages under "Offline library" before the web's
  pages, each with the archive it is from; pages show inside Happy Bot as their site
  does (pictures, tables, links), videos play in place and scanned books open in the
  view's PDF reader, whatever their size; typing an archive's name offers its front
  page, for collections that are browsed rather than searched; the AI is told which
  archives there are and looks
  things up in them offline; setup also finds archives already on the computer and
  opens any ZIM file; one optional monthly check covers them all. (Checked live on
  the maintainer's Wikipedia archive and a small second archive, and a TED talk and
  a PDF book in the real page view. On 2026-11-30 four small recommended
  archives, 35 MB, were picked and downloaded through the wizard in the real
  panel and found by "Search the web"; the download's progress now shows beside
  its button and the sizes of small archives in MB. The full recommended set,
  about 64 GB here, and the large video collections themselves, not yet.)

Start screen and System info (requested 2026-11-25, Phase 11):

- ● Date and calendar on the start screen (2026-11-30, the maintainer, to need the panel less): its button
  shows the time and date; its page a month to pick a day from, the day's events from the connected
  calendar (and the coming week on today), and up to four world clocks added by city. (CalendarView.qml,
  calendar_routes.py; checked with a fake calendar in tst_CalendarView.qml)
- ● The floating shortcut docks on the top and bottom edges too (2026-11-30), when dragged close to one;
  checked live on the top edge.
- ● Quick settings on the start screen (2026-11-30, in place of the panel's system tray): volume and
  brightness sliders, Wi-Fi, Bluetooth, Do Not Disturb, night light, power profile, keyboard layout and
  battery, read together and changed through the same tools the AI uses (undoable, logged); and power
  buttons (lock, sleep, log out, restart, shut down; the last three ask first) at the bottom of the
  page. (quick_settings.py, QuickSettings.qml, PowerButtons.qml)

- ● Home's edit mode (2026-11-30, replacing the Appearance page's list): hold a button down, then drag
  each button to any cell of the grid (gaps kept; one in the way moves to the first free cell),
  drag a corner to resize one (up to the grid's size, chosen in edit mode up to 4 × 4 with cards one size), hide
  buttons or the greeting with ×, add them back from the list underneath, or reset to the default; every
  cell is the same height. An extra **Happy Bot** card with its picture can be added; it does nothing yet. The input box is a card too, in a row of its own outside the grid's size (moved, resized
  in width, or hidden: typing shows it at the window's edge), and edit mode's Model choice switch hides the model choice
  on Home. The window's width fits the columns in use, as its height does. (`start_field`, `start_model_picker`, `start_grid`) Appearance
  keeps **Reset Home**; the start screen is called Home since 2026-11-30. (StartTiles.qml;
  `ui.start_screen`, `start_screen_places`, `start_greeting`)
- ✓ An optional System info button shows live processor, memory,
  graphics, network, disk and battery readings with graphs of the last
  minutes, and the busiest programs with Stop. (Checked in the real panel
  on 2026-11-30; long card names and values now fit their cards.)

Mascot nudges and the floating shortcut (Phase 12):

- ✓ A small gold note on the mascot signals low battery, low disk space,
  waiting updates or a pending restart. Each has its own switch in Settings → Notifications. Open Happy Bot to see the issue and
  its suggested action on Home (not over a chat or another page). Dismiss a nudge to hide it until the condition clears
  and returns. The pose has been rendered and checked at panel and floating sizes,
  and seen on 2026-11-30 for waiting updates on the tray icon, the docked
  shortcut and the popup. The tray icon's tooltip names the nudge too
  ("Happy Bot: Software updates are available"): plasmawindowed passes only
  the widget's title to the tray, so the app puts the nudge in its title, and
  keeps it plain while Plasma names the Settings window.
- ✓ Set the size of the floating shortcut under Appearance. The popup has
  its own size controls. (150% checked on the docked shortcut on 2026-11-30;
  it resizes at once.)

Other mascot ideas:

- A morning card the first time Happy Bot opens each day: weather, waiting
  updates, today's reminders and anything left unfinished.
- A short happy pose when a long install or task finishes.

Automation and help:

- "Save this as a routine" offered as a button after a multi-step request
  succeeds.
- ● Routines started by events: a monitor or dock connected, headphones or a
  Bluetooth device connected, switching to battery, logging in (beside the
  existing network and battery conditions), and a ready-made morning
  briefing. (Phase 21; the briefing's request ran live with weather, calendar,
  reminders, updates and notifications; the system bus and display listeners
  checked live; connecting real headphones or a monitor not yet tried)
- Focus mode: one request sets Do Not Disturb, closes chat applications,
  starts a timer and gives the mascot a focused pose.
- "What's this?" for a screen region: drag a box (Spectacle) and a model
  that sees pictures explains it or reads its text to copy.
- Voice typing anywhere: what is said is typed into the field in use
  instead of going to the AI.
- "Show me" for how-to questions: open the exact System Settings page and
  point at the setting instead of describing the steps.
- Tidy-up suggestions: large old downloads, duplicates and old screenshots,
  listed with a preview and cleared with one approval.

## 1. The Bar

- ● The mascot reacts to the computer: heat, sustained CPU load, memory
  pressure, downloads and uploads, and the microphone while it captures,
  which takes priority (``icon_activity``, ``IconActivity.qml``). The
  daemon samples the machine once a second (``system_sensors``: the CPU
  sensor's own temperature limit, ``/proc/stat``, ``/proc/meminfo``, PSI
  memory stalls, the default route's byte counters). (checked live
  2026-11-25: a real download showed the download pose, a microphone
  capture during it took over, and the download pose came back after)

- ● Answer buttons: the AI may ask one short question with 2–4 answers as
  buttons (``ask_user``) or offer 1–3 next steps after an answer
  (``suggest_next``); a click is the user's next message, and the turn ends
  there so the AI waits. Offered only to Happy Bot's own window, not KRunner,
  routines or the CLI. (asked for by the maintainer 2026-11-25; thinking was
  left as it is: the GPU model's template only switches it on or off)

- ● The panel's search bar searches as you type, like the launcher:
  applications, settings pages, answers, saved chats and files (up
  to 20) show in a scrolling list right above the bar, which never takes
  the keyboard; Enter opens the selected (top) result, and the AI is asked
  only from the "Ask Happy Bot about …" row (the maintainer typed
  "minecraft" and got an AI answer instead of the Prism Launcher they had
  installed). (not yet tried in a running panel)
- ✓ Meta+Space popup and the floating Happy Bot: typing is a request and
  Enter sends it to the assistant; nothing is searched as the user types
  (results once popped up over replies), except in "Find a file", which
  searches like the panel bar (applications, settings and files).
- ✓ The welcome screen's help shortcut names the application in use ("Help
  with Kate", with its icon) however Happy Bot is opened (floating button,
  hotkey or panel); "Close chat" returns to the welcome screen, keeping the chat.
- ✓ What the AI is told about that application: its name, window title and
  version (from its package), and Plasma's and the system's; in a chat
  started with "Help with …", also the selected text, the window's controls
  and the file it has open (`app_context.py`, `app_snapshot.py`). The
  Behaviour page's choice (`agent.app_context`: AIs on this computer only by
  default, any AI, or off) decides which AI sees it, and what tools read
  inside applications, even across a hand-over from a local AI to an online
  one; secrets a local AI read are hidden again for an online one.
  A screenshot of the window goes to an AI marked as seeing pictures
  (`vision`), taken only when "Help with …" is clicked: the application is
  made active for a moment (Plasma lets helpers capture only the active
  window), captured with Spectacle, and Happy Bot takes focus back; it is
  used once. Both provider formats send pictures (`Message.images`).
- ● Happy Bot as an app of its own: "Happy Bot" in the application menu runs
  the widget outside the panel (`happy-bot-app`, Plasma's plasmawindowed),
  where it is only the floating Happy Bot; launching it again opens or
  closes it; it can start at login. The panel widget is optional, and its
  own settings are only the panel's (icon or bar, width); everything else
  is set in the app and shared, so both always match.
- ● A floating button over other windows (a layer-shell surface: anywhere on
  the screen, dragged to move, faded while not in use) and a hotkey set on
  the app's Keyboard Shortcuts page; both open Happy Bot with the application in use
  sent along with the questions as background, unseen, so nobody has to
  say which application they mean (and can still ask about another). The
  button opens into Happy Bot itself, right where it is, so the panel is not
  needed. (the button and its open view were seen in place; clicking,
  dragging and the hotkey are not yet tried by a person)
- ● The local engine reads Happy Bot's instructions and tools ahead of the first chat (2026-11-29, the
  maintainer found chat slower): the first chat after the engine starts waited about 55 s to read
  18,000 tokens; measured afterwards, the first answer came in 10.9 s. Measured the same day: the memory
  saver does not slow reading (301 vs 286–293 tokens a second; it reads slightly faster), and thinking off
  saved only 1–6 s on simple requests. (engine_warmup.py)
- ● Move and change the desktop's panels (2026-11-29, after a local model hand-edited Plasma's config file
  with a value Plasma does not have and claimed the panel had moved): `list_panels` and `change_panel`
  through Plasma's scripting interface (edge, alignment, thickness, floating, hiding, length), applied
  at once and read back, so a change that did not take is reported as a failure; the model is told to
  check results and never hand-edit a running program's configuration. (tools/panels.py)
- ✓ A choice of panel form: a search bar typed into in the panel itself
  (the `inputInPanel` setting; the default for a newly added widget since
  2026-11-29), which accepts Plasma's blue panel focus indicator while it has
  focus, or the icon with the popup.
- ✓ Streamed answers, tool activity lines, approval cards, Stop.
- ✓ Saved conversations sidebar with `history_days` expiry.
- ● An AI picker for each chat, beside the typing field, shown only when two
  or more AIs are set up: "Automatic" follows the user's order, or one AI
  answers every request of that chat; the pick is saved with the chat and
  comes back when it is reopened.
- ✓ Instant results that are not files: apps, System Settings pages,
  recent conversations and calculator results, all with no model. (quick
  results, in the panel bar's list, under headings; open windows were
  dropped as odd among search results. Checked from the real app on
  2026-11-30: apps, files and Chromium history while typing, Tab completion,
  and a file's right-click menu with Copy path. The maintainer then found
  maths out of place in "Find a file", so in the app it searches only apps,
  settings, websites, chats, files and documents, and photos only when the
  text asks for them ("photos of the dog"); the panel bar still shows
  everything, as the launcher does. Previews that are mostly control
  characters, from an index that stored a PDF's bytes, are dropped.)
- ● Browser bookmarks and recently visited websites in those results, each
  switched on under Browser results in the setup wizard's Web search step (off by default): Firefox-family and
  Chromium-family browsers, native or Flatpak, read from private copies of
  their databases into memory (``browsers``), refreshed every minute; a
  click opens the page in the default browser. (asked for by the maintainer
  2026-11-25)
- ✓ Inline calculator, unit, currency, time-zone and date arithmetic ("3 weeks
  from friday") with no model. (currency shows two decimals and the rates'
  date; the bar never fetches rates, the AI's calculate tool refreshes them.
  In the app it has its own page since 2026-11-30, the start screen's
  "Calculate" button (on by default): answers and characters as you type,
  Enter copies, and the answers copied there this session are listed when
  the field is empty. Checked live: 12*7+3, 5 km in miles, 3 weeks from
  friday, 100 usd in eur, euro sign)
- ✓ Instant commands typed on the app's start screen ("timer 10m", "do not
  disturb 30m", "volume 30") run at once instead of asking the AI: a line
  says "Enter does this now: …" first. (2026-11-30, when they left "Find a
  file"; checked live: a 1-minute timer rang with its Alarm notification, and
  Do Not Disturb went on and off, without a chat being started)
- ● Optional prefix shortcuts for power users (`?` web, `>` shell); never
  required. (`/` files and `=` calc went with searching while typing)
- ● Up arrow recalls earlier requests; Tab completes app and file names. (Tab
  completes the top result's name)
- ● Action chips on results: Open, Open with, Show in folder, Copy path, Send
  to chat. (right-click menu: Open, Show in folder, Copy path, Ask about this;
  no Open with)
- ● Drag a result out to another app; drop files onto the bar to ask about
  them. (not tried by a person)
- ✓ Follow-ups in the same thread ("now do the same for Pictures").
- ● Pin a conversation; search across saved conversations. (pinned ones are
  listed first and never expire; earlier conversations also appear in quick
  results by title)
- ● Continue a conversation from the CLI and back. (happy-bot history,
  ask --conversation)
- ● A notification when a long task finishes (done for long requests; a switch
  under Notifications turns it off, and its icon follows the mascot setting);
  clicking it reopens the thread. (its Open button opens the popup through the
  applet's shortcut action, which the maintainer saw open the popup; the button itself
  not yet clicked)
- ● A global "ask about selection" shortcut: highlighted text in any app
  becomes the request's context. (Explain selected text, answered as a
  notification; KDE registers it at the next login, not yet verified)
- ● A global "ask about this window" shortcut. (same entry; keys are assigned
  in System Settings)
- ● Compact answer cards for common results: weather, definition, conversion,
  a file list with thumbnails. (quick results show computed answers and
  conversions as cards in the bar; in answers, the weather tool's result is
  a weather card and lists of files open with a click, pictures showing
  their thumbnail; definitions have no tool of their own, so they stay text)
- ● Markdown, code blocks with Copy, and tables in answers. (each code block
  has its own Copy button and its language; checked rendered offscreen, not
  yet seen by a person in the popup)
- ● A KRunner plugin so the same assistant answers from KRunner. (checked live
  over DBus)
- ● Talk instead of typing: the microphone and the Talk shortcut, through a
  speech-to-text service the user sets. Read aloud is available on replies. (see
  Image And Voice Input)

## 2. Finding Things

- ✓ File search through the user's index (lexical in the file finder,
  hybrid when the model asks).
- ✓ Open a result with its default app.
- ● Photo search through the user's Immich (2026-11-29, the maintainer: Happy Bot could not find
  the photos of his dog): Immich's Smart Search and people's names, in Find a file's Photos group (when the text asks for photos)
  and a chat tool for private AIs only, with thumbnails; connect an existing Immich or let Happy
  Bot install one (official compose file, read-in-place external library, weekly updates with a
  database backup). (photo_library.py, immich_setup.py, PhotoSetup.qml; tested against a fake
  Immich, not yet against a real one)
- ● Making pictures (2026-11-29, the maintainer: "Happy Bot needs a way to generate images. This would
  be an optional thing users can setup in the wizard"): the wizard's Image generation step sets up Happy
  Bot's own generator (pinned stable-diffusion.cpp, Vulkan, FLUX.2 [klein] 4B or Z-Image-Turbo), connects
  the user's own (OpenAI images API, ComfyUI, AUTOMATIC1111/Forge) or an online service (OpenAI, Google,
  OpenRouter); pictures in chat (made or changed), from a start-screen "Make a picture" (which switches
  and downloads the picture model in place, 2026-12-01), saved, copied or set as wallpaper; online costs counted exactly where the service reports them and capped monthly;
  family-safe on by default. (pictures.py, picture_services.py, picture_setup.py, picture_routes.py,
  tools/picture_tools.py, PictureSetup.qml, PicturesCard.qml, MakePicture.qml, PictureModelPicker.qml)
- ● Picture models sized to the computer (2026-11-29, the maintainer asked whether two models were the
  best, and about smaller and larger computers and updates): a reviewed list published from the project
  (picture_models.json, picture_catalog.py, checked weekly by scripts/check_picture_catalog.py) with
  sizes for no graphics card, small, mid-sized and large cards, free and personal-use licences
  labelled, and the generator kept at the list's build weekly with a test and rollback
  (picture_updates.py)
- ● Happy Bot's own photo search, for users without Immich (2026-11-29, the maintainer: "build our
  own simple version in case someone doesn't want immich"; photo details only, no picture model):
  the folders the user chooses, by date, place (nearest town from GPS, GeoNames' list downloaded
  once), camera, folder and file name, from each file's own details (EXIF in JPEG, HEIC, PNG, WebP
  and raw files; MP4/MOV creation time and position). (photo_details.py, photo_query.py,
  place_names.py, photo_index.py; run on the maintainer's 17,383 photos in 12 seconds with the
  real GeoNames list)
- ● Answer from the user's own documents (RAG): a local meaning index of
  passages from folders they choose (text, Markdown, PDF, Word, OpenDocument),
  searched by the model through `search_documents`. (semantic_search.py,
  tools/document_search.py; run with the real indexer and the smaller model
  on Markdown, Word and PDF test documents, not yet through a chat model)
- ⏸ Meaning-based matching in the instant path when the index can answer fast
  enough. (the user's index answers lexically in the file finder; the hybrid search
  stays a model tool)
- ● Filters typed in plain words: "pdfs from last month", "images over 5 MB",
  "edited today". (find_files by size, age and type)
- ● Find apps, settings pages, open windows, browser tabs and bookmarks.
  (apps, settings pages, windows, bookmarks; browser tabs need a browser
  extension)
- ✓ Find by content inside documents, email and chats, through MCP or the
  index. (through the user's index)
- ● "Where did I save…" from recently used files (KActivities or
  `recently-used.xbel`). (recently-used.xbel)
- ● Find duplicate, large and old files.
- ● Search inside archives.
- ● Find text in images through the index's OCR. (text_from_image (tesseract))
- ● Show where a file came from (download URL in extended attributes) when
  recorded.

## 3. Answers And Knowledge

- ✓ Web answers with links through the configured search tool.
- For a research or comparison request, Happy Bot can open public pages and PDFs from
  the configured read-only search source, compare passages, follow up on missing evidence,
  and show links to the pages it read. Local only turns off web research.
- ● Fetch and read a web page or PDF by URL, then summarise or answer from it.
  (public addresses only, checked live)
- ✓ Offline reference through MCP (for example ZIM archives) when there is no
  network or for privacy. (any MCP server the user connects)
- ● Weather and sunrise/sunset for a configured location. (Open-Meteo, no key;
  off with local only)
- ✓ Definitions, translation, spelling, synonyms. (the model, with web search
  when needed)
- ● Explain an error message pasted into the bar or found in the journal.
  (read_journal)
- ✓ Cite sources for every claim taken from the web. (required by the system
  prompt)
- ● A "local only" switch: answer without anything leaving the machine.
- ● Exact maths, units and currency for the AI: the bar's calculator and qalc
  as the `calculate` tool; currency rates refreshed when a question finds
  them over a day old, never under Local only. (Phase 18)
- ● Places, directions and travel times from OpenStreetMap, as a card that
  opens the route on openstreetmap.org. (Phase 24; Seattle to Portland
  checked live against the services)
- ● Hands-free: "Hey Happy Bot", then a back-and-forth spoken conversation
  (voice typing to hear, read aloud to answer, a follow-up without the wake
  word), recognised on this computer; say "stop" or press the microphone to
  end. (Phase 25; the wake word checked on spoken audio, the conversation
  with the microphone and speech faked; across-the-room use not yet tried)

## 4. Windows And Workspace

- ✓ List, focus, move, resize, tile and close windows.
- ● Saved layouts ("coding layout": editor left, terminal right, browser on
  the second monitor).
- ● Virtual desktops: create, name, switch, move a window to one.
- ● Activities: switch, and create one from a description.
- ● Minimise all, show desktop, keep above, fullscreen.
- ● "Close everything except Firefox", with unsaved work protected.
- ⏸ Restore yesterday's window session. (Plasma's own session restore does
  this; saved layouts cover the rest)
- ● Find a window by its content ("the window with the invoice"). (titles,
  then what each window shows through its accessibility tree)
- ✓ Arrange windows across several monitors. (arrange_window takes a screen)

## 5. System Settings And Hardware

- ✓ Volume, dark mode and colour schemes, reading KDE settings, display list,
  Wi-Fi list, system information.
- ◐ Wi-Fi connect and display switching (built and tested; turning Wi-Fi on
  and off with "wifi on" and "wifi off" checked from the real panel on
  2026-11-30; joining a network and switching displays not yet verified on
  real hardware).
- ● Brightness, night light, power profile, sleep, lock, log out; reboot and
  shut down ask first. (lock, sleep, log out, reboot and shut down were
  already built)
- ● Bluetooth: pair, connect and disconnect devices by name.
- ● Audio: choose output and input devices, per-app volume, microphone mute.
- ● Do Not Disturb with an end time ("quiet until 3pm").
- ● Wallpaper (one picture, or a slideshow of a folder), accent colour,
  global theme, fonts, cursor and icon theme. (fonts through System
  Settings, which Happy Bot opens at the Fonts page)
- ● Desktop widgets: list, add (to the desktop or a panel), set up and
  remove KDE's own widgets; the weather widget's town is found through
  KDE's weather providers. (Phase 16)
- ● Any KDE setting by words ("make animations faster", "wobbly windows",
  "lock after 10 minutes"): found in KDE's own setting descriptions, the
  value checked, applied at once and read back; otherwise the right System
  Settings page opens. Display scale, resolution and rotation. (Phase 16)
- ● Keyboard layout, input methods, key repeat, touchpad settings. (layouts,
  key repeat, mouse and touchpad speed, natural scrolling, tap to click)
- ● Printers: list, set default, show the queue, cancel a job.
- ● VPN connect and disconnect through NetworkManager.
- ● Battery health and charge limit on laptops. (health and charge; a charge
  limit is deferred, it needs root)
- ● Default applications ("make Firefox my default browser").
- ● Autostart applications: list, add, remove.
- ● Mount, unmount and eject removable drives; "is my backup drive plugged
  in?" (drives the system mounted are refused)
- ● Describe the hardware: GPU, memory, disks, temperatures. (temperatures
  added)

## 6. Files And Documents

- ✓ Read, write, move and trash files; make folders; disk usage; bulk rename
  with preview.
- Edit one exact passage of a UTF-8 file, with approval and undo. An ambiguous match or a
  file changed since approval requires a fresh read.
- ● Copy, compress and extract.
- ● Convert formats with tools already installed (`ffmpeg`, ImageMagick,
  LibreOffice). (ffmpeg and ImageMagick; LibreOffice is not installed here)
- ● Resize, rotate or strip metadata from images in bulk.
- ● Merge, split and extract PDF pages; fill PDF forms. (filling PDF forms is
  deferred)
- ✓ Summarise or answer from a document, spreadsheet or folder of notes.
  (read_text_file, text_from_image, read_web_page)
- ✓ Tidy Downloads into folders by type or date, with a preview. (the model
  plans moves with move_path; each move can be undone)
- ● Find and remove duplicates (removal is `danger`).
- ● Change permissions and ownership of the user's own files. (ownership
  changes need root and are not offered)
- ● Share a file: to the phone through KDE Connect, as an email attachment, or
  as a link through a configured tool. (Email attachments through the user's
  own mail server since Phase 26: the approval lists each file with its path
  and size, and a draft with files asks first too; tested against fake mail
  servers.)
- ● Restore from Trash.
- ● Compare two files or folders.

## 7. Driving Other Applications

- ✓ Accessibility tree snapshot, press controls, set and read text, type and
  press keys, in Qt and GTK apps.
- ✓ Launch apps, verify an install shows in the launcher, refresh the menu
  cache.
- ⏸ Pointer input and screenshot-and-click for models with vision. (see Image
  And Voice Input)
- ● KDE apps through their DBus interfaces: Dolphin tabs, Kate at a line,
  Okular at a page, Konsole tab with a command. (Kate at a line, Okular at a
  page, folders in Dolphin, a terminal in a folder)
- ● Browser control: list, switch and close tabs, read the page you are on
  ("summarise this page"), and fill a form after you approve the exact text
  (never a password, never sent), through the browser's accessibility
  interface, with no extension. (Phase 22; tabs, reading, switching, closing
  and finding fields checked live in Firefox and Chromium; typing into a form
  waits for your one-time "allow typing")
- ● Fill a web or desktop form from saved personal details, with a preview.
  (Web forms through fill_form, whose approval is the preview, with details
  the user asked the assistant to remember; desktop forms through
  ui_set_text. The request "fill in the form with my name and email" was
  checked with the local model.)
- ⏸ Record a GUI task and replay it as a macro through the accessibility tree.
  (needs a recorder for accessibility events)
- ✓ Say plainly in the UI when an app publishes no accessibility tree.
  (ui_snapshot reports it)

## 7b. Office Documents

- ● Office apps step in the setup wizard: choose the office suite (Craft
  suite, LibreOffice, Collabora, ONLYOFFICE, Nextcloud Office Desktop,
  Calligra, WPS), or install the recommended Craft suite for the user only.
  (Phase 17)
- ● Make a spreadsheet with a chart, a document or a presentation (with
  pictures or photos from photo search) from a request; with the Craft suite
  everything its apps can do (editing, formulas, formatting, charts,
  transitions) through their own tools, loaded on demand, and open it in the chosen suite; Happy Bot works inside the Craft
  apps and writes standard files for the others. (Phase 17)

## 8. Software Management

- ● Install apps from official sources first, ask before third-party ones,
  verify in the launcher. (verified 2026-11-23: asked to install
  kcolorchooser, it searched every source, installed it from the
  distribution's repository in a terminal after approval and the
  maintainer's password, and confirmed it in the launcher; the software
  search marks what is already installed, and with Shelly installed the
  assistant installs through `shelly install` in a terminal, which needs
  approval like pacman)
- ● System update with reboot detection. (check_updates lists what is
  waiting from the distribution, the AUR and Flatpak, warns when the kernel
  is among them, and gives the one command run_in_terminal uses; after it,
  the shell tool reports a pending restart. Checked on the maintainer's
  computer with nothing waiting; a real update has not been run through it)
- ● One search across repositories, AUR and Flatpak, with the official source
  marked. (checked live)
- ✓ Clean uninstall including leftovers (`danger`). (through run_in_terminal,
  approved as danger)
- ● "What changed in my last update?" from the package log.
- ⏸ Package rollback through the broker. (no external broker exists yet)
- ● View and edit Flatpak permissions.
- ✓ Explain and fix a broken package or dependency conflict. (read_journal,
  recent_updates and the terminal)
- ● Firmware updates through `fwupd`.

## 9. Clipboard, Text And Screen

- ✓ Read the clipboard, summarise it, write the result back.
- ● Search clipboard history (Klipper).
- ● Transform selected or clipboard text: translate, fix grammar, shorten,
  change tone, reformat JSON or CSV, make a table. (selected_text and the
  model)
- ● Screenshot a region and ask about it (vision model or OCR). (OCR; vision
  models later)
- ● OCR a screen region to the clipboard.
- ● Start and stop screen recording (Spectacle). (Spectacle's recorder; the
  user stops it)
- ● Extract text from an image file.
- ● Colour picker.

## 10. Personal Information And Communication

- ● Calendar: the agenda and new, changed or deleted events ("lunch with Sam
  Thursday at noon") on the user's own CalDAV server (Nextcloud, Radicale,
  Baïkal, SOGo). (Phase 19; checked live on Nextcloud)
- ● Reminders and timers ("remind me at 4 to call the vet") as notifications
  that survive a restart. (a real reminder fired on time)
- ● Contacts lookup on the user's own CardDAV server. (Phase 19; checked live)
- ● Email on the user's own mail server (IMAP/SMTP): read, search,
  summarise, draft replies; sending shows the exact message and asks first.
  (Phase 19; tested against fake servers, no live mail server yet)
- ● A calendar and contacts server Happy Bot sets up for users with none
  (Radicale, on this computer only), which they can share with their phone
  over HTTPS with a password they choose. (Phase 19; set up, an event added
  and read, and HTTPS checked live on 127.0.0.1)
- ● Desktop notifications: "what did I miss?" lists what arrived while the
  screen was locked (or in the last hours), grouped by app, and opens one or
  presses its button. Happy Bot keeps its own record until logout, since
  Plasma shares notifications only as they arrive; apps hidden from Plasma's
  history are left out. (Phase 20; watcher and button press checked live)
- ● Replying to a phone's chat notification through KDE Connect; the reply
  always asks first. (Phase 20; tested against a fake KDE Connect)
- ● Home Assistant: lights, switches, climate, covers, scenes and sensors
  from the bar, found by room and name; locks, alarms and garage doors always
  ask first, and Home Assistant's own tools can be added (each asks first).
  Users with none can have Happy Bot set up Home Assistant on this computer.
  (Phase 23; a real setup checked live, then removed; controlling devices
  tested against a fake Home Assistant)
- ● KDE Connect: ring the phone, send it a file or text, read its
  notifications and battery level. (listing checked live; ringing not tried;
  SMS always asks first)
- ● Quick notes appended to a notes file or app.
- ● A to-do list with due dates.

## 11. Media

- ● Play, pause, skip and "what's playing" through MPRIS. (now_playing, seek;
  checked live)
- ● Play something by name from a local library or a media server through MCP.
  (from the Music folder)
- ● Build a playlist from a description.
- ⏸ Cast to a TV or speaker when a tool exists for it. (needs a casting tool
  server)
- ● Download audio or video from a URL when the user has a tool for it. (with
  the user's yt-dlp, into Downloads)
- ● Scheduled requests ("every weekday at 8, summarise my calendar and the
  weather") as user systemd timers.
- ● Triggers: a file appears, a device connects, the battery is low, a network
  joins, a time arrives. (a schedule, a watched folder, a drive plugged in, joining
  a network, the battery dropping below a level; network and battery are checked
  every two minutes and fire once when they become true)
- ● Named routines ("start work" opens apps, applies a layout, sets Do Not
  Disturb). (a folder-watching routine ran end to end)
- ● Save a successful multi-step request as a routine.
- ● List, pause and delete routines from the bar.
- ● A dry run for every routine.

## 13. Power Users And Developers

- Choose a project folder in chat or with `happy-bot ask --workspace . "What changed?"`.
  The conversation remembers the folder when reopened. File reads and edits, project search,
  Git inspection, and terminal commands can use it as their working directory.
- ✓ Run commands, run in a visible terminal and wait, classify shell risk.
- ✓ Explain a command before running it, or explain one that already ran. (the
  approval card and the model)
- ● Read and explain the journal ("why did the network drop at 2pm?").
- ● Manage systemd user units; system units through the broker. (system units
  need the broker)
- ● Git status, recent commits and "what did I change today" in a named
  repository.
- Inspect staged or unstaged Git changes, optionally for one tracked file. Follow a
  project search match by reading the file from the matching line.
- ● Open a project in the editor at a file and line.
- ● Container status and logs.
- ✓ Run a read-only command over SSH on a saved host. (run_command)
- ● What is using CPU, memory or GPU, and stop a process (asks first).
  (stopping asks first)
- ● Network diagnostics: ping, DNS, port check, speed test. (no speed test:
  nothing to measure against without a chosen server)

## 14. Memory And Personalisation

- ✓ Standard folders from XDG user-dirs, with overrides.
- ✓ Standing preferences in the system prompt (install sources, never kill a
  started program unless asked). (since 2026-11-23 in the editable
  instructions)
- ● User-editable facts (home city, preferred apps, units, address). (remember
  and recall into the instructions)
- ● Learned aliases ("my notes" is `~/Documents/Notes`), visible and editable.
  (the same remembered lines)
- ⏸ Per-app hints learned from successful GUI tasks.
- ● Forget a fact or a conversation on request.
- ● Export and import all personal data. (without secrets)

## 15. Models And Providers

- ● The local engine tuned to the computer (2026-11-30, the maintainer saw llama-server use about seven
  CPU cores while their graphics card ran the whole model): setup measures the model on each GPU backend
  the engine has (on AMD, ROCm and Vulkan with the integrated GPU allowed) and with a few CPU thread
  counts (speed of reading and writing, and the CPU it took) and keeps the setting as fast as the best with
  the least CPU, in the engine's unit; "Tune for this computer" in the engine's settings measures again.
  (engine_tuning.py; on the maintainer's computer ROCm with 4 of 32 threads used 57% less CPU than the
  default 16, and Vulkan answered as fast with 1 thread and under a third of one core)
- ● Drafting tuned to the computer (2026-12-07): for a model that drafts its replies (multi-token
  prediction), tuning also times each drafting length from off to 4 tokens ahead on reply-like prompts and
  saves the fastest on the model; after the engine updates to a new version it measures the drafting again
  on its own, without restarting the engine. (draft_tuning.py; on the maintainer's computer qwen4 35B-A3B
  wrote 70 tokens a second drafting 2 ahead against 55 with the package's 4)
- ✓ OpenAI-compatible provider with tools and streaming, loopback discovery,
  extra headers, models added by id when a service cannot list them.
- ● OpenAI's Responses API, which OpenAI's newest models need for tools; the
  OpenAI preset uses it. (not yet tried with a real key)
- ● Anthropic's Messages API (`anthropic`), which the Claude preset uses: Anthropic's OpenAI-compatible
  address has no prompt caching, so every request paid full price for the ~22,000 tokens of tools and
  instructions. The tools, the instructions and the conversation are cached (three breakpoints), and the
  spending record prices cache reads and writes apart (`cache_read_price`, `cache_write_price`).
  Thinking blocks go back unchanged, bound with `drop_block`, so Happy Bot's edits to earlier turns drop
  that thinking instead of failing. (providers/anthropic_messages.py, 2026-12-07)
- ● Online services by name: Claude, OpenAI, Google Gemini, Grok, Qwen,
  Muse, Mistral, DeepSeek, Kimi, Groq and OpenRouter, each with its key page,
  short directions and suggested models; every model added is tested and
  removed again if it does not answer. The setup wizard's Chat step lists the models
  in the order they are asked, each with its own settings under it. (checked against each
  service's documentation 2026-11-24; no online service tried with a real
  key yet)
- ⏸ Native providers where the compatible route loses features (Anthropic,
  Gemini), written from current vendor documentation. (the OpenAI-compatible
  route works for the hosted model in use)
- ● A model per task: a fast one for small actions, a strong one for long
  tasks, a vision one for screenshots. (the models are asked in the user's
  order; one marked to hand long requests on passes the same conversation
  to the next after four steps, and any that fails passes it on too; a
  request can still name its model. A vision model waits for image input,
  which is deferred)
- ● Fallback when a model is unreachable, offered rather than silent when it
  would send data off the machine. (only a local fallback is used
  automatically)
- ● Token and cost display for hosted models, and a monthly spend cap.
- ● Context management: summarise long threads, trim large tool results.
  (dropped turns are replaced by a short digest; large tool results are cut)
- ● Show which model answered each message.

## 16. Tools And Extensibility

- ✓ Stdio MCP client, import from other agents' configs, roles, read-only
  marking per server.
- ● Tool servers on demand: a server's tools are looked up and called through
  two fixed tools instead of being sent with every request, with nothing
  lost; and a server can run calls without asking, except saving over an
  existing file. (Settings → Advanced, each server's switches)
- ● One-press setup of file search and web search: choices found on this
  computer (other AI programs' tools that pass a test search, KDE's file
  index, the file-name database, a direct look through the home folder that
  needs no index) and checked web-search suggestions, the
  best one marked, each tested before it is kept. (search_setup.py; the
  KDE-index switch-on and the page driven by hand are not yet verified)
- Ask which app tool servers and built-in accounts are configured and what each offers. On-demand connections
  are identified as configured until their tools are requested.
- ● HTTP and SSE MCP transports. (streamable HTTP, both reply forms)
- ⏸ An in-app list of suggested MCP servers by need (calendar, email, browser,
  media) that the user approves. (needs a list checked against current
  sources)
- ● Per-tool enable and disable, and per-server risk overrides. (built-in
  groups and each server's tools)
- ● Tool usage statistics: which tools the model uses and which fail.
  (tool_usage totals the action log)
- ● Offer the assistant's desktop tools as an MCP server to other agents,
  under the same approval rules. (happy-bot mcp-serve)
- ● Small Python tools dropped into a folder as plugins.

## 17. Safety, Trust And Privacy

- ✓ Token auth, Origin/Host checks, `0600` secrets file, per-call `danger`
  gate, action log, stricter policy levels.
- ● Undo for the last change where possible: move back, restore from trash,
  previous volume or window layout. (checked live)
- ● An optional plan preview before a multi-step request starts.
- ● "What did you do today?" as a readable history from the action log.
  (checked live)
- ✓ A plain warning in settings that read results leave the machine with a
  hosted model (planned in Phase 6).
- ● Redact secrets found in tool results before they reach a hosted model.
- ⏸ Privileged actions through the external broker with exact-command
  approval. (no broker exists yet)
- ● Check the model's claims against the action log, so "I opened the
  terminal" after a declined approval is caught. (the popup lists what was not
  done after every answer)

## 18. Reliability And Diagnostics

- ✓ MCP servers restart on demand; errors name the fix; long steps report
  progress.
- ● A self-check in the CLI and settings: model reachable, tools running,
  portal consent kept, applet version matches the daemon. (checked live)
- ✓ Restart the daemon after an upgrade and prompt to reload the applet. (the
  installer restarts it and says to reload the panel)
- ● An evaluation run of the acceptance scenarios against a chosen model, with
  timings and pass/fail. (8 of 8 passed live on the local GPU model)
- ● Tell the user when a single-slot model is busy with another client. (a
  notice when every slot of a local service is busy)

## 19. Install, Setup And Reach

- ◐ One-command install and uninstall, first-run setup (testing from a
  fresh Plasma login is still on the installation test list).
- ◐ An AUR package, then the KDE Store, then Flatpak if it proves workable.
  (an Arch PKGBUILD builds from the checkout; publishing to the AUR, the KDE
  Store or Flatpak is deferred)
- ● Move settings between machines through an export file.
- ◐ Translations through i18n catalogues. (scripts/translations.sh makes
  the template of the applet's 335 strings, merges po/<lang>.po files and
  compiles them into the installed applet, checked end to end with a test
  language; no translation exists yet)
- ◐ Accessibility of the assistant's own UI: screen-reader labels, high
  contrast, full keyboard use. (every icon button has a text label; result
  rows, saved conversations and the Ask row now have names, and the Menu key
  or Shift+F10 opens a match's actions; not yet tried with a screen reader)
- ✓ Layouts for vertical panels and touch. (the bar is an icon with a popup)
- ⏸ On several monitors, open the popup on the screen that has the cursor.
  (Plasma places the popup by its panel)
