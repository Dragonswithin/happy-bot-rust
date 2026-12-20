# Wayland desktop plan

Happy Bot targets **native Wayland only on Linux**. Plasma and GNOME come first. Keep Sway
in the development loop to catch assumptions about KDE or a particular shell. Test COSMIC
and Hyprland separately before claiming support there. X11 and Xwayland are outside the
support matrix. The CLI and per-user daemon can run without a display.

## One search window, separate desktop integrations

Build the same search window for every compositor. Keep query handling, result selection,
recovery, theme selection and the Rust session client shared. The Plasma field adds the
inline entry, popup position and focus behavior specific to a panel. No other desktop should
have to install Plasma to get search. A missing panel, portal, tray or window-management
interface must leave the app launchable from a menu or directly with `happy-bot app`.

Use the following checklist on **each** desktop. Check what each compositor exposes before
attempting a desktop-specific operation.

| Priority and session | Shared window | Panel or launcher | Global shortcut | Window control |
|---|---|---|---|---|
| First · Plasma / KWin | Launch from menu and terminal, then compare results with the panel | Field beside Kickoff, anchored results, panel restart, horizontal and vertical layouts | Focus the existing field, release focus on Escape and after opening | Test KWin capability discovery, focus and tiling with independent geometry checks |
| First · GNOME / Mutter | Launch from the overview with no KDE services or shell extensions | Verify direct application activation with no required tray, test optional shell integration separately | Test portal approval, refusal and later revocation, verify menu access on refusal | Check available interfaces on an unmodified session and explain any unsupported action |
| Continuous · Sway | Start on a bare compositor without KDE or a tray, check tiling and floating | Launch directly and from a configured bar, repeat with the bar absent | Test a user binding and missing portal backend, prevent duplicate windows | Check available compositor interfaces, focus and workspace changes, then remove access |
| Additional · COSMIC / cosmic-comp | Verify launch, focus and scale changes | Test launcher and panel with optional integration present and absent | Verify granted and denied bindings across a session restart | Probe support and verify effects independently, including denied operations |
| Additional · Hyprland | Check keyboard navigation and focus in a tiled layout | Launch with and without an external bar | Verify a configured binding, conflicts and an unavailable backend | Check active workspace, focus and geometry on a supported interface or show the limit |

## Acceptance and evidence

1. **Stage 2, search.** Use the same seeded index and filenames on each desktop. Verify the
   native window identity, first launch, accented paths, fast Enter, Down then Enter, a click,
   Escape, a miss, an unavailable index, a deleted result and a restarted daemon. Record the
   exact path handed to the opener, the final focus and zero model requests. Repeat with an
   actual viewer before a release. Check Rivet and Native, including the open appearance dialog.
2. **Stage 4, window control.** Probe capabilities on the running session. Request permission
   through supported interfaces. Test success, refusal, missing support and a stale target.
   Verify which window moved or received focus with a second observer. Never infer success
   from a command exit status. Keep search working after denial.
3. **Stage 5, entry points.** Test panel integration, menu launch and shortcut activation
   independently. Check reactivation, no duplicate instance, focus return, multiple displays,
   panel restart, logout and login. If an optional integration is unavailable, exercise and
   document the alternative that still opens search.
4. **Stage 6, release.** Repeat on the actual installed artifact in each advertised session.
   Record distro, build revision, compositor, Qt and portal versions, permissions, the input
   sequence and the observed result for every column. Distinguish a verified capability limit
   from a test that has never run. Keep raw logs and captures outside the checkout.

## Evidence so far

The matrix uses temporary profiles, native Wayland and synthetic data. A separate
[installed Plasma pilot](INSTALL.md#plasma-pilot) verified the field beside Kickoff and
the installed search and open path. No session has passed the release gate.

| Session | Shared search window | Panel or launcher | Global shortcut | Window control |
|---|---|---|---|---|
| Plasma / KWin 6.8.4 | Launched via GIO and the desktop file. Keyboard search, live Rivet and Native previews, nested control and focus return passed | Private horizontal panel beside Kickoff passed keyboard and click. Vertical panel icon opened the same page. Okular confirmed the PDF from the horizontal field | Pending | Pending |
| GNOME Shell / Mutter 51.2 | Headless virtual monitor passed keyboard search with a keyboard present before launch. Late keyboard attachment remains open. On 19 December 2026, Mutter 50.6 (Fedora 44, `tests/desktop/compositors.sh`) passed launch, typed search through Mutter's remote desktop interface, Down and Enter, and zero model connections | Direct launch passed. Overview launch and optional integration pending | Pending | Pending |
| Sway | Headless keyboard search, real plocate, deleted target, miss, recovery, two daemon restarts and zero model connections passed | Direct launch passed without a bar. Configured bar pending | Pending | Pending |
| COSMIC / cosmic-comp 1.12.0 | Nested compositor passed direct launch and keyboard selection. Repeated on 19 December 2026 in Fedora 44, nested in a headless Sway (`tests/desktop/compositors.sh`) | COSMIC launcher and panel pending | Pending | Pending |
| Hyprland 0.57.2 | Nested tiled session passed direct launch and keyboard selection without a bar. Repeated on 19 December 2026 in Arch, nested in a virtual KWin (`tests/desktop/compositors.sh`) | Bar integration pending | Pending | Pending |

The common probe looked for `tax return` and chose the second match with Down and Enter.
A recording opener received `2025 Tax Return – Café.pdf`. The additional Plasma test used
`xdg-open` and a real one-page PDF. Okular reported the precise file and page count, and the
test text was visible. The first viewer attempt exposed a missing ThreadWeaver library in
the test environment. Adding it to that environment resolved the failure.

For the Home and finder update, the private Plasma 6.8.4 run exercised the installed
horizontal field, logo popup and desktop entry. The KDE and Rust versions rendered the
same three file hits with matching field width, group and row positions and popup height
at the test scale. The automated comparison allows three pixels for heading rounding.
Pip, Rivet and Native were checked. A real window exposed hidden controls after changing
themes. Switching the controls' opacity fixed the problem. Escape in a row menu now
leaves the query intact while the keyboard stays in the panel. On a left-edge vertical
panel the mascot opened Home, typing brought up the finder and Down and Enter opened
the second match.

The [idle-panel test](../tests/plasma/panel-focus.sh) starts Plasma under
virtual KWin with character animation off. The first focus request must move
the keyboard to the panel even when the pointer stays still. A private run
with a pointer and keyboard also verified the query in the field, the results
above it and the exact file passed to the opener. Checking the file alone
would miss focus failures because typing on the desktop can invoke KRunner.

The [popup tests](../tests/plasma/tst_HomeAndFinder.qml) also check the field, Back button,
first row, conversation control and eight tiles against the KDE components. At normal scale
both finders measured 540 × 468 and Home after Back measured 540 × 376 with that profile.
At 200% scale Home originally placed the field nine logical pixels too low. Reserving
scrollbar space until the page closes fixed this and kept cards stable through a resize.
The offscreen checks passed at 100%, 125% and 200%. Repeat with physical displays,
live scale changes and the full desktop matrix before claiming support.

In GNOME the virtual keyboard sometimes arrived after the search window. The window got focus
but the Wayland trace showed no key events. Starting the test keyboard first, dismissing the
overview, then launching the app passed four consecutive runs. Test input changes on a full
GNOME login before closing this case. The controlled session lacked GDM and system services.
COSMIC and Hyprland ran inside virtual KWin. COSMIC reported graphics and session warnings
despite the visible result. Repeat on each full desktop with its own shell and portals.

For the older KDE floating shortcut, a fresh virtual KWin profile showed a host window with
a field on the first launch. The docked tab appeared only on the second launch. This repeated
with Rivet and Native. Keep [R11](REVIEW.md) open independently of the new window tests.
See the [search verification](SEARCH.md#verification) for builds and distro coverage.
