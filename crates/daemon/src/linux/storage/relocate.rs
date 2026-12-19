//! Background moves of the large downloads to a newly chosen folder.
//!
//! `start` serves `POST /storage` for `models`, `archives`, `pictures` and
//! `large_downloads` (all three, clearing per-category choices). It plans every
//! move from the current settings, refuses overlapping destinations, and runs
//! one `storage` job, which conflicts with local engine setup, tuning, model
//! deletion, engine changes, the picture generator's setup (`pictures`) and
//! weekly update (`picture-update`, which also refuses to start during a
//! move) and offline library downloads (the `library` job, which in turn refuses to
//! start during a move). A models move also waits for active chat turns
//! because the engine must stop.
//!
//! The worker holds the chat and picture helper locks, stops whichever of
//! Happy Bot's own units would lose their files, and moves everything through
//! one `moving::Batch`. Only after every move succeeds does it repoint the
//! helper units, save the new `storage` section and repoint the offline
//! library reader's folder and tool-server argument. Any failure or a
//! cancellation reverses the moves, restores unit text and restarts paused
//! units, so the settings never name a folder that does not hold the data.
//! Old cross-volume copies are deleted last. The job reports `done_bytes`,
//! `total_bytes` and a final message for the settings page.
use super::{
    Fault, Path, PathBuf, Result, Session, Storage, Value, archives, existing, folder, free, json,
    library, moving, raw, selected, store,
};
use crate::linux::{jobs::Work, managed, pictures, process};
use std::sync::Arc;

/// One planned move: what it is and where it goes.
struct Plan {
    from: PathBuf,
    to: PathBuf,
}
/// The settings `storage` section after choosing `value` for `kind`.
fn destination(current: &Storage, kind: &str, value: &str) -> Result<Storage> {
    let mut next = if kind == "large_downloads" {
        Storage::default()
    } else {
        current.clone()
    };
    let value = value.to_owned();
    match kind {
        "large_downloads" => next.large_downloads = value,
        "models" => next.models = Some(value),
        "archives" => next.archives = Some(value),
        "pictures" => next.pictures = Some(value),
        _ => return Err(Fault::invalid("Unknown download location.")),
    }
    Ok(next)
}
fn populated(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|mut d| d.next().is_some())
}
fn plan(current: &super::Config, next: &Storage) -> Result<Vec<Plan>> {
    let roots = ["models", "pictures", "archives"].map(|k| selected(next, k));
    for (i, a) in roots.iter().enumerate() {
        if roots
            .iter()
            .enumerate()
            .any(|(j, b)| i != j && a.starts_with(b))
        {
            return Err(Fault::invalid(
                "Choose a folder outside the other download locations.",
            ));
        }
    }
    let mut moves = vec![];
    if raw(&current.storage, "archives") != raw(next, "archives") {
        let target = selected(next, "archives");
        for file in archives(&library(current)) {
            let name = file.file_name().unwrap_or_default().to_owned();
            moves.push(Plan {
                from: file,
                to: target.join(name),
            })
        }
    }
    for kind in ["models", "pictures"] {
        let from = folder(current, kind);
        if populated(&from) {
            moves.push(Plan {
                from,
                to: selected(next, kind),
            })
        }
    }
    moves.retain(|m| m.from != m.to);
    if moves.iter().any(|m| {
        m.to.starts_with(&m.from)
            || m.to
                .canonicalize()
                .ok()
                .zip(m.from.canonicalize().ok())
                .is_some_and(|(t, f)| t.starts_with(f))
    }) {
        return Err(Fault::invalid(
            "Choose a folder outside the downloads being moved.",
        ));
    }
    Ok(moves)
}

/// Replace a moved root inside a helper unit's paths, leaving other text alone.
/// Both the plain and the `ExecStart` escaping of the path are recognized.
pub(super) fn repoint(text: &str, old: &Path, new: &Path) -> Result<String> {
    let mut out = String::with_capacity(text.len());
    let pairs = [
        (managed::quoted(old, false)?, managed::quoted(new, false)?),
        (managed::quoted(old, true)?, managed::quoted(new, true)?),
    ];
    for line in text.split_inclusive('\n') {
        let mut line = line.to_owned();
        if ["Environment=", "ExecStart=", "WorkingDirectory="]
            .iter()
            .any(|k| line.starts_with(k))
        {
            for (from, to) in &pairs {
                for end in ["/", "\"", "'", " ", "\n"] {
                    line = line.replace(&format!("{from}{end}"), &format!("{to}{end}"));
                }
                if line.ends_with(from.as_str()) {
                    line.truncate(line.len() - from.len());
                    line.push_str(to);
                }
            }
        }
        out.push_str(&line);
    }
    Ok(out)
}

/// A helper unit stopped and rewritten for the move, restorable on failure.
struct Helper {
    name: &'static str,
    original: String,
    running: bool,
    rewritten: bool,
}
async fn active(name: &str) -> bool {
    process::text("systemctl", &["--user", "is-active", name])
        .await
        .is_ok_and(|s| s.trim() == "active")
}
async fn pause(name: &'static str) -> Result<Option<Helper>> {
    let Some(original) = managed::unit(name) else {
        return Ok(None);
    };
    let running = active(name).await;
    if running {
        managed::control("stop", name).await?;
    }
    Ok(Some(Helper {
        name,
        original,
        running,
        rewritten: false,
    }))
}
async fn reload() -> Result<()> {
    process::text("systemctl", &["--user", "daemon-reload"])
        .await
        .map(|_| ())
}
impl Helper {
    async fn point(&mut self, old: &Path, new: &Path) -> Result<()> {
        let text = repoint(&self.original, old, new)?;
        if text != self.original {
            store::replace(&managed::dir().join(self.name), text.as_bytes())?;
            self.rewritten = true;
            reload().await?;
        }
        Ok(())
    }
    async fn restore(&self) {
        if self.rewritten {
            let _ = store::replace(&managed::dir().join(self.name), self.original.as_bytes());
            let _ = reload().await;
        }
        self.resume().await;
    }
    async fn resume(&self) {
        if self.running {
            let _ = managed::control("start", self.name).await;
        }
    }
}

/// Settings edit: the new storage section and the library reader's folder.
fn save(s: &Session, next: &Storage, old_library: &Path, new_library: &Path) -> Result<()> {
    let storage = serde_json::to_value(next).map_err(|_| store::storage())?;
    let (old, new) = (old_library.to_string_lossy(), new_library.to_string_lossy());
    s.profile().change(|doc| {
        doc["storage"] = storage;
        if old == new {
            return Ok(());
        }
        let swap = |list: &mut Value| {
            if let Some(items) = list.as_array_mut() {
                let mut seen = std::collections::BTreeSet::new();
                items.retain_mut(|v| {
                    if v.as_str() == Some(&old) {
                        *v = Value::from(new.as_ref())
                    }
                    seen.insert(v.to_string())
                });
            }
        };
        let listed = doc["library"]["folders"]
            .as_array()
            .is_some_and(|f| f.iter().any(|v| v.as_str() == Some(&old)));
        if listed {
            swap(&mut doc["library"]["folders"]);
            if let Some(server) = doc["library"]["server"].as_str().map(str::to_owned)
                && doc["tool_servers"][&server].is_object()
            {
                swap(&mut doc["tool_servers"][&server]["args"]);
            }
        }
        Ok(())
    })?;
    Ok(())
}

pub(super) fn start(s: Arc<Session>, kind: String, value: String) -> Result {
    let settings = s.settings();
    let current = &settings.value;
    let next = destination(&current.storage, &kind, &value)?;
    let moves = plan(current, &next)?;
    let models = moves.iter().any(|m| m.from == folder(current, "models"));
    if models && s.archive.busy() {
        return Err(Fault::new(
            "busy",
            "Wait for the current chat reply to finish before moving chat models.",
        ));
    }
    let total = moves
        .iter()
        .fold(0u64, |n, m| n.saturating_add(moving::size(&m.from)));
    let work = s
        .jobs
        .start(
            "storage",
            &[
                "starter",
                "tune",
                "delete-model",
                "engine",
                "pictures",
                pictures::UPDATE_JOB,
                "library",
            ],
            json!({"kind":kind,"folder":value,"done_bytes":0,"total_bytes":total,"message":""}),
        )
        .map_err(|_| {
            Fault::invalid(
                "Wait for the current download or setup to finish before changing the folder.",
            )
        })?;
    let mut shown = s.jobs.status("storage");
    shown["state"] = "moving".into();
    let old = settings.clone();
    tokio::spawn(async move {
        let result = run(&s, &old.value, next, &kind, moves, total, &work).await;
        work.finish(
            result.map_err(|e| {
                Fault::new(e.code, format!("The folder was not changed. {}", e.message))
            }),
        );
    });
    Ok(shown)
}

/// Move everything, then repoint helpers and settings. On error the caller
/// restores `helpers`; a returned batch has not been committed yet.
#[allow(clippy::too_many_arguments)]
async fn transfer(
    s: &Arc<Session>,
    next: &Storage,
    moves: Vec<Plan>,
    roots: [(&PathBuf, &PathBuf); 3],
    work: &Work,
    helpers: &mut Vec<Helper>,
) -> Result<moving::Batch> {
    let [
        (old_chat, new_chat),
        (old_pictures, new_pictures),
        (old_library, new_library),
    ] = roots;
    if old_chat != new_chat && moves.iter().any(|m| &m.from == old_chat) {
        helpers.extend(pause(managed::CHAT).await?);
    }
    if old_pictures != new_pictures && moves.iter().any(|m| &m.from == old_pictures) {
        helpers.extend(pause(managed::PICTURES).await?);
    }
    let probe = work.probe();
    let batch = tokio::task::spawn_blocking(move || -> Result<moving::Batch> {
        let crossing = moves
            .iter()
            .filter(|m| !moving::same_volume(&m.from, existing(&m.to)))
            .fold(0u64, |n, m| n.saturating_add(moving::size(&m.from)));
        if let Some(first) = moves.first()
            && crossing > 0
            && free(&first.to) < crossing.saturating_add(moving::MARGIN)
        {
            return Err(Fault::failed(
                "There is not enough free space there for what is already downloaded.",
            ));
        }
        let mut batch = moving::Batch::default();
        for m in &moves {
            if let Err(e) = batch.transfer(&m.from, &m.to, Some(&probe)) {
                // Undo on this thread: reversing a copy can delete a large tree.
                drop(batch);
                return Err(e);
            }
        }
        Ok(batch)
    })
    .await
    .map_err(|_| Fault::failed("The move stopped unexpectedly."))??;
    let finish = async {
        work.check()?;
        for h in helpers.iter_mut() {
            if h.name == managed::CHAT {
                h.point(old_chat, new_chat).await?
            } else {
                h.point(old_pictures, new_pictures).await?
            }
        }
        let (s, next) = (s.clone(), next.clone());
        let (a, b) = (old_library.clone(), new_library.clone());
        tokio::task::spawn_blocking(move || save(&s, &next, &a, &b))
            .await
            .map_err(|_| store::storage())?
    };
    match finish.await {
        Ok(()) => Ok(batch),
        Err(e) => {
            let _ = tokio::task::spawn_blocking(move || drop(batch)).await;
            Err(e)
        }
    }
}

async fn run(
    s: &Arc<Session>,
    current: &super::Config,
    next: Storage,
    kind: &str,
    moves: Vec<Plan>,
    total: u64,
    work: &Work,
) -> Result {
    let old_chat = folder(current, "models");
    let new_chat = selected(&next, "models");
    let old_pictures = folder(current, "pictures");
    let new_pictures = selected(&next, "pictures");
    let old_library = library(current);
    let new_library = if raw(&current.storage, "archives") != raw(&next, "archives") {
        selected(&next, "archives")
    } else {
        old_library.clone()
    };
    let _chat = managed::CHAT_LOCK.lock().await;
    let _pictures = managed::PICTURE_LOCK.lock().await;
    work.check()?;
    let mut helpers = vec![];
    let roots = [
        (&old_chat, &new_chat),
        (&old_pictures, &new_pictures),
        (&old_library, &new_library),
    ];
    let batch = match transfer(s, &next, moves, roots, work, &mut helpers).await {
        Ok(batch) => batch,
        Err(e) => {
            for h in &helpers {
                h.restore().await
            }
            return Err(e);
        }
    };
    let mut problem = String::new();
    for h in &helpers {
        h.resume().await;
        if h.running && !active(h.name).await {
            problem.push_str(" The local service did not restart. Check its settings.");
        }
    }
    let moved = batch.moved();
    let left = tokio::task::spawn_blocking(move || batch.commit())
        .await
        .unwrap_or_default();
    for name in left {
        problem.push_str(&format!(" The old copy of {name} could not be deleted."));
    }
    let label = match kind {
        "models" => "Chat models",
        "archives" => "Library archives",
        "pictures" => "Image models",
        _ => "Large downloads",
    };
    let chosen = raw(&next, kind);
    let place = if chosen.is_empty() {
        "Happy Bot’s own folder"
    } else {
        chosen
    };
    let extra = if moved {
        " What was already downloaded was moved."
    } else {
        ""
    };
    Ok(json!({"ok":true,"done_bytes":total,"total_bytes":total,
        "message":format!("{label} now go to {place}.{extra}{problem}")}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repoints_only_the_moved_root() {
        let unit = "[Service]\nEnvironment=\"HOME=/srv/old/local-chat/home\"\nEnvironment=\"OLLAMA_MODELS=/srv/old/local-chat/models\"\nExecStart=\"/srv/old/local-chat/ollama/bin/ollama\" serve\nDescription=/srv/old/local-chat\nWorkingDirectory=/srv/old/local-chat-other\n";
        let out = repoint(
            unit,
            Path::new("/srv/old/local-chat"),
            Path::new("/data/new dir/local-chat"),
        )
        .unwrap();
        assert!(out.contains("HOME=/data/new dir/local-chat/home\""));
        assert!(out.contains("ExecStart=\"/data/new dir/local-chat/ollama/bin/ollama\" serve"));
        assert!(out.contains("Description=/srv/old/local-chat\n"));
        assert!(out.contains("WorkingDirectory=/srv/old/local-chat-other"));
    }
    #[test]
    fn shared_choice_clears_overrides() {
        let c = Storage {
            models: Some("/a".into()),
            ..Default::default()
        };
        let next = destination(&c, "large_downloads", "/b").unwrap();
        assert_eq!((next.large_downloads.as_str(), next.models), ("/b", None));
        let next = destination(&c, "pictures", "").unwrap();
        assert_eq!(next.models.as_deref(), Some("/a"));
        assert_eq!(
            selected(&next, "pictures"),
            crate::linux::platform::data_root().join("features/pictures")
        );
    }
}
