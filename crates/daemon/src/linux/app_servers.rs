//! Installed applications that bring their own tools for AI: a command line
//! named `<program>-cli` whose `mcp` command serves the application's commands
//! over stdio, as every Craft app's does.
//!
//! - `installed` finds them for the settings page.
//! - `of` recognizes a configured tool server as such an application. It is
//!   decided from the command and the menu each time, not stored, so existing
//!   settings and older releases keep working. `search::mcp` sends those
//!   servers here and every other stdio server to the search sandbox.
//! - `call` and `list` use one kept session per server (`session`), because an
//!   application holds open documents between calls. The application gets the
//!   access it has when the user opens it, except Happy Bot's private stores
//!   (`tools::sandbox::application`). One that can confine its file access is
//!   given the home folder; some refuse to start without that limit.
//!
//! Approval is decided before a call reaches this module (`tools::Connected`).
mod installed;
mod session;

pub(super) use installed::{Found, find, offer};

use super::{
    api::{Fault, Result, blocking},
    platform::{self, applications, files},
    process, store,
    tools::sandbox::{self, Access},
};
use happy_bot_core::schema::{Config, ToolServer};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::Mutex,
    time::{Duration, SystemTime},
};
use tokio::process::Command;

/// Seconds a command line may take to describe itself.
const HELP_SECONDS: u64 = 5;
const HELP_BYTES: usize = 512 * 1024;
/// The least time one step in an application may take; exports are slow.
const STEP: Duration = Duration::from_secs(120);
const CONFINE: [&str; 2] = ["--automation-read-root", "--automation-write-root"];

/// An installed application with its own tool server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct App {
    /// The name shown to people ("DeckCraft").
    pub title: String,
    /// The command line without its arguments: a program, or `flatpak run …`.
    cli: Vec<String>,
    /// The configured arguments, starting with `mcp`.
    args: Vec<String>,
}

/// The program an `Exec` line starts, without quotes or arguments.
fn executable(exec: &str) -> &str {
    let exec = exec.trim();
    match exec.strip_prefix('"') {
        Some(rest) => rest.split('"').next().unwrap_or_default(),
        None => exec.split_whitespace().next().unwrap_or_default(),
    }
}
fn base(path: &str) -> &str {
    Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
}
/// A server's launch, taken apart.
struct Launch {
    /// The command line before `mcp`: a program, or `flatpak run …`.
    cli: Vec<String>,
    /// `mcp` and what follows it.
    args: Vec<String>,
    /// The application's own program.
    program: String,
    flatpak: Option<String>,
}
/// `server`'s launch when it has the form of an application's command line.
fn parts(server: &ToolServer) -> Option<Launch> {
    if !server.url.is_empty() {
        return None;
    }
    let serve = server.args.iter().position(|a| a == "mcp")?;
    let (before, args) = server.args.split_at(serve);
    let mut cli = vec![server.command.clone()];
    cli.extend_from_slice(before);
    let (program, flatpak) = if base(&server.command) == "flatpak" {
        let program = before
            .iter()
            .find_map(|a| a.strip_prefix("--command=")?.strip_suffix("-cli"))?;
        let id = before.last().filter(|a| !a.starts_with('-'))?;
        if before.first()? != "run" {
            return None;
        }
        (program, Some(id.clone()))
    } else {
        let program = base(&server.command).strip_suffix("-cli")?;
        if !before.is_empty() || program.is_empty() {
            return None;
        }
        (program, None)
    };
    Some(Launch {
        cli,
        args: args.to_vec(),
        program: program.to_owned(),
        flatpak,
    })
}
/// The menu entry of the application `program` (or Flatpak `id`) starts.
fn menu_title(program: &str, id: Option<&str>) -> Option<String> {
    applications::installed().into_iter().find_map(|app| {
        let entry = applications::fields(&app.path)?;
        let same = match id {
            Some(id) => entry.get("X-Flatpak").is_some_and(|v| v == id),
            None => base(executable(entry.get("Exec")?)) == program,
        };
        same.then_some(app.name)
    })
}
/// The application `server` belongs to; `None` for any other tool server.
pub(super) async fn of(server: &ToolServer) -> Option<App> {
    // An application stays recognized while the daemon runs; without its
    // command line a call fails to start and says so.
    static KNOWN: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());
    let Launch {
        cli,
        args,
        program,
        flatpak,
    } = parts(server)?;
    let key = cli.join("\0");
    let known = KNOWN.lock().unwrap().get(&key).cloned();
    let title = match known {
        Some(title) => title,
        None => {
            let title = blocking(move || Ok(menu_title(&program, flatpak.as_deref())))
                .await
                .ok()??;
            KNOWN.lock().unwrap().insert(key, title.clone());
            title
        }
    };
    Some(App { title, cli, args })
}

/// What `command` prints, read-only and offline. A Flatpak needs its own
/// runtime files, so it is only kept offline.
async fn help(cli: &[String], args: &[&str]) -> String {
    let mut command = cli.to_vec();
    command.extend(args.iter().map(|a| (*a).to_owned()));
    let access = if base(&cli[0]) == "flatpak" {
        Access::Work { local_only: true }
    } else {
        Access::Look
    };
    let Ok(Ok(line)) =
        tokio::task::spawn_blocking(move || sandbox::application(&command, access)).await
    else {
        return String::new();
    };
    let mut command = Command::new(&line[0]);
    command.args(&line[1..]);
    match process::run(&mut command, &[], HELP_BYTES, HELP_SECONDS).await {
        Ok(out) => format!(
            "{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
        Err(_) => String::new(),
    }
}
/// Whether the application can limit its file access to a folder; asked once
/// per installed version.
async fn confines(cli: &[String]) -> bool {
    type Asked = BTreeMap<(String, Option<SystemTime>), bool>;
    static ASKED: Mutex<Asked> = Mutex::new(BTreeMap::new());
    let changed = std::fs::metadata(&cli[0]).and_then(|m| m.modified()).ok();
    let key = (cli.join("\0"), changed);
    if let Some(known) = ASKED.lock().unwrap().get(&key) {
        return *known;
    }
    let (own, all) = tokio::join!(help(cli, &["mcp", "--help"]), help(cli, &["--help"]));
    let found = CONFINE
        .iter()
        .all(|flag| own.contains(flag) || all.contains(flag));
    ASKED.lock().unwrap().insert(key, found);
    found
}
/// The full command for a session. Arguments the user added are kept as they are.
async fn command(app: &App) -> Vec<String> {
    let mut line = app.cli.clone();
    line.extend(app.args.iter().cloned());
    if app.args.len() == 1 && confines(&app.cli).await {
        let home = platform::home().to_string_lossy().into_owned();
        for flag in CONFINE {
            line.extend([flag.to_owned(), home.clone()]);
        }
    }
    line
}
/// One session's identity: the server as configured, its environment included.
fn key(server: &ToolServer, local_only: bool) -> String {
    store::hash(format!("{local_only}:{}:{:?}", json!(server), server.env).as_bytes())
}
/// Whether any text in `value` names a location `test` accepts, read as the
/// application would: it starts in the home folder.
fn names(value: &Value, test: fn(&Path) -> bool) -> bool {
    match value {
        Value::String(text) => {
            let text = text.strip_prefix("file://").unwrap_or(text);
            test(&platform::home().join(text.strip_prefix("~/").unwrap_or(text)))
        }
        Value::Array(list) => list.iter().any(|v| names(v, test)),
        Value::Object(map) => map.values().any(|v| names(v, test)),
        _ => false,
    }
}
/// Whether a call to an application names an existing file, which it could
/// replace. Other stdio servers cannot write, so this is false for them.
pub(super) fn touches_file(server: &ToolServer, args: &Value) -> bool {
    parts(server).is_some() && names(args, Path::is_file)
}
/// Whether an argument names a private Happy Bot store or another process's
/// view of the files, which the sandbox's covers cannot hide.
fn protected(args: &Value) -> bool {
    names(args, files::protected)
}
/// Run one of the application's tools (`params` of `tools/call`) in its kept session.
pub(super) async fn call(
    server: &ToolServer,
    app: &App,
    local_only: bool,
    params: Value,
    limit: Duration,
) -> Result {
    if protected(&params) {
        return Err(Fault::denied("That location is private to Happy Bot."));
    }
    session::call(
        &key(server, local_only),
        session::Launch {
            title: app.title.clone(),
            command: command(app).await,
            env: server.env.clone(),
            local_only,
        },
        params,
        limit.max(STEP),
    )
    .await
}
/// The application's `tools/list` result, from its running session or a
/// session that ends with this request.
pub(super) async fn list(server: &ToolServer, app: &App, local_only: bool) -> Result {
    session::list(
        &key(server, local_only),
        session::Launch {
            title: app.title.clone(),
            command: command(app).await,
            env: server.env.clone(),
            local_only,
        },
    )
    .await
}
/// The usage advice the application gave when it last started, or "".
pub(super) fn guide(server: &ToolServer, local_only: bool) -> String {
    session::guide(&key(server, local_only))
}
/// End the sessions of servers that were removed, changed or switched off.
pub(super) fn retain(config: &Config) {
    let keep = config
        .tool_servers
        .values()
        .filter(|server| server.enabled && parts(server).is_some())
        .map(|server| key(server, config.agent.local_only))
        .collect::<Vec<_>>();
    session::retain(&keep);
}

/// The settings entry for an application's server: discovered on demand, with
/// approval only for dangerous calls.
pub(super) fn entry(command: &str, args: &[String], description: &str) -> Value {
    json!({"command":command,"args":args,"env":{},"enabled":true,"read_only":false,"tools":null,
        "url":"","headers":{},"on_demand":true,"approve_each_call":false,"description":description})
}

#[cfg(test)]
mod tests {
    use super::*;
    fn server(command: &str, args: &[&str]) -> ToolServer {
        ToolServer {
            command: command.into(),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
            ..Default::default()
        }
    }
    #[test]
    fn only_an_applications_own_command_line_is_split() {
        let app = parts(&server("/usr/bin/deckcraft-cli", &["mcp", "--sample"])).unwrap();
        assert_eq!((app.cli.len(), app.args.len()), (1, 2));
        assert_eq!((app.program.as_str(), app.flatpak), ("deckcraft", None));
        let app = parts(&server(
            "flatpak",
            &[
                "run",
                "--command=deckcraft-cli",
                "ai.storyteller.deckcraft",
                "mcp",
            ],
        ))
        .unwrap();
        assert_eq!(app.cli.len(), 4);
        assert_eq!(app.program, "deckcraft");
        assert_eq!(app.flatpak.unwrap(), "ai.storyteller.deckcraft");
        for (command, args) in [
            ("/usr/bin/python", &["server.py", "mcp"][..]),
            ("/usr/bin/tool-cli", &["serve"]),
            ("/usr/bin/tool-cli", &["--flag", "mcp"]),
            ("/usr/bin/-cli", &["mcp"]),
            ("flatpak", &["run", "org.example.App", "mcp"]),
            (
                "flatpak",
                &["install", "--command=a-cli", "org.example.App", "mcp"],
            ),
        ] {
            assert!(
                parts(&server(command, args)).is_none(),
                "{command} {args:?}"
            );
        }
        let mut remote = server("/usr/bin/deckcraft-cli", &["mcp"]);
        remote.url = "http://127.0.0.1:1/mcp".into();
        assert!(parts(&remote).is_none());
    }
    #[test]
    fn a_changed_environment_is_another_session() {
        let mut one = server("/usr/bin/deckcraft-cli", &["mcp"]);
        let before = key(&one, false);
        assert_ne!(before, key(&one, true));
        one.env.insert("KEY".into(), "changed".into());
        assert_ne!(before, key(&one, false));
    }
    #[test]
    fn private_locations_are_refused_at_any_depth() {
        assert!(protected(
            &json!({"steps":[{"path":"/proc/1/root/etc/passwd"}]})
        ));
        assert!(protected(&json!("file:///proc/self/environ")));
        assert!(!protected(
            &json!({"path":"/tmp/deck.pptx","text":"/ or proc"})
        ));
    }
    #[test]
    fn an_existing_file_is_noticed_however_it_is_written() {
        let app = server("/usr/bin/deckcraft-cli", &["mcp"]);
        let file = std::env::current_exe().unwrap();
        let up = "../".repeat(platform::home().components().count());
        let relative = format!("{up}{}", file.strip_prefix("/").unwrap().display());
        for path in [
            file.display().to_string(),
            format!("file://{}", file.display()),
            format!("~/{relative}"),
            relative,
        ] {
            let args = json!({"steps":[{"path":path}]});
            assert!(touches_file(&app, &args), "{path}");
            assert!(!touches_file(&server("/usr/bin/python", &["mcp"]), &args));
        }
        assert!(!touches_file(
            &app,
            &json!({"path":"no such file","count":3})
        ));
    }
}
