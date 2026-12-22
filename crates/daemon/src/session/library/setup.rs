//! Setting up the offline library: putting archives in use, taking them out of
//! use, and what is in use. Port of the reference `offline_setup.py`.
//!
//! What can be chosen is `choices.rs`.
//!
//! `use_choice` takes `folder:<path>` (every archive in a found folder),
//! `archive:<path>` (one opened `.zim` file, read where it is; a path inside
//! Happy Bot's private stores other than its archive folder is refused)
//! or `books` (downloads into Happy Bot's archive folder through `queue`).
//! `apply` gives the reader tool server the folder and saves the `library`
//! settings. The reader is openzim-mcp `READER_VERSION` in advanced mode, run
//! from an `openzim-mcp` program on `PATH` or Happy Bot's private environment, with its rate
//! limit raised for whole pages (`READER_ENV`), marked read-only and lending
//! the AI only `AI_TOOLS`. Before the first archive is saved the reader is
//! started once in the MCP sandbox and asked for a title; if that fails the
//! settings stay as they were. Like the reference, a missing reader is
//! installed into the private feature runtime (`packages`). `adopt_reader`
//! moves readers the KDE version launched through `uvx` onto that program.
//!
//! `remove` stops using one archive (the last turns the library off) and
//! `turn_off` removes the reader. Files always stay on disk and the message
//! says where. Every settings change goes through `Profile::change` and then
//! `schedule::sync`, which keeps the monthly timer in step.
use super::{catalog, fetch, queue, schedule, shelf};
use crate::session::{Session, packages, platform::files, search::mcp, storage};
use happy_bot_core::schema::{Config, ToolServer};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

const READER_VERSION: &str = "3.5.2";
pub(super) const READER_ENV: [(&str, &str); 2] = [
    ("OPENZIM_MCP_RATE_LIMIT__REQUESTS_PER_SECOND", "200"),
    ("OPENZIM_MCP_RATE_LIMIT__BURST_SIZE", "600"),
];
pub(super) const SERVER_NAME: &str = "library";
const AI_TOOLS: [&str; 3] = ["zim_query", "zim_search", "zim_get"];
const FIRST_START: Duration = Duration::from_secs(240);
const MAX_PICKS: usize = 60;

/// The tool-server entry that reads the archives in `folders`. The reader is
/// `openzim-mcp` from `PATH` or Happy Bot's private environment, installed
/// there when missing, as the reference `feature_runtime` does. `uvx` is not
/// used: it needs a writable cache, which the read-only tool sandbox denies.
pub(super) async fn reader_entry(folders: &[String], offline: bool) -> Result<Value, String> {
    let command = reader_program(offline).await?;
    let mut args: Vec<String> = vec!["--mode".into(), "advanced".into()];
    args.extend(folders.iter().cloned());
    let env: BTreeMap<_, _> = READER_ENV.into_iter().collect();
    Ok(
        json!({"command":command,"args":args,"env":env,"enabled":true,"read_only":true,"tools":AI_TOOLS}),
    )
}
/// The reader program's path, installing the pinned package when allowed.
pub(super) async fn reader_program(offline: bool) -> Result<String, String> {
    let package = format!("openzim-mcp=={READER_VERSION}");
    let found = tokio::task::spawn_blocking(move || {
        packages::executable(&package, "openzim-mcp", !offline, offline)
    })
    .await
    .map_err(|_| "The offline reader could not be installed.".to_owned())?;
    match found {
        Ok(Some(path)) => Ok(path.to_string_lossy().into_owned()),
        Ok(None) | Err(_) if offline => Err(
            "The offline reader still needs to be installed. Allow downloads in Privacy, then retry setup."
                .into(),
        ),
        Ok(None) => Err("The offline reader could not be installed.".into()),
        Err(e) => Err(e.message),
    }
}

/// Start the reader once and look up one title, so nothing broken is saved.
async fn test(entry: &Value, archive: &Path, offline: bool) -> Result<(), String> {
    let server: ToolServer = serde_json::from_value(entry.clone())
        .map_err(|_| "The archive reader would not start: invalid reader settings".to_owned())?;
    let params = json!({"name":"zim_search","arguments":{"query":"Earth","mode":"title","limit":1,
        "zim_file_path":archive}});
    let result = mcp::invoke_within(&server, offline, params, FIRST_START)
        .await
        .map_err(|e| format!("The archive reader would not start: {}", e.message))?;
    if result["isError"] == true {
        let text: String = super::reader::text(&result).chars().take(200).collect();
        return Err(format!(
            "The archive reader could not read the archive: {text}"
        ));
    }
    Ok(())
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| s.as_str().map(str::to_owned))
        .collect()
}
fn unique(items: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    items
        .into_iter()
        .filter(|i| seen.insert(i.clone()))
        .collect()
}
/// A settings change, then the monthly timer brought in step with it.
async fn change(
    s: &Session,
    edit: impl FnOnce(&mut Value) -> crate::session::api::Result<()>,
) -> Result<Config, String> {
    let saved = s.profile().change(edit).map_err(|e| e.message)?;
    let _ = schedule::sync(&saved.value).await;
    Ok(saved.value.clone())
}
/// The reader's environment as saved, real values included, so that changing
/// its arguments never loses them in the redacted settings document.
fn real_env(c: &Config, server: &str) -> Value {
    c.tool_servers.get(server).map_or(json!({}), |e| {
        json!(e.env.clone().into_iter().collect::<BTreeMap<_, _>>())
    })
}

/// Put `books` (archives in `folder`) in use beside what already is.
pub(super) async fn apply(
    s: &Session,
    folder: &Path,
    books: &[String],
    auto_update: bool,
    first: bool,
) -> Result<String, String> {
    let present = shelf::newest(folder);
    let books: Vec<String> = unique(books.iter().cloned())
        .into_iter()
        .filter(|b| present.iter().any(|a| &a.book == b))
        .collect();
    let Some(first_book) = books.first() else {
        return Err(format!(
            "There is no archive in {} any more.",
            folder.display()
        ));
    };
    let current = s.settings();
    let c = &current.value;
    let offline = c.agent.local_only;
    let folder = folder.to_string_lossy().into_owned();
    let folders = unique(
        shelf::settings(c)
            .folders
            .into_iter()
            .chain([folder.clone()]),
    );
    let entry = reader_entry(&folders, offline).await?;
    if first {
        let archive = &present.iter().find(|a| &a.book == first_book).unwrap().path;
        test(&entry, archive, offline).await?;
    }
    let added = books.clone();
    let saved = change(s, move |doc| {
        let saved = doc["library"].clone();
        let name = match saved["server"].as_str() {
            Some(n) if !n.is_empty() => n.to_owned(),
            _ => SERVER_NAME.to_owned(),
        };
        let every = unique(strings(&saved["folders"]).into_iter().chain([folder]));
        let kept_elsewhere = every
            .iter()
            .all(|f| !shelf::updated_elsewhere(Path::new(f)).is_empty());
        let keep = (auto_update || saved["auto_update"] == true) && !kept_elsewhere;
        let mut reader = entry.clone();
        let args = strings(&entry["args"]);
        let prefix = &args[..args.len() - folders.len()];
        reader["args"] = json!(prefix.iter().chain(&every).collect::<Vec<_>>());
        doc["tool_servers"][&name] = reader;
        doc["library"] = json!({"server":name,"folders":every,
            "books":unique(strings(&saved["books"]).into_iter().chain(added)),
            "auto_update":keep,"download_monthly":keep && saved["download_monthly"] == true});
        Ok(())
    })
    .await?;
    let titles: Vec<String> = books.iter().map(|b| catalog::title(b)).collect();
    let mut message = if titles.len() == 1 {
        format!("{} is ready.", titles[0])
    } else {
        format!("{} archives are ready.", titles.len())
    };
    if shelf::settings(&saved).auto_update {
        let problem = schedule::error();
        message.push(' ');
        message.push_str(if problem.is_empty() {
            "Monthly update checks are on."
        } else {
            &problem
        });
    }
    Ok(message)
}

fn downloads(c: &Config, books: &[Value]) -> Result<Vec<fetch::Download>, String> {
    if books.is_empty() || books.len() > MAX_PICKS {
        return Err("Choose at least one archive to download.".into());
    }
    let folder = storage::library(c);
    let names = unique(
        books
            .iter()
            .map(|b| b.as_str().map_or_else(|| b.to_string(), str::to_owned)),
    );
    names
        .into_iter()
        .map(|book| {
            let directory = catalog::directory_for(&book);
            if directory.is_empty() {
                return Err("Choose downloads from the list of available archives.".to_owned());
            }
            Ok(fetch::Download {
                book,
                directory: directory.into(),
                folder: folder.clone(),
                existing: false,
            })
        })
        .collect()
}

/// Use one of `choices`, or download `books` in the background.
pub(super) async fn use_choice(
    s: &Arc<Session>,
    choice: &str,
    auto_update: bool,
    books: Option<&Vec<Value>>,
) -> Result<Value, String> {
    let c = s.settings().value.clone();
    if let Some(books) = books {
        let queue = downloads(&c, books)?;
        if c.agent.local_only {
            return Err("Downloads are turned off by Local only.".into());
        }
        // Say now, not after hours of downloading, if the archives could not be read.
        reader_entry(&[queue[0].folder.to_string_lossy().into_owned()], false).await?;
        queue::start(s, queue, queue::After::PutInUse { auto_update })?;
        return Ok(
            json!({"ok":true,"started":true,"message":"Downloading… you can close this; it carries on."}),
        );
    }
    let (kind, value) = choice.split_once(':').unwrap_or((choice, ""));
    let message = match kind {
        "archive" => {
            let refused = || "Choose a ZIM archive file from this computer.".to_owned();
            let path = Path::new(value);
            if !path.is_absolute() || value.chars().any(char::is_control) {
                return Err(refused());
            }
            let path = path.canonicalize().map_err(|_| refused())?;
            let own = storage::library(&c).canonicalize().unwrap_or_default();
            if files::private_roots().iter().any(|r| path.starts_with(r)) && !path.starts_with(&own)
            {
                return Err("Happy Bot keeps this location private. Choose another file.".into());
            }
            let archive = Some(&path)
                .filter(|p| p.is_file())
                .and_then(|p| shelf::parse(p))
                .ok_or("Choose a .zim archive whose name has only letters, digits, dots, dashes and underscores.")?;
            apply(s, &archive.folder(), &[archive.book], false, true).await?
        }
        "folder" => {
            let folder = PathBuf::from(value);
            if !shelf::find_folders(&c).contains(&folder) {
                return Err("That folder no longer holds archives.".into());
            }
            let books: Vec<_> = shelf::newest(&folder).into_iter().map(|a| a.book).collect();
            apply(s, &folder, &books, auto_update, true).await?
        }
        _ => return Err("That choice is not offered any more.".into()),
    };
    Ok(json!({"ok":true,"message":message}))
}

/// Stop using every archive and remove the reader; the files stay.
pub(super) async fn turn_off(s: &Session) -> Result<Value, String> {
    queue::cancel(s);
    let library = shelf::settings(&s.settings().value);
    let server = library.server.clone();
    change(s, move |doc| {
        if !server.is_empty()
            && let Some(servers) = doc["tool_servers"].as_object_mut()
        {
            servers.remove(&server);
        }
        doc["library"] = json!({"server":"","folders":[],"books":[],"auto_update":false,"download_monthly":false});
        Ok(())
    })
    .await?;
    let mut message = "The offline library is off.".to_owned();
    if !library.folders.is_empty() {
        message += &format!(
            " The archives are still in {}; delete them there to free the space.",
            library.folders.join(", ")
        );
    }
    Ok(json!({"ok":true,"message":message}))
}

/// Stop using one archive; the last one turns the library off.
pub(super) async fn remove(s: &Session, book: &str) -> Result<Value, String> {
    let c = s.settings().value.clone();
    let library = shelf::settings(&c);
    if !library.books.iter().any(|b| b == book) {
        return Err("That archive is not in use.".into());
    }
    let books: Vec<String> = library
        .books
        .iter()
        .filter(|b| *b != book)
        .cloned()
        .collect();
    if books.is_empty() {
        return turn_off(s).await;
    }
    let gone = shelf::in_use(&library).into_iter().find(|a| a.book == book);
    let kept: BTreeSet<PathBuf> = shelf::in_use(&happy_bot_core::schema::Library {
        books: books.clone(),
        ..library.clone()
    })
    .iter()
    .map(shelf::Archive::folder)
    .collect();
    let dropped = gone
        .as_ref()
        .map(shelf::Archive::folder)
        .filter(|f| !kept.contains(f))
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_default();
    let env = real_env(&c, &library.server);
    let (name, server) = (book.to_owned(), library.server.clone());
    change(s, move |doc| {
        let lib = &mut doc["library"];
        lib["books"] = json!(
            strings(&lib["books"])
                .into_iter()
                .filter(|b| *b != name)
                .collect::<Vec<_>>()
        );
        lib["folders"] = json!(
            strings(&lib["folders"])
                .into_iter()
                .filter(|f| *f != dropped)
                .collect::<Vec<_>>()
        );
        if let Some(entry) = doc["tool_servers"]
            .get_mut(&server)
            .filter(|e| e.is_object())
        {
            entry["args"] = json!(
                strings(&entry["args"])
                    .into_iter()
                    .filter(|a| *a != dropped)
                    .collect::<Vec<_>>()
            );
            entry["env"] = env;
        }
        Ok(())
    })
    .await?;
    let mut message = format!("{} is no longer used.", catalog::title(book));
    if let Some(gone) = gone {
        message += &format!(
            " Its file is still in {}; delete it there to free the space.",
            gone.folder().display()
        );
    }
    Ok(json!({"ok":true,"message":message}))
}

/// An archive on disk with its catalog description, as the page shows it.
pub(super) fn shown(archive: &shelf::Archive) -> Value {
    let mut v = archive.describe();
    if let (Some(out), Value::Object(more)) = (v.as_object_mut(), catalog::describe(&archive.book))
    {
        out.extend(more)
    }
    v
}
/// What is in use, for the setup page (`GET /library`).
pub(super) fn status(s: &Session) -> Value {
    let c = &s.settings().value;
    let library = shelf::settings(c);
    let used = shelf::in_use(&library);
    let updatable: BTreeSet<String> = super::updates::updatable(c)
        .into_iter()
        .map(|(a, _)| a.book)
        .collect();
    let connected = c
        .tool_servers
        .get(&library.server)
        .is_some_and(|e| e.enabled);
    let elsewhere = used
        .iter()
        .map(|a| shelf::updated_elsewhere(&a.folder()))
        .find(|r| !r.is_empty())
        .unwrap_or_default();
    let archives: Vec<Value> = used
        .iter()
        .map(|a| {
            let mut v = shown(a);
            v["updatable"] = updatable.contains(&a.book).into();
            v
        })
        .collect();
    let missing: Vec<String> = library
        .books
        .iter()
        .filter(|b| !used.iter().any(|a| &&a.book == b))
        .map(|b| catalog::title(b))
        .collect();
    json!({"ok":true,"set_up":connected && !used.is_empty(),"folders":library.folders,"books":library.books,
        "archives":archives,"missing":missing,"auto_update":library.auto_update,
        "download_monthly":library.download_monthly,"schedule_error":schedule::error(),
        "updated_elsewhere":if updatable.is_empty() { elsewhere } else { "" },
        "download":queue::snapshot(s)})
}

/// Readers the reference set up through `uvx` cannot start in the read-only
/// tool sandbox. Point such an entry at the same pinned version installed in
/// the private feature runtime, keeping its folders, environment and tools.
/// Runs at daemon start; Local Only only reuses an existing installation.
pub(super) async fn adopt_reader(s: &Arc<Session>) {
    let c = s.settings().value.clone();
    let name = shelf::settings(&c).server;
    let Some(entry) = c.tool_servers.get(&name) else {
        return;
    };
    let package = format!("openzim-mcp=={READER_VERSION}");
    if entry.command != "uvx"
        || entry.args.get(..3) != Some(&["--from".to_owned(), package, "openzim-mcp".to_owned()])
    {
        return;
    }
    let program = match reader_program(c.agent.local_only).await {
        Ok(p) => p,
        Err(e) => {
            eprintln!("The offline reader could not be moved off uvx: {e}");
            return;
        }
    };
    let rest: Vec<String> = entry.args[3..].to_vec();
    let saved = s.profile().change(|doc| {
        let server = &mut doc["tool_servers"][&name];
        if server["command"] != "uvx" {
            return Ok(());
        }
        server["command"] = program.clone().into();
        server["args"] = json!(rest);
        Ok(())
    });
    if let Err(e) = saved {
        eprintln!(
            "The offline reader could not be moved off uvx: {}",
            e.message
        );
    }
}
