//! The document index on disk: `file-index/rust.sqlite` in the data folder,
//! private to the user. One indexing run at a time writes it (`build`, on a
//! blocking thread, until it is done or paused or the selection changes), and
//! `search` reads it.
//!
//! A run reads only files that are new or changed (`source::identity`).
//! `documents` has a row for every file that was read, under a hash of the
//! index settings (`scope`), and `passages` holds its text with vectors. A
//! file without text has a row and no passages, so it is not read again
//! either. A file that could not be read, or that contains a saved credential,
//! gets no row: every run tries it again and names it in the status
//! (`problems`). A finished run drops the rows of all other files.
//!
//! An unchanged file costs no disk write, since the list of files to keep is
//! in memory (`present`). A document with text is stored at once; files
//! without text are stored `BATCH` at a time, which is the most a crash loses.
use super::{
    potion::Encoder,
    source::{self, Exclusions},
    text,
};
use crate::session::{
    Session,
    api::{Fault, Result},
    platform, search, store,
};
use happy_bot_core::{schema::SemanticSearch, search::Candidate};
use rusqlite::{Connection, OpenFlags, params};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

/// The most files without text that wait to be stored together.
const BATCH: usize = 200;

/// What reading one file gave. Without passages it holds no text.
struct Document {
    path: String,
    stamp: String,
    passages: Vec<(String, Vec<u8>)>,
}

fn path() -> PathBuf {
    platform::data_root().join("file-index/rust.sqlite")
}
fn problem(_: rusqlite::Error) -> Fault {
    Fault::failed(
        "The document index could not be opened or updated. Check free space or restart indexing.",
    )
}
fn safe() -> Result<PathBuf> {
    let p = path();
    if p.parent()
        .is_none_or(|d| d.is_symlink() && !platform::locations::valid_link("search", d))
        || p.is_symlink()
        || p.metadata()
            .is_ok_and(|m| !m.is_file() || m.nlink() != 1 || m.uid() != platform::uid())
    {
        return Err(store::storage());
    }
    Ok(p)
}
pub(super) fn remove() -> Result<()> {
    let p = safe()?;
    if p.exists() {
        fs::remove_file(p).map_err(|_| store::storage())?
    }
    Ok(())
}
fn open(write: bool) -> Result<Connection> {
    let p = safe()?;
    if write {
        store::mkdir(p.parent().ok_or_else(store::storage)?).map_err(|_| store::storage())?;
        if !p.exists() {
            fs::File::options()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&p)
                .map_err(|_| store::storage())?;
        }
    }
    connect(&p, write).map_err(problem)
}
/// Opens the existing file `p`. A writer also gets the tables and an empty
/// list of the files its run keeps. `documents.seen` is no longer used; it
/// stays so that an earlier build can still open the index after a rollback.
fn connect(p: &Path, write: bool) -> rusqlite::Result<Connection> {
    let mode = if write {
        OpenFlags::SQLITE_OPEN_READ_WRITE
    } else {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    };
    let db = Connection::open_with_flags(
        p,
        mode | OpenFlags::SQLITE_OPEN_NOFOLLOW | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    db.busy_timeout(Duration::from_secs(3))?;
    db.execute_batch(
        "PRAGMA trusted_schema = OFF; PRAGMA foreign_keys = ON; PRAGMA temp_store = MEMORY;",
    )?;
    if write {
        db.execute_batch("PRAGMA secure_delete = ON;
            CREATE TABLE IF NOT EXISTS documents (path TEXT PRIMARY KEY, stamp TEXT NOT NULL, scope TEXT NOT NULL, seen TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS passages (file TEXT NOT NULL REFERENCES documents(path) ON DELETE CASCADE, content TEXT NOT NULL, vector BLOB NOT NULL);
            CREATE INDEX IF NOT EXISTS passages_by_file ON passages(file);
            CREATE TEMP TABLE present (path TEXT PRIMARY KEY);")?;
    }
    Ok(db)
}
/// Keeps an unchanged file and tells whether it has text. `None` means that
/// the file has to be read.
fn keep(db: &Connection, scope: &str, path: &str, stamp: &str) -> rusqlite::Result<Option<bool>> {
    let kept = db.execute(
        "INSERT INTO present SELECT path FROM documents WHERE path=?1 AND stamp=?2 AND scope=?3",
        [path, stamp, scope],
    )?;
    if kept == 0 {
        return Ok(None);
    }
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM passages WHERE file=?1)",
        [path],
        |row| row.get(0),
    )
    .map(Some)
}
/// Stores files that were read, in place of what the index held for them.
fn save(db: &mut Connection, scope: &str, read: &[Document]) -> rusqlite::Result<()> {
    let tx = db.transaction()?;
    for file in read {
        tx.execute("DELETE FROM documents WHERE path=?1", [&file.path])?;
        tx.execute(
            "INSERT INTO documents VALUES(?1,?2,?3,'')",
            params![file.path, file.stamp, scope],
        )?;
        tx.execute("INSERT INTO present VALUES(?1)", [&file.path])?;
        let mut insert = tx.prepare_cached("INSERT INTO passages VALUES(?1,?2,?3)")?;
        for (content, vector) in &file.passages {
            insert.execute(params![file.path, content, vector])?;
        }
    }
    tx.commit()
}
/// Drops every file that this run neither kept nor stored.
fn prune(db: &Connection) -> rusqlite::Result<usize> {
    db.execute(
        "DELETE FROM documents WHERE path NOT IN (SELECT path FROM present)",
        [],
    )
}
fn scope(cfg: &SemanticSearch) -> String {
    store::hash(json!(cfg).to_string().as_bytes())
}
pub(super) fn build(s: Arc<Session>, cfg: SemanticSearch, model: Arc<Encoder>) -> Result<()> {
    let state = &s.meaning;
    let exclusion = Exclusions::load();
    let paths = exclusion.walk(&cfg, state)?;
    if state.stopped() {
        return Ok(());
    }
    let mut db = open(true)?;
    let key = scope(&cfg);
    state.change(|status| {
        status["phase"] = "indexing".into();
        status["message"] = "Indexing documents".into();
        status["total"] = paths.len().into();
    });
    let mut read = vec![];
    'files: for (i, path) in paths.into_iter().enumerate() {
        if state.stopped() {
            break;
        }
        if i % 50 == 0 && scope(&s.settings().value.semantic_search) != key {
            return Err(Fault::failed("The document selection changed."));
        }
        let Some(name) = path.to_str() else { continue };
        state.change(|status| status["current"] = json!(name));
        // Whether the file has text, or `None` if it has to be tried again.
        let mut searchable = None;
        if let Some((file, stamp)) = source::open(&path, &cfg) {
            searchable = keep(&db, &key, name, &stamp).map_err(problem)?;
            if searchable.is_none()
                && let Some(bytes) = source::bytes(file, &path, &cfg)
            {
                let handle = tokio::runtime::Handle::current();
                let result = handle.block_on(async {
                    tokio::select! {
                        _=state.interrupted()=>None,
                        r=text::extract(&path,&bytes,cfg.ocr,cfg.max_chars as usize)=>Some(r)
                    }
                });
                let Some(result) = result else { break };
                if let Ok(body) = result
                    && !search::private(&body, &s.settings().value, &s.token, false)
                    && source::open(&path, &cfg).is_some_and(|(_, after)| after == stamp)
                {
                    let title = path
                        .file_stem()
                        .and_then(|t| t.to_str())
                        .unwrap_or_default();
                    let mut passages = vec![];
                    for content in text::passages(title, &body) {
                        if state.stopped() {
                            break 'files;
                        }
                        let vector = model
                            .encode(&content)
                            .into_iter()
                            .flat_map(f32::to_le_bytes)
                            .collect::<Vec<_>>();
                        passages.push((content, vector));
                    }
                    let found = !passages.is_empty();
                    searchable = Some(found);
                    read.push(Document {
                        path: name.into(),
                        stamp,
                        passages,
                    });
                    if found || read.len() == BATCH {
                        save(&mut db, &key, &read).map_err(problem)?;
                        read.clear();
                    }
                }
            }
        }
        state.change(|status| {
            status["indexed"] = (i + 1).into();
            if searchable != Some(true) {
                status["skipped"] = (status["skipped"].as_u64().unwrap_or(0) + 1).into();
            }
            if searchable.is_none()
                && let Some(problems) = status["problems"].as_array_mut()
                && problems.len() < 50
            {
                problems.push(json!(name));
            }
        });
    }
    save(&mut db, &key, &read).map_err(problem)?;
    if !state.stopped() {
        prune(&db).map_err(problem)?;
    }
    Ok(())
}
struct Match {
    score: f32,
    path: String,
    stamp: String,
    content: String,
}
fn nearest(
    db: &Connection,
    cfg: &SemanticSearch,
    query: &[f32],
    limit: usize,
    group: bool,
) -> Result<Vec<Match>> {
    let mut stmt=db.prepare("SELECT file, stamp, content, vector FROM passages JOIN documents ON file=path WHERE scope=?1").map_err(problem)?;
    let mut rows = stmt.query([scope(cfg)]).map_err(problem)?;
    let mut found: Vec<Match> = vec![];
    while let Some(row) = rows.next().map_err(problem)? {
        let bytes = row
            .get_ref(3)
            .map_err(problem)?
            .as_blob()
            .map_err(|_| store::storage())?;
        if bytes.len() != query.len() * 4 {
            continue;
        }
        let score = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .zip(query)
            .map(|(chunk, q)| f32::from_le_bytes(*chunk) * q)
            .sum::<f32>();
        if !score.is_finite()
            || score < 0.4
            || (found.len() >= limit && found.last().is_some_and(|last| last.score >= score))
        {
            continue;
        }
        let path = row.get::<_, String>(0).map_err(problem)?;
        if group && let Some(i) = found.iter().position(|item| item.path == path) {
            if found[i].score >= score {
                continue;
            }
            found.remove(i);
        }
        let i = found.partition_point(|hit| hit.score > score);
        found.insert(
            i,
            Match {
                score,
                path,
                stamp: row.get(1).map_err(problem)?,
                content: row.get(2).map_err(problem)?,
            },
        );
        found.truncate(limit);
    }
    Ok(found)
}
pub(super) fn search(s: &Session, query: &[f32], limit: usize, group: bool) -> Result<Vec<Value>> {
    let settings = s.settings();
    let cfg = &settings.value.semantic_search;
    let exclusion = Exclusions::load();
    let mut valid = BTreeMap::new();
    let mut missed = BTreeSet::new();
    let mut output = vec![];
    let db = open(false)?;
    for hit in nearest(&db, cfg, query, limit * 6, group)? {
        if missed.contains(&hit.path) {
            continue;
        }
        let path = PathBuf::from(&hit.path);
        if !valid.contains_key(&hit.path) {
            if !exclusion.allowed(&path, cfg)
                || !source::open(&path, cfg).is_some_and(|(_, stamp)| stamp == hit.stamp)
            {
                missed.insert(hit.path);
                continue;
            }
            let Some(item) = platform::files::hits(vec![Candidate::from(path)], 1).pop() else {
                continue;
            };
            valid.insert(hit.path.clone(), item);
        }
        let item = &valid[&hit.path];
        let body = hit
            .content
            .split_once('\n')
            .map_or(hit.content.as_str(), |(_, text)| text);
        if search::private(body, &settings.value, &s.token, false) {
            continue;
        }
        let score = (hit.score * 1000.).round() / 1000.;
        output.push(if group{
            let snippet=body.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(240).collect::<String>();
            json!({"id":item.id,"location":item.location,"title":item.title,"kind":"file","source":"semantic","snippet":snippet,"score":score})
        }else{
            json!({"path":item.location,"title":item.title,"text":body,"score":score})
        });
        if output.len() == limit {
            break;
        }
    }
    if scope(&s.settings().value.semantic_search) != scope(cfg) {
        return Ok(vec![]);
    }
    Ok(output)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn document(path: &str, passages: &[&str]) -> Document {
        Document {
            path: path.into(),
            stamp: "1".into(),
            passages: passages.iter().map(|t| (t.to_string(), vec![])).collect(),
        }
    }
    #[test]
    fn a_later_run_reads_only_what_changed_and_writes_nothing_otherwise() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("index.sqlite");
        fs::write(&file, "").unwrap();
        let mut db = connect(&file, true).unwrap();
        assert_eq!(keep(&db, "all", "/a.png", "1").unwrap(), None);
        let read = [
            document("/a.png", &[]),
            document("/b.txt", &["Tea"]),
            document("/gone.png", &[]),
        ];
        save(&mut db, "all", &read).unwrap();
        prune(&db).unwrap();
        drop(db);

        let written = || fs::metadata(&file).unwrap().modified().unwrap();
        let before = written();
        let db = connect(&file, true).unwrap();
        for (path, text) in [("/a.png", false), ("/b.txt", true), ("/gone.png", false)] {
            assert_eq!(keep(&db, "all", path, "1").unwrap(), Some(text), "{path}");
        }
        assert_eq!(prune(&db).unwrap(), 0);
        drop(db);
        assert_eq!(written(), before);

        let mut db = connect(&file, true).unwrap();
        assert_eq!(keep(&db, "all", "/a.png", "2").unwrap(), None);
        assert_eq!(keep(&db, "other", "/b.txt", "1").unwrap(), None);
        assert_eq!(keep(&db, "all", "/b.txt", "1").unwrap(), Some(true));
        save(&mut db, "all", &[document("/a.png", &["Now with text"])]).unwrap();
        assert_eq!(prune(&db).unwrap(), 1);
        let left = |sql| db.query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap();
        assert_eq!(left("SELECT count(*) FROM documents"), 2);
        assert_eq!(left("SELECT count(*) FROM passages"), 2);
    }
}
