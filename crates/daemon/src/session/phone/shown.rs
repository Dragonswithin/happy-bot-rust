//! References to files on this computer that one phone may read.
//!
//! A phone never names a path to get bytes. It gets a reference: for what a card or a
//! conversation showed it (`Why::Shown`), or for a file in a folder that was opened for
//! it (`Why::Folder`). `find` accepts only a reference issued to the same phone. It looks
//! at the folder again each time, so taking a folder away also ends what was issued from
//! it. A reference stands for one version of one file: it stays the same while the file
//! does, which lets a phone keep what it has and continue a broken transfer. The list is
//! in memory and bounded. After a restart the phone asks again and gets the same one.
use super::{
    super::{
        api::{Fault, Result},
        store,
    },
    fetch,
    store::Phone,
};
use std::{
    collections::{BTreeMap, VecDeque},
    fs::Metadata,
    path::{Path, PathBuf},
    sync::Mutex,
    time::UNIX_EPOCH,
};

const MAX_REFERENCES: usize = 4000;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Why {
    Shown,
    Folder,
}
#[derive(Clone)]
struct Entry {
    path: PathBuf,
    why: Why,
    sum: Option<String>,
}
#[derive(Default)]
struct Issued {
    entries: BTreeMap<String, Entry>,
    order: VecDeque<String>,
}
static ISSUED: Mutex<Option<Issued>> = Mutex::new(None);

fn held() -> std::sync::MutexGuard<'static, Option<Issued>> {
    ISSUED.lock().unwrap_or_else(|e| e.into_inner())
}
/// When a file changed last, in Unix milliseconds.
pub(super) fn changed(info: &Metadata) -> u64 {
    info.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as u64)
}
/// What the reference to this version of a file is.
pub(super) fn name(path: &Path, info: &Metadata, phone: &str) -> String {
    let version = format!(
        "{phone}\n{}\n{}\n{}",
        path.display(),
        changed(info),
        info.len()
    );
    store::hash(version.as_bytes())[..32].to_owned()
}
/// A reference for this phone to one local file, or nothing when it cannot be read.
pub(super) fn issue(path: &Path, phone: &str, why: Why) -> Option<String> {
    let info = std::fs::metadata(path).ok().filter(Metadata::is_file)?;
    let reference = name(path, &info, phone);
    let key = format!("{phone}/{reference}");
    let mut held = held();
    let issued = held.get_or_insert_default();
    if let Some(entry) = issued.entries.get_mut(&key) {
        // What was shown stays readable when it lies in an open folder as well.
        if why == Why::Shown {
            entry.why = why;
        }
        return Some(reference);
    }
    let entry = Entry {
        path: path.to_owned(),
        why,
        sum: None,
    };
    issued.entries.insert(key.clone(), entry);
    issued.order.push_back(key);
    while issued.order.len() > MAX_REFERENCES {
        if let Some(old) = issued.order.pop_front() {
            issued.entries.remove(&old);
        }
    }
    Some(reference)
}
/// The file behind a reference of this phone, while it may still read it.
pub(super) fn find(phone: &Phone, reference: &str) -> Result<PathBuf> {
    let missing = || Fault::missing("That file is no longer available. Open it again.");
    let entry = held()
        .as_ref()
        .and_then(|i| i.entries.get(&format!("{}/{reference}", phone.id)).cloned())
        .ok_or_else(missing)?;
    if entry.why == Why::Folder {
        fetch::readable(phone, &entry.path)?;
    }
    Ok(entry.path)
}
/// The checksum of the version that a reference stands for, once it is known.
pub(super) fn sum(phone: &Phone, reference: &str) -> Option<String> {
    let key = format!("{}/{reference}", phone.id);
    held().as_ref()?.entries.get(&key)?.sum.clone()
}
pub(super) fn keep_sum(phone: &Phone, reference: &str, sum: &str) {
    let key = format!("{}/{reference}", phone.id);
    if let Some(entry) = held().as_mut().and_then(|i| i.entries.get_mut(&key)) {
        entry.sum = Some(sum.to_owned());
    }
}
