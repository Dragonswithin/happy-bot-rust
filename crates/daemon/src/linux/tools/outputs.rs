//! New output files: existing inputs, free output names, staged publication and undo records.
//!
//! The reference's `_existing`, `_new_output`, `_created` and
//! `file_transfer.new_output` (Happy Bot KDE `tools/documents.py`), shared by
//! `archives`, `conversions` and `inspect`. An input must exist and pass the
//! private-store check. An output must not be a system location or exist; its
//! parent folders are created. `staged` lets a writer fill a private staging
//! name beside the target and publishes it with `transfer::publish_new` only if
//! the name is still free, removing the staging folder either way. `created`
//! journals the output as `output_created`, which `reversal` moves to the trash.
use super::reversal;
use super::{Fault, Result, paths, transfer};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
};

/// An existing input path (the reference's `_existing`).
pub(super) fn existing(ws: &str, raw: &str) -> Result<PathBuf> {
    let path = paths::path(ws, raw)?;
    if !path.exists() {
        return Err(Fault::missing(format!("{} does not exist", path.display())));
    }
    Ok(path)
}
/// A new output path: not a system location, nothing there, parent folders created.
pub(super) fn new_output(path: &Path) -> Result<()> {
    if let Some(reason) = paths::system_reason(path) {
        return Err(Fault::denied(reason));
    }
    if paths::present(path) {
        return Err(Fault::invalid(format!(
            "{} already exists; choose another name (nothing is replaced)",
            path.display()
        )));
    }
    fs::create_dir_all(path.parent().unwrap_or(Path::new("/")))
        .map_err(|e| Fault::failed(format!("could not create {}: {e}", path.display())))
}
/// Journal a new output so undo moves it to the trash.
pub(super) fn created(tool: &str, path: &Path, what: &str) -> Result<String> {
    reversal::record(
        "output_created",
        &format!("Created {}", path.display()),
        json!({"tool":tool,"copy":path}),
        path,
    )
    .map_err(|_| Fault::failed("Created the output, but could not record undo."))?;
    Ok(format!("{what} {}.", path.display()))
}
/// Stage an output beside `target`, publish it under the still-free name, clean up either way.
pub(super) fn staged(target: &Path, make: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    let parent = target.parent().unwrap_or(Path::new("/"));
    let room = transfer::staging(parent, ".happy-bot-output-")
        .map_err(|e| Fault::failed(format!("could not prepare {}: {e}", target.display())))?;
    let pending = room.join(target.file_name().unwrap_or_default());
    let result = make(&pending).and_then(|()| transfer::publish_new(&pending, target));
    let _ = fs::remove_dir_all(&room);
    result
}
