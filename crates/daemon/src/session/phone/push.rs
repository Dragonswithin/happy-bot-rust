//! Wakes a phone that is not connected: WebPush, encrypted for that phone alone.
//!
//! The phone gives an endpoint at the push service that its owner chose, with a public
//! key and a secret for the encryption (`subscribe`). `run` sends each due outbox item
//! there, encrypted as RFC 8291 and 8188 describe and signed as RFC 8292 describes, so
//! the service sees an address, a size and a time. No project server takes part. An
//! endpoint that the service has given up is forgotten. Failures are tried again later,
//! and the item stays in the outbox either way.
use super::{
    Hub, files, lock,
    outbox::{Item, KINDS},
    store,
};
use crate::session::{
    Session,
    api::{Fault, Result},
};
use aws_lc_rs::{
    aead, agreement,
    hmac::{self, HMAC_SHA256},
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

/// A push holds at most 4096 bytes; this leaves room for the header and padding.
const MAX_PLAIN: usize = 3000;
/// A phone that is connected gets this long to report an item before it is pushed.
const PATIENCE: f64 = 4.;
/// Whom a push service may contact about this sender (RFC 8292).
const CONTACT: &str = "https://github.com/Dragonswithin/happy-bot-rust";

/// Where one phone wants its wake-ups, and what it wants to hear about.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(in crate::session) struct Notify {
    pub kinds: Vec<String>,
    pub endpoint: String,
    /// The phone's public key and authentication secret, in base64url.
    pub key: String,
    pub auth: String,
}

fn malformed() -> Fault {
    Fault::invalid("The push subscription is malformed.")
}
fn fixed<const N: usize>(text: &str) -> Option<[u8; N]> {
    let text = text.trim_end_matches('=');
    URL_SAFE_NO_PAD.decode(text).ok()?.try_into().ok()
}
fn endpoint(text: &str) -> Result<url::Url> {
    let url = url::Url::parse(text).map_err(|_| malformed())?;
    let local = match url.host() {
        Some(url::Host::Domain(name)) => name == "localhost" || name.ends_with(".localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback() || ip.is_unspecified(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback() || ip.is_unspecified(),
        None => true,
    };
    if url.scheme() != "https" || local || text.len() > 2000 || !url.username().is_empty() {
        return Err(Fault::invalid(
            "The push service needs a public https address.",
        ));
    }
    Ok(url)
}
/// `POST /v1/notify`. Without an endpoint the phone fetches its items itself.
pub(super) fn subscribe(hub: &Hub, phone: &str, body: &Value) -> Result<()> {
    let kinds: Vec<String> = body["kinds"]
        .as_array()
        .ok_or_else(|| Fault::invalid("Give the kinds as a list."))?
        .iter()
        .filter_map(Value::as_str)
        .filter(|k| KINDS.contains(k))
        .map(str::to_owned)
        .collect();
    let text = |key: &str| body[key].as_str().unwrap_or_default().to_owned();
    let mut wanted = Notify {
        kinds,
        ..Default::default()
    };
    if !text("endpoint").is_empty() {
        wanted = Notify {
            endpoint: endpoint(&text("endpoint"))?.into(),
            key: text("key"),
            auth: text("auth"),
            ..wanted
        };
        let key: [u8; 65] = fixed(&wanted.key).ok_or_else(malformed)?;
        if key[0] != 4 || fixed::<16>(&wanted.auth).is_none() {
            return Err(malformed());
        }
    }
    hub.edit(|book| {
        book.by_id(phone)?.notify = wanted;
        Ok(())
    })
}

fn mac(key: &[u8], parts: &[&[u8]]) -> hmac::Tag {
    let mut context = hmac::Context::with_key(&hmac::Key::new(HMAC_SHA256, key));
    for part in parts {
        context.update(part);
    }
    context.sign()
}
/// One `aes128gcm` record for the holder of `key` and `auth`.
fn encrypt(
    plain: &[u8],
    key: &[u8; 65],
    auth: &[u8; 16],
    own: &agreement::PrivateKey,
    salt: &[u8; 16],
) -> Result<Vec<u8>> {
    let failed = || Fault::failed("The push could not be encrypted.");
    let public = own.compute_public_key().map_err(|_| failed())?;
    let peer = agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, key);
    let secret = agreement::agree(own, peer, failed(), |secret| {
        let first = mac(auth, &[secret]);
        Ok(mac(
            first.as_ref(),
            &[b"WebPush: info\0", key, public.as_ref(), &[1]],
        ))
    })?;
    let base = mac(salt, &[secret.as_ref()]);
    let content = mac(base.as_ref(), &[b"Content-Encoding: aes128gcm\0", &[1]]);
    let nonce = mac(base.as_ref(), &[b"Content-Encoding: nonce\0", &[1]]);
    let sealing = aead::LessSafeKey::new(
        aead::UnboundKey::new(&aead::AES_128_GCM, &content.as_ref()[..16]).map_err(|_| failed())?,
    );
    let nonce =
        aead::Nonce::try_assume_unique_for_key(&nonce.as_ref()[..12]).map_err(|_| failed())?;
    let mut record = plain.to_vec();
    record.push(2); // The last record, without padding.
    sealing
        .seal_in_place_append_tag(nonce, aead::Aad::empty(), &mut record)
        .map_err(|_| failed())?;
    let mut out = salt.to_vec();
    out.extend(4096u32.to_be_bytes());
    out.push(public.as_ref().len() as u8);
    out.extend_from_slice(public.as_ref());
    out.extend(record);
    Ok(out)
}

/// The computer's key for push services, made on first use. It identifies the sender
/// to them and opens nothing.
fn sender_key() -> Result<EcdsaKeyPair> {
    let path = store::folder().join("push.key");
    let data = match files::bytes(&path, 4096).map_err(|_| files::storage())? {
        Some(data) => data,
        None => {
            let made = EcdsaKeyPair::generate_pkcs8(
                &ECDSA_P256_SHA256_FIXED_SIGNING,
                &SystemRandom::new(),
            )
            .map_err(|_| files::storage())?;
            files::replace(&path, made.as_ref())?;
            made.as_ref().to_vec()
        }
    };
    EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &data).map_err(|_| files::storage())
}
pub(super) fn public_key() -> Result<String> {
    Ok(URL_SAFE_NO_PAD.encode(sender_key()?.public_key()))
}
fn authorization(endpoint: &url::Url, key: &EcdsaKeyPair) -> Result<String> {
    let encode = |v: Value| URL_SAFE_NO_PAD.encode(v.to_string());
    let claims = json!({"aud":endpoint.origin().ascii_serialization(),
        "exp":files::now() as u64 + 12 * 3600,"sub":CONTACT});
    let text = format!(
        "{}.{}",
        encode(json!({"typ":"JWT","alg":"ES256"})),
        encode(claims)
    );
    let signature = key
        .sign(&SystemRandom::new(), text.as_bytes())
        .map_err(|_| Fault::failed("The push could not be signed."))?;
    Ok(format!(
        "vapid t={text}.{}, k={}",
        URL_SAFE_NO_PAD.encode(signature),
        URL_SAFE_NO_PAD.encode(key.public_key())
    ))
}
/// A short copy of one item. The phone fetches the rest when it can reach us.
fn message(item: &Item) -> Vec<u8> {
    let mut text: String = item.text.chars().take(700).collect();
    loop {
        let cut = text.len() < item.text.len();
        let value = json!({"v":1,"id":item.id,"kind":item.kind,"title":item.title,"text":text,"cut":cut,
            "at":item.at,"expires":item.expires,"data":item.data});
        let bytes = value.to_string().into_bytes();
        if bytes.len() <= MAX_PLAIN || text.is_empty() {
            return bytes;
        }
        text = text.chars().take(text.chars().count() / 2).collect();
    }
}
enum Sent {
    Yes,
    /// The service does not know this endpoint any more.
    Gone,
    Later,
}
async fn send(client: &reqwest::Client, to: &Notify, item: &Item) -> Result<Sent> {
    let url = endpoint(&to.endpoint)?;
    let (Some(key), Some(auth)) = (fixed(&to.key), fixed(&to.auth)) else {
        return Err(malformed());
    };
    let own =
        agreement::PrivateKey::generate(&agreement::ECDH_P256).map_err(|_| files::storage())?;
    let mut salt = [0; 16];
    getrandom::fill(&mut salt).map_err(|_| files::storage())?;
    let body = encrypt(&message(item), &key, &auth, &own, &salt)?;
    let authorization = authorization(&url, &sender_key()?)?;
    let urgent = matches!(item.kind.as_str(), "approval" | "alarm" | "reminder");
    let reply = client
        .post(url)
        .header("authorization", authorization)
        .header("content-encoding", "aes128gcm")
        .header("content-type", "application/octet-stream")
        .header(
            "ttl",
            ((item.expires - files::now()).max(0.) as u64).to_string(),
        )
        .header("urgency", if urgent { "high" } else { "normal" })
        .body(body)
        .send()
        .await;
    Ok(match reply.map(|r| r.status().as_u16()) {
        Ok(200..=299) => Sent::Yes,
        Ok(404 | 410) => Sent::Gone,
        _ => Sent::Later,
    })
}

/// Sends wake-ups for as long as the session lives.
pub(super) async fn run(session: Arc<Session>) {
    let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("happy-bot")
        .build()
    else {
        return;
    };
    let hub = session.phones.clone();
    let mut changes = hub.changes();
    loop {
        changes.borrow_and_update();
        for (phone, to, item) in due(&hub) {
            match send(&client, &to, &item).await {
                Ok(Sent::Yes) => mark(&hub, &phone, &item.id, f64::INFINITY),
                Ok(Sent::Gone) | Err(_) => {
                    let _ = hub.edit(|book| {
                        let notify = &mut book.by_id(&phone)?.notify;
                        if notify.endpoint == to.endpoint {
                            notify.endpoint.clear();
                        }
                        Ok(())
                    });
                }
                Ok(Sent::Later) => {
                    let pause = 30. * f64::from(2u32.pow(item.tries.min(6)));
                    mark(&hub, &phone, &item.id, files::now() + pause);
                }
            }
        }
        let wait = wait(&hub);
        tokio::select! {
            changed = changes.changed() => if changed.is_err() { return },
            _ = tokio::time::sleep(wait.unwrap_or(Duration::MAX)), if wait.is_some() => {}
        }
    }
}
/// How long nothing can become due. `None` while no phone wants a push.
fn wait(hub: &Hub) -> Option<Duration> {
    let book = hub.book().ok().filter(|b| b.enabled)?;
    if book.paused() {
        let left = book.paused_until - files::now();
        return (left > 0.).then(|| Duration::from_secs_f64(left.clamp(1., 3600.)));
    }
    let phones: Vec<_> = book
        .phones
        .iter()
        .filter(|p| !p.notify.endpoint.is_empty())
        .map(|p| p.id.clone())
        .collect();
    // An item for a connected phone is due a little later than the outbox says.
    let next = hub.next_push(&phones)?;
    Some(Duration::from_secs_f64(next.clamp(1., 3600.)))
}
/// What to push now: items that are due, not sent yet, and for a phone with an endpoint.
fn due(hub: &Hub) -> Vec<(String, Notify, Item)> {
    let Ok(book) = hub.book() else {
        return vec![];
    };
    if !book.enabled || book.paused() {
        return vec![];
    }
    let now = files::now();
    let connected = lock(&hub.connected).clone();
    let mut found = vec![];
    for phone in book.phones.iter().filter(|p| !p.notify.endpoint.is_empty()) {
        let patience = if connected.contains_key(&phone.pin) {
            PATIENCE
        } else {
            0.
        };
        for item in hub.waiting(&phone.id) {
            if item.next_try <= now && item.due + patience <= now {
                found.push((phone.id.clone(), phone.notify.clone(), item));
            }
        }
    }
    found
}
fn mark(hub: &Hub, phone: &str, id: &str, next: f64) {
    let mut outbox = lock(&hub.outbox);
    if let Some(item) = outbox
        .waiting
        .get_mut(phone)
        .and_then(|items| items.iter_mut().find(|i| i.id == id))
    {
        item.tries += 1;
        item.next_try = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The worked example in RFC 8291, section 5 and appendix A.
    #[test]
    fn encryption_matches_the_published_example() {
        let own = URL_SAFE_NO_PAD
            .decode("yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw")
            .unwrap();
        let own = agreement::PrivateKey::from_private_key(&agreement::ECDH_P256, &own).unwrap();
        let key = fixed("BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4").unwrap();
        let auth = fixed("BTBZMqHH6r4Tts7J_aSIgg").unwrap();
        let salt = fixed("DGv6ra1nlYgDCS1FRnbzlw").unwrap();
        let sent = encrypt(
            b"When I grow up, I want to be a watermelon",
            &key,
            &auth,
            &own,
            &salt,
        )
        .unwrap();
        assert_eq!(
            URL_SAFE_NO_PAD.encode(sent),
            "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN"
        );
    }

    #[test]
    fn a_service_can_check_who_sends() {
        use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey};
        let made =
            EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new())
                .unwrap();
        let key =
            EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, made.as_ref()).unwrap();
        let header = authorization(
            &endpoint("https://push.example:8443/a/b?c=d").unwrap(),
            &key,
        );
        let header = header.unwrap();
        let (token, public) = header
            .strip_prefix("vapid t=")
            .unwrap()
            .split_once(", k=")
            .unwrap();
        let (text, signature) = token.rsplit_once('.').unwrap();
        let decode = |v: &str| URL_SAFE_NO_PAD.decode(v).unwrap();
        UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, decode(public))
            .verify(text.as_bytes(), &decode(signature))
            .unwrap();
        let claims: Value =
            serde_json::from_slice(&decode(text.split_once('.').unwrap().1)).unwrap();
        assert_eq!(claims["aud"], "https://push.example:8443");
        let left = claims["exp"].as_f64().unwrap() - files::now();
        assert!(left > 0. && left <= 86400., "at most a day (RFC 8292)");
    }

    #[test]
    fn endpoints_are_public_and_encrypted() {
        assert!(endpoint("https://push.example/a?b=c").is_ok());
        for bad in [
            "http://push.example/a",
            "https://localhost/a",
            "https://127.0.0.1/a",
            "https://[::1]/a",
            "https://user@push.example/",
            "file:///etc/passwd",
            "nonsense",
        ] {
            assert!(endpoint(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_long_item_is_cut_to_what_a_push_can_hold() {
        let item = Item {
            text: "ß".repeat(4000),
            title: "🦀".repeat(200),
            ..serde_json::from_value(
                json!({"id":"a","kind":"answer","title":"","text":"","at":0.,"expires":1.}),
            )
            .unwrap()
        };
        let sent = message(&item);
        assert!(sent.len() <= MAX_PLAIN);
        let sent: Value = serde_json::from_slice(&sent).unwrap();
        assert_eq!(sent["cut"], true);
        assert!(!sent["text"].as_str().unwrap().is_empty());
    }
}
