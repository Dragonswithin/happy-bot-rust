//! Atomic edits to user documents. Compare content again at commit and
//! undo, retain the old mode, and never treat a link as a document.
use super::{
    api::{Fault, Result},
    attachments, platform, store, undo,
};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs,
    io::Write,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Component, Path, PathBuf},
    sync::Mutex,
};
pub(super) static EDIT: Mutex<()> = Mutex::new(());
pub(super) const LIMIT: u64 = 16 * 1024 * 1024;
pub(super) const BACKUP_LIMIT: u64 = 5000000;
fn changed() -> Fault {
    Fault::new(
        "conflict",
        "The file has changed. Review it before trying again.",
    )
}
fn problem() -> Fault {
    Fault::failed("The document could not be saved. Check the path and its permissions.")
}
pub(super) fn destination(raw: &Path) -> Result<PathBuf> {
    if !raw.is_absolute()
        || raw.to_str().is_none_or(|s| s.chars().any(char::is_control))
        || raw.components().any(|v| v == Component::ParentDir)
        || raw.is_symlink()
    {
        return Err(Fault::invalid(
            "Choose an absolute document path without links or parent traversal.",
        ));
    }
    let ancestor = raw
        .ancestors()
        .find(|p| p.exists() || p.is_symlink())
        .ok_or_else(problem)?;
    let checked = attachments::checked_path(ancestor.to_str().ok_or_else(problem)?)?;
    let path = if raw == ancestor {
        checked
    } else {
        checked.join(raw.strip_prefix(ancestor).map_err(|_| problem())?)
    };
    if platform::files::private_roots()
        .iter()
        .any(|r| path.starts_with(r) || raw.starts_with(r))
    {
        return Err(Fault::denied("Happy Bot keeps this location private."));
    }
    Ok(path)
}
pub(super) fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    store::bytes(path, LIMIT)
        .map_err(|_| Fault::failed("Choose a readable regular document up to 16 MiB."))
}
fn backups() -> PathBuf {
    platform::runtime_root().join("document-undo")
}
pub(super) fn prune_backups(keep: &HashSet<&str>) -> Result<()> {
    let dir = backups();
    if !dir.exists() {
        return Ok(());
    }
    if dir.is_symlink() {
        return Err(store::storage());
    }
    for item in fs::read_dir(dir).map_err(|_| store::storage())? {
        let item = item.map_err(|_| store::storage())?;
        if item
            .file_name()
            .to_str()
            .is_some_and(|name| backup_name(name) && !keep.contains(name))
            && item.file_type().is_ok_and(|t| t.is_file())
        {
            fs::remove_file(item.path()).map_err(|_| store::storage())?;
        }
    }
    Ok(())
}
fn backup_name(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())
}
pub(super) fn discard_backup(token: &str) {
    if backup_name(token)
        && !backups().is_symlink()
        && let Err(e) = fs::remove_file(backups().join(token))
        && e.kind() != std::io::ErrorKind::NotFound
    {
        eprintln!("Could not reclaim an old document backup.");
    }
}
pub(super) fn commit(
    path: &Path,
    before: Option<&[u8]>,
    after: &[u8],
    note: Option<(&str, &str)>,
) -> Result<()> {
    if after.len() as u64 > LIMIT {
        return Err(Fault::invalid(
            "This edit would exceed the document size limit.",
        ));
    }
    if destination(path)? != path || read(path)?.as_deref() != before {
        return Err(changed());
    }
    if before == Some(after) {
        return Ok(());
    }
    let dir = path.parent().ok_or_else(problem)?;
    store::mkdir(dir).map_err(|_| problem())?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|_| problem())?;
    tmp.write_all(after).map_err(|_| problem())?;
    if before.is_some() {
        let meta = path.symlink_metadata().map_err(|_| changed())?;
        if meta.uid() != platform::uid()
            || meta.nlink() != 1
            || !meta.is_file()
            || meta.permissions().readonly()
        {
            return Err(Fault::denied("Choose a writable document you own."));
        }
        tmp.as_file()
            .set_permissions(fs::Permissions::from_mode(meta.mode() & 0o777))
            .map_err(|_| problem())?;
    }
    tmp.as_file().sync_all().map_err(|_| problem())?;
    let backup = if note.is_some()
        && let Some(data) = before
    {
        if data.len() as u64 > BACKUP_LIMIT {
            return Err(Fault::invalid(
                "This file is too large to back up for undo. The original was kept.",
            ));
        }
        if backups().is_symlink() {
            return Err(store::storage());
        }
        let token = store::random_id()?;
        store::replace(&backups().join(&token), data)?;
        Some(token)
    } else {
        None
    };
    let save = || -> Result<()> {
        if destination(path)? != path || read(path)?.as_deref() != before {
            return Err(changed());
        }
        if before.is_some() {
            tmp.persist(path).map_err(|_| problem())?;
        } else {
            tmp.persist_noclobber(path).map_err(|_| changed())?;
        }
        if let Ok(dir) = fs::File::open(dir) {
            let _ = dir.sync_all();
        }
        Ok(())
    };
    if let Err(e) = save() {
        if let Some(token) = backup {
            discard_backup(&token);
        }
        return Err(e);
    }
    if let Some((tool, summary)) = note {
        let kind = if backup.is_some() {
            "file_replaced"
        } else {
            "file_created"
        };
        let details = json!({
            "tool":tool, "path":path,
            "before":before.map(store::hash), "after":store::hash(after),
            "backup":backup, "backup_bytes":before.map(<[u8]>::len)
        });
        if undo::record(kind, summary, details).is_err() {
            if let Some(token) = backup {
                discard_backup(&token);
            }
            return Err(Fault::failed(
                "Saved the document, but could not record undo. Review the file before making more changes.",
            ));
        }
    }
    Ok(())
}
pub(super) fn restore(entry: &Value) -> Result<String> {
    let _lock = EDIT.lock().map_err(|_| store::storage())?;
    let details = &entry["data"];
    let path = destination(Path::new(details["path"].as_str().ok_or_else(changed)?))?;
    let now = read(&path)?.ok_or_else(changed)?;
    if details["after"] != store::hash(&now) {
        return Err(changed());
    }
    match entry["kind"].as_str() {
        Some("file_created") => fs::remove_file(&path).map_err(|_| problem())?,
        Some("file_replaced") => {
            let token = details["backup"]
                .as_str()
                .filter(|s| backup_name(s))
                .ok_or_else(changed)?;
            if backups().is_symlink() {
                return Err(changed());
            }
            let old = store::bytes(&backups().join(token), BACKUP_LIMIT)
                .map_err(|_| changed())?
                .ok_or_else(changed)?;
            if details["before"] != store::hash(&old) {
                return Err(changed());
            }
            commit(&path, Some(&now), &old, None)?;
            discard_backup(token);
        }
        _ => return Err(changed()),
    }
    Ok(format!("Undid the change to {}.", path.display()))
}
