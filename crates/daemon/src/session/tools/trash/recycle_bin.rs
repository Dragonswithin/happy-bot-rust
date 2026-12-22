//! The Recycle Bin, as the trash tools use it on Windows.
//!
//! `desktop.rs` offers the same functions on Linux, and `trash` calls the one of
//! this system. The work is in `happy_bot_platform::recycle`: it refuses what
//! Windows would delete for good, and restores without replacing anything.
//! Everything runs on the blocking pool, and a change is finished once begun.
use super::{Fault, Result, Value, gate, missing, occupied, paths};
use happy_bot_platform::recycle;
use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
};

/// What people call it here.
pub(in crate::session::tools) const NAME: &str = "Recycle Bin";
const MAX_LISTED: usize = 100;

/// Move `path` to the Recycle Bin; the caller has checked it.
pub(in crate::session::tools) async fn put(path: &Path) -> Result<()> {
    let path = path.to_owned();
    gate::commit(move || {
        recycle::put(&path).map_err(|e| {
            Fault::failed(format!(
                "could not move {} to the Recycle Bin: {e}",
                path.display()
            ))
        })
    })
    .await
}
/// Where the items came from, the latest first.
pub(super) async fn list(args: &Value) -> Result<String> {
    let drive = args["mount_point"].as_str().unwrap_or("").trim().to_owned();
    let wanted = args["contains"].as_str().unwrap_or("").to_lowercase();
    gate::work(move || {
        let root = (!drive.is_empty())
            .then(|| paths::absolute("", &format!("{}\\", drive.trim_end_matches(['\\', '/']))))
            .transpose()?;
        if root.as_ref().is_some_and(|root| root.parent().is_some()) {
            return Err(Fault::invalid(r"Choose a drive, such as D:\"));
        }
        Ok(shown(
            recycle::list(root.as_deref())
                .into_iter()
                .map(|i| i.original),
            &wanted,
        ))
    })
    .await
}
fn shown(items: impl DoubleEndedIterator<Item = PathBuf>, wanted: &str) -> String {
    let found: Vec<_> = items
        .rev()
        .map(|path| path.display().to_string())
        .filter(|path| path.to_lowercase().contains(wanted))
        .collect();
    if found.is_empty() {
        return if wanted.is_empty() {
            "The Recycle Bin is empty.".into()
        } else {
            format!("Nothing in the Recycle Bin matches '{wanted}'.")
        };
    }
    let mut lines: Vec<_> = found.iter().take(MAX_LISTED).cloned().collect();
    if found.len() > MAX_LISTED {
        lines.push(format!("[{} more]", found.len() - MAX_LISTED));
    }
    lines.join("\n")
}
/// Put the newest item that came from `original` back.
pub(in crate::session::tools) async fn restore(original: &Path) -> Result<()> {
    let original = original.to_owned();
    gate::commit(move || {
        if paths::present(&original) {
            return Err(occupied(&original));
        }
        match recycle::restore(&original) {
            Ok(true) => Ok(()),
            Ok(false) => Err(missing(&original)),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => Err(occupied(&original)),
            Err(e) => Err(Fault::failed(format!(
                "could not restore {}: {e}",
                original.display()
            ))),
        }
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_latest_items_come_first_and_are_filtered() {
        let items = || [r"C:\old.txt", r"C:\Notes\New.txt"].map(PathBuf::from);
        assert_eq!(
            shown(items().into_iter(), ""),
            "C:\\Notes\\New.txt\nC:\\old.txt"
        );
        assert_eq!(shown(items().into_iter(), "new"), r"C:\Notes\New.txt");
        assert!(shown(items().into_iter(), "x y").starts_with("Nothing"));
        assert_eq!(
            shown(Vec::new().into_iter(), ""),
            "The Recycle Bin is empty."
        );
    }
}
