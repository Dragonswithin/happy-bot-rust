//! Per-call risk, precheck and approval wording for the file and shell tools.
//!
//! The catalogue gives each operation a default risk. As in Happy Bot KDE's
//! `ToolRegistry.assess` and `precheck`, a call whose effect depends on its
//! arguments is judged here before the permission gate runs: a write that
//! replaces an existing file, a target under a system path, several renames,
//! the second single `move_path` of a request, or a dangerous shell command
//! becomes `danger`; a folder that already exists is only a `read`. A call that
//! cannot succeed (a missing source, a move into the trash, an impossible
//! rename list, a private path) carries a `problem` and is refused before the
//! user is asked. `tools::dispatch` and `tools::serve` use the assessment for
//! the approval card's summary and reason, and `scope` hands what was seen at
//! assessment time (the destination's `State`) to the running owner through a
//! task-local `Call`, so a destination that changed while the user decided is
//! refused rather than overwritten. Calls from other programs are assessed the
//! same way; a call outside a scope is checked afresh by its owner.
//!
//! Assessment is synchronous metadata work. `work` runs owner jobs on Tokio's
//! blocking pool without a time limit, because a half-finished move or copy
//! must complete and record its undo entry; `shorten` applies the reference's
//! 8000-character result limit with a visible marker. `owns` and `run` are the
//! single entry from `tools::registry` and `tools::invoke` to these owners.
use super::{
    Answer, CATALOG, Fault, Result, Turn, Value, archives, conversions, developer, files, git,
    inspect, listing, moves, observe, paths, renames, services, shell, trash,
};
use crate::session::{platform, process};
use std::{
    future::Future,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// What the gate needs to know about one call.
pub(in crate::session) struct Assessment {
    pub risk: &'static str,
    pub reason: String,
    pub summary: String,
    pub problem: Option<Fault>,
    pub(super) state: State,
}
impl Assessment {
    pub(super) fn new(risk: &'static str) -> Self {
        Self {
            risk,
            reason: String::new(),
            summary: String::new(),
            problem: None,
            state: State::Fresh,
        }
    }
    pub(super) fn danger(reason: impl Into<String>) -> Self {
        Self::new("danger").because(reason)
    }
    pub(super) fn because(mut self, reason: impl Into<String>) -> Self {
        self.reason = reason.into();
        self
    }
    pub(super) fn with(mut self, state: State) -> Self {
        self.state = state;
        self
    }
    /// The context the running owner sees for this call.
    pub(in crate::session) fn call(&self, id: &Value) -> Call {
        Call {
            id: id.clone(),
            state: Some(self.state.clone()),
            progress: None,
        }
    }
}

/// What a destination was when the call was assessed.
#[derive(Clone, Debug, Default)]
pub(super) enum State {
    #[default]
    Fresh,
    Stamp(Option<paths::Stamp>),
    Landing(PathBuf, Option<paths::Identity>),
    Folder(Option<paths::Identity>),
}

#[derive(Clone, Default)]
pub(in crate::session) struct Call {
    pub id: Value,
    state: Option<State>,
    pub(super) progress: Option<Arc<Progress>>,
}
impl Call {
    /// A call the gate did not assess, known only by its id (for progress events).
    pub(in crate::session) fn unassessed(id: &Value) -> Self {
        Self {
            id: id.clone(),
            state: None,
            progress: None,
        }
    }
}
tokio::task_local! {
    static CALL: Call;
}
/// Run `job` with `call` visible to the owners it reaches.
pub(in crate::session) async fn scope<T>(call: Call, job: impl Future<Output = T>) -> T {
    CALL.scope(call, job).await
}
/// The assessed state of the running call; `None` when it was not assessed by the gate.
pub(super) fn assessed() -> Option<State> {
    CALL.try_with(|c| c.state.clone()).ok().flatten()
}
/// The running call's id, for progress events.
pub(super) fn call_id() -> Value {
    CALL.try_with(|c| c.id.clone()).unwrap_or_default()
}

/// A turn polls one tool at a time. A blocking writer cannot be interrupted
/// by dropping its JoinHandle, so keep polling through its recorded result.
#[derive(Default)]
pub(in crate::session) struct Progress {
    writing: AtomicBool,
    cancelled: AtomicBool,
}
impl Progress {
    pub(in crate::session) fn cancel_and_drain(&self) -> bool {
        self.cancelled.store(true, Ordering::Release);
        self.writing.load(Ordering::Acquire)
    }
    pub(super) fn check(&self) -> Result<()> {
        if self.cancelled.load(Ordering::Acquire) {
            return Err(Fault::new("cancelled", "Not run: the user cancelled."));
        }
        Ok(())
    }
}

/// Also usable after waiting for a writer lock, before the first change.
pub(in crate::session) fn before_commit() -> Result<()> {
    if let Ok(Some(progress)) = CALL.try_with(|c| c.progress.clone()) {
        progress.check()?;
    }
    Ok(())
}

pub(in crate::session) async fn commit<T: Send + 'static>(
    job: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    let Ok(call) = CALL.try_with(Clone::clone) else {
        return work(job).await;
    };
    let Some(progress) = call.progress.clone() else {
        return work(job).await;
    };
    progress.writing.store(true, Ordering::Release);
    let result = work(move || {
        CALL.sync_scope(call, || {
            before_commit()?;
            job()
        })
    })
    .await;
    progress.writing.store(false, Ordering::Release);
    result
}

/// Run a blocking owner job to completion on the blocking pool.
pub(super) async fn work<T: Send + 'static>(
    job: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(job)
        .await
        .map_err(|_| Fault::failed("The operation stopped unexpectedly."))?
}

/// Run a program without a shell; a missing program is `unavailable`, never a failure of the request.
pub(super) async fn outcome(
    name: &str,
    args: &[impl AsRef<std::ffi::OsStr>],
    seconds: u64,
) -> Result<process::Output> {
    let Some(binary) = platform::files::program(name) else {
        return Err(Fault::new(
            "unavailable",
            format!("the '{name}' command is not installed"),
        ));
    };
    let mut command = tokio::process::Command::new(binary);
    command.args(args).env("LC_ALL", "C.UTF-8");
    process::run(&mut command, &[], 4 * 1024 * 1024, seconds).await
}
/// The reference's `run_checked`: standard output, or the program's own error as the failure.
pub(super) async fn checked(
    name: &str,
    args: &[impl AsRef<std::ffi::OsStr>],
    seconds: u64,
) -> Result<String> {
    let out = outcome(name, args, seconds).await?;
    if !out.success {
        let text = if out.stderr.is_empty() {
            &out.stdout
        } else {
            &out.stderr
        };
        let text = String::from_utf8_lossy(text).trim().to_owned();
        return Err(Fault::failed(if text.is_empty() {
            format!("{name} failed")
        } else {
            text
        }));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// Happy Bot KDE's `registry.shorten`: cut long results with a visible marker.
pub(super) fn shorten(text: String) -> String {
    const LIMIT: usize = 8000;
    let total = text.chars().count();
    if total <= LIMIT {
        return text;
    }
    let head: String = text.chars().take(LIMIT).collect();
    format!(
        "{}\n[result cut: {} more characters not shown]",
        head.trim_end(),
        total - LIMIT
    )
}

/// Run an operation of one of these owners for this turn.
pub(super) async fn run(turn: &mut Turn, name: &str, args: &Value) -> Result<Answer> {
    let ws = turn.chat.workspace.clone();
    let text = if files::NAMES.contains(&name) {
        files::run(&ws, name, args).await?
    } else if moves::NAMES.contains(&name) {
        moves::run(&ws, name, args).await?
    } else if renames::NAMES.contains(&name) {
        renames::run(&ws, args).await?
    } else if trash::NAMES.contains(&name) {
        trash::run(&ws, name, args).await?
    } else if archives::NAMES.contains(&name) {
        archives::run(&ws, name, args).await?
    } else if conversions::NAMES.contains(&name) {
        conversions::run(&ws, name, args).await?
    } else if inspect::NAMES.contains(&name) {
        inspect::run(&ws, name, args).await?
    } else if listing::NAMES.contains(&name) {
        listing::run(&ws, name, args).await?
    } else if shell::NAMES.contains(&name) {
        shell::run(turn, name, args).await?
    } else if services::NAMES.contains(&name) {
        services::run(name, args).await?
    } else if developer::NAMES.contains(&name) {
        developer::run(turn, name, args).await?
    } else if git::NAMES.contains(&name) {
        git::run(&ws, name, args).await?
    } else {
        return observe::run(&ws, name, args).await;
    };
    Ok(text.into())
}

/// Whether one of these owners implements `name`.
pub(super) fn owns(name: &str) -> bool {
    [
        files::NAMES,
        moves::NAMES,
        renames::NAMES,
        trash::NAMES,
        archives::NAMES,
        conversions::NAMES,
        inspect::NAMES,
        listing::NAMES,
        shell::NAMES,
        developer::NAMES,
        services::NAMES,
        git::NAMES,
        observe::NAMES,
    ]
    .iter()
    .any(|names| names.contains(&name))
}

fn arg<'a>(args: &'a Value, key: &str) -> &'a str {
    args[key].as_str().unwrap_or("?")
}
/// The reference's one-line description of a call, for the approval card.
fn summary(name: &str, a: &Value) -> String {
    match name {
        "edit_text_file" => format!("Edit the text in {}", arg(a, "path")),
        "make_directory" => format!("Create folder {}", arg(a, "path")),
        "move_path" => format!("Move {} to {}", arg(a, "source"), arg(a, "destination")),
        "copy_path" => format!("Copy {} to {}", arg(a, "source"), arg(a, "destination")),
        "trash_path" => format!("Move to {}: {}", trash::NAME, arg(a, "path")),
        "create_archive" => format!("Create the archive {}", arg(a, "archive")),
        "extract_archive" => format!("Extract {}", arg(a, "archive")),
        "list_archive" => format!("Look inside {}", arg(a, "archive")),
        "convert_file" => format!("Convert {} to {}", arg(a, "path"), arg(a, "to")),
        "edit_images" => format!(
            "Edit {} picture(s)",
            a["paths"].as_array().map_or(0, Vec::len)
        ),
        "pdf_pages" => format!("PDF {} into {}", arg(a, "action"), arg(a, "output")),
        "find_duplicates" => format!("Look for duplicates in {}", arg(a, "folder")),
        "find_files" => format!("Look through {}", arg(a, "folder")),
        "list_trash" => format!("Look in the {}", trash::NAME),
        "restore_from_trash" => format!(
            "Restore {} from the {}",
            arg(a, "original_path"),
            trash::NAME
        ),
        "compare" => "Compare files".into(),
        "text_from_image" => format!("Read the text in {}", arg(a, "path")),
        "set_permissions" => format!("Make {} {}", arg(a, "path"), arg(a, "mode")),
        "read_journal" => "Read the system log".into(),
        "user_services" => "List background services".into(),
        "user_service_action" => {
            let action = arg(a, "action");
            let mut letters = action.chars();
            let first = letters.next().map(|c| c.to_uppercase().to_string());
            format!(
                "{}{} the service {}",
                first.unwrap_or_default(),
                letters.as_str(),
                arg(a, "unit")
            )
        }
        "processes" => "Check running programs".into(),
        "stop_process" => format!("Stop {}", arg(a, "process")),
        "git_summary" => format!("Check the repository {}", arg(a, "repository")),
        "git_diff" => "Read repository changes".into(),
        "containers" => "Check containers".into(),
        "network_check" => format!("Check the connection to {}", arg(a, "host")),
        "open_in_editor" => format!("Open {} in the editor", arg(a, "path")),
        "run_command" => format!(
            "Run: {}",
            a["command"]
                .as_str()
                .unwrap_or("")
                .chars()
                .take(300)
                .collect::<String>()
        ),
        "run_in_terminal" => format!(
            "Open a terminal running: {}",
            a["command"]
                .as_str()
                .unwrap_or("")
                .chars()
                .take(300)
                .collect::<String>()
        ),
        "recent_files" => "Check recently used files".into(),
        "file_origin" => format!("Check where {} came from", arg(a, "path")),
        "search_project" => format!(
            "Search inside {}",
            a["folder"].as_str().unwrap_or("the project")
        ),
        _ => name.replace('_', " "),
    }
}

/// Judge one call. `moves` counts the `move_path` calls that already succeeded in this request.
pub(in crate::session) fn assess(
    workspace: &str,
    name: &str,
    args: &Value,
    moves: usize,
) -> Option<Assessment> {
    if !owns(name) {
        return None;
    }
    let base = match CATALOG[name]["risk"].as_str() {
        Some("read") => "read",
        Some("change") => "change",
        _ => "danger",
    };
    let judged = if files::NAMES.contains(&name) {
        files::assess(workspace, name, args)
    } else if moves::NAMES.contains(&name) {
        moves::assess(workspace, name, args, moves)
    } else if renames::NAMES.contains(&name) {
        renames::assess(workspace, args)
    } else if shell::NAMES.contains(&name) {
        shell::assess(workspace, name, args)
    } else if name == "trash_path" {
        trash::assess(workspace, args)
    } else if name == "stop_process" {
        Ok(Assessment::danger("the program's unsaved work is lost"))
    } else {
        Ok(Assessment::new(base))
    };
    let mut assessment = judged.unwrap_or_else(|e| {
        let mut refused = Assessment::new(base);
        refused.problem = Some(e);
        refused
    });
    if assessment.summary.is_empty() {
        assessment.summary = summary(name, args);
    }
    Some(assessment)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn long_results_are_cut_with_a_marker() {
        let cut = shorten("x".repeat(8010));
        assert!(cut.ends_with("[result cut: 10 more characters not shown]"));
        assert_eq!(shorten("short".into()), "short");
    }
    #[test]
    fn summaries_follow_the_reference() {
        assert_eq!(
            summary(
                "user_service_action",
                &json!({"action":"restart","unit":"x.service"})
            ),
            "Restart the service x.service"
        );
        assert_eq!(
            summary("search_project", &json!({})),
            "Search inside the project"
        );
        assert!(assess("", "current_time", &json!({}), 0).is_none());
        let stop = assess("", "stop_process", &json!({"process":"1"}), 0);
        assert_eq!(
            stop.map(|a| a.risk),
            cfg!(target_os = "linux").then_some("danger")
        );
    }
}
