//! Start programs and open files the way a Linux desktop does.
//!
//! `windows/launch.rs` offers the same functions to the shared `files` module.
//! Nothing here starts a program: callers get a command to run after their
//! own checks.
use crate::home;
use happy_bot_core::search::{Backend, Outcome, Problem};
use std::{
    env,
    fs::Metadata,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::Command,
};

pub fn program(name: &str) -> Option<PathBuf> {
    env::split_paths(&env::var_os("PATH")?)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|file| {
            file.metadata()
                .is_ok_and(|m| m.is_file() && m.mode() & 0o111 != 0)
        })
}

/// Kernel views of processes and devices, which are no files of the user.
pub fn system_view(path: &Path) -> bool {
    ["/proc", "/sys", "/dev"]
        .into_iter()
        .any(|p| path.starts_with(p))
}
/// Whether opening this file would run it instead of showing it. Desktop
/// entries go through the registered application path, never here.
pub fn runs_code(path: &Path, meta: &Metadata) -> bool {
    meta.mode() & 0o111 != 0
        || path
            .extension()
            .is_some_and(|v| v.eq_ignore_ascii_case("desktop"))
}

/// Something that was checked and can be started once.
pub type Launch = Command;

pub fn desktop_opener(location: &str) -> Outcome<Launch> {
    let mut cmd = if let Some(path) = program("xdg-open") {
        Command::new(path)
    } else if let Some(path) = program("gio") {
        let mut c = Command::new(path);
        c.arg("open");
        c
    } else {
        return Err(Problem::new(
            "unavailable",
            "Install xdg-open or GIO to open files.",
        ));
    };
    cmd.arg(location);
    Ok(cmd)
}

/// The folders that belong to the user.
pub(crate) fn bases() -> Vec<PathBuf> {
    vec![home()]
}
/// No index here is read inside this process.
pub(crate) fn system_index(_: &str, _: usize) -> Outcome<Vec<PathBuf>> {
    Err(Problem::invalid("Unsupported file index."))
}
/// Whether this file index can be used here.
pub fn index_ready(backend: Backend) -> bool {
    match backend {
        Backend::Folders => true,
        Backend::Baloo => program("baloosearch6").is_some(),
        Backend::Plocate => program("plocate").is_some(),
        _ => false,
    }
}
// These are the index selectors saved by the KDE setup flow.
pub fn index_command(backend: Backend, text: &str, limit: usize) -> Outcome<Command> {
    let words = text.split_whitespace().take(6);
    let mut cmd = match backend {
        Backend::Baloo => {
            let exe = program("baloosearch6").ok_or(Problem::new(
                "unavailable",
                "Baloo search is not installed.",
            ))?;
            let mut c = Command::new(exe);
            c.arg("-l")
                .arg((limit * 4).to_string())
                .arg("-d")
                .arg(home());
            c
        }
        Backend::Plocate => {
            let exe = program("plocate")
                .ok_or(Problem::new("unavailable", "plocate is not installed."))?;
            let mut c = Command::new(exe);
            if let Some(db) = env::var_os("HAPPY_BOT_PLOCATE_DB") {
                if !Path::new(&db).is_absolute() {
                    return Err(Problem::invalid(
                        "Choose an absolute plocate database path.",
                    ));
                }
                c.arg("-d").arg(db);
            }
            c.args(["-i", "-b", "-0", "-l", "2000"]);
            c
        }
        _ => return Err(Problem::invalid("Unsupported file index.")),
    };
    cmd.arg("--").args(words);
    Ok(cmd)
}
