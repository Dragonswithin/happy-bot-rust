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
- Without `approve`, the phone shows the prompt and only the computer can answer.

Direct changes, such as the volume or a new task, count as an approved change:
they need `approve`. The power buttons, locks and doors need `danger` and a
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

## Rules

- **Off by default.** With the switch off or paused there is no open port and no
  announcement.
- The listener binds every address on port 47800, or another port chosen in
  Settings. It never changes a firewall. Settings and `happy-bot phone status`
  say which port to allow and show the command for UFW and firewalld.
- Private files: `phones/phones.json` and `phones/computer.key` under the data
  folder, mode 0600. They are not part of the settings export.
- A phone's name is written to the action history with everything it changes.
- Logs hold no phone name, address, key, code, question or answer.

## Dependencies

- `rcgen` makes the self-signed certificate for the computer's key. It shares
  rustls' AWS-LC provider.
- `hyper-util` serves the router on a TLS connection, which `axum::serve` cannot
  end for one removed phone. It was already locked through axum.
- `h2` comes with HTTP/2, so that streams and calls share one connection and the
  phone's hardware signs once.
- `qrcodegen` draws the picture code. It has no dependencies.
- Avahi announces the computer when it is running. Without it, pairing by code
  still works, because the code holds the addresses.
