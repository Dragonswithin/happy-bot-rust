//! Happy Bot's own photo search: an index of the photos and videos in the
//! folders the user chose, for users without Immich (reference
//! `photo_index.py`).
//!
//! One SQLite table in `photo-index.sqlite` (the `photo_index` feature
//! location, 0600), in the reference's exact schema, so an index built by
//! Happy Bot KDE is searched as it is. Each row holds what the file says
//! about itself (`details.rs`): when it was taken (the file's modification
//! time when it does not say), the GPS position, the nearest town's name
//! (`places.rs`) and the camera. Nothing looks at the pictures themselves,
//! so a search finds photos by date, place, camera, folder and file name
//! (`query.rs`), not by what they show. An index this port wrote before it
//! read those details (`PRAGMA user_version` 0) has every file read again
//! once; the version is then 1.
//!
//! `Indexer` owns one background thread at the lowest CPU priority, started
//! on first use. A pass runs when `wake` gives the folders and whether Local
//! Only is on, and again every `RESCAN` while the daemon runs. A pass first
//! prepares the place names (once; a failure, or Local Only, is the status
//! `message` and the photos are indexed without them), then walks the
//! folders (hidden entries skipped, links not followed), reads only new or
//! changed files, names the places of photos read before the place names
//! arrived, and forgets files that are gone. `forget` stops a pass (and a
//! place names download) and deletes the index. `status` is the reference
//! shape `{"state","photos","read","message","places"}`.
//!
//! `search` runs read-only on the caller's thread: every date and word of
//! the query must match, newest first. A hit's `thumbnail` is the photo's own
//! `file://` address (the popup scales it) and "" for a video; the
//! freedesktop thumbnail cache is not consulted yet.
use super::{details, places, query};
use chrono::{Local, NaiveDate, TimeZone};
use rusqlite::{Connection, OpenFlags, params_from_iter};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

const RESCAN: Duration = Duration::from_secs(6 * 3600);
const COMMIT_EVERY: usize = 200;
const PHOTOS: &[&str] = &[
    ".jpg", ".jpeg", ".jpe", ".heic", ".heif", ".avif", ".png", ".webp", ".gif", ".tif", ".tiff",
    ".dng", ".nef", ".cr2", ".cr3", ".arw", ".orf", ".rw2", ".raf", ".pef", ".srw",
];
const VIDEOS: &[&str] = &[".mp4", ".m4v", ".mov", ".3gp", ".mkv", ".webm", ".avi"];
const SCHEMA: [&str; 2] = [
    "CREATE TABLE IF NOT EXISTS photos (path TEXT PRIMARY KEY, size INTEGER, stamp INTEGER, taken TEXT, lat REAL, lon REAL, place TEXT, camera TEXT, video INTEGER, words TEXT, place_words TEXT)",
    "CREATE INDEX IF NOT EXISTS photos_taken ON photos(taken)",
];

pub(super) fn database_path() -> PathBuf {
    let data = super::super::platform::data_root();
    super::super::platform::locations::feature_file("photo_index", &data.join("photo-index.sqlite"))
}
fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{}", e.to_lowercase()))
        .unwrap_or_default()
}
fn key(words: &[String]) -> String {
    words.iter().map(|w| format!(" {w}")).collect()
}
fn walk(folder: &Path, out: &mut Vec<(PathBuf, String)>, root: &Path, stop: &AtomicBool) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_dir() {
            walk(&path, out, root, stop);
        } else if kind.is_file() {
            let ext = extension(&path);
            if PHOTOS.contains(&ext.as_str()) || VIDEOS.contains(&ext.as_str()) {
                let relative = path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .into_owned();
                out.push((path, relative));
            }
        }
    }
}
/// Index rows carry each file's own details from this version on.
const DETAILS_VERSION: i64 = 1;
fn connect() -> rusqlite::Result<Connection> {
    let path = database_path();
    if let Some(parent) = path.parent() {
        let _ = super::super::store::mkdir(parent);
    }
    let fresh = !path.exists();
    let db = Connection::open(&path)?;
    if fresh {
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    for s in SCHEMA {
        db.execute(s, [])?;
    }
    let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version < DETAILS_VERSION {
        // Rows written without the files' own details are read again.
        db.execute("UPDATE photos SET stamp = -1", [])?;
        db.execute_batch(&format!("PRAGMA user_version = {DETAILS_VERSION}"))?;
    }
    Ok(db)
}
fn count() -> i64 {
    let path = database_path();
    if !path.is_file() {
        return 0;
    }
    Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .and_then(|db| db.query_row("SELECT COUNT(*) FROM photos", [], |r| r.get(0)))
        .unwrap_or(0)
}

#[derive(Default)]
struct Shared {
    status: Mutex<Value>,
    folders: Mutex<Option<Vec<String>>>,
    wake: Condvar,
    pass: Mutex<()>,
    stop: AtomicBool,
    /// Local Only as of the last `wake`; no place names are downloaded then.
    offline: AtomicBool,
}
pub(super) struct Indexer(Arc<Shared>);
static INDEXER: OnceLock<Indexer> = OnceLock::new();

pub(super) fn indexer() -> &'static Indexer {
    INDEXER.get_or_init(|| {
        let shared = Arc::new(Shared {
            offline: AtomicBool::new(true),
            ..Shared::default()
        });
        *shared.status.lock().unwrap() =
            json!({"state":"idle","photos":count(),"read":0,"message":"","places":false});
        let worker = shared.clone();
        std::thread::Builder::new()
            .name("photo-index".into())
            .spawn(move || run(&worker))
            .expect("photo index thread");
        Indexer(shared)
    })
}
fn report(s: &Shared, changes: Value) {
    if let (Some(status), Value::Object(new)) = (s.status.lock().unwrap().as_object_mut(), changes)
    {
        status.extend(new);
    }
}
fn run(s: &Shared) {
    let _ = rustix::process::setpriority_process(None, 19);
    let mut folders: Vec<String> = Vec::new();
    loop {
        {
            let mut pending = s.folders.lock().unwrap();
            if pending.is_none() {
                pending = s.wake.wait_timeout(pending, RESCAN).unwrap().0;
            }
            if let Some(new) = pending.take() {
                folders = new;
            }
        }
        if folders.is_empty() {
            continue;
        }
        let _pass = s.pass.lock().unwrap();
        // A new selection or a disable may have arrived while taking pass.
        if s.folders.lock().unwrap().is_some() || s.stop.load(Ordering::Relaxed) {
            continue;
        }
        report(s, json!({"state":"reading","read":0,"message":""}));
        let offline = s.offline.load(Ordering::Relaxed);
        let note = places::prepare(offline, &s.stop, &|text| report(s, json!({"message":text})))
            .err()
            .unwrap_or_default();
        match index(s, &folders) {
            Ok(Some(total)) => report(s, json!({"state":"done","photos":total,"message":note})),
            Ok(None) => (),
            Err(e) => report(
                s,
                json!({"state":"failed","message":format!("Could not read your photos: {e}")}),
            ),
        }
    }
}
/// One row's values after the path, size and stamp: `taken`, `lat`, `lon`,
/// `place`, `camera`, `video`, `words` and `place_words`.
struct Row {
    taken: String,
    lat: Option<f64>,
    lon: Option<f64>,
    place: String,
    camera: String,
    video: bool,
    words: String,
    place_words: String,
}
fn row(path: &Path, relative: &str, mtime: i64, places: Option<&mut places::Places>) -> Row {
    let found = details::read(path);
    let taken = if found.taken.is_empty() {
        Local
            .timestamp_opt(mtime, 0)
            .single()
            .map(|t| t.format("%Y-%m-%dT%H:%M:%S").to_string())
            .unwrap_or_default()
    } else {
        found.taken
    };
    let place = match (places, found.lat, found.lon) {
        (Some(p), Some(lat), Some(lon)) => p.near(lat, lon),
        _ => String::new(),
    };
    let mut words = query::words_of(relative);
    words.extend(query::words_of(&found.camera));
    Row {
        taken,
        lat: found.lat,
        lon: found.lon,
        place_words: key(&query::words_of(&place)),
        place,
        camera: found.camera,
        video: VIDEOS.contains(&extension(path).as_str()),
        words: key(&words),
    }
}
fn index(s: &Shared, folders: &[String]) -> rusqlite::Result<Option<i64>> {
    let mut places = places::Places::open();
    let mut db = connect()?;
    let known: HashMap<String, (i64, i64)> = {
        let mut stmt = db.prepare("SELECT path, size, stamp FROM photos")?;
        stmt.query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?
            .flatten()
            .collect()
    };
    let mut found = Vec::new();
    for folder in folders {
        walk(Path::new(folder), &mut found, Path::new(folder), &s.stop);
    }
    let mut seen = HashSet::new();
    let mut read = 0;
    let tx = db.transaction()?;
    for (path, relative) in found {
        if s.stop.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let text = path.to_string_lossy().into_owned();
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if !seen.insert(text.clone()) {
            continue;
        }
        let stamp = meta.mtime() * 1_000_000_000 + meta.mtime_nsec();
        if known.get(&text) == Some(&(meta.size() as i64, stamp)) {
            continue;
        }
        let r = row(&path, &relative, meta.mtime(), places.as_mut());
        tx.execute(
            "INSERT OR REPLACE INTO photos VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            rusqlite::params![
                text,
                meta.size() as i64,
                stamp,
                r.taken,
                r.lat,
                r.lon,
                r.place,
                r.camera,
                i64::from(r.video),
                r.words,
                r.place_words
            ],
        )?;
        read += 1;
        if read % COMMIT_EVERY == 0 {
            report(s, json!({"read":read,"photos":seen.len()}));
        }
    }
    for gone in known.keys().filter(|p| !seen.contains(*p)) {
        tx.execute("DELETE FROM photos WHERE path = ?1", [gone])?;
    }
    if let Some(places) = places.as_mut() {
        // Photos read before the place names arrived.
        let unnamed: Vec<(String, f64, f64)> = {
            let mut stmt = tx.prepare(
                "SELECT path, lat, lon FROM photos WHERE lat IS NOT NULL AND lon IS NOT NULL AND place = ''",
            )?;
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .flatten()
                .collect()
        };
        for (path, lat, lon) in unnamed {
            let place = places.near(lat, lon);
            if !place.is_empty() {
                tx.execute(
                    "UPDATE photos SET place = ?1, place_words = ?2 WHERE path = ?3",
                    rusqlite::params![place, key(&query::words_of(&place)), path],
                )?;
            }
        }
    }
    tx.commit()?;
    report(s, json!({"read":read}));
    db.query_row("SELECT COUNT(*) FROM photos", [], |r| r.get(0))
        .map(Some)
}
impl Indexer {
    pub fn status(&self) -> Value {
        let mut v = self.0.status.lock().unwrap().clone();
        v["places"] = places::ready().into();
        v
    }
    /// Whether Local Only is on, for the next pass.
    pub fn offline(&self, offline: bool) {
        self.0.offline.store(offline, Ordering::Relaxed);
    }
    /// Read `folders` again soon; `offline` is Local Only.
    pub fn wake(&self, folders: Vec<String>, offline: bool) {
        self.0.stop.store(true, Ordering::Relaxed);
        let _pass = self.0.pass.lock().unwrap();
        self.0.offline.store(offline, Ordering::Relaxed);
        report(
            &self.0,
            json!({"state":"reading","photos":0,"read":0,"message":""}),
        );
        *self.0.folders.lock().unwrap() = Some(folders);
        self.0.stop.store(false, Ordering::Relaxed);
        self.0.wake.notify_one();
    }
    /// Stop any pass and delete the index.
    pub fn forget(&self) {
        self.0.stop.store(true, Ordering::Relaxed);
        {
            let _pass = self.0.pass.lock().unwrap();
            *self.0.folders.lock().unwrap() = Some(vec![]);
            let path = database_path();
            for suffix in ["", "-wal", "-shm", "-journal"] {
                let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
            }
            self.0.stop.store(false, Ordering::Relaxed);
        }
        self.0.wake.notify_one();
        report(
            &self.0,
            json!({"state":"idle","photos":0,"read":0,"message":""}),
        );
    }
}
fn file_url(path: &str) -> String {
    url::Url::from_file_path(path).map_or_else(|_| String::new(), |u| u.to_string())
}
/// Photos matching `text`, newest first; none when there is no index.
pub(super) fn search(text: &str, limit: usize, today: NaiveDate, folders: &[String]) -> Vec<Value> {
    let path = database_path();
    if !path.is_file() {
        return vec![];
    }
    let q = query::parse(text, today);
    let mut clauses: Vec<String> = Vec::new();
    let mut values: Vec<rusqlite::types::Value> = Vec::new();
    // Scope before applying LIMIT, even while a replacement pass is reading.
    // instr compares literal path prefixes (including the directory separator).
    if folders.is_empty() {
        return vec![];
    }
    clauses.push(format!(
        "({})",
        vec!["instr(path, ?) = 1"; folders.len()].join(" OR ")
    ));
    values.extend(
        folders
            .iter()
            .map(|p| format!("{}/", p.trim_end_matches('/')).into()),
    );
    if !q.ranges.is_empty() {
        clauses.push(format!(
            "({})",
            vec!["(taken >= ? AND taken < ?)"; q.ranges.len()].join(" OR ")
        ));
        for (a, b) in &q.ranges {
            values.push(a.clone().into());
            values.push(b.clone().into());
        }
    }
    if !q.months.is_empty() {
        clauses.push(format!(
            "CAST(substr(taken, 6, 2) AS INTEGER) IN ({})",
            vec!["?"; q.months.len()].join(", ")
        ));
        values.extend(q.months.iter().map(|m| i64::from(*m).into()));
    }
    if q.video {
        clauses.push("video = 1".into());
    }
    for word in &q.words {
        clauses.push("(words || place_words) LIKE ?".into());
        values.push(format!("% {word}%").into());
    }
    let sql = format!(
        "SELECT path, taken, place, video FROM photos{} ORDER BY taken DESC LIMIT ?",
        if clauses.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", clauses.join(" AND "))
        }
    );
    values.push((limit.clamp(1, 100) as i64).into());
    let rows = || -> rusqlite::Result<Vec<Value>> {
        let db = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let mut stmt = db.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(values.iter()), |r| {
            let path: String = r.get(0)?;
            let taken: Option<String> = r.get(1)?;
            let place: Option<String> = r.get(2)?;
            let video: i64 = r.get::<_, Option<i64>>(3)?.unwrap_or(0);
            let title = Path::new(&path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            Ok(json!({"kind":"photo","id":path,"title":title,"taken":taken.unwrap_or_default(),
                "place":place.unwrap_or_default(),"people":[],"video":video != 0,"immich_url":"",
                "location":path,"thumbnail":if video != 0 { String::new() } else { file_url(&path) }}))
        })?;
        Ok(rows.flatten().collect())
    };
    rows().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn key_starts_each_word() {
        assert_eq!(
            key(&query::words_of("Trips/Paris 2023/IMG_1.jpg")),
            " trips paris 2023 img 1 jpg"
        );
    }
}
