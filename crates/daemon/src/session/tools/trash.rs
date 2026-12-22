//! The desktop trash: move to it, list it, restore from it, and undo a trashing.
//!
//! Port of `trash_path` (Happy Bot KDE `tools/files.py`), `list_trash` and
//! `restore_from_trash` (`tools/documents.py`) and the trash reversal of
//! `tools/undo.py`. Trashing and restoring go through `gio trash`, so the
//! freedesktop metadata that lets the desktop restore an item is written; a
//! missing `gio` is reported as unavailable. Trashing is always `danger` and
//! a missing item is refused before approval. When gio cannot list the trash,
//! `list_trash` reads the freedesktop `info/*.trashinfo` metadata of the home
//! trash and of each mounted volume's `.Trash-UID` (and a sticky `.Trash/UID`)
//! without following links or changing the drive. When gio can list but not
//! restore (no gvfs), an item in the home trash is moved back by hand.
//!
//! Blocking: subprocesses are awaited with a timeout; metadata reads are small
//! and run on the blocking pool.
use super::{
    Fault, Result, Value,
    gate::{self, Assessment},
    paths, required,
};
use crate::session::{platform, undo};
use serde_json::json;
use std::{
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
};

pub(super) const NAMES: &[&str] = &["trash_path", "list_trash", "restore_from_trash"];
const MAX_LISTED: usize = 50;

pub(super) fn assess(ws: &str, args: &Value) -> Result<Assessment> {
    let path = paths::path(ws, required(args, "path")?)?;
    if !paths::present(&path) {
        return Err(Fault::missing(format!(
            "{} does not exist. Check the folder with list_directory or search for the file.",
            path.display()
        )));
    }
    Ok(Assessment::danger("moves it to the trash"))
}

/// Move `path` to the trash with gio; the caller has checked it.
pub(super) async fn put(path: &Path) -> Result<()> {
    let out = gate::outcome(
        "gio",
        &["trash".as_ref(), "--".as_ref(), path.as_os_str()],
        60,
    )
    .await
    .map_err(|e| {
        if e.code == "unavailable" {
            Fault::new(
                "unavailable",
                "the 'gio' command is not installed, so the trash cannot be used",
            )
        } else {
            e
        }
    })?;
    if !out.success {
        let text = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        return Err(Fault::failed(if text.is_empty() {
            format!("could not move {} to the trash", path.display())
        } else {
            text
        }));
    }
    Ok(())
}
async fn items() -> Result<Vec<(String, String)>> {
    Ok(gate::checked("gio", &["trash", "--list"], 20)
        .await?
        .lines()
        .filter_map(|line| {
            let (uri, original) = line.split_once('\t').unwrap_or((line, ""));
            (!uri.is_empty()).then(|| (uri.to_owned(), original.to_owned()))
        })
        .collect())
}
fn unescape(field: &str) -> String {
    let mut out = String::new();
    let mut rest = field;
    while let Some(at) = rest.find('\\') {
        out.push_str(&rest[..at]);
        let code = rest
            .get(at + 1..at + 4)
            .filter(|c| c.bytes().all(|b| (b'0'..=b'7').contains(&b)));
        match code.and_then(|c| u8::from_str_radix(c, 8).ok()) {
            Some(byte) => {
                out.push(byte as char);
                rest = &rest[at + 4..];
            }
            None => {
                out.push('\\');
                rest = &rest[at + 1..];
            }
        }
    }
    out + rest
}
fn mounts() -> Vec<PathBuf> {
    let text = fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
    let mut found: Vec<PathBuf> = text
        .lines()
        .filter_map(|line| {
            let (fields, device) = line.split_once(" - ")?;
            device
                .split_whitespace()
                .nth(1)?
                .starts_with("/dev/")
                .then_some(())?;
            Some(PathBuf::from(unescape(fields.split_whitespace().nth(4)?)))
        })
        .collect();
    found.sort();
    found.dedup();
    found
}
fn decode(text: &str) -> String {
    url::form_urlencoded::parse(format!("x={}", text.replace('+', "%2B")).as_bytes())
        .next()
        .map(|(_, v)| v.into_owned())
        .unwrap_or_default()
}
/// Original locations recorded in freedesktop trash folders, read without following links.
fn originals(roots: &[PathBuf], mount: &Path) -> Vec<String> {
    let mut found = vec![];
    for root in roots {
        let info = root.join("info");
        let owned = root
            .symlink_metadata()
            .is_ok_and(|m| m.is_dir() && m.uid() == platform::uid());
        if !owned || info.is_symlink() {
            continue;
        }
        let files = root.join("files");
        if files.symlink_metadata().is_ok_and(|m| m.is_dir())
            && let Ok(list) = fs::read_dir(&files)
        {
            for item in list.flatten() {
                let mut name = item.file_name();
                name.push(".trashinfo");
                if !info.join(name).is_file() {
                    found.push(format!(
                        "{} (trash metadata missing; original location unknown)",
                        item.path().display()
                    ));
                }
            }
        }
        for entry in fs::read_dir(&info).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|e| e != "trashinfo")
                || !entry.file_type().is_ok_and(|t| t.is_file())
            {
                continue;
            }
            let Ok(text) = fs::read(&path) else { continue };
            if let Some(line) = String::from_utf8_lossy(&text)
                .lines()
                .find_map(|l| l.strip_prefix("Path=").map(str::to_owned))
            {
                found.push(mount.join(decode(&line)).display().to_string());
            }
        }
    }
    found
}
fn volume(mount: &Path, home: Option<PathBuf>) -> Vec<String> {
    let uid = platform::uid();
    let mut roots = vec![mount.join(format!(".Trash-{uid}"))];
    let shared = mount.join(".Trash");
    if shared
        .symlink_metadata()
        .is_ok_and(|m| m.is_dir() && m.permissions().mode() & 0o1000 != 0)
    {
        roots.push(shared.join(uid.to_string()));
    }
    roots.extend(home);
    originals(&roots, mount)
}
async fn list(args: &Value) -> Result<String> {
    let drive = args["mount_point"].as_str().unwrap_or("").to_owned();
    let home = paths::resolved(&paths::data_home());
    let (originals, mount) = if !drive.is_empty() {
        let mount = paths::resolved(Path::new(&drive));
        let mounted = gate::work(|| Ok(mounts())).await?;
        if !Path::new(&drive).is_absolute() || !mounted.contains(&mount) {
            return Err(Fault::invalid(format!(
                "Choose the exact mounted drive path: {}",
                mounted
                    .iter()
                    .map(|m| m.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            )));
        }
        let home_mount = mounted
            .iter()
            .filter(|m| home.starts_with(m))
            .max_by_key(|m| m.components().count())
            .cloned();
        let trash = (Some(&mount) == home_mount.as_ref()).then(|| home.join("Trash"));
        let m = mount.clone();
        (
            gate::work(move || Ok(volume(&m, trash))).await?,
            Some(mount),
        )
    } else {
        match items().await {
            Ok(list) => (list.into_iter().map(|(_, o)| o).collect(), None),
            Err(_) => {
                let found = gate::work(move || {
                    let mut found = originals(&[home.join("Trash")], &home);
                    for mount in mounts() {
                        found.extend(volume(&mount, None));
                    }
                    found.sort();
                    found.dedup();
                    Ok(found)
                })
                .await?;
                (found, None)
            }
        }
    };
    let wanted = args["contains"].as_str().unwrap_or("").to_lowercase();
    let shown: Vec<_> = originals
        .iter()
        .filter(|o| o.to_lowercase().contains(&wanted))
        .take(MAX_LISTED * 2)
        .cloned()
        .collect();
    if !shown.is_empty() {
        let listing = shown.join("\n");
        return Ok(match mount {
            Some(mount) => format!(
                "Trash on {}:\n{listing}\nTo clear only this drive, open Trash in Dolphin, choose Details in the View menu, select entries by original location, then delete the selected entries. Empty Trash affects all drives. Entries missing metadata may be invisible in Trash: open their listed parent folder in Dolphin, review the individual entries and select only the intended ones before pressing Shift+Delete. Avoid terminal wildcards and leave the trash folders themselves in place.",
                mount.display()
            ),
            None => listing,
        });
    }
    Ok(if !wanted.is_empty() {
        format!("Nothing in the trash matches '{wanted}'.")
    } else if let Some(mount) = mount {
        format!("No trash entries on {}.", mount.display())
    } else {
        "No trash entries found.".into()
    })
}
fn by_hand(uri: &str, original: &Path) -> bool {
    let name = decode(uri.strip_prefix("trash:///").unwrap_or(""));
    let trash = paths::data_home().join("Trash");
    let stored = trash.join("files").join(&name);
    let info = trash.join("info").join(format!("{name}.trashinfo"));
    if name.is_empty() || name.contains('/') || !paths::present(&stored) || !info.is_file() {
        return false;
    }
    let parent = original.parent().unwrap_or(Path::new("/"));
    fs::create_dir_all(parent).is_ok()
        && super::transfer::transfer(&stored, original, None, true).is_ok()
        && fs::remove_file(info).is_ok()
}
/// Put the newest trashed item that came from `original` back. Shared with undo.
pub(super) async fn restore(original: &Path) -> Result<()> {
    let text = original.display().to_string();
    let uri = items()
        .await?
        .into_iter()
        .filter(|(_, o)| *o == text)
        .map(|(uri, _)| uri)
        .next_back()
        .ok_or_else(|| {
            Fault::missing(format!(
                "{text} is not in the trash. Use list_trash to see what is."
            ))
        })?;
    if paths::present(original) {
        return Err(Fault::new(
            "conflict",
            format!("something is already at {text}; it was not restored"),
        ));
    }
    match gate::checked("gio", &["trash", "--restore", &uri], 60).await {
        Ok(_) => Ok(()),
        Err(e) if e.message.to_lowercase().contains("not supported") => {
            let target = original.to_path_buf();
            if gate::work(move || Ok(by_hand(&uri, &target))).await? {
                Ok(())
            } else {
                Err(e)
            }
        }
        Err(e) => Err(e),
    }
}
pub(super) async fn run(ws: &str, name: &str, args: &Value) -> Result<String> {
    match name {
        "trash_path" => {
            let path = paths::path(ws, required(args, "path")?)?;
            paths::checked(&path, path.is_dir())?;
            if !paths::present(&path) {
                return Err(Fault::missing(format!("{} does not exist", path.display())));
            }
            put(&path).await?;
            undo::record("trashed", &format!("Moved {} to the trash", path.display()), json!({"tool":"trash_path","path":path}))
                .map_err(|_| Fault::failed("Moved it to the trash, but could not record undo. It can be restored from the trash."))?;
            Ok(format!(
                "Moved {} to the trash. It can be restored from there.",
                path.display()
            ))
        }
        "list_trash" => list(args).await,
        _ => {
            let original = paths::path(ws, required(args, "original_path")?)?;
            restore(&original).await?;
            Ok(format!("Restored {}.", original.display()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn freedesktop_metadata_is_read_without_gio() {
        assert_eq!(unescape(r"/media/my\040disk"), "/media/my disk");
        assert_eq!(
            decode("Documents/old%20draft.txt"),
            "Documents/old draft.txt"
        );
        let dir = tempfile::tempdir().unwrap();
        let trash = dir.path().join("Trash");
        fs::create_dir_all(trash.join("info")).unwrap();
        fs::create_dir_all(trash.join("files")).unwrap();
        fs::write(trash.join("files/a.txt"), "x").unwrap();
        fs::write(
            trash.join("info/a.txt.trashinfo"),
            "[Trash Info]\nPath=/home/u/a%20b.txt\nDeletionDate=2026-01-01T00:00:00\n",
        )
        .unwrap();
        fs::write(trash.join("files/orphan"), "x").unwrap();
        let found = originals(&[trash], Path::new("/"));
        assert!(found.contains(&"/home/u/a b.txt".to_owned()));
        assert!(
            found
                .iter()
                .any(|f| f.contains("orphan") && f.contains("metadata missing"))
        );
    }
}
