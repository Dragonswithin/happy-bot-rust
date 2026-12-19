//! Reverse journalled file changes made by the file tools.
//!
//! Port of the file reversals of Happy Bot KDE `tools/undo.py`, called by
//! `controls::reverse` for an `undo_change` whose entry has one of `KINDS`:
//! a move is moved back unless something now occupies the old place; a copy
//! or a new archive, conversion or edited picture (`output_created`) goes to
//! the trash; an append is cut back to the previous length only when
//! the file still ends with exactly the added bytes; created folders are
//! removed while they are empty, up to the topmost one created; a trashed item
//! is restored from the trash. New and replaced files (`file_created`,
//! `file_replaced`) keep their hash-checked reversal in `documents::restore`.
//! Reversals do not add journal entries, so undoing twice steps further back.
//! `tools::dispatch` already makes reversals that remove data `danger`.
use super::{Fault, Result, Value, gate, paths, transfer, trash};
use std::{
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

/// The journal kinds reversed here.
pub(in crate::linux) const KINDS: &[&str] = &[
    "moved",
    "copied",
    "output_created",
    "folder_created",
    "trashed",
    "file_appended",
];

fn path(data: &Value, key: &str) -> Result<PathBuf> {
    data[key]
        .as_str()
        .filter(|s| Path::new(s).is_absolute())
        .map(PathBuf::from)
        .ok_or_else(|| Fault::invalid("This change has no recorded location."))
}
fn moved_back(data: &Value) -> Result<String> {
    let (source, landing) = (path(data, "source")?, path(data, "landing")?);
    let (s, l) = (source.display(), landing.display());
    if !paths::present(&landing) {
        return Err(Fault::missing(format!(
            "{l} is no longer there, so it cannot be moved back"
        )));
    }
    if paths::present(&source) {
        return Err(Fault::new(
            "conflict",
            format!("something is now at {s}, so {l} was not moved back"),
        ));
    }
    paths::checked(&source, true)?;
    paths::checked(&landing, true)?;
    transfer::transfer(&landing, &source, None, true)
        .map_err(|e| transfer::failure(true, &landing, e))?;
    let lost = if data["replaced"] == true {
        " The file it had replaced was not kept and cannot be brought back."
    } else {
        ""
    };
    Ok(format!("Moved {l} back to {s}.{lost}"))
}
fn appended(data: &Value) -> Result<String> {
    let file = path(data, "path")?;
    let shown = file.display();
    let (Some(size), Some(added)) = (data["size"].as_u64(), data["added"].as_u64()) else {
        return Err(Fault::invalid("This change has no recorded size."));
    };
    paths::checked(&file, false)?;
    let mut handle = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&file)
        .map_err(|_| Fault::missing(format!("{shown} no longer exists")))?;
    let now = handle.metadata().map(|m| m.len()).unwrap_or(0);
    let mut tail = Vec::new();
    let same = now == size + added
        && handle.seek(SeekFrom::Start(size)).is_ok()
        && handle.by_ref().take(added).read_to_end(&mut tail).is_ok()
        && data["tail"] == crate::linux::store::hash(&tail);
    if !same {
        return Err(Fault::new(
            "conflict",
            format!("{shown} was changed after the addition, so it was left as it is"),
        ));
    }
    handle
        .set_len(size)
        .map_err(|e| Fault::failed(format!("could not shorten {shown}: {e}")))?;
    Ok(format!("Removed what was added to {shown}."))
}
fn folders(data: &Value) -> Result<String> {
    let (folder, topmost) = (path(data, "path")?, path(data, "topmost")?);
    if !folder.is_dir() {
        return Err(Fault::missing(format!(
            "{} no longer exists",
            folder.display()
        )));
    }
    if !folder.starts_with(&topmost) {
        return Err(Fault::invalid("This change has no recorded location."));
    }
    let mut current = folder.as_path();
    loop {
        if fs::read_dir(current).map_or(true, |mut d| d.next().is_some()) {
            return Err(Fault::new(
                "conflict",
                format!(
                    "{} is not empty, so it was left in place",
                    current.display()
                ),
            ));
        }
        fs::remove_dir(current)
            .map_err(|e| Fault::failed(format!("could not remove {}: {e}", current.display())))?;
        match current.parent() {
            Some(parent) if current != topmost => current = parent,
            _ => break,
        }
    }
    Ok(format!("Removed the folder {}.", topmost.display()))
}
/// Reverse one journal entry of a kind in `KINDS`.
pub(in crate::linux) async fn reverse(entry: &Value) -> Result<String> {
    let data = entry["data"].clone();
    match entry["kind"].as_str() {
        Some("moved") => gate::work(move || moved_back(&data)).await,
        Some("file_appended") => gate::work(move || appended(&data)).await,
        Some("folder_created") => gate::work(move || folders(&data)).await,
        Some("copied" | "output_created") => {
            let copy = path(&data, "copy")?;
            if !paths::present(&copy) {
                return Err(Fault::missing(format!(
                    "{} no longer exists, so there is nothing to remove",
                    copy.display()
                )));
            }
            paths::checked(&copy, copy.is_dir())?;
            trash::put(&copy).await?;
            Ok(format!("Moved {} to the trash.", copy.display()))
        }
        Some("trashed") => {
            let original = path(&data, "path")?;
            if paths::present(&original) {
                return Err(Fault::new(
                    "conflict",
                    format!(
                        "something is already at {}, so the trashed item was not restored",
                        original.display()
                    ),
                ));
            }
            trash::restore(&original).await?;
            Ok(format!("Restored {} from the trash.", original.display()))
        }
        _ => Err(Fault::invalid("That change cannot be undone here.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn appends_and_folders_are_reversed_only_when_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("log.txt");
        fs::write(&file, "one\ntwo\n").unwrap();
        let data =
            json!({"path":file,"size":4,"added":4,"tail":crate::linux::store::hash(b"two\n")});
        appended(&data).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "one\n");
        fs::write(&file, "one\nTWO\n").unwrap();
        assert!(appended(&data).is_err());
        let top = dir.path().join("a");
        fs::create_dir_all(top.join("b/c")).unwrap();
        fs::write(top.join("b/keep"), "x").unwrap();
        let data = json!({"path":top.join("b/c"),"topmost":top});
        assert!(folders(&data).is_err());
        assert!(top.join("b").exists() && !top.join("b/c").exists());
        fs::remove_file(top.join("b/keep")).unwrap();
        fs::create_dir(top.join("b/c")).unwrap();
        folders(&data).unwrap();
        assert!(!top.exists());
    }
}
