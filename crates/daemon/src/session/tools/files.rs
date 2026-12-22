//! File tools that change a file or folder in place: write, edit, create folders, permissions.
//!
//! Port of the write, edit and folder tools of Happy Bot KDE `tools/files.py`
//! and the permission tool of `tools/documents.py` (moves and copies are in
//! `moves`). `assess` classifies each call as the reference does: `danger` for
//! replacing an existing file's contents, every passage edit and any target
//! under a system path (`paths::SYSTEM_PATHS`); `change` otherwise; an existing
//! folder is only a `read`. A replacement of a missing file is refused before
//! approval. The file identity captured by `assess` (`gate::State`) must still
//! match when the call runs.
//!
//! Writes: a new file is created exclusively (`O_EXCL`, the user's umask), a
//! replacement goes through `documents::commit` (content compared again at
//! commit, mode kept, a hash-checked backup for undo), and an append writes in
//! place under `flock` and records the added bytes' hash. Moves and copies go
//! through `transfer`. Every successful change is journalled in `undo` with the
//! data `reversal` (or `documents::restore`) needs to put it back. There is no
//! permanent delete; `trash::trash_path` is the deletion route.
use super::{
    Fault, Result, Value,
    gate::{self, Assessment, State},
    paths, required,
};
use crate::session::{documents, store, undo};
use rustix::fs::{FlockOperation, flock};
use serde_json::json;
use std::{
    fs,
    io::{Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};

pub(super) const NAMES: &[&str] = &[
    "write_text_file",
    "edit_text_file",
    "make_directory",
    "set_permissions",
];
const MAX_WRITE_CHARS: usize = 2_000_000;

fn mode(args: &Value) -> Result<&'static str> {
    match args["mode"].as_str() {
        None if args["mode"].is_null() => Ok("create"),
        Some("create") => Ok("create"),
        Some("replace") => Ok("replace"),
        Some("append") => Ok("append"),
        Some("upsert") => Ok("upsert"),
        _ => Err(Fault::invalid(
            "Choose create, replace, append, or upsert as the write mode.",
        )),
    }
}
fn missing_replacement(workspace: &str, path: &Path) -> Fault {
    let reason = format!(
        "Cannot replace {}: it does not exist. No file was created.",
        path.display()
    );
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
    if let Some(name) = name.filter(|_| !workspace.is_empty()) {
        let candidate = Path::new(workspace).join(&name);
        if candidate != path && paths::checked(&candidate, false).is_ok() && candidate.is_file() {
            return Fault::invalid(format!(
                "{reason} The selected project contains {}. If that is the requested file, pass its relative name '{name}'.",
                candidate.display()
            ));
        }
    }
    Fault::invalid(format!(
        "{reason} Use list_directory or search_project to locate the intended file."
    ))
}
fn changed() -> Fault {
    Fault::new(
        "conflict",
        "The file changed after it was checked. Nothing was written.",
    )
}
pub(super) fn assess(ws: &str, name: &str, args: &Value) -> Result<Assessment> {
    match name {
        "write_text_file" | "edit_text_file" => {
            let path = paths::path(ws, required(args, "path")?)?;
            let found = paths::stamp(&path);
            let state = State::Stamp(found);
            if name == "edit_text_file" {
                let (old, new) = (args["old_text"].as_str(), args["new_text"].as_str());
                let reason = match (old, new) {
                    (Some(old), Some(new)) => format!(
                        "Replace this passage:\n{}\nWith:\n{}",
                        old.chars().take(300).collect::<String>(),
                        new.chars().take(300).collect::<String>()
                    ),
                    _ => "edits an existing file".into(),
                };
                return Ok(Assessment::danger(reason).with(state));
            }
            let mode = mode(args)?;
            if mode == "replace" && found.is_none() {
                return Err(missing_replacement(ws, &path));
            }
            let verb = match mode {
                "create" => "Create",
                "replace" => "Replace",
                "append" => "Append to",
                _ => "Write",
            };
            let mut judged = if let Some(reason) = paths::system_reason(&path) {
                Assessment::danger(reason)
            } else if matches!(mode, "replace" | "upsert") && found.is_some() {
                Assessment::danger(format!(
                    "replaces the contents of the existing file {}",
                    path.display()
                ))
            } else {
                Assessment::new("change")
            };
            judged.summary = format!("{verb} {}", path.display());
            Ok(judged.with(state))
        }
        "make_directory" => {
            let path = paths::path(ws, required(args, "path")?)?;
            let existing = paths::identity(&path).filter(|_| path.is_dir());
            if existing.is_some() {
                return Ok(Assessment::new("read")
                    .because(format!("{} is already a folder.", path.display()))
                    .with(State::Folder(existing)));
            }
            Ok(paths::system_reason(&path)
                .map_or_else(|| Assessment::new("change"), Assessment::danger)
                .with(State::Folder(None)))
        }
        _ => {
            let path = paths::path(ws, required(args, "path")?)?;
            Ok(paths::system_reason(&path)
                .map_or_else(|| Assessment::new("change"), Assessment::danger))
        }
    }
}

fn create(path: &Path, content: &str, summary: &str) -> Result<()> {
    let fail =
        |e: std::io::Error| Fault::failed(format!("could not write {}: {e}", path.display()));
    let parent = path.parent().ok_or_else(changed)?;
    fs::create_dir_all(parent).map_err(fail)?;
    let real = documents::destination(path)?;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o666)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK)
        .open(&real)
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                changed()
            } else {
                fail(e)
            }
        })?;
    file.write_all(content.as_bytes()).map_err(fail)?;
    undo::record("file_created", summary, json!({"tool":"write_text_file","path":real,"after":store::hash(content.as_bytes())}))
        .map_err(|_| Fault::failed("Saved the file, but could not record undo. Review the file before making more changes."))
}
fn append(path: &Path, content: &str, expected: Option<paths::Stamp>) -> Result<()> {
    let fail =
        |e: std::io::Error| Fault::failed(format!("could not write {}: {e}", path.display()));
    let mut file = fs::OpenOptions::new()
        .append(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK)
        .open(path)
        .map_err(fail)?;
    flock(&file, FlockOperation::LockExclusive).map_err(|e| fail(e.into()))?;
    if paths::stamp(path) != expected {
        return Err(changed());
    }
    let size = file.metadata().map_err(fail)?.size();
    file.write_all(content.as_bytes()).map_err(fail)?;
    let details = json!({
        "tool":"write_text_file","path":path,"size":size,
        "added":content.len(),"tail":store::hash(content.as_bytes())
    });
    super::reversal::record(
        "file_appended",
        &format!("Appended to {}", path.display()),
        details,
        path,
    )
    .map_err(|_| {
        Fault::failed(
            "Appended, but could not record undo. Review the file before making more changes.",
        )
    })
}
fn replace(path: &Path, content: &str, summary: &str, tool: &str) -> Result<()> {
    let real = documents::destination(path)?;
    let before = documents::read(&real)?.ok_or_else(changed)?;
    documents::commit(
        &real,
        Some(&before),
        content.as_bytes(),
        Some((tool, summary)),
    )
}
/// Port of `files.write_text_file`. `expected` is the destination seen when the call was assessed.
fn write(
    path: &Path,
    args: &Value,
    expected: Option<paths::Stamp>,
    ws: &str,
    tool: &str,
) -> Result<String> {
    let content = args["content"]
        .as_str()
        .ok_or_else(|| Fault::invalid("'content' is required and must be text"))?;
    if content.chars().count() > MAX_WRITE_CHARS {
        return Err(Fault::invalid(
            "the content is too large to write in one call",
        ));
    }
    if path.is_dir() {
        return Err(Fault::invalid(format!("{} is a folder", path.display())));
    }
    let mode = if tool == "edit_text_file" {
        "replace"
    } else {
        mode(args)?
    };
    let existed = expected.is_some();
    if mode == "replace" && !existed {
        return Err(missing_replacement(ws, path));
    }
    if mode == "create" && existed {
        return Err(Fault::invalid(format!(
            "{} already exists. Use mode='replace' to replace it or mode='append' to add to it.",
            path.display()
        )));
    }
    if expected.is_some_and(|s| !s.is_file()) {
        return Err(Fault::invalid("Choose a regular file to write."));
    }
    let _guard = documents::EDIT.lock().map_err(|_| store::storage())?;
    if paths::stamp(path) != expected {
        return Err(changed());
    }
    let action = if !existed {
        create(path, content, &format!("Created {}", path.display()))?;
        "Created"
    } else if mode == "append" {
        append(path, content, expected)?;
        "Appended to"
    } else {
        replace(
            path,
            content,
            &format!("Replaced the contents of {}", path.display()),
            tool,
        )?;
        "Replaced"
    };
    Ok(format!(
        "{action} {} ({} characters).",
        path.display(),
        content.chars().count()
    ))
}
/// Port of `files.edit_text_file`: one exact, unique passage.
fn edit(path: &Path, args: &Value, expected: Option<paths::Stamp>, ws: &str) -> Result<String> {
    if args["mode"].as_str().is_some_and(|m| m != "replace") {
        return Err(Fault::invalid(
            "A passage edit only supports replace. Give old_text and new_text.",
        ));
    }
    let (Some(before), Some(after)) = (
        args["old_text"].as_str().filter(|s| !s.is_empty()),
        args["new_text"].as_str(),
    ) else {
        return Err(Fault::invalid("Give the exact old_text and its new_text."));
    };
    if !expected.is_some_and(|s| s.is_file()) {
        return Err(Fault::invalid("Choose an existing regular text file."));
    }
    let mut raw = Vec::new();
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| Fault::failed("The file could not be read."))?;
    if paths::stamp(path) != expected {
        return Err(Fault::new(
            "conflict",
            "The file changed. Read it again before editing.",
        ));
    }
    file.take((MAX_WRITE_CHARS * 4 + 1) as u64)
        .read_to_end(&mut raw)
        .map_err(|_| Fault::failed("The file could not be read."))?;
    if raw.len() > MAX_WRITE_CHARS * 4 || raw.contains(&0) {
        return Err(Fault::invalid(
            "Choose a UTF-8 text file within the text editing limit.",
        ));
    }
    let text =
        String::from_utf8(raw).map_err(|_| Fault::invalid("This file is not UTF-8 text."))?;
    let mut found = text.match_indices(before);
    let (Some((start, _)), None) = (found.next(), found.next()) else {
        return Err(Fault::invalid(
            "The old text must match exactly once. Read the file and include more surrounding text.",
        ));
    };
    let content = format!("{}{after}{}", &text[..start], &text[start + before.len()..]);
    write(
        path,
        &json!({"content":content}),
        expected,
        ws,
        "edit_text_file",
    )
}
fn make_directory(path: &Path, assessed: Option<State>) -> Result<String> {
    if let Some(State::Folder(Some(seen))) = assessed {
        // Allowed as a read: it must never reach mkdir, even if the name changed hands.
        if paths::identity(path) != Some(seen) || !path.is_dir() {
            return Err(Fault::new(
                "conflict",
                format!(
                    "{} is no longer the existing folder that was checked. Nothing was created.",
                    path.display()
                ),
            ));
        }
        return Ok(format!("{} already exists.", path.display()));
    }
    if path.is_dir() {
        return Ok(format!("{} already exists.", path.display()));
    }
    let mut topmost = path.to_path_buf();
    while let Some(parent) = topmost.parent().filter(|p| !p.exists()) {
        topmost = parent.to_path_buf();
    }
    fs::create_dir_all(path)
        .map_err(|e| Fault::failed(format!("could not create {}: {e}", path.display())))?;
    super::reversal::record(
        "folder_created",
        &format!("Created folder {}", path.display()),
        json!({"tool":"make_directory","path":path,"topmost":topmost}),
        &topmost,
    )
    .map_err(|_| Fault::failed("Created the folder, but could not record undo."))?;
    Ok(format!("Created folder {}.", path.display()))
}
fn permissions(path: &Path, args: &Value) -> Result<String> {
    if !path.exists() {
        return Err(Fault::missing(format!("{} does not exist", path.display())));
    }
    let wanted = required(args, "mode")?;
    let mode = match wanted {
        "private" => "600",
        "shared" => "644",
        "executable" => "755",
        "read-only" => "444",
        other => other,
    };
    if mode.len() != 3 || !mode.bytes().all(|b| (b'0'..=b'7').contains(&b)) {
        return Err(Fault::invalid(
            "'mode' must be private, shared, executable, read-only or an octal mode like 640",
        ));
    }
    let meta = path
        .metadata()
        .map_err(|_| Fault::failed("Cannot read the file's permissions."))?;
    if meta.uid() != crate::session::platform::uid() {
        return Err(Fault::denied(format!(
            "{} belongs to another user; its permissions are not changed here",
            path.display()
        )));
    }
    let previous = format!("{:o}", meta.mode() & 0o777);
    let bits = u32::from_str_radix(mode, 8).unwrap_or(0o600);
    fs::set_permissions(path, fs::Permissions::from_mode(bits))
        .map_err(|e| Fault::failed(format!("could not change {}: {e}", path.display())))?;
    Ok(format!(
        "{} permissions changed from {previous} to {mode}.",
        path.display()
    ))
}

pub(super) async fn run(ws: &str, name: &str, args: &Value) -> Result<String> {
    let (ws, name, args) = (ws.to_owned(), name.to_owned(), args.clone());
    let assessed = gate::assessed();
    gate::commit(move || {
        let ws = ws.as_str();
        let path: PathBuf = paths::path(ws, required(&args, "path")?)?;
        let expected = match &assessed {
            Some(State::Stamp(seen)) => *seen,
            _ => paths::stamp(&path),
        };
        match name.as_str() {
            "write_text_file" => write(&path, &args, expected, ws, "write_text_file"),
            "edit_text_file" => edit(&path, &args, expected, ws),
            "make_directory" => make_directory(&path, assessed),
            _ => permissions(&path, &args),
        }
    })
    .await
}
