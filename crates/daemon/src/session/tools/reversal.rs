//! Reverse journalled changes to files, documents and tasks.
//!
//! Port of the file reversals of Happy Bot KDE `tools/undo.py`. `undo` answers
//! `undo_change` for the entries it owns, on every system; `controls` knows
//! the rest. The changes of the file tools have one of `KINDS`:
//! a move is moved back unless something now occupies the old place; a copy
//! or a new archive, conversion or edited picture (`output_created`) goes to
//! the trash; an append is cut back to the previous length only when
//! the file still ends with exactly the added bytes; created folders are
//! removed while they are empty, up to the topmost one created; a trashed item
//! is restored from the trash. New and replaced files (`file_created`,
//! `file_replaced`) keep their hash-checked reversal in `documents::restore`.
//! Reversals do not add journal entries, so undoing twice steps further back.
//! `tools::dispatch` already makes reversals that remove data `danger`.
//! An owner that keeps the list of its files elsewhere, such as the pictures a
//! phone sent in one run (`phone::once`), notes each with `print` and takes it
//! away again with `discard`, under the same check as a copy made here.
use super::{Fault, Result, Value, gate, json, paths, transfer, trash};
use crate::session::{Session, documents, store, tasks, undo};
use happy_bot_platform::disk;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

/// The journal kinds of the file tools.
const KINDS: &[&str] = &[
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
fn changed() -> Fault {
    Fault::new(
        "conflict",
        "The original item could not be verified. It may have changed or been replaced. Nothing was undone.",
    )
}

// Record both identity and contents. Permission-only changes are allowed.
// Traverse in a stable order without following links, with one reusable
// buffer regardless of file size. An unreadable item cannot be safely undone.
fn fingerprint(root: &Path) -> Result<String> {
    let mut pending = vec![root.to_owned()];
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    while let Some(item) = pending.pop() {
        let stamp = paths::stamp(&item).ok_or_else(changed)?;
        let meta = item.symlink_metadata().map_err(|_| changed())?;
        let name = item
            .strip_prefix(root)
            .map_err(|_| changed())?
            .as_os_str()
            .as_encoded_bytes();
        hash.update(name.len().to_le_bytes());
        hash.update(name);
        let facts = disk::facts_at(&item).map_err(|_| changed())?;
        hash.update(facts.volume.to_le_bytes());
        hash.update((facts.file as u64).to_le_bytes());
        // Only some Windows volumes number files beyond 64 bits. Leaving the
        // rest out keeps earlier records valid.
        if let Some(high) = Some(facts.file >> 64).filter(|&n| n != 0) {
            hash.update(high.to_le_bytes());
        }
        if let Ok(created) = meta.created()
            && let Ok(t) = created.duration_since(std::time::UNIX_EPOCH)
        {
            hash.update(t.as_nanos().to_le_bytes());
        }
        if meta.is_dir() {
            hash.update(b"d");
            let start = pending.len();
            for child in fs::read_dir(&item).map_err(|_| changed())? {
                pending.push(child.map_err(|_| changed())?.path());
            }
            pending[start..].sort_unstable();
        } else if meta.is_symlink() {
            hash.update(b"l");
            let link = fs::read_link(&item).map_err(|_| changed())?;
            hash.update(link.as_os_str().len().to_le_bytes());
            hash.update(link.as_os_str().as_encoded_bytes());
        } else if meta.is_file() {
            hash.update(b"f");
            hash.update(meta.len().to_le_bytes());
            let mut file = disk::open_plain(fs::OpenOptions::new().read(true), &item)
                .map_err(|_| changed())?;
            let mut left = meta.len();
            while left > 0 {
                let n = left.min(buffer.len() as u64) as usize;
                file.read_exact(&mut buffer[..n]).map_err(|_| changed())?;
                hash.update(&buffer[..n]);
                left -= n as u64;
            }
        } else {
            return Err(changed());
        }
        if paths::stamp(&item) != Some(stamp) {
            return Err(changed());
        }
    }
    Ok(store::hex(&hash.finalize()))
}

/// Adds a change of `item` to the journal, with what is needed to check it before undoing.
pub(in crate::session) fn record(
    kind: &str,
    summary: &str,
    mut data: Value,
    item: &Path,
) -> Result<()> {
    data["fingerprint"] = fingerprint(item)?.into();
    undo::record(kind, summary, data)
}

/// What `record` notes about `item`, for a change whose files are listed elsewhere.
#[cfg(target_os = "linux")]
pub(in crate::session) fn print(item: &Path) -> Result<String> {
    fingerprint(item)
}
fn verify(data: &Value, item: &Path) -> Result<()> {
    if data["fingerprint"] != fingerprint(item)? {
        return Err(changed());
    }
    Ok(())
}
/// Moves something that was made to the trash, when it is still exactly what `print`
/// described. `not_found` says that it is gone and `conflict` that it changed.
pub(in crate::session) async fn discard(made: PathBuf, print: Value) -> Result<PathBuf> {
    if !paths::present(&made) {
        return Err(Fault::missing(format!(
            "{} no longer exists, so there is nothing to remove",
            made.display()
        )));
    }
    let made = gate::work(move || {
        paths::checked(&made, made.is_dir())?;
        verify(&json!({"fingerprint":print}), &made)?;
        Ok(made)
    })
    .await?;
    trash::put(&made).await?;
    Ok(made)
}
fn moved_back(data: &Value) -> Result<String> {
    let (source, landing) = (path(data, "source")?, path(data, "landing")?);
    let (s, l) = (source.display(), landing.display());
    if !paths::present(&landing) {
        return Err(Fault::missing(format!(
            "{l} is no longer there, so it cannot be moved back"
        )));
    }
    if paths::present(&source) && !paths::recased(&landing, &source) {
        return Err(Fault::new(
            "conflict",
            format!("something is now at {s}, so {l} was not moved back"),
        ));
    }
    paths::checked(&source, true)?;
    paths::checked(&landing, true)?;
    verify(data, &landing)?;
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
    verify(data, &file)?;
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
        && data["tail"] == crate::session::store::hash(&tail);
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
    if !disk::within(&folder, &topmost) {
        return Err(Fault::invalid("This change has no recorded location."));
    }
    verify(data, &topmost)?;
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
/// Undo a change to a file, document or task and mark it as undone. `None` for
/// a change of another kind.
pub(in crate::session) async fn undo(s: &Session, entry: &Value) -> Option<Result<String>> {
    let tool = entry["data"]["tool"].as_str();
    match entry["kind"].as_str()? {
        "file_created" | "file_replaced" => Some(match tool {
            Some(tool) => document(s, entry, tool),
            None => Err(Fault::invalid("Unknown change.")),
        }),
        kind if KINDS.contains(&kind) => Some(if allowed(s, tool.unwrap_or("move_path")) {
            match reverse(entry).await {
                Ok(done) => undo::mark(&entry["id"]).map(|()| done),
                refused => refused,
            }
        } else {
            Err(switched_off())
        }),
        _ => None,
    }
}
fn allowed(s: &Session, tool: &str) -> bool {
    super::enabled(&s.settings().value, tool)
}
fn switched_off() -> Fault {
    Fault::denied("This tool is switched off.")
}
fn document(s: &Session, entry: &Value, tool: &str) -> Result<String> {
    if !allowed(s, tool) {
        return Err(switched_off());
    }
    let done = documents::restore(entry)?;
    undo::mark(&entry["id"])?;
    if tool.ends_with("_todo") {
        let warning = tasks::resync(s).unwrap_or_else(|e| e.message);
        if !warning.is_empty() {
            return Ok(format!("{done}\n{warning}"));
        }
    }
    Ok(done)
}
/// Reverse one journal entry of a kind in `KINDS`.
async fn reverse(entry: &Value) -> Result<String> {
    let data = entry["data"].clone();
    match entry["kind"].as_str() {
        Some("moved") => gate::commit(move || moved_back(&data)).await,
        Some("file_appended") => gate::commit(move || appended(&data)).await,
        Some("folder_created") => gate::commit(move || folders(&data)).await,
        Some("copied" | "output_created") => {
            let copy = discard(path(&data, "copy")?, data["fingerprint"].clone()).await?;
            Ok(format!("Moved {} to the {}.", copy.display(), trash::NAME))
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
            Ok(format!(
                "Restored {} from the {}.",
                original.display(),
                trash::NAME
            ))
        }
        _ => Err(Fault::invalid("That change cannot be undone here.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn replacement_nested_edits_and_old_path_only_entries_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let tree = dir.path().join("copied");
        fs::create_dir(&tree).unwrap();
        let file = tree.join("note");
        fs::write(&file, "same").unwrap();
        let data = json!({"fingerprint":fingerprint(&tree).unwrap()});
        let leaf = json!({"fingerprint":fingerprint(&file).unwrap()});
        verify(&data, &tree).unwrap();
        assert!(verify(&json!({}), &tree).is_err());
        fs::write(&file, "edit").unwrap();
        assert!(verify(&data, &tree).is_err());
        fs::rename(&file, dir.path().join("original")).unwrap();
        fs::write(&file, "same").unwrap();
        assert!(verify(&leaf, &file).is_err());
        assert!(verify(&data, &tree).is_err());
        let moved = json!({"landing":file,"source":dir.path().join("old"),"fingerprint":leaf["fingerprint"]});
        assert_eq!(moved_back(&moved).unwrap_err().code, "conflict");
        assert_eq!(fs::read(&file).unwrap(), b"same");
    }

    #[test]
    fn appends_and_folders_are_reversed_only_when_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("log.txt");
        fs::write(&file, "one\ntwo\n").unwrap();
        let data = json!({"path":file,"size":4,"added":4,"tail":crate::session::store::hash(b"two\n"),"fingerprint":fingerprint(&file).unwrap()});
        appended(&data).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "one\n");
        fs::write(&file, "one\nTWO\n").unwrap();
        assert!(appended(&data).is_err());
        let top = dir.path().join("a");
        fs::create_dir_all(top.join("b/c")).unwrap();
        let data =
            json!({"path":top.join("b/c"),"topmost":top,"fingerprint":fingerprint(&top).unwrap()});
        fs::write(top.join("b/keep"), "x").unwrap();
        assert!(folders(&data).is_err());
        assert!(top.join("b/c").is_dir());
        fs::remove_file(top.join("b/keep")).unwrap();
        folders(&data).unwrap();
        assert!(!top.exists());
    }
}
