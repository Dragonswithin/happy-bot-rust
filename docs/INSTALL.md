# Install and update the Rust preview

Windows has a [Setup of its own](WINDOWS.md#setup), which is still being tested. This page is about Linux.

This is a per-user Wayland preview. See [current capabilities](CAPABILITIES.md) for
tested workflows, live checks and limitations. A saved change or an assistant turn
can write to the active profile. Back it up separately before switching builds.
Rolling back an application does not undo profile writes.

There is no automatic conversion of a KDE installation. The installer refuses
to replace other clients, the KDE session unit or an unrecognized Rust service.

## Test before switching builds

Use the [workspace and desktop checks](../README.md#build-and-test) in a disposable
profile. Build the release and rehearse the install in the same output directory.

```sh
cargo build --release --workspace --locked
PROFILE=release desktop/build.sh
tests/install.sh
```

For Plasma, install the [KWayland development files](ARCHITECTURE.md#desktop-prototype-and-integration-tests)
and add `-DCMAKE_REQUIRE_FIND_PACKAGE_KWayland=ON` to the desktop build command.
The portable UI runs without these files.

The test creates a private home inside bubblewrap. It covers collisions, repeated installs,
an update, rollback, a changed rollback image, unit verification and a real session reading
unchanged synthetic settings. It also simulates the user manager rejecting an update and
checks that the installer switches back to the healthy daemon. It then uninstalls and
purges, packs the build with `scripts/package.sh`, refuses that archive on a too-old Qt
and installs it. The simulation cannot verify a real login or service restart.

## Install a tested checkpoint

Run as the desktop user in a Wayland login with an active systemd user
`graphical-session.target`. Put `~/.local/bin` on the desktop session's PATH.
A computer without a desktop has [its own install](#a-small-computer-that-is-always-on).
Use the same `CARGO_TARGET_DIR` as the build, if set. See the
[dependency list](ARCHITECTURE.md#desktop-prototype-and-integration-tests).

```sh
scripts/install.sh --from-build
happy-bot status
happy-bot app
```

In a Wayland session the installer then starts the app (tray icon and floating Happy
Bot) in its own transient user unit, or restarts it when the release changed, as the
original installer did. It starts at login only when **Start Happy Bot at login** is on in
the Startup section of Behaviour settings (`~/.config/autostart/io.github.dragonswithin.happybot.rust.desktop`).
That entry runs `~/.local/bin/happy-bot` by absolute path, because systemd's XDG
autostart generator does not search `~/.local/bin`. The daemon rewrites an entry
from an earlier build that named the launcher alone when it starts.
Removing the original app also removes its own login entry, so turn this on again after
switching.

Running `scripts/install.sh` alone builds a release first. The installer keeps builds
under `~/.local/lib/happy-bot-rust/releases` and switches the `current` symlink. An update
removes older builds. It keeps the one before it for `--rollback`, any that a running
program still has open, and any whose files were changed. Commands
go in `~/.local/bin`. The application entry, hicolor app icon and Plasma package use the
XDG data directory. The app icon links to the same Happy Bot SVG used by the widget.
The user unit lives under the XDG config directory in `systemd/user`. It starts with
the graphical login. No root service is installed. The installer checks the executable
and process ID against the status reply. Reinstalling a healthy unchanged build leaves
the daemon running. A new daemon loses the previous session's in-memory recents.

An update or rollback waits for an idle session. If it says the update is
deferred, finish active turns and background jobs, save or clear unsent work
in the app and the panel, close the editors, then retry. Drafts stay in the
window. The installer checks a shared lock and reads no draft content.
Temporary chats and picture previews last only for the current daemon session.
Save anything you want to keep before a restart. When upgrading a running
build that predates these checks, verify that all work is saved first and add
`--legacy-idle` to the install command. This flag cannot override a busy lock.
Use `--no-start` only for a separate staging home and runtime.

In a Plasma Wayland session, the installer adds a missing field beside a recognized
launcher. An existing field stays where the user placed it. The installer also places
`krunner/dbusplugins/happy-bot.desktop` under the XDG data directory, refusing a
conflicting file. A rollback to a release predating the KRunner integration removes
only its managed link. If the panel package changed,
the installer restarts the managed Plasma shell to reload QML and the bridge. This
briefly hides the panels. Run `scripts/plasma-panel.sh` to retry placement, or add
**Happy Bot Search** from the widget list if `qdbus6` is unavailable. Other desktops
can launch the shared window from the menu.

Use `happy-bot app` for the floating shortcut on Plasma or the regular window elsewhere.
Use `happy-bot app window` for a separate desktop frame when starting the app.
`happy-bot app settings` opens Settings. `happy-bot app setup` opens the wizard.
A second launch uses the existing instance. Quit the old app from its menu before
switching UI versions if you want a fresh window. The optional login entry starts the
app alongside the daemon. The panel can run on its own.

Reopen test windows after a UI update. Check the running app, the session service and
the panel against `current`. Search for a disposable document with a unique name,
verify the viewer received the selected path and remove the test file. Confirm the
removed match is no longer offered. Keep personal files and credentials out of tests.

`--no-start` still installs files and changes links. Use it only with isolated HOME and
XDG paths. It skips systemd activation and panel integration.

## Install a release archive

A release archive holds one build for one distribution family, made by
[`scripts/package.sh`](../scripts/package.sh). The Qt window and the Plasma widget's
plugin link the distribution's own Qt, so take the archive named for your distribution
(Arch and its derivatives, Fedora, or Debian 13). The [release workflow](../.github/workflows/release.yml)
builds them in containers of those distributions. Manual runs produce artifacts only.
Publication requires a pushed `v*` tag, checks for that commit, matching archive
manifests, network-isolated optimized tests and a successful install, rollback
and removal rehearsal for each archive. Unpack the
matching archive and run its installer as your desktop user in a Wayland login.

```sh
tar -xzf happy-bot-rust-VERSION-DISTRO-ARCH.tar.gz
cd happy-bot-rust-VERSION-DISTRO-ARCH
scripts/install.sh
```

`release.txt` records the version, commit, distribution, architecture and Qt version.
Before switching, the installer checks the architecture, that every library the build
links is installed, that the C library is new enough and that this system's Qt 6 is at
least the minor release it was built with. It refuses otherwise and names what is missing.
The same folder's `scripts/install.sh --rollback` and `--uninstall` work as from a checkout.
An archive and a checkout build of the same source install the same release.

## A small computer that is always on

Happy Bot can run on a computer that has no desktop and stays on, such as a small
box in a cupboard. It then starts with the computer, without anybody logging in, and
a paired phone is its window. It stays one user's own service: nothing is installed
system-wide, nothing runs as root, and [Phone access](PHONE.md) is off until that
user switches it on.

The installer needs systemd with user services, `jq` and `loginctl`. A user's services
normally end at logout. **Lingering** keeps them running from the computer's start, and
an administrator switches it on once. The installer never does that itself and stops
with this command when it is missing:

```sh
sudo loginctl enable-linger YOUR_USER
```

Then, as that user, from a checkout or from an unpacked release archive:

```sh
scripts/install.sh --always-on
```

From a checkout this builds the two programs and nothing of the window or the panel,
so it needs Rust, a C toolchain, CMake and Perl but no Qt. From an archive it uses the
two programs in it and does not look for Qt. It installs:

- `~/.local/bin/happy-bot` and `~/.local/bin/happy-bot-daemon`, as links into
  `~/.local/lib/happy-bot-rust`, where the build before it is kept for `--rollback`;
- the user unit `app-io.github.dragonswithin.happybot.rust.service` under the XDG
  config directory in `systemd/user`, from [`scripts/always-on.service`](../scripts/always-on.service).
  It is wanted by `default.target` and runs `happy-bot-daemon --foreground --always-on`.

No menu entry, icon, widget, KRunner plugin or login entry is installed. Use
`--always-on` with `--from-build`, `--rollback` and `--no-start` as on a desktop, and
`--uninstall` as it is. A computer has one of the two kinds: the installer refuses to
put one over the other, so uninstall first to change.

Set it up from a terminal, for example over SSH. There is no settings window:

```sh
happy-bot status
happy-bot model add main --url http://ADDRESS/v1 --model MODEL_ID   # add --key-stdin for a key
happy-bot role choices file_search          # what can find files here
happy-bot role use file_search builtin:folders
happy-bot phone on                          # shows the port and the firewall command
happy-bot phone pair                        # shows a code, then asks about four words
happy-bot phone allow PHONE_ID danger on    # only if the phone may approve dangerous actions
happy-bot doctor
```

`happy-bot phone status` lists the paired phones with their IDs. Settings from a desktop
can be brought over with `happy-bot export FILE` there and `happy-bot import FILE` here.
Keys are not part of an export, so add each model's key again.

What a phone needs works as on a desktop: asking, saved chats, files and search, tasks,
notes, reminders, routines, pictures, uploads, the phone's own tools and wake-ups.
Reminders, alarms and hardware alerts go to the paired phones, because this computer
shows and plays nothing. What needs a screen or a desktop's services says so in one
sentence instead of failing: opening something on the computer, the picture of a
window, the clipboard, the quick controls, media, the power buttons and the
notifications that were missed. The assistant is not offered the tools for those. An
action that the asking phone may not approve is declined at once, because nobody can be
asked at the computer. Allow more for that phone with `happy-bot phone allow`.

After a restart of the computer, check from a terminal:

```sh
loginctl show-user YOUR_USER --property=Linger   # Linger=yes
systemctl --user status app-io.github.dragonswithin.happybot.rust.service
happy-bot status
```

The action history and Undo are kept until the computer restarts, as they are kept
until logout on a desktop. The announcement on the home network is made when Phone
access opens its port. If the computer's announcing service starts later, phones use
the addresses from their pairing.

`tests/always-on.sh` shows the mode in a throwaway container that has no display and
no desktop program: the session starts, a phone is paired with `happy-bot phone pair`,
asks a question and finds a file, and after a restart the same phone is let in again.
`tests/install.sh` rehearses this install. Neither has been repeated on a real small
computer yet.

## Rollback

If the new daemon fails its startup check, the installer attempts to restore the
previous Rust build automatically. A panel failure happens after the daemon check.
After two distinct Rust builds have been installed, this command switches them back.

```sh
scripts/install.sh --rollback
```

Reopen the window and verify search after reverting. This command changes Rust releases
only. It cannot restore a previous Python package, its scheduled jobs or its helpers.
Keep those in a separate, private backup along with their activation state. Do not run
both daemons against one profile.

Releases installed before 18 December 2026 linked the system AWS-LC library
dynamically and stop starting after a distribution update of that library. A
rollback to such a release fails the same way. Reinstall from a current
checkout instead.

## Uninstall

```sh
scripts/install.sh --uninstall            # keep settings
scripts/install.sh --uninstall --purge    # remove settings and stored keys too
scripts/install.sh --uninstall --dry-run  # list what would be removed
```

The [uninstaller](../scripts/uninstall.sh) checks the active Rust release, command links
and session ownership under the install lock. It leaves an absent installation alone.
When the installed daemon answers, it asks that daemon to remove managed SearXNG
and stop Immich, Radicale and Home Assistant. Offline it disables their Rust units
directly and keeps their data. A failed stop or removal leaves the installation
available for a retry. The user service manager must be available.

Uninstall stops and deletes the Rust session unit and its marked local chat, picture,
reminder, routine and library units. It reports older units bearing only the shared
KDE marker and leaves them in place unless they explicitly belong to the Rust service.
It removes the field from Plasma panels, the Rust commands, menu entry, icon, widget,
KRunner plugin, login entry and kept releases. Pass `--purge` during uninstall
if needed. Once the installation is gone, the script refuses to erase shared settings.

Settings in `~/.config/happy-bot` stay unless you pass `--purge`. Saved conversations and
downloads in `~/.local/share/happy-bot` always stay. To erase conversations first, use
**History & Folders → Saved conversations → Clear…**.

## Plasma pilot

On 12 December 2026 a single Plasma 6.8.4 Wayland login switched to the preview.
The old app files and service definitions were saved privately. Two scheduled jobs
were paused and the old session's chat, picture and web helpers stopped. A separate
restoration script was exercised on synthetic files with a simulated service manager.
A live switch back remains untested.

The new service was enabled and running, read the existing settings without changing
the file, and selected the configured Baloo backend. The running panel loaded the
installed bridge beside Kickoff. The CLI and UI request path both found a uniquely
named temporary file with spaces and non-ASCII characters. Kate opened that document.
After cleanup, search returned no hit and opening the old identity failed. A private
KWin session also loaded the installed files, inserted the field twice without
duplication and opened the expected matches from panel and application-menu launches.
The first UI update restarted the shell, preserved the field next to the launcher and
loaded the new bridge into both the running shell and the relaunched test window. The
old Rust build remained available for rollback. The settings file was byte-identical.
The updated app icon matched the KDE source SVG. Both the CLI and the widget's request
path found a fresh test file after the last update, then rejected the deleted match.
In a private KWin session, typing on Home opened the finder even with the field hidden.
Repeat after a fresh login and on each advertised desktop before release.
