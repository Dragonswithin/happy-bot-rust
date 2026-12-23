//! Saving a phone's file into a folder on this computer, whole or not at all.
//!
//! A phone may save only inside the folders that were opened for it at the computer
//! (`Phone::write_folders`), and it never replaces a file: a taken name gets a number.
//! The bytes come from `uploads`. They are copied into the folder under a hidden name,
//! checked against the phone's checksum and then renamed, so nobody sees half a file.
//! The place is recorded before the file appears there. A save that a crash or a lost
//! reply interrupted is therefore found again instead of being done twice. Each one is
//! in the action history under the phone's name and can be undone, which moves the file
//! to the trash. A save with `once` is for pictures that a phone sends by itself: `once`
//! knows which files came before and keeps a run of them as one line of the history.
//! Copying blocks and runs to its end on Tokio's blocking pool.
use super::{
    super::{
        Session, actions, always_on,
        api::{Fault, Result},
        attachments, documents, permissions,
        platform::{self, DesktopPlatform},
        store as files,
        tools::reversal,
        turns::Client,
    },
    chat, once,
    routes::Call,
    store::Phone,
    uploads::{Hold, Upload, clean_name, digest, gone, key, room, split},
};
use happy_bot_core::search::{Action, ActionType};
use happy_bot_platform::disk;
use serde_json::{Value, json};
use std::{
    fs,
    io::ErrorKind,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

/// `GET /v1/folders`: where this phone may save, and where it may read.
pub(super) fn folders(phone: &Phone) -> Value {
    let list = |folders: &[String]| -> Vec<Value> {
        folders
            .iter()
            .filter(|f| Path::new(f).is_dir())
            .map(|f| {
                let name = Path::new(f).file_name().unwrap_or_default();
                json!({"path":f,"name":name.to_string_lossy()})
            })
            .collect()
    };
    json!({"ok":true,"write":list(&phone.write_folders),"read":list(&phone.read_folders)})
}
/// What a new phone may save into: the person's Downloads folder.
pub(super) fn usual(session: &Session) -> Vec<String> {
    if session.settings.is_err() {
        return vec![];
    }
    let folders = platform::Native.folders(&session.settings().value.folders);
    folders
        .get("Downloads")
        .and_then(|f| attachments::checked_path(f).ok())
        .filter(|f| f.is_dir())
        .and_then(|f| f.to_str().map(str::to_owned))
        .into_iter()
        .collect()
}
/// The folder for a save, when it lies in one that was opened for this phone.
fn target(phone: &Phone, raw: &str) -> Result<PathBuf> {
    let path = documents::destination(Path::new(raw))?;
    let open = phone.write_folders.iter().any(|allowed| {
        disk::canonicalize(Path::new(allowed)).is_ok_and(|root| disk::within(&path, &root))
    });
    if !open {
        return Err(Fault::new(
            "not_allowed",
            "This phone may not save there. Allow the folder for it in Happy Bot's settings on the computer.",
        ));
    }
    if !path.is_dir() {
        return Err(Fault::missing("That folder is no longer on the computer."));
    }
    Ok(path)
}
/// `POST /v1/uploads/ID/save`. Never replaces a file: a taken name gets a number.
///
/// `open` also shows it on the computer, once, where there is a screen. With `once` a file that this phone saved
/// into the folder before gets its first answer and `repeated` in place of a second copy,
/// also when its bytes have not been sent again.
pub(super) async fn save(session: &Session, phone: &Phone, id: &str, call: &Call) -> Result {
    if let Some(done) = Upload::find(&phone.id, id)?.saved {
        return Ok(done);
    }
    let folder = target(phone, call.arg("folder"))?;
    let only_once = call.flag("once");
    let hold = Hold::take(&key(&phone.id, id))?;
    let mut upload = Upload::find(&phone.id, id)?;
    let client = chat::client(phone);
    if !call.arg("name").is_empty() {
        upload.name = clean_name(call.arg("name"));
    }
    // A started copy runs to its end, whoever still listens.
    let done = tokio::task::spawn_blocking(move || -> Result {
        let _hold = hold;
        if let Some(done) = upload.saved {
            return Ok(done);
        }
        let _order = only_once.then(once::order);
        let before = match only_once {
            true => once::first(&upload.phone, &folder, &upload.sha256)?,
            false => None,
        };
        let done = if let Some(mut first) = before {
            first["repeated"] = true.into();
            first
        } else {
            let path = match finished(&upload) {
                Some(path) => path,
                None => {
                    Upload::whole(&upload.phone, &upload.id)?;
                    place(&mut upload, &folder)?
                }
            };
            if only_once {
                once::kept(&client, &folder, &upload, &path)?
            } else {
                noted(&client, &folder, &upload, &path)?
            }
        };
        upload.saved = Some(done.clone());
        upload.write()?;
        let _ = fs::remove_file(upload.bytes());
        Ok(done)
    })
    .await
    .map_err(|_| files::storage())??;
    if call.flag("open") && done["repeated"] != true {
        let action = Action {
            kind: ActionType::Open,
            target: done["path"].as_str().unwrap_or_default().to_owned(),
        };
        // The file is safe. Whether a program could show it is another matter, and
        // without a desktop there is no screen to show it on.
        let shown = !always_on::on() && actions::quick_action(session, action).await.is_ok();
        let mut done = done;
        done["opened"] = shown.into();
        return Ok(done);
    }
    Ok(done)
}
/// Writes one saved file into the Undo journal and the action history, and answers the
/// save.
fn noted(client: &Client, folder: &Path, upload: &Upload, path: &Path) -> Result {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let summary = format!("Saved {name} from {}", client.phone().unwrap_or("a phone"));
    let undo = json!({"tool":"save_from_phone","copy":path});
    let undoable = reversal::record("output_created", &summary, undo, path).is_ok();
    let note = json!({"name":"save_from_phone","arguments":{"path":path}});
    permissions::audit_for(&note, "change", "ran without asking", client, None)?;
    Ok(json!({"ok":true,"name":name,"path":path,"folder":folder,
        "size":upload.size,"sha256":upload.sha256,"undo":undoable}))
}
/// Keeps a file that the phone sent because the assistant asked for it, such as a photo.
/// It goes to the Pictures folder. The tool call is already in the history.
pub(super) async fn received(
    session: &Session,
    phone: &Phone,
    id: &str,
    tool: &'static str,
) -> Result<PathBuf> {
    let folders = platform::Native.folders(&session.settings().value.folders);
    let folder = ["Pictures", "Downloads"]
        .iter()
        .filter_map(|name| attachments::checked_path(folders.get(*name)?).ok())
        .find(|f| f.is_dir())
        .ok_or_else(|| Fault::failed("There is no Pictures folder on this computer."))?;
    let mut upload = Upload::whole(&phone.id, id)?;
    let hold = Hold::take(&key(&phone.id, id))?;
    let from = phone.name.clone();
    tokio::task::spawn_blocking(move || {
        let _hold = hold;
        let path = place(&mut upload, &folder)?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let undo = json!({"tool":tool,"copy":path});
        let _ = reversal::record(
            "output_created",
            &format!("Saved {name} from {from}"),
            undo,
            &path,
        );
        upload.forget();
        Ok(path)
    })
    .await
    .map_err(|_| files::storage())?
}
/// Where an interrupted save already put the whole file.
fn finished(upload: &Upload) -> Option<PathBuf> {
    let path = upload.planned.clone()?;
    let mut file = disk::open_plain(fs::OpenOptions::new().read(true), &path).ok()?;
    let right = file.metadata().ok()?.len() == upload.size
        && digest(&mut file, &mut std::io::sink()).ok()? == upload.sha256;
    right.then_some(path)
}
/// Copies the upload next to its place under a hidden name, checks it and renames it.
fn place(upload: &mut Upload, folder: &Path) -> Result<PathBuf> {
    let problem = || Fault::failed("The file could not be saved in that folder.");
    room(folder, upload.size)?;
    let mut hidden = tempfile::Builder::new()
        .prefix(".happy-bot-")
        // The person's umask decides, as for any file they save.
        .permissions(fs::Permissions::from_mode(0o666))
        .tempfile_in(folder)
        .map_err(|_| problem())?;
    let mut source = fs::File::open(upload.bytes()).map_err(|_| gone())?;
    if digest(&mut source, &mut hidden)? != upload.sha256 {
        return Err(Fault::new(
            "checksum",
            "The file was damaged on the computer. Send it again.",
        ));
    }
    hidden.as_file().sync_all().map_err(|_| problem())?;
    let name = upload.name.clone();
    let (stem, end) = split(&name);
    for number in 1..10_000 {
        let path = folder.join(match number {
            1 => name.clone(),
            n => format!("{stem} {n}{end}"),
        });
        if path.symlink_metadata().is_ok() {
            continue;
        }
        upload.planned = Some(path.clone());
        upload.write()?;
        match hidden.persist_noclobber(&path) {
            Ok(_) => {
                let _ = disk::sync_dir(folder);
                return Ok(path);
            }
            Err(e) if e.error.kind() == ErrorKind::AlreadyExists => hidden = e.file,
            Err(_) => return Err(problem()),
        }
    }
    Err(problem())
}
