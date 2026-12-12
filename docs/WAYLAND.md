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

| Session | Shared search window | Panel or launcher | Global shortcut | Window control |
|---|---|---|---|---|
| Plasma / KWin | Pending installed-session check | Private Plasma 6.8.4 horizontal panel passed keyboard and pointer selection beside Kickoff | Pending | Pending |
| GNOME / Mutter | Pending | Pending | Pending | Pending |
| Sway | Headless native Wayland passed keyboard selection and live theme switching | Direct launch passed, bar pending | Pending | Pending |
| COSMIC / cosmic-comp | Pending | Pending | Pending | Pending |
| Hyprland | Pending | Pending | Pending | Pending |

The private tests use synthetic files and a recording opener. They do not certify an installed
desktop, physical input devices or the desktop's default PDF viewer. See the
[roadmap](ROADMAP.md#linux-support-targets) for distro coverage.
