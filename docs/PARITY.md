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
