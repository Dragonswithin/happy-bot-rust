//! Pictures that a phone sends by itself: each one once, and a run of them as one line.
//!
//! A save that carries `once` (the phone app's link contract, "Files") comes here from
//! `saves`. The computer remembers every file that a phone saved into a folder this
//! way, by its checksum, in `phones/once/PHONE.jsonl` with one line for each file.
//! `first` finds the answer that the same file got before, so that a second one makes
//! no second copy. `kept` remembers a new file.
//!
//! Such saves come in runs, one picture after the other. A run is one row of the action
//! history, which counts its files, and one entry of the Undo journal. `kept` puts the
//! next file into the newest row while that row is this phone's run and the file before
//! it came less than ten minutes ago. Anything else that is done in between ends the
//! run, and so does a restart. The files of a run are the lines here that carry its id,
//! each with what `tools::reversal` noted about the file. `undo` moves every one that
//! is still exactly as it was saved to the trash, leaves the others alone and counts
//! them. It runs to its end on a task of its own and marks the entry as undone. What
//! it took away is forgotten here, so that the phone may send it again.
//!
//! `order` keeps saves with `once` one at a time: two uploads of one picture cannot
//! both be the first. The lists hold paths and checksums and no content, are private
//! to this user and are deleted with their phone. Blocking, except `undo`.
use super::{
    super::{
        api,
        api::{Fault, Result},
        permissions, store as files,
        tools::reversal,
        turns::Client,
        undo as journal,
    },
    lock, store,
    uploads::Upload,
};
use happy_bot_platform::disk;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
};

/// A run ends when its phone sent nothing for this long, in seconds.
const RUN_GAP: f64 = 600.;
/// One phone's list may grow to this size, which is about 40,000 files. Then the
/// oldest quarter is forgotten.
const ROOM: u64 = 16 * 1024 * 1024;
/// The name of these saves in the action history, as for every save from a phone.
const TOOL: &str = "save_from_phone";

/// One file that a phone saved with `once`.
#[derive(Clone, Serialize, Deserialize)]
struct Kept {
    sha256: String,
    folder: PathBuf,
    path: PathBuf,
    size: u64,
    /// Whether Undo knows it.
    undo: bool,
    /// The run that it came with.
    run: String,
    /// What `tools::reversal` noted about the file, to know it again.
    print: String,
    at: f64,
}
impl Kept {
    /// The answer that the save got, and gets again.
    fn answer(&self) -> Value {
        let name = self.path.file_name().unwrap_or_default().to_string_lossy();
        json!({"ok":true,"name":name,"path":self.path,"folder":self.folder,
            "size":self.size,"sha256":self.sha256,"undo":self.undo})
    }
}

/// The run that a phone is in.
#[derive(Clone)]
struct Run {
    id: String,
    /// Its entry in the Undo journal. Empty when that could not be written.
    entry: String,
    count: u64,
    /// The folder of every file so far, or nothing when they went to several.
    folder: Option<PathBuf>,
    last: f64,
}
impl Run {
    /// What the action history keeps: the file of a single save, then the count.
    fn arguments(&self, path: &Path) -> Value {
        let mut arguments = json!({"count":self.count,"run":self.id});
        match (&self.folder, self.count) {
            (_, 1) => arguments["path"] = json!(path),
            (Some(folder), _) => arguments["folder"] = json!(folder),
            (None, _) => {}
        }
        arguments
    }
    fn summary(&self, phone: &str, path: &Path) -> String {
        match self.count {
            1 => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                format!("Saved {name} from {phone}")
            }
            count => format!("Saved {count} files from {phone}"),
        }
    }
}
static RUNS: Mutex<BTreeMap<String, Run>> = Mutex::new(BTreeMap::new());
static ORDER: Mutex<()> = Mutex::new(());

/// The right to save with `once`, for one save at a time.
pub(super) fn order() -> MutexGuard<'static, ()> {
    lock(&ORDER)
}
fn list(phone: &str) -> PathBuf {
    let name = format!("{}.jsonl", &files::hash(phone.as_bytes())[..32]);
    store::folder().join("once").join(name)
}
/// The lines of a phone's list that contain `part`. A line that a crash cut short is
/// not one.
fn read(phone: &str, part: &str) -> Result<Vec<Kept>> {
    let text = files::bytes(&list(phone), 4 * ROOM)
        .map_err(|_| files::storage())?
        .unwrap_or_default();
    let wanted = part.as_bytes();
    Ok(text
        .split(|b| *b == b'\n')
        .filter(|line| wanted.is_empty() || line.windows(wanted.len()).any(|w| w == wanted))
        .filter_map(|line| serde_json::from_slice(line).ok())
        .collect())
}
fn encoded(lines: &[Kept]) -> Result<Vec<u8>> {
    let mut text = Vec::new();
    for line in lines {
        // The empty line in front ends a line that a crash cut short.
        text.push(b'\n');
        serde_json::to_writer(&mut text, line).map_err(|_| files::storage())?;
        text.push(b'\n');
    }
    Ok(text)
}
fn remember(phone: &str, line: &Kept) -> Result<()> {
    let path = list(phone);
    if fs::metadata(&path).is_ok_and(|m| m.len() > ROOM) {
        let all = read(phone, "")?;
        files::replace(&path, &encoded(&all[all.len() / 4..])?)?;
    }
    let folder = path.parent().ok_or_else(files::storage)?;
    disk::private_dirs(folder).map_err(|_| files::storage())?;
    let mut file = disk::private(fs::OpenOptions::new().append(true).create(true))
        .open(&path)
        .map_err(|_| files::storage())?;
    file.write_all(&encoded(std::slice::from_ref(line))?)
        .and_then(|()| file.sync_all())
        .map_err(|_| files::storage())
}

/// The answer that this file got when this phone saved it into `folder` before.
pub(super) fn first(phone: &str, folder: &Path, sha256: &str) -> Result<Option<Value>> {
    Ok(read(phone, sha256)?
        .iter()
        .find(|kept| kept.sha256 == sha256 && kept.folder == folder)
        .map(Kept::answer))
}
/// The run of a row in the action history, when it is one.
fn row_run(row: &Value) -> Option<String> {
    if row["tool"] != TOOL {
        return None;
    }
    let arguments: Value = serde_json::from_str(row["arguments"].as_str()?).ok()?;
    arguments["run"].as_str().map(str::to_owned)
}
/// Remembers a file that was just saved with `once`, and writes it into the history
/// as the next one of its phone's run or as the first of a new run. Answers the save.
/// The caller holds `order`.
pub(super) fn kept(client: &Client, folder: &Path, upload: &Upload, path: &Path) -> Result<Value> {
    let (phone, now) = (client.key(), files::now());
    let fresh = files::random_id()?[..12].to_owned();
    let before = lock(&RUNS)
        .get(phone)
        .filter(|run| now - run.last <= RUN_GAP)
        .cloned();
    let mut run = None;
    permissions::audit_step("change", "ran without asking", client, None, |newest| {
        let newest = newest.and_then(row_run);
        let same = before
            .filter(|was| newest.as_deref() == Some(&was.id))
            .map(|was| Run {
                count: was.count + 1,
                folder: was.folder.clone().filter(|f| f == folder),
                last: now,
                ..was
            });
        let goes_on = same.is_some();
        let next = same.unwrap_or(Run {
            id: fresh,
            entry: String::new(),
            count: 1,
            folder: Some(folder.to_owned()),
            last: now,
        });
        let call = json!({"name":TOOL,"arguments":next.arguments(path)});
        run = Some(next);
        (call, goes_on)
    })?;
    let mut run = run.ok_or_else(files::storage)?;
    // The file is saved. Without its entry in the journal it only cannot be undone.
    let summary = run.summary(client.phone().unwrap_or("a phone"), path);
    let data = json!({"tool":TOOL,"phone":phone,"run":run.id,"count":run.count});
    let known = !run.entry.is_empty()
        && journal::revise(&run.entry, &summary, data.clone()).unwrap_or(false);
    if !known {
        run.entry = journal::add("phone_saves", &summary, data).unwrap_or_default();
    }
    let print = reversal::print(path).unwrap_or_default();
    let line = Kept {
        sha256: upload.sha256.clone(),
        folder: folder.to_owned(),
        path: path.to_owned(),
        size: upload.size,
        undo: !run.entry.is_empty() && !print.is_empty(),
        run: run.id.clone(),
        print,
        at: now,
    };
    remember(phone, &line)?;
    lock(&RUNS).insert(phone.to_owned(), run);
    Ok(line.answer())
}

/// What Undo says about a run of `total` files.
fn report(moved: &[PathBuf], total: usize) -> String {
    match (moved, total - moved.len()) {
        ([one], 0) => format!("Moved {} to the trash.", one.display()),
        (all, 0) => format!("Moved {} files to the trash.", all.len()),
        (some, 1) => format!(
            "Moved {} of {total} files to the trash. One had changed or was gone and stayed as it is.",
            some.len()
        ),
        (some, left) => format!(
            "Moved {} of {total} files to the trash. {left} had changed or were gone and stayed as they are.",
            some.len()
        ),
    }
}
/// Undoes the run of a journal entry: every file of it that is still as it was saved
/// goes to the trash, and the entry is marked as undone. Once started it runs to its
/// end, whoever still listens: a long run would otherwise stop halfway when the phone
/// that asked loses its connection.
pub(in crate::session) async fn undo(entry: &Value) -> Result<String> {
    let (id, data) = (entry["id"].clone(), entry["data"].clone());
    tokio::spawn(async move {
        let done = take_back(&data).await?;
        journal::mark(&id)?;
        Ok(done)
    })
    .await
    .map_err(|_| files::storage())?
}
async fn take_back(data: &Value) -> Result<String> {
    let text = |key: &str| data[key].as_str().unwrap_or_default().to_owned();
    let (phone, run) = (text("phone"), text("run"));
    let saved = {
        let (phone, run) = (phone.clone(), run.clone());
        api::blocking(move || {
            let mut found = read(&phone, &run)?;
            found.retain(|kept| kept.run == run);
            Ok(found)
        })
        .await?
    };
    if saved.is_empty() {
        return Err(Fault::invalid(
            "The list of these files is no longer kept, so they cannot be taken back from here.",
        ));
    }
    let mut moved = vec![];
    for kept in &saved {
        match reversal::discard(kept.path.clone(), json!(kept.print)).await {
            Ok(path) => moved.push(path),
            Err(e) if matches!(e.code, "not_found" | "conflict") => {}
            // The trash itself does not work. Say so instead of counting on.
            Err(e) if moved.is_empty() => return Err(e),
            Err(_) => {}
        }
    }
    if moved.is_empty() {
        return Err(Fault::new(
            "conflict",
            "None of these files is still as it was saved, so nothing was undone.",
        ));
    }
    let gone = moved.clone();
    api::blocking(move || {
        let _order = order();
        lock(&RUNS).retain(|_, current| current.id != run);
        let mut all = read(&phone, "")?;
        all.retain(|kept| kept.run != run || !gone.contains(&kept.path));
        files::replace(&list(&phone), &encoded(&all)?)
    })
    .await?;
    Ok(report(&moved, saved.len()))
}
/// Forgets everything about a removed phone.
pub(super) fn forget(phone: &str) {
    let _order = order();
    lock(&RUNS).remove(phone);
    let _ = fs::remove_file(list(phone));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(count: u64, folder: Option<&str>) -> Run {
        Run {
            id: "abc123def456".into(),
            entry: String::new(),
            count,
            folder: folder.map(PathBuf::from),
            last: 0.,
        }
    }

    #[test]
    fn a_run_says_its_first_file_and_then_how_many() {
        let path = Path::new("/home/ana/Pictures/One.jpg");
        let one = run(1, Some("/home/ana/Pictures"));
        assert_eq!(
            one.arguments(path),
            json!({"count":1,"run":"abc123def456","path":path})
        );
        assert_eq!(
            one.summary("Ana's phone", path),
            "Saved One.jpg from Ana's phone"
        );
        let many = run(12, Some("/home/ana/Pictures"));
        assert_eq!(
            many.arguments(path),
            json!({"count":12,"run":"abc123def456","folder":"/home/ana/Pictures"})
        );
        assert_eq!(
            many.summary("Ana's phone", path),
            "Saved 12 files from Ana's phone"
        );
        assert_eq!(
            run(3, None).arguments(path),
            json!({"count":3,"run":"abc123def456"})
        );
    }

    #[test]
    fn a_row_of_the_history_names_its_run() {
        let arguments = run(2, Some("/x")).arguments(Path::new("/x/a")).to_string();
        let row = json!({"tool":TOOL,"arguments":arguments});
        assert_eq!(row_run(&row).as_deref(), Some("abc123def456"));
        let other = json!({"tool":"set_volume","arguments":arguments});
        assert_eq!(row_run(&other), None);
        // An ordinary save from a phone is no run.
        let single = json!({"tool":TOOL,"arguments":r#"{"path":"/x/a"}"#});
        assert_eq!(row_run(&single), None);
        assert_eq!(row_run(&json!({"tool":TOOL,"arguments":"{\"pa"})), None);
    }

    #[test]
    fn undo_says_what_it_moved_and_what_it_left() {
        let files = [PathBuf::from("/x/a.jpg"), PathBuf::from("/x/b.jpg")];
        assert_eq!(report(&files[..1], 1), "Moved /x/a.jpg to the trash.");
        assert_eq!(report(&files, 2), "Moved 2 files to the trash.");
        assert_eq!(
            report(&files, 5),
            "Moved 2 of 5 files to the trash. 3 had changed or were gone and stayed as they are."
        );
        assert_eq!(
            report(&files, 3),
            "Moved 2 of 3 files to the trash. One had changed or was gone and stayed as it is."
        );
    }

    #[test]
    fn a_line_that_was_cut_short_costs_only_itself() {
        let kept = Kept {
            sha256: "a".repeat(64),
            folder: "/x".into(),
            path: "/x/a.jpg".into(),
            size: 3,
            undo: true,
            run: "abc123def456".into(),
            print: "b".repeat(64),
            at: 1.,
        };
        let mut text = b"{\"sha256\":\"cut".to_vec();
        text.extend(encoded(&[kept.clone(), kept.clone()]).unwrap());
        let read: Vec<Kept> = text
            .split(|b| *b == b'\n')
            .filter_map(|line| serde_json::from_slice(line).ok())
            .collect();
        assert_eq!(read.len(), 2);
        assert_eq!(read[0].answer(), kept.answer());
        assert_eq!(
            kept.answer(),
            json!({"ok":true,"name":"a.jpg","path":"/x/a.jpg","folder":"/x","size":3,
                "sha256":"a".repeat(64),"undo":true})
        );
    }
}
