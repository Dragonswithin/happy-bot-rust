//! Files on their way from a phone.
//!
//! The phone names an upload with its own id, its size and its SHA-256, then sends the
//! bytes in as many pieces as the connection allows. `begin` always answers how much is
//! here, so a transfer that broke off continues where it stopped and one that finished
//! is never sent twice. The bytes wait in `phones/uploads`, private to this user. From
//! there a question takes them (`attach`), their text is read (`text`), or `saves` puts
//! them into a folder.
//!
//! `Hold` gives one task at a time the right to an upload. A new sender takes over from
//! an old one, because the old connection may be dead without anyone knowing yet.
//! Unused files are deleted two days after the last byte. A finished save is remembered
//! for a week, so a repeated request gets the same answer.
use super::{
    super::{
        Session, api,
        api::{Fault, Result},
        attachments::{self, Files},
        meaning, store as files,
    },
    lock,
    store::{self, Phone},
};
use axum::body::Body;
use futures_util::StreamExt;
use happy_bot_platform::disk;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{io::AsyncWriteExt, sync::Notify};

const MAX_SIZE: u64 = 4 * 1024 * 1024 * 1024;
/// What one phone may have waiting here.
const MAX_WAITING: usize = 64;
const MAX_WAITING_BYTES: u64 = 8 * 1024 * 1024 * 1024;
/// Never fill the disk to the last byte.
const SPARE: u64 = 512 * 1024 * 1024;
const KEEP_BYTES: f64 = 2. * 86400.;
const KEEP_RECORD: f64 = 7. * 86400.;
const SILENCE: Duration = Duration::from_secs(30);

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Upload {
    pub phone: String,
    pub id: String,
    pub name: String,
    pub size: u64,
    pub sha256: String,
    /// When something last happened to it.
    at: f64,
    /// All bytes are here and the checksum was right.
    #[serde(default)]
    whole: bool,
    /// Where a save is about to put it, written before the file appears there.
    #[serde(default)]
    pub planned: Option<PathBuf>,
    #[serde(default)]
    pub saved: Option<Value>,
}

/// The right to change one upload, until it is dropped.
pub(super) struct Hold {
    key: String,
    stop: Arc<Notify>,
}
static HELD: Mutex<BTreeMap<String, Arc<Notify>>> = Mutex::new(BTreeMap::new());
impl Hold {
    pub fn take(key: &str) -> Result<Self> {
        let mut held = lock(&HELD);
        if held.contains_key(key) {
            return Err(Fault::new(
                "busy",
                "That file is still being received or saved. Try again in a moment.",
            ));
        }
        let stop = Arc::new(Notify::new());
        held.insert(key.to_owned(), stop.clone());
        Ok(Self {
            key: key.to_owned(),
            stop,
        })
    }
    async fn take_over(key: &str) -> Result<Self> {
        for _ in 0..60 {
            if let Ok(hold) = Self::take(key) {
                return Ok(hold);
            }
            if let Some(stop) = lock(&HELD).get(key) {
                stop.notify_one();
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Self::take(key)
    }
}
impl Drop for Hold {
    fn drop(&mut self) {
        lock(&HELD).remove(&self.key);
    }
}

fn folder() -> PathBuf {
    store::folder().join("uploads")
}
pub(super) fn key(phone: &str, id: &str) -> String {
    files::hash(format!("{phone}\n{id}").as_bytes())[..32].to_owned()
}
pub(super) fn gone() -> Fault {
    Fault::missing("The computer no longer has that file. Send it again.")
}
impl Upload {
    fn key(&self) -> String {
        key(&self.phone, &self.id)
    }
    pub fn bytes(&self) -> PathBuf {
        folder().join(self.key() + ".bytes")
    }
    fn read(path: &Path) -> Result<Option<Self>> {
        let value = files::json(path, Value::Null)?;
        Ok(serde_json::from_value(value).ok())
    }
    pub fn find(phone: &str, id: &str) -> Result<Self> {
        if !super::super::history::valid_id(id) {
            return Err(gone());
        }
        Self::read(&folder().join(key(phone, id) + ".json"))?.ok_or_else(gone)
    }
    /// The upload, once every byte is here.
    pub fn whole(phone: &str, id: &str) -> Result<Self> {
        let found = Self::find(phone, id)?;
        if !found.whole || !found.bytes().is_file() {
            return Err(gone());
        }
        Ok(found)
    }
    pub fn write(&mut self) -> Result<()> {
        self.at = files::now();
        let record = serde_json::to_value(&*self).map_err(|_| files::storage())?;
        files::save(&folder().join(self.key() + ".json"), &record)
    }
    fn received(&self) -> u64 {
        if self.whole {
            return self.size;
        }
        fs::metadata(self.bytes()).map_or(0, |m| m.len())
    }
    fn view(&self) -> Value {
        json!({"ok":true,"id":self.id,"name":self.name,"size":self.size,
            "received":self.received(),"whole":self.whole,"saved":self.saved})
    }
    pub fn forget(&self) {
        let _ = fs::remove_file(self.bytes());
        let _ = fs::remove_file(folder().join(self.key() + ".json"));
    }
    /// Marks a complete upload whole, or throws away bytes that are not the file.
    fn verify(&mut self) -> Result<()> {
        let mut file = fs::File::open(self.bytes()).map_err(|_| gone())?;
        if digest(&mut file, &mut std::io::sink())? != self.sha256 {
            fs::File::create(self.bytes()).map_err(|_| files::storage())?;
            return Err(Fault::new(
                "checksum",
                "The file arrived damaged. Send it again.",
            ));
        }
        file.sync_all().map_err(|_| files::storage())?;
        self.whole = true;
        self.write()
    }
}
fn all() -> Vec<Upload> {
    let Ok(list) = fs::read_dir(folder()) else {
        return vec![];
    };
    list.flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| Upload::read(&e.path()).ok().flatten())
        .collect()
}
/// Copies `from` to `to` and returns the SHA-256 of what went through.
pub(super) fn digest(from: &mut impl Read, to: &mut impl Write) -> Result<String> {
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 256 * 1024];
    loop {
        match from.read(&mut buffer) {
            Ok(0) => return Ok(files::hex(&hash.finalize())),
            Ok(n) => {
                hash.update(&buffer[..n]);
                to.write_all(&buffer[..n]).map_err(|_| {
                    Fault::failed("The file could not be written. The disk may be full.")
                })?;
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => return Err(files::storage()),
        }
    }
}
/// A name that is safe in any folder: one part, visible, and not too long.
pub(super) fn clean_name(raw: &str) -> String {
    let flat: String = raw
        .chars()
        .map(|c| match c {
            '/' | '\\' => '_',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let flat = flat.trim().trim_start_matches('.').trim();
    if flat.is_empty() {
        return "File from phone".into();
    }
    let (stem, end) = split(flat);
    let mut room = 180usize.saturating_sub(end.len());
    let stem: String = stem
        .chars()
        .take_while(|c| {
            let fits = room >= c.len_utf8();
            room = room.saturating_sub(c.len_utf8());
            fits
        })
        .collect();
    format!("{}{end}", stem.trim_end())
}
/// A name as its stem and its ending with the dot.
pub(super) fn split(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(at) if at > 0 && name.len() - at <= 12 => name.split_at(at),
        _ => (name, ""),
    }
}

/// `POST /v1/uploads`. Announces a file, or asks how much of it is here.
pub(super) async fn begin(phone: &Phone, body: &Value) -> Result {
    let id = body["id"].as_str().unwrap_or_default().to_owned();
    if !super::super::history::valid_id(&id) {
        return Err(Fault::invalid("Give the file an id of 4 to 64 letters."));
    }
    let size = body["size"]
        .as_u64()
        .ok_or_else(|| Fault::invalid("Say how large the file is."))?;
    if size > MAX_SIZE {
        return Err(Fault::invalid("A file from a phone can be up to 4 GB."));
    }
    let sha256 = body["sha256"]
        .as_str()
        .filter(|s| s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
        .ok_or_else(|| Fault::invalid("Send the file's SHA-256 in lower case."))?
        .to_owned();
    let name = clean_name(body["name"].as_str().unwrap_or_default());
    let phone = phone.id.clone();
    api::blocking(move || {
        static BEGIN: Mutex<()> = Mutex::new(());
        let _order = lock(&BEGIN);
        sweep();
        if let Ok(known) = Upload::find(&phone, &id) {
            if known.size != size || known.sha256 != sha256 {
                return Err(Fault::new("conflict", "That id belongs to another file."));
            }
            if known.whole || known.bytes().is_file() {
                return Ok(known.view());
            }
        }
        let waiting: Vec<_> = all()
            .into_iter()
            .filter(|u| u.phone == phone && u.saved.is_none())
            .collect();
        let bytes: u64 = waiting.iter().map(|u| u.size).sum();
        if waiting.len() >= MAX_WAITING || bytes + size > MAX_WAITING_BYTES {
            return Err(Fault::new(
                "too_many",
                "Too many files from this phone are waiting on the computer. Finish or cancel some first.",
            ));
        }
        disk::private_dirs(&folder()).map_err(|_| files::storage())?;
        room(&folder(), size)?;
        let mut upload = Upload {
            phone,
            id,
            name,
            size,
            sha256,
            at: 0.,
            whole: false,
            planned: None,
            saved: None,
        };
        disk::private(fs::OpenOptions::new().write(true).create(true).truncate(true))
            .open(upload.bytes())
            .map_err(|_| files::storage())?;
        upload.write()?;
        if size == 0 {
            upload.verify()?;
        }
        Ok(upload.view())
    })
    .await
}
pub(super) fn room(folder: &Path, size: u64) -> Result<()> {
    let free = disk::space(folder).map_or(0, |s| s.free);
    if free < size.saturating_add(SPARE) {
        return Err(Fault::new(
            "disk_full",
            "There is not enough free space on the computer for this file.",
        ));
    }
    Ok(())
}
/// `PUT /v1/uploads/ID?at=N`: the bytes from `N` on. What arrived before a connection
/// broke stays and counts.
pub(super) async fn append(phone: &Phone, id: &str, at: &str, body: Body) -> Result {
    let hold = Hold::take_over(&key(&phone.id, id)).await?;
    let mut upload = Upload::find(&phone.id, id)?;
    if upload.whole {
        return Ok(upload.view());
    }
    let mut length = upload.received();
    if at.parse() != Ok(length) {
        return Err(Fault::new(
            "conflict",
            "Ask how much of the file is here, then send the rest.",
        ));
    }
    let mut file = tokio::fs::OpenOptions::new()
        .append(true)
        .open(upload.bytes())
        .await
        .map_err(|_| gone())?;
    let mut parts = body.into_data_stream();
    let result = loop {
        let next = tokio::select! {
            _ = hold.stop.notified() => break Err(Fault::new("busy", "Another connection sends this file now.")),
            next = tokio::time::timeout(SILENCE, parts.next()) => next,
        };
        match next {
            Ok(Some(Ok(part))) => {
                length += part.len() as u64;
                if length > upload.size {
                    break Err(Fault::invalid("The file is larger than announced."));
                }
                if file.write_all(&part).await.is_err() {
                    break Err(Fault::failed(
                        "The file could not be written on the computer.",
                    ));
                }
            }
            Ok(None) => break Ok(()),
            Ok(Some(Err(_))) => break Err(Fault::new("interrupted", "The transfer broke off.")),
            Err(_) => break Err(Fault::new("timeout", "Nothing more arrived.")),
        }
    };
    // Tokio's file reports a failed write with the next call only.
    file.flush().await.map_err(|_| files::storage())?;
    drop(file);
    result?;
    tokio::task::spawn_blocking(move || {
        let _hold = hold;
        if upload.received() == upload.size {
            upload.verify()?;
        } else {
            upload.write()?;
        }
        Ok(upload.view())
    })
    .await
    .map_err(|_| files::storage())?
}
/// `POST /v1/uploads/ID/cancel`.
pub(super) fn cancel(phone: &Phone, id: &str) -> Result {
    if let Ok(upload) = Upload::find(&phone.id, id) {
        let _hold = Hold::take(&upload.key())?;
        if upload.saved.is_none() {
            upload.forget();
        }
    }
    Ok(api::ok())
}

/// The checksums of a question's files, or why they cannot be used.
pub(super) fn checked(phone: &Phone, ids: &Value) -> Result<Vec<String>> {
    let list = ids
        .as_array()
        .filter(|l| l.len() <= attachments::MAX_FILES)
        .ok_or_else(|| Fault::invalid("Attach up to eight files."))?;
    list.iter()
        .map(|id| {
            let upload = Upload::whole(&phone.id, id.as_str().unwrap_or_default())?;
            if upload.size > attachments::MAX_BYTES {
                return Err(Fault::invalid("An attached file can be up to 8 MiB."));
            }
            Ok(upload.sha256)
        })
        .collect()
}
/// The files of a phone's question: those it sent, then those of this computer that
/// `fetch::chosen` let through. The sent ones are deleted here: a question uses them once.
pub(super) async fn attach(session: &Session, phone: &str, question: &Value) -> Result<Files> {
    let mut found = Files::default();
    let ids = question["uploads"].as_array().into_iter().flatten();
    for id in ids.filter_map(Value::as_str).take(attachments::MAX_FILES) {
        let upload = Upload::whole(phone, id)?;
        let bytes = content(&upload).await?;
        upload.forget();
        found.add(session, &upload.name, None, bytes).await?;
    }
    if question["computer_files"].is_array() {
        attachments::load_into(&mut found, session, &question["computer_files"]).await?;
    }
    Ok(found)
}
/// The bytes of one file for a call that uses it up. The file is deleted.
pub(super) async fn taken(phone: &Phone, id: &str) -> Result<Vec<u8>> {
    let upload = Upload::whole(&phone.id, id)?;
    let bytes = content(&upload).await?;
    upload.forget();
    Ok(bytes)
}
async fn content(upload: &Upload) -> Result<Vec<u8>> {
    let path = upload.bytes();
    api::blocking(move || {
        happy_bot_core::read_regular(&path, attachments::MAX_BYTES).map_err(|_| gone())
    })
    .await
}
/// `POST /v1/uploads/ID/text`: the words in a picture or document. Contacts no model.
pub(super) async fn text(phone: &Phone, id: &str) -> Result {
    let upload = Upload::whole(&phone.id, id)?;
    if upload.size > attachments::MAX_BYTES {
        return Err(Fault::invalid(
            "Text can be read from files of up to 8 MiB.",
        ));
    }
    let bytes = content(&upload).await?;
    let text = if attachments::image_type(&bytes).is_some() {
        meaning::text::recognize(&bytes).await?
    } else {
        meaning::text::extract(Path::new(&upload.name), &bytes, true, 100_000).await?
    };
    Ok(json!({"ok":true,"text":text.trim()}))
}

/// Deletes what nobody came back for.
fn sweep() {
    let now = files::now();
    for upload in all() {
        let keep = if upload.saved.is_some() {
            KEEP_RECORD
        } else {
            KEEP_BYTES
        };
        let old = now - upload.at > keep;
        if old && let Ok(_hold) = Hold::take(&upload.key()) {
            upload.forget();
        }
    }
}
/// Deletes everything of a removed phone.
pub(super) fn forget(phone: &str) {
    for upload in all().iter().filter(|u| u.phone == phone) {
        if let Some(stop) = lock(&HELD).get(&upload.key()) {
            stop.notify_one();
        }
        upload.forget();
    }
}
/// Keeps the folder small while nothing is sent.
pub(super) async fn run() {
    loop {
        let _ = tokio::task::spawn_blocking(sweep).await;
        tokio::time::sleep(Duration::from_secs(6 * 3600)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_stay_in_their_folder_and_keep_their_ending() {
        for (raw, clean) in [
            ("Plan.pdf", "Plan.pdf"),
            ("../../etc/passwd", "_.._etc_passwd"),
            (".bashrc", "bashrc"),
            (" a\nb.txt ", "a b.txt"),
            ("...", "File from phone"),
            ("", "File from phone"),
        ] {
            assert_eq!(clean_name(raw), clean, "{raw:?}");
        }
        let long = clean_name(&("ä".repeat(300) + ".jpeg"));
        assert!(long.len() <= 180 && long.ends_with("ä.jpeg"));
        assert_eq!(split("archive.tar.gz"), ("archive.tar", ".gz"));
        assert_eq!(split("no ending"), ("no ending", ""));
    }
    #[tokio::test]
    async fn a_new_sender_takes_over() {
        let first = Hold::take("test").unwrap();
        assert!(Hold::take("test").is_err());
        let waiting = tokio::spawn(async { Hold::take_over("test").await.map(|h| h.key.clone()) });
        first.stop.notified().await;
        drop(first);
        assert_eq!(waiting.await.unwrap().unwrap(), "test");
    }
}
