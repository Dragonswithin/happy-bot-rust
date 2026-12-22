//! Move, rename or copy one file or folder (`move_path`, `copy_path`), shared with `renames`.
//!
//! Port of `classify_transfer`, `_transfer` and the move prechecks of Happy Bot
//! KDE `tools/files.py`. `assess` refuses a missing source and a move into a
//! trash folder (`TRASH_BY_MOVE`: that would delete without the record the
//! trash needs) before approval, and makes a call `danger` when the source or
//! landing place is a system path, when `overwrite` would replace something
//! existing, or when it is the second single move of a request (the
//! reference's `permissions.repeated_move`; `rename_paths` previews a list).
//! The landing place is the destination itself, or inside it when it is an
//! existing folder. `relocate` re-checks private stores for whole trees, the
//! landing identity seen at assessment, an existing item without `overwrite`
//! and a folder moved into itself, then performs the change with `transfer`
//! and journals `moved` or `copied` for `reversal`.
use super::reversal;
use super::{
    Fault, Result, Value,
    gate::{self, Assessment, State},
    paths, required, transfer,
};
use happy_bot_platform::disk;
use serde_json::json;
use std::path::Path;

pub(super) const NAMES: &[&str] = &["move_path", "copy_path"];

pub(super) const TRASH_BY_MOVE: &str = "is inside the trash. Moving something there deletes it without the record that lets it be restored. Use trash_path, which asks the user first.";

pub(super) fn assess(ws: &str, name: &str, args: &Value, moves: usize) -> Result<Assessment> {
    let moving = name == "move_path";
    let source = paths::path(ws, required(args, "source")?)?;
    let destination = paths::path(ws, required(args, "destination")?)?;
    if !paths::present(&source) {
        return Err(Fault::missing(format!(
            "{} does not exist. Check the folder with list_directory or search for the file.",
            source.display()
        )));
    }
    let landing = paths::landing(&source, &destination);
    if moving && paths::in_trash(&landing) {
        return Err(Fault::invalid(format!(
            "{} {TRASH_BY_MOVE}",
            landing.display()
        )));
    }
    let found = paths::identity(&landing).filter(|_| !paths::recased(&source, &landing));
    let state = State::Landing(landing.clone(), found);
    let candidates: &[&Path] = if moving {
        &[&landing, &source]
    } else {
        &[&landing]
    };
    if let Some(reason) = candidates.iter().find_map(|p| paths::system_reason(p)) {
        return Ok(Assessment::danger(reason).with(state));
    }
    if args["overwrite"] == true && found.is_some() && landing != source {
        let kind = if landing.is_dir() { "folder" } else { "file" };
        return Ok(Assessment::danger(format!(
            "replaces the existing {kind} {}",
            landing.display()
        ))
        .with(state));
    }
    if moving && moves > 0 {
        return Ok(Assessment::danger(format!(
            "would be move number {} in this request; rename_paths shows the whole list first",
            moves + 1
        ))
        .with(state));
    }
    Ok(Assessment::new("change").with(state))
}
/// Port of `files._transfer`, shared with `renames`.
pub(super) fn relocate(
    source: &Path,
    landing: &Path,
    overwrite: bool,
    moving: bool,
    assessed: Option<State>,
) -> Result<String> {
    paths::checked(source, source.is_dir())?;
    paths::checked(landing, landing.is_dir())?;
    if !paths::present(source) {
        return Err(Fault::missing(format!(
            "{} does not exist",
            source.display()
        )));
    }
    if landing == source {
        return Err(Fault::invalid("the source and destination are the same"));
    }
    if moving && paths::in_trash(landing) {
        return Err(Fault::invalid(format!(
            "{} {TRASH_BY_MOVE}",
            landing.display()
        )));
    }
    let expected = match assessed {
        Some(State::Landing(seen, found)) if seen == landing => found,
        Some(State::Landing(..)) => {
            return Err(Fault::new(
                "conflict",
                "The destination changed after it was checked.",
            ));
        }
        _ => paths::identity(landing).filter(|_| !paths::recased(source, landing)),
    };
    let replaced = expected.is_some();
    if replaced && !overwrite {
        return Err(Fault::invalid(format!(
            "{} already exists. Pass overwrite=true to replace it.",
            landing.display()
        )));
    }
    if source.is_dir()
        && !paths::recased(source, landing)
        && disk::within(&paths::resolved(landing), &paths::resolved(source))
    {
        return Err(Fault::invalid(
            "Choose a destination outside the source folder.",
        ));
    }
    transfer::transfer(source, landing, expected, moving)
        .map_err(|e| transfer::failure(moving, source, e))?;
    let (src, dst) = (source.display(), landing.display());
    let journal = if moving {
        reversal::record(
            "moved",
            &format!("Moved {src} to {dst}"),
            json!({"tool":"move_path","source":source,"landing":landing,"replaced":replaced}),
            landing,
        )
    } else {
        reversal::record(
            "copied",
            &format!("Copied {src} to {dst}"),
            json!({"tool":"copy_path","copy":landing,"replaced":replaced}),
            landing,
        )
    };
    journal
        .map_err(|_| Fault::failed("The change was made, but could not be recorded for undo."))?;
    Ok(format!(
        "{} {src} to {dst}.",
        if moving { "Moved" } else { "Copied" }
    ))
}
pub(super) async fn run(ws: &str, name: &str, args: &Value) -> Result<String> {
    let (ws, moving, args) = (ws.to_owned(), name == "move_path", args.clone());
    let assessed = gate::assessed();
    gate::commit(move || {
        let source = paths::path(&ws, required(&args, "source")?)?;
        let destination = paths::path(&ws, required(&args, "destination")?)?;
        let landing = paths::landing(&source, &destination);
        relocate(
            &source,
            &landing,
            args["overwrite"] == true,
            moving,
            assessed,
        )
    })
    .await
}
