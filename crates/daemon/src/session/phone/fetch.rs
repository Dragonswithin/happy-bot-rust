//! Files on their way from this computer to a phone.
//!
//! A phone reads only inside the folders that were opened for it at the computer
//! (`Phone::read_folders`, none for a new phone). `readable` is the one check: it
//! resolves links first, keeps Happy Bot's own stores and special files out through
//! `attachments::checked_path`, and hides what begins with a dot. What Happy Bot made at
//! this phone's own request can be fetched from anywhere, by the reference in its answer
//! (`offered`).
//!
//! `prepare` answers with a reference (`shown`), the size and the SHA-256. `bytes` sends
//! that version from any point on, so a broken transfer continues, and refuses once the
//! file is a different one. Reading a disk blocks and happens on Tokio's blocking pool.
use super::{
    super::{
        api::{self, Fault, Result},
        attachments, store as files,
    },
    routes::Call,
    shown::{self, Why},
    store::Phone,
    uploads,
};
use axum::{
    body::{Body, Bytes},
    http::Response,
};
use happy_bot_platform::disk;
use serde_json::{Value, json};
use std::{
    fs::{File, OpenOptions},
    io::{Read, Seek, SeekFrom},
    path::{Component, Path, PathBuf},
};

/// The largest file that travels, as for a phone's own files.
const MAX_BYTES: u64 = 4 * 1024 * 1024 * 1024;
/// What one folder shows at most.
const MAX_ITEMS: usize = 2000;
const CHUNK: usize = 256 * 1024;

fn refused() -> Fault {
    Fault::new(
        "not_allowed",
        "This phone may not read there. Allow the folder for it in Happy Bot's settings on the computer.",
    )
}
fn gone() -> Fault {
    Fault::missing("That file or folder is no longer on the computer.")
}
/// The path without links, when it lies in a folder that this phone may read.
pub(super) fn readable(phone: &Phone, raw: &Path) -> Result<PathBuf> {
    let text = raw.to_str().ok_or_else(gone)?;
    // Outside the open folders a phone learns nothing, not even whether a path is there.
    let path = attachments::checked_path(text).map_err(|_| {
        let plain = raw.components().all(|c| c != Component::ParentDir);
        if plain && !raw.exists() && phone.read_folders.iter().any(|f| raw.starts_with(f)) {
            gone()
        } else {
            refused()
        }
    })?;
    let open = phone.read_folders.iter().any(|allowed| {
        disk::canonicalize(Path::new(allowed)).is_ok_and(|root| {
            disk::within(&path, &root)
                && path.strip_prefix(&root).is_ok_and(|rest| {
                    rest.components().all(
                    |c| matches!(c, Component::Normal(n) if !n.to_string_lossy().starts_with('.')),
                )
                })
        })
    });
    if open { Ok(path) } else { Err(refused()) }
}
fn label(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// `GET /v1/files?path=`: what a folder holds, folders first. Without a path, the folders
/// that this phone may read.
pub(super) async fn list(phone: &Phone, call: &Call) -> Result {
    let (phone, raw) = (phone.clone(), call.arg("path").to_owned());
    api::blocking(move || {
        if raw.is_empty() {
            let items: Vec<_> = phone
                .read_folders
                .iter()
                .filter(|f| Path::new(f).is_dir())
                .map(|f| json!({"name":label(Path::new(f)),"path":f,"kind":"folder"}))
                .collect();
            return Ok(json!({"ok":true,"path":"","items":items,"cut":false}));
        }
        let folder = readable(&phone, Path::new(&raw))?;
        if !folder.is_dir() {
            return Err(gone());
        }
        let mut found = vec![];
        for entry in std::fs::read_dir(&folder).map_err(|_| gone())?.flatten() {
            let path = entry.path();
            // A link is shown only when it leads to another place this phone may read.
            let Ok(real) = readable(&phone, &path) else {
                continue;
            };
            let Some((place, info)) = path.to_str().zip(real.metadata().ok()) else {
                continue;
            };
            if label(&path).starts_with('.') || !(info.is_dir() || info.is_file()) {
                continue;
            }
            let mut item = json!({"name":label(&path),"path":place,"changed":shown::changed(&info)/1000,
                "kind":if info.is_dir() { "folder" } else { "file" }});
            if info.is_file() {
                item["size"] = info.len().into();
            }
            found.push(item);
        }
        found.sort_by_cached_key(|i| {
            let name = i["name"].as_str().unwrap_or_default().to_lowercase();
            (i["kind"] == "file", name)
        });
        let cut = found.len() > MAX_ITEMS;
        found.truncate(MAX_ITEMS);
        Ok(json!({"ok":true,"path":folder,"name":label(&folder),"items":found,"cut":cut}))
    })
    .await
}

/// The files of this computer that a question takes along, with their checksums. `sent`
/// is how many come from the phone.
pub(super) async fn chosen(
    phone: &Phone,
    paths: &Value,
    sent: usize,
) -> Result<(Vec<String>, Vec<String>)> {
    let none = vec![];
    let list = match paths {
        Value::Null => &none,
        other => other
            .as_array()
            .ok_or_else(|| Fault::invalid("Attach files by their path."))?,
    };
    if list.len() + sent > attachments::MAX_FILES {
        return Err(Fault::invalid("Attach up to eight files."));
    }
    let list: Vec<_> = list.iter().map(|p| p.as_str().map(str::to_owned)).collect();
    let phone = phone.clone();
    api::blocking(move || {
        let mut found = (vec![], vec![]);
        for raw in list {
            let path = readable(&phone, Path::new(&raw.ok_or_else(gone)?))?;
            let bytes = happy_bot_core::read_regular(&path, attachments::MAX_BYTES)
                .map_err(|_| Fault::invalid("An attached file can be up to 8 MiB."))?;
            found.0.push(path.to_str().ok_or_else(gone)?.to_owned());
            found.1.push(files::hash(&bytes));
        }
        Ok(found)
    })
    .await
}

/// `POST /v1/downloads` `{path}` or `{id}`: which bytes will come. An `id` is a reference
/// that the phone already has, from an answer or from an earlier call.
pub(super) async fn prepare(phone: &Phone, call: &Call) -> Result {
    let (phone, raw, id) = (
        phone.clone(),
        call.arg("path").to_owned(),
        call.arg("id").to_owned(),
    );
    tokio::task::spawn_blocking(move || -> Result {
        let (path, reference) = if id.is_empty() {
            let path = readable(&phone, Path::new(&raw))?;
            let reference = shown::issue(&path, &phone.id, Why::Folder).ok_or_else(gone)?;
            (path, reference)
        } else {
            (shown::find(&phone, &id)?, id)
        };
        let mut file = open(&phone, &path, &reference)?;
        let info = file.metadata().map_err(|_| gone())?;
        if info.len() > MAX_BYTES {
            return Err(Fault::invalid(
                "That file is too large to send to the phone.",
            ));
        }
        let sum = match shown::sum(&phone, &reference) {
            Some(sum) => sum,
            None => {
                let sum = uploads::digest(&mut file, &mut std::io::sink())?;
                // It may have been written to while it was read.
                open(&phone, &path, &reference)?;
                shown::keep_sum(&phone, &reference, &sum);
                sum
            }
        };
        Ok(
            json!({"ok":true,"id":reference,"name":label(&path),"size":info.len(),
            "changed":shown::changed(&info)/1000,"sha256":sum}),
        )
    })
    .await
    .map_err(|_| files::storage())?
}
/// Opens the version that `reference` stands for, and no other.
fn open(phone: &Phone, path: &Path, reference: &str) -> Result<File> {
    let file = disk::open_plain(OpenOptions::new().read(true), path).map_err(|_| gone())?;
    let info = file.metadata().map_err(|_| gone())?;
    if shown::name(path, &info, &phone.id) != reference {
        return Err(Fault::new(
            "conflict",
            "The file changed on the computer. Start again to get the new one.",
        ));
    }
    Ok(file)
}
/// `GET /v1/downloads/ID/bytes?at=N`: the bytes from `N` on.
pub(super) async fn bytes(phone: &Phone, id: &str, at: &str) -> Result<Response<Body>> {
    let at: u64 = if at.is_empty() { "0" } else { at }
        .parse()
        .map_err(|_| Fault::invalid("at is a number."))?;
    let (phone, id) = (phone.clone(), id.to_owned());
    let (file, left) = api::blocking(move || {
        let path = shown::find(&phone, &id)?;
        let mut file = open(&phone, &path, &id)?;
        let size = file.metadata().map_err(|_| gone())?.len();
        if at > size {
            return Err(Fault::invalid("The file is not that long."));
        }
        file.seek(SeekFrom::Start(at)).map_err(|_| gone())?;
        Ok((file, size - at))
    })
    .await?;
    let parts = futures_util::stream::unfold(Some((file, left)), |state| async move {
        let (mut file, left) = state.filter(|(_, left)| *left > 0)?;
        let read = tokio::task::spawn_blocking(move || {
            let mut chunk = vec![0; CHUNK.min(usize::try_from(left).unwrap_or(CHUNK))];
            file.read_exact(&mut chunk).map(|()| (chunk, file))
        })
        .await
        .map_err(std::io::Error::other)
        .flatten();
        Some(match read {
            Ok((chunk, file)) => {
                let left = left - chunk.len() as u64;
                (Ok(Bytes::from(chunk)), Some((file, left)))
            }
            // The connection ends here. The phone asks again and hears what happened.
            Err(e) => (Err(e), None),
        })
    });
    Response::builder()
        .header("content-type", "application/octet-stream")
        .header("content-length", left)
        .header("cache-control", "no-store")
        .body(Body::from_stream(parts))
        .map_err(|_| files::storage())
}

/// Puts references in place of the paths of files that Happy Bot made in this step. They
/// are offered to the phone that asked for them. Another phone sees those that lie in a
/// folder it may read.
pub(super) fn offered(event: &mut Value, phone: &Phone) {
    let Some(made) = event.as_object_mut().and_then(|e| e.remove("made")) else {
        return;
    };
    let files: Vec<Value> = made
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let raw = Path::new(item["path"].as_str()?);
            let (path, why) = if item["for"] == phone.id.as_str() {
                (attachments::checked_path(raw.to_str()?).ok()?, Why::Shown)
            } else {
                (readable(phone, raw).ok()?, Why::Folder)
            };
            let size = path.metadata().ok()?.len();
            let id = shown::issue(&path, &phone.id, why)?;
            Some(json!({"id":id,"name":label(&path),"size":size}))
        })
        .collect();
    if !files.is_empty() {
        event["files"] = files.into();
    }
}
