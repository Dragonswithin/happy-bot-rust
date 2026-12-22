//! Locations of the smaller feature stores, moved before the daemon starts.
//!
//! The kinds and their anchors (paths under the data root) belong to
//! `platform::locations`. A moved store keeps its name: its anchor becomes a
//! symlink to `<folder>/HappyBotData-<uid>/<kind>/<name>`, a private directory
//! owned by the user, so saved paths and unit files keep working. Single files
//! (SQLite databases with sidecars, JSON state) are first gathered into
//! `.feature-files/<kind>/`, which then moves like any directory.
//!
//! `schedule` records a choice in `feature-locations.json` with the identity
//! of the chosen volume. A store that does not exist yet is created at the
//! destination at once. Existing data moves in `apply`, which the daemon runs
//! before it opens any store, so nothing holds the files. Happy Bot's own
//! service units for the kind are stopped for the move and started again.
//!
//! A move is all or nothing per kind. Each anchor is copied beside its
//! destination with `moving::replicate`, checked for identical ownership and modes, and
//! published with one rename or an atomic exchange. Finished anchors of the
//! same kind move back on failure, and the reason is saved as the kind's
//! `error` for the storage screen. `apply` never fails the daemon's start.
//! This mirrors the reference `feature_locations.py`.
use super::{
    Config, Fault, Path, PathBuf, Result, Value, base, checked, drives, existing, free, fs, json,
    moving, platform, store,
};
use platform::locations::{self, FILES, anchors, originals, state_file, target};
use rustix::fs::{CWD, RenameFlags, renameat_with};
use std::{
    os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt, symlink},
    process::Command,
    sync::Mutex,
};

const STAGING: &str = ".happy-bot-move-";

fn fail(message: impl Into<String>) -> Fault {
    Fault::invalid(message)
}
// A single daemon owns this file. Atomic replacement protects readers but
// the complete read/initialize/save transaction must also exclude other writers.
static LOCATIONS: Mutex<()> = Mutex::new(());
type Records = serde_json::Map<String, Value>;

fn unreadable() -> Fault {
    Fault::new(
        "storage",
        "Cannot read feature-locations.json. Check its permissions or restore it from a backup before changing storage. The original file has been kept.",
    )
}
fn records() -> Result<Records> {
    let Some(bytes) =
        store::bytes(&state_file(), locations::STATE_LIMIT).map_err(|_| unreadable())?
    else {
        return Ok(Records::new());
    };
    let records: Records = serde_json::from_slice(&bytes).map_err(|_| unreadable())?;
    // Preserve unknown kinds from other versions. Never try to move them.
    for (_, entry) in records.iter().filter(|(k, _)| locations::known(k)) {
        let fields = entry.as_object().ok_or_else(unreadable)?;
        for key in ["folder", "pending"] {
            if let Some(value) = fields.get(key) {
                let path = value.as_str().ok_or_else(unreadable)?;
                if !path.is_empty() && !Path::new(path).is_absolute() {
                    return Err(unreadable());
                }
            }
        }
        if fields.contains_key("pending") && !entry["filesystem"].is_string() {
            return Err(unreadable());
        }
    }
    Ok(records)
}
fn save(records: &Records) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(records).map_err(|_| store::storage())?;
    if bytes.len() as u64 > locations::STATE_LIMIT {
        return Err(store::storage());
    }
    store::replace(&state_file(), &bytes)
}
fn identity(dir: &Path) -> String {
    drives::mount(&existing(dir).canonicalize().unwrap_or_default()).identity()
}
fn file_kind(kind: &str) -> bool {
    FILES.iter().any(|(k, _)| *k == kind)
}
fn fresh(kind: &str, paths: &[PathBuf]) -> bool {
    !file_kind(kind) && paths.iter().all(|p| !p.exists() && !p.is_symlink())
}

pub(super) fn describe(kind: &str) -> Result {
    let saved = {
        let _guard = LOCATIONS.lock().map_err(|_| store::storage())?;
        records()?
    };
    let entry = saved.get(kind).cloned().unwrap_or_else(|| json!({}));
    let paths = anchors(kind);
    let files = originals(kind);
    let dirs = if files.is_empty() {
        &paths[..]
    } else {
        &paths[..paths.len() - 1]
    };
    let current: Vec<_> = files
        .iter()
        .map(|p| locations::feature_file(kind, p))
        .collect();
    let shown: Vec<PathBuf> = dirs
        .iter()
        .chain(&current)
        .map(|p| p.canonicalize().unwrap_or_else(|_| p.clone()))
        .collect();
    let used = dirs.iter().chain(&current).fold(0u64, |n, p| {
        n.saturating_add(moving::size(
            &p.canonicalize().unwrap_or_else(|_| p.clone()),
        ))
    });
    let folder = entry["folder"].as_str().unwrap_or_default();
    let recommended: Vec<&PathBuf> = dirs.iter().chain(&files).collect();
    Ok(
        json!({"ok":true,"folder":folder,"default_folder":base(),"paths":shown,
        "recommended_paths":recommended,
        "free":free(&if folder.is_empty() {base()} else {PathBuf::from(folder)}),
        "used_bytes":used,"on_startup":!fresh(kind,&paths),"scheduled":entry["pending"],
        "error":entry["error"].as_str().unwrap_or_default(),"move":{"state":"idle"}}),
    )
}

/// A private directory owned by the user, created if missing.
fn private_child(parent: &Path, name: &str) -> Result<PathBuf> {
    let child = parent.join(name);
    match fs::DirBuilder::new().mode(0o700).create(&child) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(_) => return Err(store::storage()),
    }
    let meta = child.symlink_metadata().map_err(|_| store::storage())?;
    if meta.is_symlink()
        || !meta.is_dir()
        || meta.uid() != platform::uid()
        || meta.mode() & 0o077 != 0
    {
        return Err(fail(format!(
            "Choose a location where {name} is a private directory owned by you."
        )));
    }
    Ok(child)
}
fn destination_parent(folder: &str, kind: &str) -> Result<PathBuf> {
    let parent = Path::new(folder);
    store::mkdir(parent).map_err(|_| store::storage())?;
    private_child(
        &private_child(parent, &format!("HappyBotData-{}", platform::uid()))?,
        kind,
    )
}
fn initialize(kind: &str, value: &str, paths: &[PathBuf], saved: &Records) -> Result<()> {
    destination_parent(value, kind)?;
    let mut created = Vec::new();
    let result =
        (|| {
            for path in paths {
                store::mkdir(path.parent().ok_or_else(store::storage)?)
                    .map_err(|_| store::storage())?;
                let dest = target(value, kind, path);
                fs::DirBuilder::new().mode(0o700).create(&dest).map_err(|e| {
                if e.kind() == std::io::ErrorKind::AlreadyExists {
                    fail("A feature folder already exists there. Choose an empty destination.")
                } else {
                    store::storage()
                }
            })?;
                if !locations::valid_target(&dest) || symlink(&dest, path).is_err() {
                    let _ = fs::remove_dir(&dest);
                    return Err(fail(
                        "Could not create the feature folder. Check the location and try again.",
                    ));
                }
                created.push((path, dest));
            }
            save(saved)
        })();
    if result.is_err() {
        for (path, dest) in created.into_iter().rev() {
            // Never unlink a replacement or recursively delete data.
            if fs::read_link(path).is_ok_and(|link| link == dest) && fs::remove_file(path).is_ok() {
                let _ = fs::remove_dir(dest);
            }
        }
    }
    result
}

/// `POST /storage` for a feature kind. `value` is canonical (or empty).
pub(super) fn schedule(kind: &str, value: &str) -> Result {
    let _guard = LOCATIONS.lock().map_err(|_| store::storage())?;
    let mut saved = records()?;
    let entry = saved.entry(kind.to_owned()).or_insert_with(|| json!({}));
    if entry["folder"].as_str().unwrap_or_default() == value {
        if let Some(map) = entry.as_object_mut() {
            for key in ["pending", "error", "filesystem"] {
                map.remove(key);
            }
        }
    } else {
        let dir = if value.is_empty() {
            base()
        } else {
            PathBuf::from(value)
        };
        entry["pending"] = value.into();
        entry["error"] = "".into();
        entry["filesystem"] = identity(&dir).into();
    }
    let first = !value.is_empty()
        && entry.get("pending").is_some()
        && entry["folder"].as_str().unwrap_or_default().is_empty();
    let paths = anchors(kind);
    if first && fresh(kind, &paths) {
        saved.insert(kind.to_owned(), json!({"folder":value}));
        initialize(kind, value, &paths, &saved)?;
        return Ok(
            json!({"state":"done","message":"New files will be saved in the selected location."}),
        );
    }
    save(&saved)?;
    Ok(json!({"state":"done","message":"Storage choice saved."}))
}

fn exchange(a: &Path, b: &Path) -> Result<()> {
    renameat_with(CWD, a, CWD, b, RenameFlags::EXCHANGE)
        .map_err(|_| fail("This system cannot swap two directories in one step, so the store was left where it is."))
}
fn same_owner_and_modes(source: &Path, copy: &Path) -> bool {
    let Ok(old) = source.symlink_metadata() else {
        return false;
    };
    let Ok(new) = copy.symlink_metadata() else {
        return false;
    };
    if (old.uid(), old.gid(), old.mode()) != (new.uid(), new.gid(), new.mode()) {
        return false;
    }
    if old.is_dir() {
        let Ok(items) = fs::read_dir(source) else {
            return false;
        };
        for item in items {
            let Ok(item) = item else { return false };
            if !same_owner_and_modes(&item.path(), &copy.join(item.file_name())) {
                return false;
            }
        }
    }
    true
}
/// Hold the original directory or link until every anchor and the locations
/// file are committed. Rollback exchanges names, without another data copy.
struct Switch {
    alias: PathBuf,
    original: Option<(tempfile::TempDir, PathBuf)>,
    old_target: Option<PathBuf>,
    new_target: Option<PathBuf>,
    committed: bool,
}
impl Switch {
    fn commit(mut self) {
        self.committed = true;
        if let Some(old) = &self.old_target
            && fs::remove_dir_all(old).is_err()
        {
            eprintln!("A previous feature directory could not be removed.");
        }
    }
}
impl Drop for Switch {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        if let Some((dir, path)) = self.original.take() {
            if exchange(&path, &self.alias).is_err() {
                let retained = dir.keep();
                eprintln!(
                    "Could not restore a moved folder. Original retained in {}.",
                    retained.display()
                );
                return;
            }
        } else if fs::remove_file(&self.alias).is_err() {
            return;
        }
        if let Some(new) = &self.new_target {
            let _ = fs::remove_dir_all(new);
        }
    }
}

fn move_directory(alias: &Path, previous: &Path, dest: &Path) -> Result<Option<Switch>> {
    let name = alias.file_name().unwrap_or_default().to_string_lossy();
    if alias.is_symlink()
        && alias.canonicalize().ok().as_deref() == Some(dest)
        && locations::valid_target(dest)
        && fs::read_dir(dest).is_ok()
        && dest != alias
    {
        return Ok(None); // published before an interruption
    }
    if dest == alias && !alias.is_symlink() {
        return Ok(None);
    }
    if alias.is_symlink()
        && (alias.canonicalize().ok().as_deref() != Some(previous) || !previous.is_dir())
    {
        return Err(fail(format!(
            "The original location of {name} has changed or is unavailable."
        )));
    }
    if dest != alias && dest.symlink_metadata().is_ok() {
        return Err(fail(format!(
            "{} already exists. Choose an empty destination.",
            dest.display()
        )));
    }
    store::mkdir(alias.parent().unwrap_or(alias)).map_err(|_| store::storage())?;
    let source = alias.canonicalize().unwrap_or_else(|_| alias.to_path_buf());
    if drives::mount_points()
        .iter()
        .any(|m| m.starts_with(&source))
    {
        return Err(fail(
            "Unmount the nested volume before moving this feature.",
        ));
    }
    if alias.exists() && !alias.is_dir() {
        return Err(fail(format!("{} is not a directory.", alias.display())));
    }
    let parent = dest.parent().ok_or_else(store::storage)?;
    let stage = tempfile::Builder::new()
        .prefix(STAGING)
        .tempdir_in(parent)
        .map_err(|_| store::storage())?;
    let copy = stage.path().join("data");
    if source.exists() {
        if free(parent) < moving::size(&source).saturating_add(moving::MARGIN) {
            return Err(fail("There is insufficient space for a complete copy."));
        }
        moving::replicate(&source, &copy).map_err(|e| {
            fail(format!(
                "{name} could not be copied completely, so it was left where it is. {}",
                e.message
            ))
        })?;
        if !same_owner_and_modes(&source, &copy) {
            return Err(fail(
                "This drive cannot preserve the permissions of the feature’s files.",
            ));
        }
    } else {
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&copy)
            .map_err(|_| store::storage())?;
    }
    // The root of a relocated store has stricter requirements than a
    // default directory restored by a backup tool. Keep child modes intact.
    if dest != alias {
        fs::set_permissions(&copy, fs::Permissions::from_mode(0o700))
            .map_err(|_| store::storage())?;
        if !locations::valid_target(&copy) || fs::read_dir(&copy).is_err() {
            return Err(fail(
                "This drive cannot provide a private, readable feature folder.",
            ));
        }
    }
    let old_target = (previous != alias && alias.is_symlink()).then(|| previous.to_owned());
    let original = if dest == alias {
        exchange(&copy, alias)?;
        Some((stage, copy))
    } else {
        let swap = if alias.symlink_metadata().is_ok() {
            let dir = tempfile::tempdir_in(alias.parent().ok_or_else(store::storage)?)
                .map_err(|_| store::storage())?;
            let link = dir.path().join("old");
            symlink(dest, &link).map_err(|_| store::storage())?;
            Some((dir, link))
        } else {
            None
        };
        moving::rename(&copy, dest)?;
        let publish = match &swap {
            Some((_, link)) => exchange(link, alias),
            None => symlink(dest, alias).map_err(|_| store::storage()),
        };
        if let Err(e) = publish {
            let _ = fs::remove_dir_all(dest);
            return Err(e);
        }
        swap
    };
    Ok(Some(Switch {
        alias: alias.to_owned(),
        original,
        old_target,
        new_target: (dest != alias).then(|| dest.to_owned()),
        committed: false,
    }))
}

fn gather_files(kind: &str) -> Result<()> {
    if !file_kind(kind) {
        return Ok(());
    }
    let anchor = base().join(".feature-files").join(kind);
    store::mkdir(&anchor).map_err(|_| store::storage())?;
    for original in originals(kind) {
        let sqlite = original.extension().is_some_and(|e| e == "sqlite");
        let suffixes: &[&str] = if sqlite {
            &["", "-wal", "-shm", "-journal"]
        } else {
            &[""]
        };
        for suffix in suffixes {
            let mut name = original.file_name().unwrap_or_default().to_owned();
            name.push(suffix);
            let src = original.with_file_name(&name);
            let dest = anchor.join(&name);
            if src.exists() {
                if dest.exists() {
                    return Err(fail(format!(
                        "Both copies of {} exist. Resolve the conflict first.",
                        name.to_string_lossy()
                    )));
                }
                moving::rename(&src, &dest)?;
            }
        }
    }
    Ok(())
}
fn return_files(kind: &str) {
    let anchor = base().join(".feature-files").join(kind);
    for original in originals(kind) {
        for suffix in ["", "-wal", "-journal", "-shm"] {
            let mut name = original.file_name().unwrap_or_default().to_owned();
            name.push(suffix);
            let file = anchor.join(&name);
            if file.exists() {
                let _ = store::mkdir(original.parent().unwrap_or(&original));
                let _ = moving::rename(&file, &original.with_file_name(&name));
            }
        }
    }
    let _ = fs::remove_dir(anchor);
}

/// Keep ownership of the stopped list across partial failures.
#[derive(Default)]
struct Paused(Vec<String>);
impl Paused {
    fn quiet(&mut self, kind: &str) -> Result<()> {
        let units: &[&str] = match kind {
            "web" => &["searxng"],
            "calendar" => &["radicale"],
            "photo_service" => &["immich"],
            "home" => &["homeassistant"],
            "software" => &["radicale", "searxng"],
            _ => &[],
        };
        for name in units {
            let unit = format!("happy-bot-{name}.service");
            let path = crate::session::managed::dir().join(&unit);
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            let state = Command::new("systemctl")
                .args(["--user", "is-active", &unit])
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
                .unwrap_or_default();
            match state.as_str() {
                "inactive" | "failed" => continue,
                "active" | "activating" | "reloading" => {}
                other => {
                    return Err(fail(format!(
                        "Could not verify that {unit} is stopped: {other}"
                    )));
                }
            }
            if crate::session::managed::setting(&text, "X-HappyBot") != Some("yes") {
                return Err(fail(format!("{unit} is in use.")));
            }
            let ok = Command::new("systemctl")
                .args(["--user", "stop", &unit])
                .status()
                .is_ok_and(|s| s.success());
            if !ok {
                return Err(fail(format!("Could not stop {unit}.")));
            }
            self.0.push(unit);
        }
        Ok(())
    }

    // Startup can be a dependency of these services. Queue starts without
    // blocking on this daemon's own readiness. Attempt all, even on failure.
    fn resume(&mut self) -> Vec<String> {
        self.0
            .drain(..)
            .rev()
            .filter(|unit| {
                !Command::new("systemctl")
                    .args(["--user", "--no-block", "start", unit])
                    .status()
                    .is_ok_and(|s| s.success())
            })
            .collect()
    }
}
impl Drop for Paused {
    fn drop(&mut self) {
        for unit in self.resume() {
            eprintln!("Could not restart {unit} after a storage move.");
        }
    }
}

fn apply_one(c: &Config, kind: &str, saved: &mut Records, paused: &mut Paused) -> Result<()> {
    let entry = &saved[kind];
    let pending = entry["pending"].as_str().unwrap_or_default();
    let value = checked(c, kind, pending)?["folder"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let previous = entry["folder"].as_str().unwrap_or_default();
    let dir = if value.is_empty() {
        base()
    } else {
        PathBuf::from(&value)
    };
    if Some(identity(&dir).as_str()) != entry["filesystem"].as_str() {
        return Err(fail(
            "The selected drive is unavailable. Reconnect it or choose another location.",
        ));
    }
    if !value.is_empty() {
        destination_parent(&value, kind)?;
    }
    paused.quiet(kind)?;
    gather_files(kind)?;
    let mut changed = Vec::new();
    for alias in anchors(kind) {
        if let Some(switch) = move_directory(
            &alias,
            &target(previous, kind, &alias),
            &target(&value, kind, &alias),
        )? {
            changed.push(switch);
        }
    }
    let mut updated = saved.clone();
    updated[kind] = json!({"folder": value});
    save(&updated)?;
    *saved = updated;
    for change in changed {
        change.commit();
    }
    if value.is_empty() && file_kind(kind) {
        return_files(kind);
    }
    Ok(())
}

/// Keep the original store on failure. Record why when storage is available.
pub(super) fn apply(c: &Config) -> Result<()> {
    let _guard = LOCATIONS.lock().map_err(|_| store::storage())?;
    let mut saved = records()?;
    let kinds: Vec<String> = saved
        .keys()
        .filter(|k| locations::known(k))
        .cloned()
        .collect();
    for kind in kinds {
        if saved[&kind].get("pending").is_none() {
            continue;
        }
        let mut paused = Paused::default();
        let result = apply_one(c, &kind, &mut saved, &mut paused);
        let failed = paused.resume();
        let mut errors = vec![];
        if let Err(e) = result {
            errors.push(e.message);
        }
        if !failed.is_empty() {
            errors.push(format!("Could not restart {}.", failed.join(", ")));
        }
        if !errors.is_empty() {
            saved[&kind]["error"] = errors.join(" ").into();
            save(&saved)?;
        }
    }
    Ok(())
}
