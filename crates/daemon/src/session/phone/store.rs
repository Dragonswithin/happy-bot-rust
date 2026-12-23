//! The private record of phone access: the switch, the port and the paired phones.
//!
//! `phones/phones.json` under the data folder, mode 0600, replaced whole on each
//! change. It holds public keys and permissions, never a secret, and is not part of
//! the settings export: a restored backup must not bring back a removed phone. A
//! damaged file is kept and reported, and phone access stays off until it is fixed.
use super::super::{
    api::{Fault, Result},
    platform, store,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::PathBuf};

pub(in crate::session) const DEFAULT_PORT: u16 = 47800;
const MAX_PHONES: usize = 32;

/// The SHA-256 of a certificate's SubjectPublicKeyInfo: the identity of one side.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::session) struct Pin(pub [u8; 32]);
impl Pin {
    pub fn text(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.0)
    }
    /// The short form for the home-network announcement and a phone's ID.
    pub fn short(&self) -> String {
        store::hex(&self.0[..8])
    }
}
impl Serialize for Pin {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&self.text())
    }
}
impl<'de> Deserialize<'de> for Pin {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        URL_SAFE_NO_PAD
            .decode(&text)
            .ok()
            .and_then(|b| b.try_into().ok())
            .map(Self)
            .ok_or_else(|| serde::de::Error::custom("a key pin has 32 bytes"))
    }
}

/// What a phone may do beyond looking (docs/PHONE.md).
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(in crate::session) struct Permissions {
    pub chat: bool,
    pub approve: bool,
    pub danger: bool,
    pub tools: bool,
}
impl Default for Permissions {
    fn default() -> Self {
        Self {
            chat: true,
            approve: true,
            danger: false,
            tools: true,
        }
    }
}
impl Permissions {
    /// Reads a full or partial change. `danger` implies `approve`, which implies `chat`.
    pub fn changed(mut self, change: &Value) -> Result<Self> {
        for (key, value) in change
            .as_object()
            .ok_or_else(|| Fault::invalid("Give the permissions as an object."))?
        {
            let on = value
                .as_bool()
                .ok_or_else(|| Fault::invalid("A permission is on or off."))?;
            match key.as_str() {
                "chat" => self.chat = on,
                "approve" => self.approve = on,
                "danger" => self.danger = on,
                "tools" => self.tools = on,
                _ => return Err(Fault::invalid("Choose a known permission.")),
            }
        }
        if self.danger && !self.approve || self.approve && !self.chat {
            return Err(Fault::invalid(
                "Approving dangerous actions needs “approve changes”, and that needs “chat”.",
            ));
        }
        Ok(self)
    }
    pub fn names(self) -> Vec<&'static str> {
        [
            ("look", true),
            ("chat", self.chat),
            ("approve", self.approve),
            ("danger", self.danger),
            ("tools", self.tools),
        ]
        .into_iter()
        .filter_map(|(name, on)| on.then_some(name))
        .collect()
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(in crate::session) struct Phone {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub model: String,
    pub pin: Pin,
    /// The key that signs after a fingerprint, as SubjectPublicKeyInfo in base64url.
    #[serde(default)]
    pub confirm_key: String,
    #[serde(default)]
    pub permissions: Permissions,
    /// Folders this phone may read from and write to, as absolute paths.
    #[serde(default)]
    pub read_folders: Vec<String>,
    #[serde(default)]
    pub write_folders: Vec<String>,
    /// What this phone wants to be told, and where its wake-ups go.
    #[serde(default)]
    pub notify: super::push::Notify,
    /// What its app can do for the assistant, each with the person's switch (`calls`).
    #[serde(default)]
    pub offers: BTreeMap<String, bool>,
    pub added: f64,
    #[serde(default)]
    pub seen: f64,
    #[serde(default)]
    pub app: String,
    #[serde(flatten)]
    pub other: BTreeMap<String, Value>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(in crate::session) struct Book {
    version: u32,
    #[serde(default)]
    pub enabled: bool,
    /// Unix time until which access is paused, or -1 until it is resumed.
    #[serde(default)]
    pub paused_until: f64,
    #[serde(default = "default_port")]
    pub port: u16,
    /// The person's own address for this computer from outside, with an optional port.
    #[serde(default)]
    pub address: String,
    #[serde(default)]
    pub phones: Vec<Phone>,
    #[serde(flatten)]
    pub other: BTreeMap<String, Value>,
}
fn default_port() -> u16 {
    DEFAULT_PORT
}
impl Default for Book {
    fn default() -> Self {
        Self {
            version: 1,
            enabled: false,
            paused_until: 0.,
            port: DEFAULT_PORT,
            address: String::new(),
            phones: vec![],
            other: BTreeMap::new(),
        }
    }
}
pub(super) fn folder() -> PathBuf {
    platform::data_root().join("phones")
}
fn path() -> PathBuf {
    folder().join("phones.json")
}
impl Book {
    pub fn load() -> Result<Self> {
        let value = store::json(&path(), Value::Null)?;
        if value.is_null() {
            return Ok(Self::default());
        }
        let book: Self = serde_json::from_value(value).map_err(|_| damaged())?;
        if book.version != 1 {
            return Err(Fault::new(
                "storage",
                "The list of phones was saved by a newer Happy Bot. Update Happy Bot to use it.",
            ));
        }
        Ok(book)
    }
    pub fn save(&self) -> Result<()> {
        store::save(&path(), &json!(self))
    }
    pub fn paused(&self) -> bool {
        self.paused_until < 0. || self.paused_until > store::now()
    }
    pub fn phone(&self, pin: &Pin) -> Option<&Phone> {
        self.phones.iter().find(|p| p.pin == *pin)
    }
    pub fn by_id(&mut self, id: &str) -> Result<&mut Phone> {
        self.phones
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or_else(|| Fault::missing("That phone is no longer paired."))
    }
    /// Adds a phone. Pairing the same key again replaces its entry.
    pub fn add(&mut self, phone: Phone) -> Result<()> {
        self.phones.retain(|p| p.pin != phone.pin);
        if self.phones.len() >= MAX_PHONES {
            return Err(Fault::invalid("Remove a phone before adding another one."));
        }
        self.phones.push(phone);
        Ok(())
    }
}
fn damaged() -> Fault {
    Fault::new(
        "storage",
        "The list of phones is unreadable. The original file has been kept.",
    )
}
/// A phone's name as the person sees it: one line without control characters.
pub(super) fn clean_name(raw: &str) -> Result<String> {
    let name = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if name.is_empty() || name.chars().count() > 60 {
        return Err(Fault::invalid(
            "Give the phone a name of up to 60 characters.",
        ));
    }
    Ok(name)
}

#[cfg(test)]
impl Phone {
    /// A phone for tests, with the standard permissions and no folders.
    pub fn pretend(id: &str) -> Self {
        let fields = json!({"id":id,"name":"Test phone","pin":Pin([7; 32]),"added":0.});
        serde_json::from_value(fields).expect("a valid phone")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permissions_build_on_each_other() {
        let standard = Permissions::default();
        assert_eq!(standard.names(), ["look", "chat", "approve", "tools"]);
        assert!(standard.changed(&json!({"danger":true})).unwrap().danger);
        for bad in [
            json!({"chat":false}),
            json!({"approve":false,"danger":true}),
            json!({"look":false}),
            json!({"chat":"yes"}),
            json!([]),
        ] {
            assert!(standard.changed(&bad).is_err(), "{bad}");
        }
        let look = json!({"chat":false,"approve":false,"tools":false});
        assert_eq!(standard.changed(&look).unwrap().names(), ["look"]);
    }

    #[test]
    fn names_are_one_clean_line() {
        assert_eq!(clean_name(" My\n phone\t2 ").unwrap(), "My phone 2");
        assert!(clean_name(" \n").is_err());
        assert!(clean_name(&"x".repeat(61)).is_err());
    }
}
