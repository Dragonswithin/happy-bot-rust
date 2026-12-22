//! Trash tools: move something to the trash, list what is there, put it back.
//!
//! Port of `trash_path` (Happy Bot KDE `tools/files.py`), `list_trash` and
//! `restore_from_trash` (`tools/documents.py`) and the trash reversal of
//! `tools/undo.py`. The trash itself belongs to the system: `trash/desktop.rs`
//! uses the freedesktop trash on Linux, and `trash/recycle_bin.rs` the Recycle
//! Bin on Windows. Both offer `put`, `list` and `restore`. Trashing is always
//! `danger`, a missing item is refused before approval, and every trashing is
//! journalled so that `reversal` can put the item back. Nothing here deletes
//! for good.
use super::{
    Fault, Result, Value,
    gate::{self, Assessment},
    paths, required,
};
use crate::session::undo;
use serde_json::json;
use std::path::Path;

#[cfg(target_os = "linux")]
#[path = "trash/desktop.rs"]
mod bin;
#[cfg(windows)]
#[path = "trash/recycle_bin.rs"]
mod bin;
pub(super) use bin::{NAME, put, restore};

pub(super) const NAMES: &[&str] = &["trash_path", "list_trash", "restore_from_trash"];

fn missing(original: &Path) -> Fault {
    Fault::missing(format!(
        "{} is not in the {NAME}. Use list_trash to see what is.",
        original.display()
    ))
}
fn occupied(original: &Path) -> Fault {
    Fault::new(
        "conflict",
        format!(
            "something is already at {}; it was not restored",
            original.display()
        ),
    )
}

pub(super) fn assess(ws: &str, args: &Value) -> Result<Assessment> {
    let path = paths::path(ws, required(args, "path")?)?;
    if !paths::present(&path) {
        return Err(Fault::missing(format!(
            "{} does not exist. Check the folder with list_directory or search for the file.",
            path.display()
        )));
    }
    Ok(Assessment::danger(format!("moves it to the {NAME}")))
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
            let done = format!("Moved {} to the {NAME}", path.display());
            undo::record("trashed", &done, json!({"tool":"trash_path","path":path}))
                .map_err(|_| Fault::failed(format!("Moved it to the {NAME}, but could not record undo. It can be restored from the {NAME}.")))?;
            Ok(format!("{done}. It can be restored from there."))
        }
        "list_trash" => bin::list(args).await,
        _ => {
            let original = paths::path(ws, required(args, "original_path")?)?;
            restore(&original).await?;
            Ok(format!("Restored {}.", original.display()))
        }
    }
}
