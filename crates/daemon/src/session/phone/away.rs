//! How phones reach this computer away from home: an address of the person's own, for a
//! VPN or a forwarded port, or their relay. This file owns what is stored, what paired
//! phones are told about it, and the tests that run before either is kept.
//!
//! The address is part of `phones.json`. The relay's setup code holds a secret and has a
//! private file of its own, `phones/relay.json`. A phone never gets that code: its ticket
//! is derived from it and works for that phone's key alone.
use super::{
    super::{
        api::{Fault, Result},
        store as files,
    },
    Hub, lock,
    relay::{self, State, Step},
    store::{self, Pin},
    tls,
};
use aws_lc_rs::hmac;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio::{net::TcpStream, time::timeout};
use tokio_rustls::{TlsConnector, rustls::pki_types::ServerName};
use url::Url;

/// A relay as its setup code describes it.
pub(super) struct Relay {
    address: String,
    pub key: [u8; 32],
    /// The relay's own key, when it made its certificate itself.
    pub pin: Option<Pin>,
}
fn file() -> PathBuf {
    store::folder().join("relay.json")
}
fn thirty_two(text: &str) -> Option<[u8; 32]> {
    URL_SAFE_NO_PAD.decode(text).ok()?.try_into().ok()
}
impl Relay {
    pub fn parse(code: &str) -> Result<Self> {
        let bad = || {
            Fault::invalid(
                "This is not a relay's setup code. It begins with https:// and has #v=1 in it.",
            )
        };
        let mut url = Url::parse(code.trim()).map_err(|_| bad())?;
        let fields: std::collections::BTreeMap<_, _> =
            url::form_urlencoded::parse(url.fragment().ok_or_else(bad)?.as_bytes())
                .into_owned()
                .collect();
        let get = |name: &str| fields.get(name).map(String::as_str);
        match get("v") {
            Some("1") => {}
            Some(_) => {
                return Err(Fault::invalid(
                    "This setup code is for a newer Happy Bot. Update Happy Bot to use it.",
                ));
            }
            None => return Err(bad()),
        }
        let here = matches!(url.host_str(), Some("127.0.0.1" | "[::1]" | "localhost"));
        if !(url.scheme() == "https" || url.scheme() == "http" && here)
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
        {
            return Err(bad());
        }
        let key = get("k").and_then(thirty_two).ok_or_else(bad)?;
        let pin = match get("p") {
            Some(text) => Some(Pin(thirty_two(text).ok_or_else(bad)?)),
            None => None,
        };
        url.set_fragment(None);
        Ok(Self {
            address: url.as_str().trim_end_matches('/').to_owned(),
            key,
            pin,
        })
    }
    fn code(&self) -> String {
        let mut code = format!(
            "{}/#v=1&k={}",
            self.address,
            URL_SAFE_NO_PAD.encode(self.key)
        );
        if let Some(pin) = &self.pin {
            code.push_str("&p=");
            code.push_str(&pin.text());
        }
        code
    }
    /// Without a slash at the end.
    pub fn address(&self) -> &str {
        &self.address
    }
    /// What this phone shows to the relay.
    pub fn ticket(&self, phone: &Pin) -> [u8; 32] {
        let key = hmac::Key::new(hmac::HMAC_SHA256, &self.key);
        let text = [b"happybot-relay-phone-v1".as_slice(), &phone.0].concat();
        hmac::sign(&key, &text)
            .as_ref()
            .try_into()
            .expect("SHA-256 has 32 bytes")
    }
    pub fn load() -> Result<Option<Self>> {
        match files::json(&file(), Value::Null)?["code"].as_str() {
            Some(code) => Self::parse(code).map(Some),
            None => Ok(None),
        }
    }
}

/// The relay to use right now: one is set up, and access is on and not paused.
pub(super) fn now_relay(hub: &Hub) -> Option<Arc<Relay>> {
    let on = hub.book().is_ok_and(|b| b.enabled && !b.paused());
    on.then(|| lock(&hub.relay).clone()).flatten()
}

/// What a paired phone needs to come back from elsewhere.
pub(super) fn for_phone(hub: &Hub, phone: &Pin) -> Value {
    let address = hub.book().map(|b| b.address).unwrap_or_default();
    let relay = lock(&hub.relay).clone().map(|relay| {
        json!({"address":relay.address(),"pin":relay.pin.as_ref().map(Pin::text),
            "ticket":URL_SAFE_NO_PAD.encode(relay.ticket(phone))})
    });
    json!({"address":address,"relay":relay})
}
/// The same for Settings, without anything secret.
pub(super) fn view(hub: &Hub) -> Value {
    let address = hub.book().map(|b| b.address).unwrap_or_default();
    let relay = lock(&hub.relay).clone().map(|relay| {
        let (state, problem) = match lock(&hub.relay_state).clone() {
            State::Off => ("off", String::new()),
            State::Connecting => ("connecting", String::new()),
            State::Connected => ("connected", String::new()),
            State::Failed(why) => ("failed", why),
        };
        json!({"address":relay.address(),"state":state,"problem":problem})
    });
    json!({"address":address,"relay":relay})
}
/// The self-check's row, while a relay is set up and access is on.
pub(super) fn check(hub: &Hub) -> Option<(bool, String, String)> {
    now_relay(hub)?;
    Some(match lock(&hub.relay_state).clone() {
        State::Connected => (true, "Connected.".into(), String::new()),
        State::Off | State::Connecting => (true, "Connecting…".into(), String::new()),
        State::Failed(why) => (
            false,
            why,
            "In Settings → Phone access → Away from home, test the relay or paste its setup code again.".into(),
        ),
    })
}

fn report(steps: Vec<Step>) -> Value {
    let ok = steps.iter().all(|s| s.outcome.is_ok());
    let steps: Vec<_> = steps
        .into_iter()
        .map(|s| {
            let ok = s.outcome.is_ok();
            let detail = s.outcome.unwrap_or_else(|e| e.message);
            json!({"name":s.name,"ok":ok,"detail":detail})
        })
        .collect();
    json!({"ok":ok,"steps":steps})
}

/// Tests a relay and keeps it only when every step worked. Without a code it tests the
/// one that is set up.
pub(super) async fn set_relay(hub: &Hub, code: Option<&str>) -> Result {
    let relay = match code {
        Some(code) => Arc::new(Relay::parse(code)?),
        None => lock(&hub.relay)
            .clone()
            .ok_or_else(|| Fault::missing("No relay is set up."))?,
    };
    let test = report(relay::try_out(&relay).await);
    if test["ok"] == true && code.is_some() {
        files::save(&file(), &json!({"code":relay.code()}))?;
        *lock(&hub.relay) = Some(relay);
        hub.changed();
    }
    Ok(test)
}
pub(super) fn remove_relay(hub: &Hub) -> Result<()> {
    match std::fs::remove_file(file()) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(files::storage()),
        _ => {}
    }
    *lock(&hub.relay) = None;
    hub.changed();
    Ok(())
}

/// A host with an optional port, as `(host, port)`. IPv6 with a port needs brackets.
fn host_port(typed: &str, standard: u16) -> Result<(String, u16)> {
    let bad = || Fault::invalid("Give an address such as home.example.org or 100.64.0.5:47800.");
    let bare = typed.parse::<std::net::Ipv6Addr>().is_ok();
    let text = if bare {
        format!("[{typed}]")
    } else {
        typed.to_owned()
    };
    let url = Url::parse(&format!("tls://{text}")).map_err(|_| bad())?;
    let host = url
        .host_str()
        .filter(|h| !h.is_empty() && h.len() <= 253)
        .ok_or_else(bad)?;
    if !url.path().is_empty()
        || url.query().is_some()
        || url.fragment().is_some()
        || !url.username().is_empty()
        || typed.chars().any(char::is_whitespace)
    {
        return Err(bad());
    }
    Ok((
        host.trim_matches(['[', ']']).to_owned(),
        url.port().unwrap_or(standard),
    ))
}
/// Goes to the address the way a phone does and looks at who answers.
async fn try_address(hub: &Hub, host: &str, port: u16) -> Vec<Step> {
    let mut steps = vec![];
    let away = |text: String| Fault::new("unavailable", text);
    let socket = timeout(Duration::from_secs(10), TcpStream::connect((host, port))).await;
    let Ok(Ok(socket)) = socket else {
        let text = format!(
            "Nothing answers there on port {port} from this computer. Some routers do not let a computer call its own outside address."
        );
        steps.push(Step {
            name: "Reach the address",
            outcome: Err(away(text)),
        });
        return steps;
    };
    steps.push(Step {
        name: "Reach the address",
        outcome: Ok(format!("Port {port} answers.")),
    });
    let outcome = async {
        let config = tls::only(&hub.identity()?.pin)?;
        let name = ServerName::try_from("happybot.link").expect("a fixed name");
        let greeting = TlsConnector::from(Arc::new(config)).connect(name, socket);
        match timeout(Duration::from_secs(10), greeting).await {
            Ok(Ok(_)) => Ok("It is this computer.".to_owned()),
            _ => Err(away("Something else answers there.".into())),
        }
    }
    .await;
    steps.push(Step {
        name: "Find this computer",
        outcome,
    });
    steps
}
/// Tests an address of the person's own and keeps it. With `anyway` it is kept even if
/// this computer cannot check it from the inside. An empty one is forgotten.
pub(super) async fn set_address(hub: &Hub, typed: &str, anyway: bool) -> Result {
    let typed = typed.trim();
    let mut test = Value::Null;
    if !typed.is_empty() {
        let (host, port) = host_port(typed, hub.book()?.port)?;
        test = report(try_address(hub, &host, port).await);
        if test["ok"] != true && !anyway {
            return Ok(test);
        }
    }
    hub.edit(|book| {
        book.address = typed.to_owned();
        Ok(())
    })?;
    Ok(test)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_setup_code_survives_and_others_are_refused() {
        let key = "A".repeat(43);
        let code = format!("https://relay.example.org:8443/bot/#v=1&k={key}&p={key}");
        let relay = Relay::parse(&format!(" {code}\n")).unwrap();
        assert_eq!(relay.address(), "https://relay.example.org:8443/bot");
        assert_eq!(relay.code(), code);
        let plain = Relay::parse(&format!("https://relay.example.org/#v=1&k={key}")).unwrap();
        assert!(plain.pin.is_none());
        assert_eq!(plain.address(), "https://relay.example.org");
        for bad in [
            String::new(),
            "https://relay.example.org/".into(),
            format!("https://relay.example.org/#k={key}"),
            format!("https://relay.example.org/#v=2&k={key}"),
            format!("https://relay.example.org/#v=1&k={key}&p=short"),
            "https://relay.example.org/#v=1&k=short".into(),
            format!("http://relay.example.org/#v=1&k={key}"),
            format!("https://me:word@relay.example.org/#v=1&k={key}"),
            format!("https://relay.example.org/?a=b#v=1&k={key}"),
        ] {
            assert!(Relay::parse(&bad).is_err(), "{bad}");
        }
    }

    /// The phone app's project computes these answers (`contract/make_relay.py`).
    #[test]
    fn matches_the_shared_relay_contract() {
        let known: Value =
            serde_json::from_str(include_str!("../../../tests/link/relay.json")).unwrap();
        let text = |v: &Value| v.as_str().unwrap().to_owned();
        let relay = Relay::parse(&text(&known["code"])).unwrap();
        assert_eq!(relay.code(), text(&known["code"]));
        let phone = Pin(thirty_two(&text(&known["phone_pin"])).unwrap());
        let ticket = relay.ticket(&phone);
        let status = &known["status"]["relay"];
        assert_eq!(relay.address(), text(&status["address"]));
        assert_eq!(relay.pin.unwrap().text(), text(&status["pin"]));
        assert_eq!(URL_SAFE_NO_PAD.encode(ticket), text(&status["ticket"]));
        assert_ne!(ticket, relay.ticket(&Pin([1; 32])));
        let said = relay::named([&ticket].into_iter()).to_string();
        assert_eq!(said, json!({"phones":[known["hash"]]}).to_string());
    }

    #[test]
    fn an_address_has_a_host_and_perhaps_a_port() {
        for (typed, host, port) in [
            ("home.example.org", "home.example.org", 47800),
            ("100.64.0.5:5000", "100.64.0.5", 5000),
            ("fd00::5", "fd00::5", 47800),
            ("[fd00::5]:5000", "fd00::5", 5000),
        ] {
            assert_eq!(host_port(typed, 47800).unwrap(), (host.to_owned(), port));
        }
        for bad in [
            "",
            "a b",
            "https://home.example.org",
            "home.example.org/path",
            "me@home.example.org",
            "host:99999",
        ] {
            assert!(host_port(bad, 47800).is_err(), "{bad}");
        }
    }
}
