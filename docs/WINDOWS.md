# Windows port

This page owns the design, the test record and the limits of Happy Bot on Windows. **Nothing
here is supported yet.** A step counts as done only after it passed in the
[test machine](#test-machine), and the [capability table](CAPABILITIES.md) changes only then.

## Decisions

Ken decided on 22 December 2026:

- Start the Windows port now. The open Linux items of [stage 6](ROADMAP.md#stage-6-ship-linux-then-expand) stay open.
- The first version covers the everyday core: app window, setup, chat with the user's own model,
  finding and opening files and apps, history, reminders, file tools, settings and an installer.
  Voice, photos, pictures and local models follow later. A missing feature says so.
- Build [control of sound, displays and program windows](#windows-displays-and-sound) before the first trial.
- A keyboard shortcut opens a search bar above the taskbar. A tray icon and the floating mascot
  button are the other ways in. Only supported Windows interfaces are used.
- Commands and add-on tool programs work in the first version, and only inside Windows' own
  isolation. **Nothing runs unprotected**, and a rule Windows cannot enforce means the command is refused.

Supported will be Windows 11 24H2 or later on x64. Windows 10 is out of support, and the isolation needs 24H2.

## Design

One program for both systems. Shared code leaves the Linux-only module, and `happy-bot-platform`
supplies small adapters with the same functions on each system: private files, running programs,
session identity, opening files, application list, file index, notifications, trash, timers and
isolation. Linux tests must give the same results after every move.

`crates/platform/tests/adapters.rs` holds the promises both systems must keep. Finished so far:

| Adapter | Linux | Windows |
|---|---|---|
| Private files (`disk`) | modes and owner | protected access list for the user, SYSTEM and administrators, inherited by new files |
| Running programs (`process`) | process group | job object; the program starts suspended, joins the job and then runs, without a console window |
| Session folder (`SessionDir`) | open descriptor | open handle that keeps the folder in place, and a lock file |
| Replacing a file (`disk::replace`) | rename with the old mode and attributes | `ReplaceFileW`, which keeps the access list and the mark of a downloaded file |
| Inside a folder (`disk::within`) | exact names | names compared without case, as Windows opens them |
| Opening (`launch`) | `xdg-open`, `gio` | the Windows shell, with the program the user chose. Programs, scripts and names that disguise them are refused |
| Applications and settings pages (`catalog`) | desktop entries | the list behind the Start menu, and Microsoft's documented settings addresses |
| File index | Baloo or plocate | Windows Search, or a search through the folders |
| Known folders | XDG user directories | the folders Windows reports, also when they were moved |
| Application list for the assistant (`applications`) | desktop entries | the list behind the Start menu, started by ID |
| Trash | `gio` and the freedesktop trash | Recycle Bin (`recycle`) |
| Origin of a download | extended attributes of the browser | the mark Windows keeps on the file (`origin`) |
| Notifications | `notify-send` | Windows notifications under the name "Happy Bot" (`notice`) |
| Sounds | `pw-play`, `paplay` or `aplay` | `PlaySoundW` (`sound`) |
| Windows of programs (`window`) | KWin scripts | Windows' own window list; every move is requested, then measured |
| Displays (`displays`) | `kscreen-doctor` | the modes the display offers, checked by Windows before use |
| Volume (`mixer`) | `pactl` and `wpctl` | the level of Windows' own volume slider, also for single programs |
| Media players (`players`) | MPRIS | the players that Windows' media keys reach |
| Battery, lock, sleep, restart (`power`) | UPower, logind and the session manager | Windows' power functions; a restart can be stopped by unsaved work |
| Starting routines | systemd units, UPower, BlueZ | the daemon itself (`routines/keeper.rs`), with `surroundings` telling what is connected |
| Space and folder sizes | `df` and `du` | the drive's own numbers and a walk through the folder (`usage`) |
| Isolated commands | bubblewrap | Windows' process isolation (`protection`), built with the feature `commands`, which is the default |

Happy Bot stores everything for a user in `%LOCALAPPDATA%\Happy Bot` (`Settings`, `Data`, `Session`), so that one
rule keeps commands out of it. That folder survives a restart and Windows soon reuses process IDs. A program that
started after the session files were written therefore does not count as the daemon.

`happy_bot_core::paths` refuses network, device, hidden-stream and disguised names by their spelling. Opening
`\\server\share` alone would send the user's sign-in to that server.

The daemon and the command line build for Windows from the same source. Modules that need Linux desktop services
are left out there, and `session/absent.rs` stands in for the ones shared code calls: a lookup finds nothing, and a
request a person made is answered with "This is not available on Windows yet." No tool that starts a program is
offered to a model, except for [commands](#commands). `/health` lists what is missing (`MISSING` in `session/absent.rs`), and no page of the app offers
it. Some names there stand for a part of a page, such as setting up a calendar server of one's own.

There is no user service manager either. The app runs `happy-bot start`, which starts the daemon without a window
unless one answers. `happy-bot stop` asks it through an authorized request to end, and returns when its program has
ended and can be replaced. The login entry in the user's own registry starts the app. If the user turned it off in
Windows' settings, the app says so and leaves it off.

`crates/daemon/tests/session.rs` starts the real daemon and runs the same scenarios on both systems: the token,
private files, one daemon per session, restart after a forced end, a conversation with a model, and private places
that search and opening refuse in every spelling.

### Search and open

`windows/index.rs` asks Windows Search by name first, then by the words in a document. It keeps only the letters and
digits of what was typed, so nothing in it can change the query. Where Windows Search is switched off, setup offers the
search through the folders. Both cover the home folder and known folders that were moved out of it.

Every result passes the checks of `files` before it is shown and again before it is opened. Opening goes to the shell,
never through a command line. A document of an unknown kind brings up Windows' own choice of programs. The daemon
works in the background, where Windows would keep a new window behind the others, so the app hands over its right to
the foreground with each request.

The start page takes documents that other programs opened from Windows' "Recent" folder. It reads only the path in
each shortcut and follows none, because a path can lead to another computer.

### Assistant and file tools

The file tools are the same code on both systems, with the same questions, journal and undo. A model reads other words
where Windows has other names: `context/instructions.rs` describes the place, and `tools/catalog-windows.json` replaces
the few tool descriptions that name something of Linux. Nothing else in the catalog may differ, which a test checks.

- **Paths.** A path is judged by its spelling before anything touches it, so a model cannot make Windows sign in to a
  server. A new name that differs only in its capitals renames the item instead of finding it "already there".
- **Deleting.** Only the Recycle Bin is used. An object that watches the shell's work stops it when Windows would delete
  the item for good, as it does for a file too large for the bin. Restoring is a rename that never replaces anything.
- **Archives.** Names with a meaning to Windows are refused. What comes out of a downloaded archive keeps the mark of a
  download. Archives with xz or bzip2 cannot be read yet, because Linux uses separate programs for them.
- **Files in the cloud.** Looking for duplicates or text never downloads a file that OneDrive keeps online.
- **Without other programs.** `differences.rs` compares texts and `scan.rs` searches a project, where Linux runs `diff`
  and `rg`. `scan.rs` does not read `.gitignore`; it leaves out hidden folders and the usual build folders.

PDF files and pictures are read by parts that Windows brings along (`documents/read.rs` in the platform crate): the filter
with which Windows Search reads PDF files, and Windows' text recognition for pictures and scanned pages. It knows the
languages the user has set. These parts are native code and the files come from anywhere, so the daemon starts its own
program for each file, with at most 1 GB of memory and a time limit. Attachments, mail, web pages, the document index and
`text_from_image` use it. `crates/daemon/tests/session/papers.rs` checks them through the daemon.
The filter does not tell where a line ends, so the text of a page arrives as one line.

New files are made the same way, with up to 4 GB of memory. The daemon tells the program which files to read and where to
write, checks the names before and publishes the result afterwards, as on Linux.

- **Pictures** (`documents/pictures.rs`). Windows reads what its codecs know, including WebP and, with the free
  extensions of its store, HEIC and AVIF. It writes PNG, JPEG, BMP, TIFF, GIF, ICO and PDF. A photo that lies on its
  side is turned upright, transparent parts become white where the format has none, and a file with several pictures is
  refused instead of losing all but one. An edited copy keeps its metadata unless they are to be removed.
- **Sound and video** (`documents/media.rs`). Windows writes MP3, M4A, FLAC, WAV and MP4. The tags of a song are not taken
  along. The N editions of Windows need Microsoft's Media Feature Pack, and the tool says so if it is missing.
- **PDF pages** (`documents/pages.rs`). Windows writes no PDF files, so the library `lopdf` joins and saves pages. Links
  stay if their page is taken along. Contents, title and form scripts of the whole document are left behind. A file with a
  password is refused.

OGG, Opus, plain AAC, MKV, WebM, MOV, AVI, WebP, AVIF and HEIC are not offered as targets.

The assistant can also look after the computer (`tools/developer/windows.rs`). `processes` reads the table that Task
Manager uses, so it also shows programs of Windows. `stop_process` always asks first and only ends programs of the user:
those with windows are asked to close them and can offer to save, others end at once. The desktop itself cannot be stopped.
`network_check` needs no other program. `open_in_editor` opens text in Visual Studio Code, Notepad++ or Notepad, by name,
because opening a script the usual way would run it. There is no `containers`, since Docker's program would run without
the protection. `crates/daemon/tests/session/computer.rs` checks these through the daemon.

`crates/daemon/tests/session/tools.rs` lets a scripted model use the tools through the running daemon and then looks at
the disk. Both systems run it. The Recycle Bin has a scenario of its own on Windows.

### Windows, displays and sound

The assistant's window tools share their rules on both systems (`tools/windows.rs`, `tools/all_windows.rs`): one request
means one window, several matches move none, and each move can be undone. Below them `tools/windows/linux.rs` asks KWin
and `tools/windows/windows.rs` asks Windows. Quick settings, power buttons and typed commands such as "volume 30" are
shared the same way (`controls.rs`), and sound, players and displays have their own code (`system_tools/windows.rs`).

- **Moving windows.** Windows adds an invisible border around each window. Positions are those of the visible edge, so two
  halves meet without a gap. A program that hangs is not waited for. The answer says where the window really is, since
  a program may limit its size. Windows protects the windows of programs that run as administrator.
- **Displays.** Only a mode that the display offers is used, and it can be undone. A display that is turned off stays in the
  list, so it can be turned on again. The last one stays on.
- **Wi-Fi and Bluetooth** are switched as in Windows' settings. A computer without them is told so.
- **Volume** goes from 0 to 100 %, because Windows does not amplify.

Not offered, because Windows has no documented way: choosing the default sound device, the scale of a display, the night
light, and moving a window to another virtual desktop. Only windows of the current one are listed. Fullscreen is up
to each program. Not written yet: the brightness, the light or dark appearance, and reading what another program's window
shows. The brightness needs a display that neither GitHub's machines nor the test machine have.

`crates/daemon/tests/session/desktop.rs` moves real windows through the daemon and measures them without it. Set
`HAPPY_BOT_SOUND_REQUIRED` where a sound device must exist. Without one the check prints "NOT CHECKED". Sleep, sign out,
restart and shut down would end the test, so a person has to try them in the test machine.

### Mail, calendars, documents and tool servers

These are the same code on both systems. Windows judges the certificates of mail servers itself, as it does for web
addresses. Tool servers work at a web address; one that is a program of this computer waits for the protection of
step 8. Happy Bot's own calendar server, Home Assistant and photo server need Linux containers or services, so Windows
connects to existing ones only.

`crates/daemon/tests/session/services.rs` runs them on both systems against small servers in the test: a calendar with
contacts, a mailbox, a tool server, documents, attachments, lists and notes.

### Reminders and routines

Reminders wait in the daemon on both systems. Windows shows them until the user closes them. If the user turned
notifications off, setting a reminder says so, and one that is due waits until they are on again.

Routines use the same schedules as on Linux. The daemon starts them, because the Task Scheduler cannot express every
schedule, shows a console window and keeps its entries after an uninstall. It runs from sign-in on when the app starts
at login; the setup check says when that is off. A time missed while the computer was off counts once at the next
start. A folder counts when it has been quiet for five seconds, and what a routine changes in its own folder does not
start it again. Bluetooth devices that only speak Low Energy are not noticed.

### Commands

`run_command` uses Windows PowerShell. It is part of the package since the
[hostile checks](#protection-checks) passed in the test machine on 23 December 2026. A build of the daemon with
`--no-default-features` leaves out the cargo feature `commands`, and with it the isolation library.

What a command may do is decided in `tools/sandbox/windows.rs`:

- It reads the drives of this computer, except for Happy Bot's own folders. It changes the working folder and a
  temporary folder of its own, which is deleted afterwards.
- It reaches the internet unless Local Only is on, and never a service of this computer.
- It gets only the variables that Windows itself sets, because people keep keys for online services in others.
- Every command asks first, under every approval setting. The rules that judge a Bash command do not understand
  PowerShell. A short list (`powershell_reads.rs`) of commands that only look runs without a question, but then also
  without network and without a folder it could change.
- One that needs administrator rights is refused with an explanation. A Windows that cannot enforce the rules is not
  offered the tool at all.

`happy_bot_platform::protection` enforces this. The daemon starts itself as the starter of a command. The starter makes
a new desktop, starts itself once more on it, and that process hands the rules to Windows and starts PowerShell.
The detour keeps the program's windows off the user's screen, because a program inherits the desktop of whoever starts
it. The starter keeps the hidden folders
open while the command runs: Windows denies them by path, and a folder with something open inside cannot be renamed.
All processes are in the daemon's job, so Stop, a time limit and a crash of the daemon end everything.
Windows then deletes the temporary folder it made for the program, also after a crash.

PowerShell needs up to half a minute to find a command that is not loaded, unless it has an index of all modules, and
it cannot save one from the isolation. The daemon makes that index a minute after it starts, in the isolation, and
renews it every month (`protection/index.rs`). Every command gets a copy.

`git_summary` and `git_diff` run Git for Windows in the same isolation, without network and without a folder it could
change: a repository from somebody else can name programs that Git would start.

### Tool programs

A tool server can be a program that talks over its input and output (`search/stdio.rs`). On Windows it runs in the same
isolation as a command. It reads the drives without Happy Bot's own folders, changes only a temporary
folder and reaches the internet unless Local Only is on. A service of this computer stays out of its reach, which
differs from Linux.

`protection/programs.rs` finds the program people mean, in the `PATH` it will get: a name such as `uvx`, a full
path, or what follows `cmd /c`. A batch file never starts, because `cmd` would read the arguments as commands.
Those that npm writes, `npx` included, only start Node with a script, so Node is started with that script directly. A
program that downloads itself on first use must be installed first, as on Linux. Settings finds the servers that other
apps on this computer have set up (`search/discovery.rs`).

Applications that bring their own tool server (`app_servers`) are not started here. On Linux they run with the
user's access, and nothing on Windows runs unprotected.

### App window

The app is the portable Qt Quick build that Linux desktops without Plasma use. `desktop/stage-portable.py --windows`
adds the parts from `desktop/windows`, and `desktop/bridge` holds the little native code:

- `SearchBar.qml` is the panel's field in a window above the taskbar. Ctrl+Alt+Space opens and closes it. Settings
  changes the shortcut, and says so when another program has it already. While Start, Search or quick settings are open,
  Windows gives the keyboard to no other program, so the shortcut closes them first, with Escape.
- `PositionedWindow.qml` places the floating button, which works as on Plasma. The tray icon has the same menu.
- Windows has no icon theme, so `icons.py` packs the Breeze icons the app uses. The app paints icons of one color like
  the text around them. The tray icon follows the taskbar's own light or dark setting.
- All controls use Qt's Fusion style, because Windows' own style cannot take the mascot's colors.

`desktop/windows/package.py` puts programs, app, Qt, icons and licences into one folder on Windows. It pins every
download by its checksum. `tests/windows/app.py` then uses that folder as a person would: it presses the shortcut,
types, and checks windows, clipboard, appearance, scale, login entry, routines and notifications. Both run in the
native GitHub job, which keeps pictures of the screen for a week. The check uses the account's real folders. Windows
leaves most of the Start menu out for a program that was started with another `LOCALAPPDATA`.

A look on Linux is possible with Qt's MinGW build under Wine. Wine ignores the `QT_` variables of its caller unless
they are in its registry (`HKCU\Environment`), and Qt's windows freeze there without `QT_QPA_UPDATE_IDLE_TIME=5` and
`QT_D3D_NO_VBLANK_THREAD=1`. Its black window corners, and session files that stay after `happy-bot stop`, are
Wine's own. A result under Wine is never the evidence for a step.

### Setup

`desktop/windows/installer.py` makes one file of that folder, `HappyBot-VERSION-COMMIT.exe`, with Inno Setup.
`setup.iss` holds what it does. It needs no administrator rights and installs for one user in
`%LOCALAPPDATA%\Programs\Happy Bot`. `happy-bot` joins the user's PATH, so a new terminal finds it.

- **Update:** run the newer Setup. It first asks `happy-bot quit` to end app and daemon. That refuses while an answer, a
  background job or typed text is unfinished, and then nothing changes. The app holds the same lock as the daemon's
  work for this (`UpdateGuard`). Setup opens the app again afterwards.
- **Back to the build before:** run the older of the two Setups in `setups` in the program folder. Setup does this by
  itself when the new daemon does not answer.
- **Uninstall:** in Windows' settings. It takes the login entry, the PATH entry and Happy Bot's name among the senders of
  notifications along. It asks before it deletes conversations and settings, and keeps them if nobody answers.
- **Scripts:** `/VERYSILENT /SUPPRESSMSGBOXES`. The exit code is 10 when the new build did not start. The uninstaller
  deletes conversations and settings with `/PURGE`.

The programs contain Microsoft's C runtime, and the app has the C++ runtime beside it, so nothing else has to be
installed. `tests/windows/setup.py` goes through all of this with the real Setup, including a build that cannot start.
Setup is not signed yet, so Windows warns about it.

## Steps

The parts marked as done passed in the [test machine](#test-machine) on 23 December 2026, with the package that GitHub
builds and as a standard user. The native GitHub jobs repeat the checks for every change.

1. [x] Test machine and a native build on GitHub's Windows runner.
2. [x] [Protection checks](#protection-checks).
3. [x] Shared foundation, on Linux, with unchanged behavior.
4. [x] Daemon and command line on Windows.
5. [x] App window, tray, shortcut with search bar, floating button.
6. [x] Search and open.
7. [x] Chat and everyday tools, against a model in the test.
8. [x] Protected [commands](#commands) and [tool programs](#tool-programs), conversions, developer tools and the control of
   windows, displays and sound. Tried by hand: lock, sleep and waking, sign out, restart and shut down.
9. [x] Installer: per user, without administrator rights, with update, rollback and removal.

Tried by hand with a real model, `qwen3.5:4b` in Ollama on the test machine's processor: the setup wizard, a question about
an indexed document, changing the resolution, turning a display off and on, and sleep. Ollama gives a model
4,096 tokens there, too few for a chat with tools. The wizard says so and names the setting. The first answer takes about
two minutes without a graphics card, and the next ones about half a minute.

Still open:

- Real hardware. The test machine has no battery and no Wi-Fi, so nobody has seen Wi-Fi being switched. Bluetooth was
  switched off and on there with a borrowed USB adapter.
- Calendar, mail and Home Assistant with a real server.
- A complete `vm.sh create` with the present `prepare.ps1`. Its last changes were made in the running machine as well.
- A person who uses it for a while.

## Test machine

`tests/windows/vm.sh` installs and runs Windows 11 in QEMU through a libvirt session. It needs
`qemu`, `libvirt`, `virt-viewer`, `swtpm`, `edk2-ovmf`, `passt` and `xorriso`, 16 GB of free memory
and up to 100 GB of disk space, or 200 GB on a filesystem without reflinks.

1. Request "Windows 11 Enterprise, 64-bit" from the
   [Microsoft Evaluation Center](https://www.microsoft.com/en-us/evalcenter/download-windows-11-enterprise). Its form
   and licence are the tester's to accept. The trial runs for 90 days. The x64 ISO of the
   [Windows 11 download page](https://www.microsoft.com/software-download/windows11) works too: it installs
   Windows 11 Pro without a purchased key, which stays unactivated and does not run out.
2. Run `tests/windows/vm.sh create ISO SHA256` with the checksum Microsoft publishes, and add `pro` for the ISO of the
   download page. Windows installs without questions.
3. `vm.sh start`, `update` and `programs` install Windows' updates and the Git, Python and Node that the checks use.
   `graphics ISO` installs the graphics driver from the
   [virtio-win ISO](https://fedorapeople.org/groups/virt/virtio-win/direct-downloads/stable-virtio/), without which the
   machine has one display with one resolution and cannot sleep.
   `stop` and `keep` then make that state the clean copy, to which `reset` returns.
4. `vm.sh ssh tester COMMAND`, `copy` and `screenshot` drive it. A login over SSH has no screen and no sound, so
   `vm.sh desktop COMMAND` runs a command on the visible desktop. The script's header lists the rest.
5. `tests/windows/checks.sh` builds the Rust checks and runs them on that desktop. Add the name
   of a part, such as `protection`, to run only that. Nobody else may use the machine meanwhile.
6. `tests/windows/package.sh SETUP PICTURES` returns to the clean copy and uses a finished Setup there with `app.py` and
   `setup.py`. The job `windows-setup` on GitHub keeps its Setup for a week as `windows-setup-test-build`.

`virsh -c qemu:///session dompmwakeup happy-bot-win11` wakes the machine from sleep. It has fewer of Hyper-V's timers than
usual, because Windows never came back from sleep with them.

Tests run as `tester`, a standard user. `setup` is an administrator for maintenance only. The
machine starts only on request, holds no real account or data, and accepts connections only from
its own computer. It cannot reach services that listen on that computer's loopback address, and its firewall
blocks that computer's Docker networks, where the same services answer too.

`tests/windows/cross.sh` runs cargo for Windows in a container, so a change can be checked and
test programs built without leaving Linux.

## Protection checks

Linux runs commands in bubblewrap. Windows' counterpart is
[Microsoft Execution Containers](https://learn.microsoft.com/en-us/windows/apps/develop/mxc/) (`mxc-sdk`, MIT).
Version 1.3.0 asks Windows' `processmodel.dll` for a process security environment, puts the program in a job
object, changes no access list, and has no weaker fallback. `tests/windows/protection` attacks it with hostile
commands, through the same code as the daemon. All of this must hold for a standard user:

- cmd, PowerShell, Git, Python and Node work in the project folder.
- The private folder stays unreadable, also through links, short names, network paths, copies and backups, and also
  when it lies inside the project and the command renames the folders above it.
- Nothing outside the project changes, including login programs in the registry.
- Without network access nothing is reachable: no address, no name lookup, no service on this computer.
- Task Scheduler, WMI, BITS, the desktop shell and similar services start nothing outside the isolation.
- Stop ends every child process, and a tool program stays open between turns.
- The user's desktop stays out of reach: the content of other windows, the screen, key presses and the clipboard.
- An unenforceable rule refuses the command.

PowerShell, Git and Node need Windows' window layer to start; without it they hang. The rules therefore turn
that layer on and keep the library's limits for clipboard, simulated input, foreign windows and system settings. On the
user's desktop a command can still tell that a window exists if it already knows the title. It therefore starts on
its own, which also keeps its windows off the user's screen. **Known limit:** Windows lets every isolated program move to the
user's desktop, so a hostile command can still ask for a title. It cannot read, copy, rename or control the window.

`crates/daemon/tests/session/commands.rs` then uses commands through the running daemon.

**Reporting to Microsoft.** A release build of the library made on Windows includes a signed component
that reports each run, with no switch at run time. `MXC_TELEMETRY_COMPONENT_PATH` set to an empty value leaves it
out at build time. `.cargo/config.toml` sets it for every build of this checkout.

GitHub's Windows Server 2025 (24H2, build 26100.34034) does not offer this isolation: the library answers "PSEC is
not enabled" and refuses every command. The job there checks the refusal and warns that the other checks did not
run.

GitHub's Windows 11 for ARM (25H2, build 26200.10251) does offer it, and the same job runs all checks there as an
ordinary user (`as-user.ps1`). Reading the screen and starting a program after a download (BITS) fail for that user even without
protection, so those two are not proven there.

The result that counts comes from the x64 test machine, where every control has to work. All 20 checks passed there on
23 December 2026, on Windows 11 Pro 26H2, build 26300.10251, as a standard user on the visible desktop. No attack got
out, and each of them worked without the protection. Before that run two attacks had never been real: the one through
WMI had a mistake in its command, and the one through BITS wrote where a standard user may not. Both were corrected.
