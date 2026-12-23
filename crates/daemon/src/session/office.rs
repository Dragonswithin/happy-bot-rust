//! Office apps: the `/office` routes for `OfficeSetup.qml` and the office
//! file tools (reference `office_routes.py` and `tools/office_tools.py`).
//!
//! Routes:
//! - `GET /office`: the chosen suite, every known suite with its installed
//!   apps (`suites::installed`), the recommended one, whether Happy Bot can
//!   work inside the Craft suite (`craft_control`) and the install job.
//! - `POST /office {suite}`: choose an installed suite ("" for none). The
//!   Craft suite also adds its apps' MCP servers on demand; another choice
//!   removes only the ones Happy Bot added.
//! - `POST /office/install {suite}` and `GET /office/install`: the per-user
//!   install in a terminal (`install`), as the background job `office`.
//!
//! Tools: `create_document`, `create_spreadsheet`, `create_presentation`
//! (`files`, `document`, `slides`) and `open_office_file`. New files go to the chat's
//! project folder or Documents, or an explicit folder; an existing file is
//! never replaced (" 2", " 3" is added); private folders are refused
//! (`documents::destination`). Each new file is saved atomically and
//! recorded for undo (`documents::commit`, kind `file_created`). The file
//! then opens in the chosen suite or with `xdg-open`; the receipt says which
//! was asked. On a computer without a desktop (`always_on`) nothing is opened
//! and the receipt says so. With the Craft suite chosen and all three of its command lines
//! running, the Craft app makes the file (`craft`); if it fails, Happy Bot
//! writes the file itself and the receipt says so, as for every other suite
//! (`files`, `document`, `slides`).
mod craft;
mod document;
mod files;
#[cfg(target_os = "linux")]
mod install;
mod slides;
mod suites;

#[cfg(windows)]
use super::absent::office_install as install;
use super::{
    Session,
    api::{Fault, Input, Result},
    attachments, documents, platform, store,
};
use happy_bot_core::schema::Config;
use happy_bot_platform::DesktopPlatform;
use happy_bot_platform::process::detach;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
};

pub(super) const NAMES: &[&str] = &[
    "create_document",
    "create_spreadsheet",
    "create_presentation",
    "open_office_file",
];
const MAX_PICTURE_BYTES: u64 = 25 * 1024 * 1024;

fn job(s: &Session) -> Value {
    let mut status = s.jobs.status("office");
    for key in ["suite", "error"] {
        if !status[key].is_string() {
            status[key] = "".into();
        }
    }
    status.as_object_mut().map(|o| o.remove("ok"));
    status
}
async fn view(s: &Session) -> Value {
    let flatpaks = suites::flatpaks().await;
    let listed = suites::installed(&flatpaks);
    let craft = listed
        .iter()
        .any(|v| v["id"] == "craft" && v["complete"] == true)
        && suites::craft_available(&flatpaks).await;
    json!({"ok":true,"suite":s.settings().value.office.suite,"suites":listed,
        "recommended":suites::RECOMMENDED,"craft_control":craft,"install":job(s)})
}
async fn save(s: &Session, r: &Input) -> Result {
    let chosen = r.arg("suite").to_owned();
    if !chosen.is_empty() && suites::suite(&chosen).is_none() {
        let ids: Vec<&str> = suites::SUITES.iter().map(|s| s.id).collect();
        return Err(Fault::invalid(format!(
            "'office': suite must be one of {}",
            ids.join(", ")
        )));
    }
    let flatpaks = suites::flatpaks().await;
    if !chosen.is_empty()
        && !suites::installed(&flatpaks)
            .iter()
            .any(|v| v["id"] == chosen && v["installed"] == true)
    {
        return Err(Fault::invalid("That office suite is not installed yet."));
    }
    let servers = if chosen == "craft" {
        suites::craft_servers(&flatpaks).await
    } else {
        Default::default()
    };
    s.profile()
        .change(|v| {
            v["office"] = json!({"suite":chosen});
            if !v["tool_servers"].is_object() {
                v["tool_servers"] = json!({});
            }
            let all = v["tool_servers"].as_object_mut().unwrap();
            all.retain(|name, entry| !suites::is_craft_server(name, entry));
            for (name, entry) in &servers {
                // A server of the user's own under one of these names stays.
                all.entry(name.clone()).or_insert_with(|| entry.clone());
            }
            Ok(())
        })
        .map_err(|e| Fault::invalid(e.message))?;
    Ok(view(s).await)
}
fn start_install(s: &Session, r: &Input) -> Result {
    let id = r.arg("suite").to_owned();
    let command = suites::install_command(&id);
    if command.is_empty() {
        return Err(Fault::invalid(
            "Happy Bot cannot install that suite; use its download page",
        ));
    }
    super::terminal::check_helpers()?;
    let work = s
        .jobs
        .start("office", &[], json!({"suite":id,"error":""}))
        .map_err(|_| Fault::invalid("an install is already running"))?;
    let terminal = s.settings().value.agent.terminal.clone();
    tokio::spawn(async move {
        let result = install::run(&command, &terminal)
            .await
            .map(|()| json!({"suite":id,"error":""}));
        work.finish(result);
    });
    let mut status = job(s);
    status["ok"] = true.into();
    Ok(status)
}
/// The routes listed in the module header.
pub(super) async fn route(s: Arc<Session>, r: &Input) -> Result {
    match (r.method.as_str(), r.path.as_str()) {
        ("GET", "/office") => Ok(view(&s).await),
        ("GET", _) => {
            let mut status = job(&s);
            status["ok"] = true.into();
            Ok(status)
        }
        (_, "/office") => save(&s, r).await,
        _ => start_install(&s, r),
    }
}

fn kind_of(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_lowercase();
    Some(match ext.as_str() {
        "xlsx" | "ods" | "csv" | "xls" => "spreadsheets",
        "docx" | "odt" | "doc" | "rtf" => "documents",
        "pptx" | "odp" | "ppt" => "presentations",
        _ => return None,
    })
}
fn target(c: &Config, workspace: &str, a: &Value, extension: &str) -> Result<PathBuf> {
    let title = a["title"]
        .as_str()
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if title.is_empty() {
        return Err(Fault::invalid("give the file a title"));
    }
    let cleaned: String = title
        .chars()
        .map(|ch| {
            if "/\\:*?\"<>|".contains(ch) || ch.is_control() {
                ' '
            } else {
                ch
            }
        })
        .collect();
    let mut name: String = cleaned.trim_matches([' ', '.']).chars().take(120).collect();
    if name.is_empty() {
        name = "Untitled".into();
    }
    let requested = match &a["folder"] {
        Value::Null => None,
        Value::String(s) if s.is_empty() => None,
        Value::String(s) => Some(s.clone()),
        _ => return Err(Fault::invalid("Give an output folder path.")),
    };
    let folder = match requested {
        Some(r) if Path::new(&r).is_absolute() => PathBuf::from(r),
        Some(r) if !workspace.is_empty() => Path::new(workspace).join(r),
        Some(_) => return Err(Fault::invalid("folder must be a full path")),
        None if !workspace.is_empty() => PathBuf::from(workspace),
        None => PathBuf::from(
            platform::Native
                .folders(&c.folders)
                .get("Documents")
                .cloned()
                .ok_or_else(|| Fault::invalid("folder must be a full path"))?,
        ),
    };
    let mut path = folder.join(format!("{name}{extension}"));
    let mut number = 2;
    while path.exists() || path.is_symlink() {
        path = folder.join(format!("{name} {number}{extension}"));
        number += 1;
    }
    documents::destination(&path)
}
async fn open(c: &Config, path: &Path, kind: &str) -> String {
    if super::always_on::on() {
        return " It was not opened, because this computer has no desktop.".into();
    }
    let suite = c.office.suite.as_str();
    let flatpaks = if suite.is_empty() {
        vec![]
    } else {
        suites::flatpaks().await
    };
    let mut command = suites::open_command(suite, kind, &path.to_string_lossy(), &flatpaks);
    let chosen = !command.is_empty();
    if !chosen && let Some(opener) = platform::files::program("xdg-open") {
        command = vec![
            opener.to_string_lossy().into_owned(),
            path.to_string_lossy().into_owned(),
        ];
    }
    if command.is_empty() {
        return " Could not request opening the file. No office launcher or desktop file opener was available.".into();
    }
    let mut opener = std::process::Command::new(&command[0]);
    detach(&mut opener).args(&command[1..]);
    let started = tokio::process::Command::from(opener)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    match started {
        Err(e) => format!(" Could not start the file opener: {e}."),
        Ok(mut child) => {
            tokio::spawn(async move {
                let _ = child.wait().await;
            });
            if !chosen {
                " Asked the desktop to open it with the default app.".into()
            } else {
                let app = suites::suite(suite)
                    .zip(suites::kind_index(kind))
                    .map_or("", |(s, i)| s.apps[i].name);
                format!(" Asked {app} to open it.")
            }
        }
    }
}
fn picture_problem(path: &Path) -> Result<Option<String>> {
    if !path.is_file() {
        return Ok(Some("is not a file".into()));
    }
    attachments::checked_path(&path.to_string_lossy())?;
    if path.metadata().map(|m| m.len()).unwrap_or(u64::MAX) > MAX_PICTURE_BYTES {
        return Ok(Some("is too large for a slide (at most 25 MB)".into()));
    }
    let head = store::bytes(path, MAX_PICTURE_BYTES)
        .ok()
        .flatten()
        .unwrap_or_default();
    Ok(
        (slides::picture_kind(&head).is_empty())
            .then(|| "is not a PNG, JPEG or GIF picture".into()),
    )
}
/// A slide's picture: its bytes and, when it is a file on this computer,
/// that file (the Craft app inserts it from there).
async fn slide_picture(c: &Config, wanted: &str) -> Result<Option<(Vec<u8>, Option<String>)>> {
    let wanted = wanted.trim();
    if wanted.is_empty() {
        return Ok(None);
    }
    let read = |p: &Path| {
        store::bytes(p, MAX_PICTURE_BYTES)
            .ok()
            .flatten()
            .ok_or_else(|| Fault::invalid(format!("slide picture {} is not a file", p.display())))
    };
    let path = Path::new(wanted);
    if path.is_absolute() {
        if let Some(problem) = picture_problem(path)? {
            return Err(Fault::invalid(format!("slide picture {wanted} {problem}")));
        }
        return read(path).map(|d| Some((d, Some(wanted.to_owned()))));
    }
    let hit = super::photos::remembered(wanted).ok_or_else(|| {
        Fault::invalid(format!(
            "slide picture '{wanted}' is neither a full path nor a photo search_photos just found"
        ))
    })?;
    let local = hit["location"].as_str().unwrap_or_default();
    if Path::new(local).is_absolute()
        && picture_problem(Path::new(local)).is_ok_and(|p| p.is_none())
    {
        return read(Path::new(local)).map(|d| Some((d, Some(local.to_owned()))));
    }
    let title = hit["title"]
        .as_str()
        .filter(|t| !t.is_empty())
        .unwrap_or(wanted);
    let data = super::photos::preview(c, wanted).await.map_err(|e| {
        Fault::invalid(format!(
            "the photo {title} cannot go on a slide: {}",
            e.message
        ))
    })?;
    if slides::picture_kind(&data).is_empty() {
        return Err(Fault::invalid(format!(
            "the photo {title} is not a PNG, JPEG or GIF picture"
        )));
    }
    Ok(Some((data, None)))
}
fn save_new(tool: &str, path: &Path, bytes: &[u8]) -> Result<()> {
    let _lock = documents::EDIT.lock().map_err(|_| store::storage())?;
    documents::commit(
        path,
        None,
        bytes,
        Some((tool, &format!("Created {}", path.display()))),
    )
}
/// One office tool's checked input.
enum Made {
    Sheet(String, Vec<Vec<files::Cell>>, Value),
    Document(String),
    /// The slides and each picture's original file, when it has one.
    Deck(Vec<slides::Slide>, Vec<Option<String>>),
}
/// The new file's bytes and the receipt's note: made by the Craft app when
/// the Craft suite is chosen and runs, else (or when it fails, said in the
/// note) by Happy Bot's own writer (reference `_make`).
async fn make(c: &Config, kind: &str, path: &Path, job: &Made) -> Result<(Vec<u8>, String)> {
    let mut note = String::new();
    if c.office.suite == "craft"
        && let Some(commands) = suites::craft_commands(&suites::flatpaks().await).await
    {
        let index = suites::kind_index(kind).unwrap_or_default();
        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let craft_job = match job {
            Made::Sheet(sheet, rows, chart) => craft::Job::Spreadsheet {
                sheet,
                rows,
                // `chart or None`: an empty object asks for no chart.
                chart: chart.as_object().filter(|o| !o.is_empty()).map(|_| {
                    let title = match &chart["title"] {
                        Value::Null | Value::Bool(false) => None,
                        Value::String(t) if t.is_empty() => None,
                        Value::String(t) => Some(t.clone()),
                        other => Some(other.to_string()),
                    };
                    (
                        chart["type"]
                            .as_str()
                            .filter(|t| !t.is_empty())
                            .unwrap_or("line"),
                        title,
                    )
                }),
            },
            Made::Document(text) => craft::Job::Document(text),
            Made::Deck(list, sources) => craft::Job::Presentation(list, sources),
        };
        match craft::make(&commands[index], &file_name, craft_job).await {
            Ok(bytes) => return Ok((bytes, note)),
            Err(e) => {
                let app = suites::SUITES[0].apps[index].name;
                note = format!(" ({app} failed: {e}; Happy Bot wrote the file itself.)");
            }
        }
    }
    let bytes = match job {
        Made::Sheet(sheet, rows, chart) => files::xlsx(sheet, rows, chart)?,
        Made::Document(text) => document::docx(text)?,
        Made::Deck(list, _) => slides::pptx(list)?,
    };
    Ok((bytes, note))
}
/// Run one office tool; the receipt text.
pub(super) async fn run(s: &Session, workspace: &str, name: &str, a: &Value) -> Result<String> {
    let settings = s.settings();
    let c = &settings.value;
    if name == "open_office_file" {
        let raw = a["path"].as_str().unwrap_or_default();
        let path = Path::new(raw);
        if !path.is_absolute() || !path.is_file() {
            return Err(Fault::invalid("give the full path of an existing file"));
        }
        let path = attachments::checked_path(raw)?;
        let kind = kind_of(&path).ok_or_else(|| {
            Fault::invalid("that is not an office file (documents, spreadsheets or presentations)")
        })?;
        return Ok(format!("{}:{}", path.display(), open(c, &path, kind).await));
    }
    let (kind, extension, job) = match name {
        "create_spreadsheet" => {
            let rows = files::checked_rows(&a["rows"])?;
            let chart = &a["chart"];
            if !chart.is_null()
                && (!chart.is_object()
                    || !files::CHART_TYPES.contains(&chart["type"].as_str().unwrap_or("line")))
            {
                return Err(Fault::invalid(format!(
                    "chart is {{\"type\": {}, \"title\"}}",
                    files::CHART_TYPES.join("|")
                )));
            }
            let sheet = a["sheet"]
                .as_str()
                .or(a["title"].as_str())
                .unwrap_or("Sheet1");
            let sheet = files::sheet_name(sheet);
            (
                "spreadsheets",
                ".xlsx",
                Made::Sheet(sheet, rows, chart.clone()),
            )
        }
        "create_document" => {
            let text = a["text"].as_str().unwrap_or_default();
            if text.trim().is_empty() {
                return Err(Fault::invalid("the document needs some text"));
            }
            ("documents", ".docx", Made::Document(text.to_owned()))
        }
        _ => {
            let list = a["slides"]
                .as_array()
                .filter(|l| !l.is_empty() && l.iter().all(Value::is_object))
                .ok_or_else(|| {
                    Fault::invalid(
                        "slides must be a list of {\"title\", \"points\": [...], \"picture\"}",
                    )
                })?;
            let (mut made, mut sources) = (vec![], vec![]);
            for slide in list {
                let points = match &slide["points"] {
                    Value::Null => vec![],
                    Value::Array(p) => p
                        .iter()
                        .map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_owned))
                        .collect(),
                    _ => return Err(Fault::invalid("each slide's points must be a list of text")),
                };
                let picture =
                    slide_picture(c, slide["picture"].as_str().unwrap_or_default()).await?;
                let (picture, source) = picture.map_or((None, None), |(d, s)| (Some(d), s));
                sources.push(source);
                made.push(slides::Slide {
                    title: slide["title"].as_str().unwrap_or_default().into(),
                    points,
                    picture,
                });
            }
            ("presentations", ".pptx", Made::Deck(made, sources))
        }
    };
    let path = target(c, workspace, a, extension)?;
    let (bytes, note) = make(c, kind, &path, &job).await?;
    let (tool, file) = (name.to_owned(), path.clone());
    super::tools::gate::commit(move || save_new(&tool, &file, &bytes)).await?;
    let opened = if a["open"] == false {
        String::new()
    } else {
        open(c, &path, kind).await
    };
    Ok(format!("Created {}.{note}{opened}", path.display()))
}
