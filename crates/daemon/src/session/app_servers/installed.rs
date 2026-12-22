//! Finds installed applications that serve their own tools.
//!
//! `find` reads the application menu, looks for a command line named
//! `<program>-cli` beside each application (or inside its Flatpak) and asks it
//! only for `--help`, read-only and offline, to see whether it has an `mcp`
//! command. `offer` describes one to `search::discovery`, which lists it and
//! adds it to the settings when the user chooses it. Nothing is stored here.
use super::super::{
    api::blocking,
    platform::{applications, files},
    store,
};
use super::{base, entry, executable, help};
use regex::Regex;
use serde_json::{Map, Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::LazyLock,
};

const MAX_SUMMARY_CHARS: usize = 120;
/// Command lines asked at the same time.
const AT_ONCE: usize = 8;
/// `mcp` listed as a command in a `--help` text.
static SERVES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^\s*(?:\S+-cli\s+)?mcp\b").unwrap());

/// An application `find` offers.
pub(in crate::session) struct Found {
    pub name: String,
    pub title: String,
    pub icon: String,
    pub description: String,
    pub desktop: PathBuf,
    pub cli: Vec<String>,
}
/// The command line beside a menu entry's program or inside its Flatpak.
fn beside(entry: &BTreeMap<String, String>) -> Option<(String, Vec<String>)> {
    if let Some(id) = entry.get("X-Flatpak") {
        let program = id.rsplit('.').next()?.to_lowercase();
        let inside = format!("flatpak/app/{id}/current/active/files/bin/{program}-cli");
        let present = [applications::data_home(), "/var/lib".into()]
            .iter()
            .any(|root| root.join(&inside).is_file());
        let flatpak = files::program("flatpak")?;
        return present.then(|| {
            let cli = vec![
                flatpak.to_string_lossy().into_owned(),
                "run".into(),
                format!("--command={program}-cli"),
                id.clone(),
            ];
            (program, cli)
        });
    }
    let exec = executable(entry.get("Exec")?);
    let program = base(exec);
    if program.is_empty() {
        return None;
    }
    let name = format!("{program}-cli");
    let cli = Some(Path::new(exec).with_file_name(&name))
        .filter(|p| p.is_absolute() && p.is_file())
        .or_else(|| files::program(&name))?;
    Some((
        program.to_lowercase(),
        vec![cli.to_string_lossy().into_owned()],
    ))
}
fn candidates() -> Vec<Found> {
    let mut found: Vec<Found> = vec![];
    for app in applications::installed() {
        let Some(entry) = applications::fields(&app.path) else {
            continue;
        };
        let Some((name, cli)) = beside(&entry) else {
            continue;
        };
        if found.iter().any(|f| f.name == name) {
            continue;
        }
        let about = [&app.comment, &app.generic]
            .into_iter()
            .find(|s| !s.trim().is_empty())
            .map(|s| format!("{}: {}", app.name, s.trim()))
            .unwrap_or_else(|| app.name.clone());
        found.push(Found {
            name,
            title: app.name,
            icon: entry.get("Icon").cloned().unwrap_or_default(),
            description: about.chars().take(MAX_SUMMARY_CHARS).collect(),
            desktop: app.path,
            cli,
        });
    }
    found
}
/// Installed applications whose command line serves tools, by name.
pub(in crate::session) async fn find() -> Vec<Found> {
    let Ok(all) = blocking(|| Ok(candidates())).await else {
        return vec![];
    };
    let mut served = vec![];
    let mut all = all.into_iter();
    while all.len() > 0 {
        let asked = all.by_ref().take(AT_ONCE).map(|app| async move {
            let text = help(&app.cli, &["--help"]).await;
            SERVES.is_match(&text).then_some(app)
        });
        served.extend(
            futures_util::future::join_all(asked)
                .await
                .into_iter()
                .flatten(),
        );
    }
    served
}
/// What an application's server entry looks like to `search::discovery`.
pub(in crate::session) fn offer(app: &Found) -> (Map<String, Value>, Value) {
    let mut args = app.cli[1..].to_vec();
    args.push("mcp".into());
    let path = app.desktop.to_string_lossy();
    let launch = store::hash(
        json!([path, app.name, app.cli[0], args])
            .to_string()
            .as_bytes(),
    );
    let public = json!({"name":app.name,"title":app.title,"icon":app.icon,"kind":"app",
        "source":"Installed app","source_path":path,"launch_id":launch,"command":app.cli[0],
        "args":args,"env_names":[]});
    let Value::Object(public) = public else {
        unreachable!("an object literal")
    };
    (public, entry(&app.cli[0], &args, &app.description))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn help_texts_and_exec_lines_are_read() {
        for text in [
            "Commands:\n  mcp        Run the MCP server\n",
            "usage:\n  gridcraft-cli mcp [--connect PORT]",
            "pdfcraft-cli mcp    [--root DIR]",
        ] {
            assert!(SERVES.is_match(text), "{text}");
        }
        for text in ["Reads .mcp files", "  mcpx  other", "see docs/mcp.md"] {
            assert!(!SERVES.is_match(text), "{text}");
        }
        assert_eq!(executable("/usr/bin/kate -b %U"), "/usr/bin/kate");
        assert_eq!(executable("\"/opt/My App/app\" %F"), "/opt/My App/app");
        assert_eq!(executable(""), "");
    }
}
