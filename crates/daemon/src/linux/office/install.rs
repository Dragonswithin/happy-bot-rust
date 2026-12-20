//! Installing an office suite for this user in a terminal window the user
//! watches (reference `office_routes.InstallJob` with
//! `tools/shell.run_in_terminal`, sandbox off).
//!
//! The command is Happy Bot's own fixed per-user install
//! (`suites::install_command`), started by the user's press, so it runs
//! outside the command sandbox and also under Local Only. The terminal is
//! the one chosen in the settings or the first supported one installed
//! (native programs only; Flatpak terminals are not looked up yet). The
//! command runs under `script` so its output is logged, its exit status is
//! written to a private status file in the runtime folder, and the window
//! stays open until the user presses a key. The office job watches the
//! same terminal status and cleanup as the assistant.
use super::super::{
    api::{Fault, Result},
    platform,
    terminal::{Outcome, Window},
};
use happy_bot_platform::DesktopPlatform;
use std::{path::PathBuf, time::Duration};

fn terminal(chosen: &str) -> Result<PathBuf> {
    if !chosen.is_empty() {
        return platform::files::program(chosen)
            .ok_or_else(|| Fault::failed(format!("the terminal chosen in the assistant's settings ({chosen}) is not installed; tell the user to choose another under Behaviour in the assistant's settings")));
    }
    platform::Native
        .terminals()
        .into_iter()
        .find_map(platform::files::program)
        .ok_or_else(|| Fault::failed("no supported terminal program is installed"))
}
/// Run `command` in a terminal and wait for it; Ok when it exited 0.
pub(super) async fn run(command: &str, chosen: &str) -> Result<()> {
    let program = terminal(chosen)?;
    let window = Window::open(&program, command, &platform::home())?;
    let outcome = loop {
        if let Some(result) = window.outcome() {
            break result;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    };
    if matches!(outcome, Outcome::Finished(0)) {
        return Ok(());
    }
    let output = window.recent();
    let text = format!(
        "[{}]\n{}",
        outcome,
        if output.trim().is_empty() {
            "(no output recorded)"
        } else {
            output.trim()
        }
    );
    let tail: String = text
        .chars()
        .rev()
        .take(600)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    Err(Fault::failed(tail))
}
