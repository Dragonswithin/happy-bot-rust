//! What a command of the assistant and a tool program may do on Windows.
//!
//! Linux decides the same in `tools/sandbox.rs`. `platform::protection` asks
//! Windows to enforce it, and a command that Windows cannot protect does not
//! run. A command reads the drives of this computer, never sees Happy Bot's own
//! folders (`storage_root` and the programs), reaches no service of this
//! computer and no window of the user, and changes the working folder and a
//! temporary folder of its own. `Access::Look` takes the network and the working
//! folder away as well. A tool program (`search::stdio`) starts in the home
//! folder and changes only its temporary folder. `git` looks at a repository
//! with `Access::Look`, because a repository can name programs of its own.
//!
//! A private file with another hard link makes commands unavailable, because
//! the other name could expose it.
//!
//! `keep_index` makes the index that PowerShell needs to find commands quickly
//! (`protection::index`) in the background and keeps it with the private data.
use super::{Fault, Result, paths};
use crate::session::{
    platform::{self, disk, protection},
    process, store,
};
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};
use tempfile::TempDir;
use tokio::process::Command;

/// What a command may change.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Access {
    /// Read files, change nothing, no network.
    Look,
    /// Work in its folder; the internet unless Local Only is on.
    Work { local_only: bool },
    /// Read files and change nothing; the internet unless Local Only is on.
    Tool { local_only: bool },
}
/// The folder that belongs to one command, deleted when this goes away. Windows
/// needs a moment to close the files of a program that was stopped.
pub(in crate::session) struct Temporary(Option<TempDir>);
impl Drop for Temporary {
    fn drop(&mut self) {
        let Some(folder) = self.0.take().map(TempDir::keep) else {
            return;
        };
        thread::spawn(move || {
            for _ in 0..20 {
                match fs::remove_dir_all(&folder) {
                    Err(_) if folder.exists() => thread::sleep(Duration::from_millis(250)),
                    _ => return,
                }
            }
        });
    }
}

/// How long an index of PowerShell's modules is kept.
const INDEX_AGE: Duration = Duration::from_secs(30 * 24 * 60 * 60);

fn index() -> PathBuf {
    platform::data_root().join("powershell-modules")
}
/// Make the index of PowerShell's modules when it is missing or old. It keeps a
/// processor busy for a while, so the first minute belongs to the user's login.
pub(in crate::session) async fn keep_index() {
    tokio::time::sleep(Duration::from_secs(60)).await;
    let prepared = tokio::task::spawn_blocking(|| {
        let recent = fs::metadata(index())
            .and_then(|about| about.modified())
            .is_ok_and(|at| at.elapsed().is_ok_and(|age| age < INDEX_AGE));
        (offered() && !recent).then(|| {
            protected(
                protection::Program::Script(protection::index::MAKE.into()),
                &platform::home(),
                Access::Look,
                BTreeMap::new(),
                protection::Errors::Apart,
            )
        })
    })
    .await;
    let Ok(Some(Ok((mut command, temporary)))) = prepared else {
        return;
    };
    // Without an index commands still work, some of them slowly.
    let made = process::run(&mut command, &[], 64 * 1024, 300).await;
    let _ = tokio::task::spawn_blocking(move || {
        let folder = temporary.0.as_ref().filter(|_| made.is_ok())?;
        let found = protection::index::made(folder.path()).ok()?;
        store::replace(&index(), &found).ok()
    })
    .await;
}

/// Whether this Windows can protect a command.
pub(in crate::session) fn offered() -> bool {
    protection::offered()
}
fn linked(entry: &Path, budget: &mut usize) -> bool {
    let Ok(facts) = disk::facts_at(entry) else {
        return false;
    };
    if entry.is_file() {
        return facts.links > 1;
    }
    // A link is not followed; what it leads to has no private name of its own.
    if entry.is_symlink() || !entry.is_dir() {
        return false;
    }
    fs::read_dir(entry)
        .into_iter()
        .flatten()
        .flatten()
        .any(|item| {
            *budget = budget.saturating_sub(1);
            *budget > 0 && linked(&item.path(), budget)
        })
}
/// Prepare `script` for PowerShell in the folder `directory`, with its error
/// output in the standard output. Keep the second value until it has ended.
pub(super) fn shell(
    script: &str,
    directory: &Path,
    access: Access,
) -> Result<(Command, Temporary)> {
    paths::checked(directory, false)?;
    protected(
        protection::Program::Script(script.into()),
        directory,
        access,
        BTreeMap::new(),
        protection::Errors::WithOutput,
    )
}
/// Prepare Git to look at the repository in `directory`, with its error output
/// apart. Keep the second value until it has ended.
pub(super) fn git(arguments: &[&str], directory: &Path) -> Result<(Command, Temporary)> {
    paths::checked(directory, false)?;
    let arguments: Vec<_> = arguments.iter().map(|a| a.to_string()).collect();
    let program = protection::Program::named("git", &arguments)
        .map_err(|_| Fault::new("unavailable", "Git for Windows is not installed."))?;
    protected(
        program,
        directory,
        Access::Look,
        BTreeMap::new(),
        protection::Errors::Apart,
    )
}
/// Prepare the tool program that people call `command`. Keep the second value
/// until it has ended.
pub(in crate::session) fn program(
    command: &str,
    arguments: &[String],
    variables: &BTreeMap<String, String>,
    local_only: bool,
) -> Result<(Command, Temporary)> {
    let program = protection::Program::named(command, arguments)
        .map_err(|e| Fault::invalid(e.to_string()))?;
    protected(
        program,
        &platform::home(),
        Access::Tool { local_only },
        variables.clone(),
        protection::Errors::Apart,
    )
}
fn protected(
    program: protection::Program,
    directory: &Path,
    access: Access,
    variables: BTreeMap<String, String>,
    errors: protection::Errors,
) -> Result<(Command, Temporary)> {
    let directory = disk::canonicalize(directory).map_err(|_| {
        Fault::invalid(format!(
            "the working directory {} does not exist",
            directory.display()
        ))
    })?;
    if directory.parent().is_none() {
        return Err(Fault::denied("Choose a working folder for this command."));
    }
    let unavailable = |why: String| Fault::new("unavailable", why);
    let private = platform::storage_root();
    if linked(&private, &mut 200_000) {
        return Err(unavailable(
            "A private Happy Bot file has another hard link, so commands cannot be isolated."
                .into(),
        ));
    }
    let starter = env::current_exe().map_err(|e| unavailable(e.to_string()))?;
    let hidden = [Some(private.as_path()), starter.parent()]
        .into_iter()
        .flatten()
        .filter_map(|folder| disk::canonicalize(folder).ok())
        .collect();
    let temporary = tempfile::Builder::new()
        .prefix("happy-bot-command-")
        .tempdir()
        .map_err(|_| Fault::failed("could not create a temporary folder for the command"))?;
    let mut rules = protection::Rules {
        directory: directory.clone(),
        writable: match access {
            Access::Look | Access::Tool { .. } => vec![],
            Access::Work { .. } => vec![directory],
        },
        // The long name: Windows compares the text of a path.
        temporary: disk::canonicalize(temporary.path())
            .map_err(|_| Fault::failed("could not use the command's temporary folder"))?,
        hidden,
        internet: matches!(
            access,
            Access::Work { local_only: false } | Access::Tool { local_only: false }
        ),
        variables,
    };
    protection::index::lend(&index(), &mut rules)
        .map_err(|_| Fault::failed("could not use the command's temporary folder"))?;
    let command = protection::command(&starter, program, &rules, errors)
        .map_err(|e| Fault::invalid(e.to_string()))?;
    Ok((command.into(), Temporary(Some(temporary))))
}
