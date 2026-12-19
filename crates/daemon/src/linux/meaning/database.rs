use super::{
    potion::Encoder,
    source::{self, Exclusions},
    text,
};
use crate::linux::{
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
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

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
    let mode = if write {
        store::mkdir(p.parent().ok_or_else(store::storage)?).map_err(|_| store::storage())?;
        if !p.exists() {
            fs::File::options()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&p)
                .map_err(|_| store::storage())?;
        }
        OpenFlags::SQLITE_OPEN_READ_WRITE
    } else {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    };
    let db = Connection::open_with_flags(
        p,
        mode | OpenFlags::SQLITE_OPEN_NOFOLLOW | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(problem)?;
    db.busy_timeout(Duration::from_secs(3)).map_err(problem)?;
    db.execute_batch(
        "PRAGMA trusted_schema = OFF; PRAGMA foreign_keys = ON; PRAGMA temp_store = MEMORY;",
    )
    .map_err(problem)?;
    if write {
        db.execute_batch("PRAGMA secure_delete = ON;
            CREATE TABLE IF NOT EXISTS documents (path TEXT PRIMARY KEY, stamp TEXT NOT NULL, scope TEXT NOT NULL, seen TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS passages (file TEXT NOT NULL REFERENCES documents(path) ON DELETE CASCADE, content TEXT NOT NULL, vector BLOB NOT NULL);
            CREATE INDEX IF NOT EXISTS passages_by_file ON passages(file);").map_err(problem)?;
    }
    Ok(db)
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
    let run = store::random_id()?;
    state.change(|status| {
        status["phase"] = "indexing".into();
        status["message"] = "Indexing documents".into();
        status["total"] = paths.len().into();
    });
    for (i, path) in paths.into_iter().enumerate() {
        if state.stopped() {
            return Ok(());
        }
        if i % 50 == 0 && scope(&s.settings().value.semantic_search) != key {
            return Err(Fault::failed("The document selection changed."));
        }
        let Some(name) = path.to_str() else { continue };
        state.change(|status| status["current"] = json!(name));
        let mut ok = false;
        if let Some((file, stamp)) = source::open(&path, &cfg) {
            let kept = db
                .execute(
                    "UPDATE documents SET seen=?1 WHERE path=?2 AND stamp=?3 AND scope=?4",
                    params![run, name, stamp, key],
                )
                .map_err(problem)?;
            if kept > 0 {
                ok = true
            } else if let Some(bytes) = source::bytes(file, &path, &cfg) {
                let handle = tokio::runtime::Handle::current();
                let result = handle.block_on(async {
                    tokio::select! {
                        _=state.interrupted()=>None,
                        r=text::extract(&path,&bytes,cfg.ocr,cfg.max_chars as usize)=>r.ok()
                    }
                });
                if let Some(body) = result.filter(|t| {
                    !t.trim().is_empty()
                        && !search::private(t, &s.settings().value, &s.token, false)
                }) && source::open(&path, &cfg).is_some_and(|(_, after)| after == stamp)
                {
                    let title = path
                        .file_stem()
                        .and_then(|t| t.to_str())
                        .unwrap_or_default();
                    let rows = text::passages(title, &body);
                    let mut data = vec![];
                    for content in rows {
                        if state.stopped() {
                            return Ok(());
                        }
                        let vector = model
                            .encode(&content)
                            .into_iter()
                            .flat_map(f32::to_le_bytes)
                            .collect::<Vec<_>>();
                        data.push((content, vector));
                    }
                    let tx = db.transaction().map_err(problem)?;
                    tx.execute("DELETE FROM documents WHERE path=?1", [name])
                        .map_err(problem)?;
                    tx.execute(
                        "INSERT INTO documents VALUES(?1,?2,?3,?4)",
                        params![name, stamp, key, run],
                    )
                    .map_err(problem)?;
                    {
                        let mut insert = tx
                            .prepare_cached("INSERT INTO passages VALUES(?1,?2,?3)")
                            .map_err(problem)?;
                        for (content, vector) in data {
                            insert
                                .execute(params![name, content, vector])
                                .map_err(problem)?;
                        }
                    }
                    tx.commit().map_err(problem)?;
                    ok = true;
                }
            }
        }
        state.change(|status| {
            status["indexed"] = (i + 1).into();
            if !ok {
                status["skipped"] = (status["skipped"].as_u64().unwrap_or(0) + 1).into();
                if let Some(problems) = status["problems"].as_array_mut()
                    && problems.len() < 50
                {
                    problems.push(json!(name));
                }
            }
        });
    }
    if !state.stopped() {
        db.execute("DELETE FROM documents WHERE seen!=?1", [run])
            .map_err(problem)?;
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
