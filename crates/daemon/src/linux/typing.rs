//! Synthetic keyboard input through the desktop's RemoteDesktop portal, and
//! the consent routes `GET /typing` and `POST /typing/allow`.
//!
//! Sending keys needs the user's explicit consent. The first `start` shows
//! the desktop's "allow remote control" dialog. The portal stores the grant
//! against a restore token, which is saved with mode 0600 at
//! `$XDG_CONFIG_HOME/happy-bot/keyboard-portal-token` (the reference path, so
//! a grant given to the Python build carries over) and presented on later
//! starts so the dialog does not reappear. Declining, or a dialog left
//! unanswered for two minutes (then withdrawn with `Request.Close`), sends
//! nothing and returns a `declined` fault. `granted` only reports whether a
//! token is saved; it never opens the dialog.
//!
//! Keys are sent as keysyms (`NotifyKeyboardKeysym`), so no keyboard layout
//! mapping is needed. One portal session is kept for the daemon's lifetime
//! and recreated once if the portal closed it. An async lock serializes
//! sessions and key sequences; calls await portal replies without blocking a
//! runtime thread. Without a portal (no session bus, another desktop) every
//! call fails with `declined` and a reason; nothing else changes.
use super::{
    api::{Fault, Input, Result},
    bus, platform, store,
};
use serde_json::json;
use std::{collections::HashMap, path::PathBuf, time::Duration};
use tokio::sync::Mutex;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value as Variant};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const INTERFACE: &str = "org.freedesktop.portal.RemoteDesktop";
const KEYBOARD: u32 = 1;
const PERSIST_UNTIL_REVOKED: u32 = 2;
const CONSENT: Duration = Duration::from_secs(120);
const REQUEST: Duration = Duration::from_secs(15);
const KEY_INTERVAL: Duration = Duration::from_millis(4);

/// The live portal session handle, or "" before consent.
static SESSION: Mutex<String> = Mutex::const_new(String::new());

fn declined(reason: impl Into<String>) -> Fault {
    Fault::new("declined", reason)
}
pub(super) fn token_path() -> PathBuf {
    platform::config_root()
        .join("happy-bot")
        .join("keyboard-portal-token")
}
/// Whether the user allowed keyboard control and the portal gave a token.
pub(super) fn granted() -> bool {
    token_path().exists()
}

fn modifier(name: &str) -> Option<u32> {
    Some(match name.to_lowercase().as_str() {
        "ctrl" | "control" => 0xFFE3,
        "shift" => 0xFFE1,
        "alt" => 0xFFE9,
        "meta" | "super" | "win" => 0xFFEB,
        _ => return None,
    })
}
fn named(name: &str) -> Option<u32> {
    let lower = name.to_lowercase();
    if let Some(n) = lower.strip_prefix('f').and_then(|n| n.parse::<u32>().ok())
        && (1..=12).contains(&n)
    {
        return Some(0xFFBD + n);
    }
    Some(match lower.as_str() {
        "return" | "enter" => 0xFF0D,
        "tab" => 0xFF09,
        "escape" | "esc" => 0xFF1B,
        "backspace" => 0xFF08,
        "delete" | "del" => 0xFFFF,
        "insert" => 0xFF63,
        "home" => 0xFF50,
        "end" => 0xFF57,
        "left" => 0xFF51,
        "up" => 0xFF52,
        "right" => 0xFF53,
        "down" => 0xFF54,
        "pageup" | "page_up" => 0xFF55,
        "pagedown" | "page_down" => 0xFF56,
        "space" => 0x20,
        "menu" => 0xFF67,
        "print" | "printscreen" => 0xFF61,
        _ => return None,
    })
}
/// The X keysym for one character: Latin-1 maps to itself, the rest to the Unicode range.
pub(super) fn keysym(c: char) -> u32 {
    match c {
        '\n' => 0xFF0D,
        '\t' => 0xFF09,
        _ => {
            let code = c as u32;
            if (0x20..=0x7E).contains(&code) || (0xA0..=0xFF).contains(&code) {
                code
            } else {
                0x0100_0000 | code
            }
        }
    }
}
/// Split `ctrl+shift+s` into modifier keysyms and the final key's keysym.
pub(super) fn combination(text: &str) -> Result<(Vec<u32>, u32)> {
    let compact: String = text.chars().filter(|c| *c != ' ').collect();
    let mut parts: Vec<&str> = compact.split('+').filter(|p| !p.is_empty()).collect();
    if compact.ends_with("++") || compact == "+" {
        parts.push("+");
    }
    let Some((key, modifiers)) = parts.split_last() else {
        return Err(Fault::invalid("No key was given."));
    };
    let modifiers = modifiers
        .iter()
        .map(|m| {
            modifier(m).ok_or_else(|| {
                Fault::invalid(format!(
                    "Unknown modifier '{m}' (use ctrl, shift, alt or meta)."
                ))
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let code = named(key).or_else(|| modifier(key)).or_else(|| {
        let mut chars = key.chars();
        let c = chars.next()?;
        chars.next().is_none().then(|| {
            keysym(if modifiers.is_empty() {
                c
            } else {
                c.to_lowercase().next().unwrap_or(c)
            })
        })
    });
    Ok((
        modifiers,
        code.ok_or_else(|| Fault::invalid(format!("Unknown key '{key}'.")))?,
    ))
}

type Options = HashMap<String, OwnedValue>;
fn option(value: Variant<'_>) -> OwnedValue {
    value.try_into().expect("simple portal option")
}
/// Call a portal method that answers through a Request object.
async fn request<B>(
    method: &str,
    build: impl FnOnce(Options) -> B,
    mut options: Options,
    wait: Duration,
) -> Result<Options>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
{
    use futures_util::StreamExt;
    let connection = bus::session()
        .await
        .map_err(|_| declined("A desktop session is needed to send keys."))?;
    let token = format!("happybot{}", &store::random_id()?[..12]);
    let sender = connection
        .unique_name()
        .map(|n| n.trim_start_matches(':').replace('.', "_"))
        .unwrap_or_default();
    let path = format!("{PORTAL_PATH}/request/{sender}/{token}");
    let req = bus::proxy(PORTAL, &path, "org.freedesktop.portal.Request").await?;
    let mut responses = req
        .receive_signal("Response")
        .await
        .map_err(|_| declined("The desktop has no remote control portal."))?;
    options.insert("handle_token".into(), option(Variant::from(token)));
    let portal = bus::proxy(PORTAL, PORTAL_PATH, INTERFACE).await?;
    portal
        .call::<_, _, OwnedObjectPath>(method, &build(options))
        .await
        .map_err(|e| declined(format!("The desktop refused keyboard control: {e}")))?;
    let reply = tokio::time::timeout(wait, responses.next()).await;
    let Ok(Some(signal)) = reply else {
        let _ = req.call::<_, _, ()>("Close", &()).await;
        return Err(declined(
            "The desktop did not answer the request to control the keyboard.",
        ));
    };
    let (code, results): (u32, Options) = signal
        .body()
        .deserialize()
        .map_err(|_| declined("The desktop sent an unreadable answer."))?;
    match code {
        0 => Ok(results),
        1 => Err(declined(
            "You declined to let the assistant control the keyboard.",
        )),
        _ => Err(declined("The desktop could not set up keyboard control.")),
    }
}
fn text_of(v: Option<&OwnedValue>) -> Option<String> {
    let v = v?;
    String::try_from(v.try_clone().ok()?).ok().or_else(|| {
        OwnedObjectPath::try_from(v.try_clone().ok()?)
            .ok()
            .map(|p| p.to_string())
    })
}
/// Open a keyboard session, showing the consent dialog unless a grant is saved.
async fn open() -> Result<String> {
    let mut create = Options::new();
    create.insert(
        "session_handle_token".into(),
        option(Variant::from(format!(
            "happybot{}",
            &store::random_id()?[..12]
        ))),
    );
    let created = request("CreateSession", |o| (o,), create, REQUEST).await?;
    let session = text_of(created.get("session_handle"))
        .ok_or_else(|| declined("The desktop did not open a keyboard session."))?;
    let handle = ObjectPath::try_from(session.clone())
        .map_err(|_| declined("The desktop did not open a keyboard session."))?;
    let mut select = Options::new();
    select.insert("types".into(), option(Variant::from(KEYBOARD)));
    select.insert(
        "persist_mode".into(),
        option(Variant::from(PERSIST_UNTIL_REVOKED)),
    );
    let saved = std::fs::read_to_string(token_path()).unwrap_or_default();
    if !saved.trim().is_empty() {
        select.insert(
            "restore_token".into(),
            option(Variant::from(saved.trim().to_owned())),
        );
    }
    request("SelectDevices", |o| (handle.clone(), o), select, REQUEST).await?;
    let started = request(
        "Start",
        |o| (handle.clone(), "", o),
        Options::new(),
        CONSENT,
    )
    .await?;
    let devices = started
        .get("devices")
        .and_then(|v| u32::try_from(v.try_clone().ok()?).ok())
        .unwrap_or_default();
    if devices & KEYBOARD == 0 {
        return Err(declined("Keyboard control was not granted."));
    }
    if let Some(token) = text_of(started.get("restore_token")).filter(|t| !t.is_empty()) {
        store::replace(&token_path(), token.as_bytes())?;
    }
    Ok(session)
}
async fn send(session: &str, keysym: u32, pressed: bool) -> Result<()> {
    let portal = bus::proxy(PORTAL, PORTAL_PATH, INTERFACE).await?;
    let handle =
        ObjectPath::try_from(session).map_err(|_| declined("The keyboard session ended."))?;
    portal
        .call::<_, _, ()>(
            "NotifyKeyboardKeysym",
            &(
                handle,
                HashMap::<String, OwnedValue>::new(),
                keysym as i32,
                u32::from(pressed),
            ),
        )
        .await
        .map_err(|_| declined("The keyboard session ended."))
}
/// Run `keys` (keysym, pressed) in the session, reopening it once if the portal closed it.
async fn with_session(keys: &[(u32, bool)], pause_after_press: bool) -> Result<()> {
    let mut session = SESSION.lock().await;
    if session.is_empty() {
        *session = open().await?;
    }
    for attempt in 0..2 {
        let mut failed = false;
        for &(key, pressed) in keys {
            if send(&session, key, pressed).await.is_err() {
                failed = true;
                break;
            }
            if pressed == pause_after_press {
                tokio::time::sleep(KEY_INTERVAL).await;
            }
        }
        if !failed {
            return Ok(());
        }
        session.clear();
        if attempt == 0 {
            *session = open().await?;
        }
    }
    Err(declined("Sending keys failed."))
}
/// Press and release one key or combination, for example `ctrl+v`.
pub(super) async fn press_keys(text: &str) -> Result<()> {
    let (modifiers, key) = combination(text)?;
    let mut keys: Vec<(u32, bool)> = modifiers.iter().map(|m| (*m, true)).collect();
    keys.push((key, true));
    keys.push((key, false));
    keys.extend(modifiers.iter().rev().map(|m| (*m, false)));
    with_session(&keys, true).await
}
/// Type `text` into whatever has keyboard focus.
#[allow(
    dead_code,
    reason = "the GUI typing tools share this portal session; they land separately"
)]
pub(super) async fn type_text(text: &str) -> Result<()> {
    let keys: Vec<(u32, bool)> = text
        .chars()
        .flat_map(|c| [(keysym(c), true), (keysym(c), false)])
        .collect();
    with_session(&keys, false).await
}
/// Ask for consent now (`POST /typing/allow`), not in the middle of a request.
pub(super) async fn start() -> Result<()> {
    let mut session = SESSION.lock().await;
    *session = open().await?;
    Ok(())
}
pub(super) async fn route(r: &Input) -> Result {
    if r.method == "POST" {
        start().await?;
    }
    Ok(json!({"ok":true,"allowed":granted()}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn combinations_and_characters() {
        assert_eq!(combination("ctrl+v").unwrap(), (vec![0xFFE3], 'v' as u32));
        assert_eq!(
            combination("Ctrl+Shift+S").unwrap(),
            (vec![0xFFE3, 0xFFE1], 's' as u32)
        );
        assert_eq!(combination("alt+F4").unwrap(), (vec![0xFFE9], 0xFFC1));
        assert_eq!(combination("ctrl++").unwrap(), (vec![0xFFE3], '+' as u32));
        assert_eq!(combination("Return").unwrap(), (vec![], 0xFF0D));
        assert_eq!(combination("S").unwrap(), (vec![], 'S' as u32));
        assert!(combination("hyper+x").is_err());
        assert!(combination("ctrl+banana").is_err());
        assert_eq!(keysym('é'), 0xE9);
        assert_eq!(keysym('€'), 0x0100_20AC);
        assert_eq!(keysym('\n'), 0xFF0D);
    }
}
