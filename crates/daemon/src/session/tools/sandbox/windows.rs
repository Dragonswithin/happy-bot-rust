//! What a command of the assistant may do on Windows.
//!
//! Linux decides the same in `tools/sandbox.rs`. `platform::protection` asks
//! Windows to enforce it, and a command that Windows cannot protect does not
//! run. A command reads the drives of this computer, never sees Happy Bot's own
//! folders (`storage_root` and the programs), reaches no service of this
//! computer and no window of the user, and changes the working folder and a
//! temporary folder of its own. `Access::Look` takes the network and the working
//! folder away as well.
//!
//! A private file with another hard link makes commands unavailable, because
//! the other name could expose it.
use super::{Fault, Result, paths};
use crate::session::platform::{self, disk, protection};
use std::{collections::BTreeMap, env, fs, path::Path, thread, time::Duration};
use tempfile::TempDir;
use tokio::process::Command;

/// What a command may change.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Access {
    /// Read files, change nothing, no network.
    Look,
    /// Work in its folder; the internet unless Local Only is on.
    Work { local_only: bool },
}
/// The `TEMP` of one command, deleted when this goes away. Windows needs a
/// moment to close the files of a program that was stopped.
pub(super) struct Temporary(Option<TempDir>);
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

/// Whether this Windows can protect a command.
pub(super) fn offered() -> bool {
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
    let rules = protection::Rules {
        directory: directory.clone(),
        writable: match access {
            Access::Look => vec![],
            Access::Work { .. } => vec![directory],
        },
        // The long name: Windows compares the text of a path.
        temporary: disk::canonicalize(temporary.path())
            .map_err(|_| Fault::failed("could not use the command's temporary folder"))?,
        hidden,
        internet: access == Access::Work { local_only: false },
        variables: BTreeMap::new(),
    };
    let script = protection::Program::Script(script.into());
    let command = protection::command(&starter, script, &rules, protection::Errors::WithOutput)
        .map_err(|e| Fault::invalid(e.to_string()))?;
    Ok((command.into(), Temporary(Some(temporary))))
}
