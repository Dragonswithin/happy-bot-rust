# Phone access

How a paired phone reaches Happy Bot, what it may do and where the code lives.
The calls, the pairing and the encryption are specified in the link contract of
the phone app (`docs/LINK.md` in the Happy Bot Mobile project). Its fixtures are
copied to `crates/daemon/tests/link`, and both projects test against them.

**Status:** in development on the branch `phone-access`. Off by default.

## Who may ask for what

This settles [R12](REVIEW.md) for phones. Every request belongs to one kind of
client, decided by how it connected and never by what it claims.

| Client | Proves itself with | Approvals |
|---|---|---|
| App, panel, CLI | The session token, on IPv4 loopback | Answers prompts. Skynet mode and remembered grants apply |
| Routine, KRunner Ask, hands-free | Started inside the daemon | Every prompt is declined |
| Another program (lent tools) | The session token, with lending switched on | Anything that needs a prompt is refused |
| **Paired phone** | Its private key, in the TLS handshake | Per phone, see below |

A turn that a phone started keeps that origin until it ends:

- Skynet mode and grants remembered on the desktop do not apply to it. "Remember"
  on a phone counts for that phone only and ends with the session.
- The computer's app may answer its prompts as well as the phone.
- `danger` needs the phone's `danger` permission **and** a signature that the
  phone's hardware gives only after a fingerprint, face or PIN check. The daemon
  checks the signature against the exact text it sent.
- A phone that asks while it is locked says so (`ask_first`). Every change of that
  turn then waits for an answer, whatever the policy or a remembered approval says.
- An action the phone may not approve asks at the computer, whatever the
  desktop's own policy says: in the app when it is open, and as a desktop
  notification with Approve and Decline.
- A Happy Bot [without a desktop](#without-a-desktop) has nobody at the computer.
  There such an action is declined at once, and the answer says why.

Direct changes, such as the volume or a new task, count as an approved change:
they need `approve`, and follow the same tool switches as the desktop's Quick Settings.
A phone can lock the screen and never unlock it. The power buttons, locks and doors need `danger` and a
signature for each press, in place of the desktop's own `confirmed` flag.

## Where it runs

Inside the session service, as the module tree `session/phone`. Answers,
approvals and history live there, and a separate process would need a credential
that can do nearly the same. The boundary is in the code:

- The listener has its own router. A phone's request never enters `dispatch` or
  `api::route`. `phone/routes.rs` holds the complete list of calls and the
  permission each one needs, so a new desktop route is unreachable from a phone
  until someone adds it there.
- Never on the list: settings, import, the approval policy, lending tools, phone
  access itself, and any reply with a credential in it.
- The loopback listener does not change. It still binds 127.0.0.1 only and
  still wants the session token.

| File | Owns |
|---|---|
| `phone.rs` | The hub: the switch, the listener's lifetime, who is connected |
| `phone/store.rs` | `phones.json`: the switch, the port, paired phones and their permissions |
| `phone/tls.rs` | The computer's key, the handshake and the pin check |
| `phone/listener.rs` | The socket, connection limits and ending a removed phone's connections |
| `phone/pairing.rs` | One open pairing: the code, attempts, check words, the test |
| `phone/routes.rs` | What a phone may call |
| `phone/desk.rs` | What the app, Settings and the CLI may call (`/phones…`) |
| `phone/announce.rs` | The announcement on the home network |
| `phone/away.rs` | The ways in from outside: the person's own address or relay, their tests, and what phones are told |
| `phone/relay.rs` | The outgoing connection to the relay, and a pipe for each phone that comes through it |
| `phone/chat.rs` | Asking, following, stopping, approvals, saved chats and the state feed |
| `phone/ledger.rs` | `requests.json`: the requests already sent, so that none runs twice |
| `phone/handover.rs` | A chat that the phone held by itself: its checks, its notice and its one arrival |
| `phone/confirm.rs` | The text of a dangerous action and the check of its signature |
| `phone/ask_here.rs` | The desktop notification for what a phone may not approve |
| `phone/pictures.rs` | Pictures of an answer, by reference and in a small size |
| `phone/uploads.rs` | Files on their way from a phone: pieces, checksums, limits, clean-up |
| `phone/saves.rs` | Saving such a file into a folder that was opened for the phone |
| `phone/once.rs` | Pictures that a phone sends by itself: which ones are here already, and a run of them as one line of the history |
| `phone/direct.rs` | What needs no conversation: notes, tasks, links, rewriting, being heard |
| `phone/fetch.rs` | Files on their way to a phone: the folders it may read, checksums, resuming |
| `phone/shown.rs` | References to files that one phone may read, in place of paths |
| `phone/signed.rs` | Dangerous actions outside a chat: the question, its challenge and its one use |
| `phone/computer.rs` | The calls about the computer itself and the permission each one needs |
| `phone/finds.rs` | Searching beyond file names, and opening a result on the computer |
| `phone/glance.rs` | System info, programs, background work, the self-check, spending, notifications, the history and Undo |
| `phone/remote.rs` | The power buttons and the media remote |
| `phone/house.rs` | Home Assistant devices and routines |
| `phone/people.rs` | Calendar, contacts, mail and remembered facts |
| `phone/drawing.rs` | Making and changing pictures |
| `phone/window.rs` | A picture of the open window for a question |
| `phone/everyday.rs` | Tasks, notes, reminders and timers, typed commands and the quick controls |
| `phone/calls.rs` | What the assistant asks a phone to do: the queue, the one hand-over, the bounded wait and what each phone offers |
| `phone/provider.rs` | The assistant's phone tools on top of that, and the phone as a stand-in for a calendar and contacts |
| `phone/no_desktop.rs` | The calls that need a desktop, and what they answer where there is none |
| `phone/news.rs` | What phones are told, in words |
| `phone/outbox.rs` | `outbox.json`: what waits for each phone |
| `phone/push.rs` | Encrypted wake-ups through the push service that the phone chose |

`session/speech/remote.rs` turns sound from a phone into text and text into sound,
with the engines and the "local only" rule of the desktop's own voice settings.
`session/history/handover.rs` writes a chat that was held on a phone in the archive's
own format.
`session/turns.rs` is shared: it numbers the events of every running turn, so a
phone can come back after a lost connection and carry on where it was. The state
feed says "still here" every 15 seconds, or as seldom as every five minutes for an
app that only stays connected, because each line wakes the phone. A desktop
turn still ends when its reader hangs up. A phone's turn runs to its end.

## Seeing and controlling the computer

Every call goes to the owner that the desktop itself uses, so tool switches, Local
Only, the spending limit and Undo hold as they do there. The phone layer adds the
permission, leaves out what a phone has no use for, and writes the phone's name into
the action history.

- **To look** needs no further permission: system info, programs, work in progress,
  the self-check, spending, what is playing, devices at home, and applications found
  by name.
- **What people wrote or are told** needs `chat`: notifications, the history,
  calendar, contacts, mail, facts, routines, photos, documents by content, visited
  sites, saved chats and made pictures.
- **A change** needs `approve`. That includes opening something on the computer's
  screen and taking a picture of its window.
- **A dangerous one** needs `danger` and a signature: log out, restart, shut down,
  locks and doors, and an Undo that removes a file. The first call only answers with
  a question. The signature counts for that phone and that exact action, once, for two
  minutes.

A phone never reads a file by its path alone. Settings lists the folders it may read,
and a new phone has none. A link that leads out of such a folder, a hidden file and
Happy Bot's own data stay closed. Beyond that a phone can fetch what an answer showed
it and what Happy Bot made at its own request, by a reference that is good for that
phone and that version of the file.

The picture of the open window follows `agent.app_context`: nothing is taken when that
is off, when no model may see it, or while the screen is locked. The person sees it on
the phone before a question takes it along.

A chat moves both ways. "Continue on the computer" opens it in Happy Bot's window. In
the conversation list, the open chat has a code that the phone scans. The code holds
this computer's fingerprint and the chat's id and is of no use to an unpaired phone.

A phone that could reach nothing may have asked a model provider of its own. It hands
that chat over afterwards, once. Here it becomes an ordinary saved chat that begins
with a notice saying which phone held it and what answered there. The next question
in it goes to this computer's models. Nothing is taken while saving chats is switched
off, so the phone keeps the chat.

## The phone as a tool

The assistant's phone tools have two providers behind the same names
(`tools/phone.rs`): the app on a paired phone, and KDE Connect (`tools/phone/kde.rs`).
The `tools` permission chooses for each phone. With it the app does the work, without
it KDE Connect does, where that is set up. A phone that both know is used once, through
the app. The rest of the approval rules do not depend on the provider: a reply to a
notification and an SMS are `danger` and always ask with the exact text.

- **What a phone offers** comes from its app (`POST /v1/tools`): the tools it has, each
  with the person's switch. The seven tools that only the app has (dialer, opening
  something, location, photo, alarm, media, Do Not Disturb) are offered to a model while
  some phone has them, and are never lent to other programs.
- **A tool that is off is refused.** The answer names the phone, and KDE Connect is not
  tried instead.
- **A call is given out once.** The phone sees it in its state feed. A sleeping phone gets
  a wake-up without content, by the way notifications already take. It then takes the call
  (`begin`), after which nobody else gets it, does it and sends the result. A phone that
  restarts in between cannot do it twice.
- **The wait is bounded**: 45 seconds, or up to ten minutes when the phone says with
  `begin` that a person has to decide something. After that the assistant hears that the
  phone did not answer, and whether it had begun.
- **The phone decides last.** It checks its own switch again, shows a request for a photo
  or a location before it answers, and keeps its own list of what was done.
- **Files** go to a phone by a reference that is good for that phone and that version.
  A photo comes back as an upload and is saved in the Pictures folder, where Undo can
  move it to the trash.
- "What did I miss?" adds the notifications of the phone apps that the person picked
  there. They are asked for at that moment and never stored here.
- A computer without a calendar or contacts of its own offers `agenda` and
  `find_contact` when a phone lends them.

A routine can be started by something on the phone, such as arriving at a place. The
phone knows the place and keeps it. It only starts the routine, with a few words on
why, which the history repeats.

The clipboard goes either way one text at a time, when the person taps for it.

## Away from home

At home a phone finds this computer by itself. For everywhere else the person sets
up one of two things in Settings, or with `happy-bot phone address` and
`happy-bot phone relay`. Each is tested step by step and kept only when it worked.

- **An own address**, for a VPN or a forwarded port. The phone connects to the same
  listener. The test goes to the address and looks for this computer's own key. A
  router may not pass a call back to itself, so an address may be kept anyway.
- **An own relay**, a small program from the phone app's project that the person runs.
  This computer holds one outgoing connection to it, so nothing at home is opened.
  Each phone that comes in becomes a pipe of bytes, which goes into the same TLS
  handshake and the same router as a socket on the home network. The relay sees
  addresses, times and sizes, and never the content. The contract is `docs/RELAY.md`
  in that project.

`GET /v1/status` tells a paired phone about both. For a relay it holds a ticket that
is derived from the setup code and this phone's key: it opens the relay for that phone
only, and stops working when the phone is removed. The setup code itself stays here.

The connection to the relay exists only while phone access is on and not paused. When
it breaks, Happy Bot tries again after one second and then ever more slowly, up to a
minute. Settings and the self-check show its state.

`crates/daemon/tests/contract/phone_relay.rs` tests this against a stand-in. Set
`HAPPY_BOT_RELAY` to the built relay program to run the same tests against the real one.

## Without a desktop

Happy Bot also runs on a computer that has no desktop and is always on
([INSTALL.md](INSTALL.md#a-small-computer-that-is-always-on)). `session/always_on.rs`
is that mode. A phone is then the only window, so everything a phone needs keeps
working: asking, saved chats, files and search, tasks, notes, reminders, routines,
pictures, uploads, the phone's own tools and wake-ups. Phones are paired and allowed
from a terminal with `happy-bot phone`.

- The status says `desktop: false`. On every other computer it says `true`.
- What needs a screen or a desktop's services answers 409 with `no_desktop` and one
  sentence that begins "This Happy Bot runs without a desktop, so". `phone/no_desktop.rs`
  lists these calls: opening something on the computer, the picture of a window, the
  clipboard, the quick controls, media, the power buttons, the wallpaper and the
  notifications that were missed. A typed command gets the same answer when its tool
  needs a desktop, and the search does not offer it. Timers and alarms still work.
- A file that is saved with `open` is saved, and `opened` is false.
- The assistant is not offered the tools that need a desktop (`tools/desktop_only.rs`),
  and its instructions say that this computer has none.
- An action that the asking phone may not approve is declined at once. The reply names
  the phone and says that nobody can be asked at the computer.
- Reminders, alarms and hardware alerts go to the phones that asked for them. Nothing
  is shown or played on the computer.

## Rules

- **Off by default.** With the switch off or paused there is no open port and no
  announcement.
- The listener binds every address on port 47800, or another port chosen in
  Settings. It never changes a firewall. Settings and `happy-bot phone status`
  say which port to allow and show the command for UFW and firewalld.
- Private files: everything in `phones/` under the data folder, mode 0600. They are not part of the settings export.
- `phones/outbox.json` holds the text of notifications that are not delivered yet,
  for three days at most. Deleting a chat deletes them, and a temporary chat, or
  any chat while history is off, is told without its text.
- A phone's files wait in `phones/uploads` until a question, a save or a text
  recognition has used them: 4 GB for one file, 64 files and 8 GB for one phone, and
  512 MB of the disk stay free. What nobody used is deleted after two days, and at
  once when the phone is removed. A question deletes its files when it has read them.
- A phone saves only inside the folders listed for it in Settings, with `approve`.
  A new phone gets the Downloads folder. A save never replaces a file, happens once
  however often it is asked for, and can be undone, which moves the file to the trash.
- Pictures that a phone sends by itself are saved with `once`. The computer remembers
  each by its checksum, for that phone and that folder, in `phones/once`: about 40,000
  files for one phone. The same picture then gets its first answer again and no second
  copy, also when the person has deleted it here. The checksum is enough for that, so
  the phone does not have to send the bytes again.
- A run of such saves is one line of the action history, which counts the files, and
  one change to undo. A run ends when the phone sent nothing for ten minutes, when
  anything else was done in between and when Happy Bot restarts. Undo moves every file
  of the run that is still exactly as it was saved to the trash and says how many it
  left alone. What it took away is forgotten, so the phone may send it again.
- A file that a phone fetches is at most 4 GB. A broken transfer continues with the same
  version only, and the phone checks the SHA-256.
- Speech from a phone is held in memory, or in a private file while a program on this
  computer reads it, and never kept. Approvals cannot be spoken.
- A push goes to a public `https` address only, encrypted for the phone
  (RFC 8291). The service sees an address, a size and a time.
  `phones/push.key` identifies the sender to it and opens nothing.
- A phone's name is written to the action history with everything it changes.
- `phones/relay.json` holds the relay's setup code. No answer, export or log repeats it.
- Logs hold no phone name, address, key, code, question or answer.

## Dependencies

- `rcgen` makes the self-signed certificate for the computer's key. It shares
  rustls' AWS-LC provider.
- `hyper-util` serves the router on a TLS connection, which `axum::serve` cannot
  end for one removed phone. It was already locked through axum.
- `h2` comes with HTTP/2, so that streams and calls share one connection and the
  phone's hardware signs once.
- `qrcodegen` draws the picture code. It has no dependencies.
- `image` makes the small copies of pictures in an answer. Only the JPEG, PNG,
  WebP and GIF decoders are built.
- Wake-ups use what was already there: AWS-LC for the encryption and `reqwest` to
  send. The two RFCs are about a hundred lines, so no push library was added.
- `tokio-tungstenite` speaks WebSocket to the relay, on a connection that `reqwest`
  opens. Only its framing is built, without a TLS or network feature.
- All of these are Linux dependencies. On Windows nothing listens for phones.
- Avahi announces the computer when it is running. Without it, pairing by code
  still works, because the code holds the addresses.
