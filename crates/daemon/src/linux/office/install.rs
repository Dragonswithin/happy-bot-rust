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
//! stays open until the user presses a key. `run` polls for the status file
//! or the window closing, at most `WAIT`, then deletes both files. The job
//! `office` reports `{"state","suite","error"}`.
use super::super::{
    api::{Fault, Result},
    platform, store,
};
use happy_bot_platform::DesktopPlatform;
use std::{path::Path, process::Stdio, time::Duration};
use tokio::time::Instant;

const WAIT: Duration = Duration::from_secs(4 * 3600);

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\"'\"'"))
}
/// Arguments that open `terminal` running `script` and keep it open.
pub(super) fn terminal_command(
    terminal: &str,
    command: &str,
    directory: &str,
    log: &str,
    status: &str,
) -> Vec<String> {
    let run = format!(
        "SHELL=\"$BASH\" script --quiet --flush --return --log-out {} --command {}; status=$?; echo $status > {}",
        quote(log),
        quote(command),
        quote(status)
    );
    let script = format!(
        "cd {} || exit 1; {run}\necho; echo \"Finished with exit status $status.\"; read -r -n 1 -s -p 'Press any key to close this window.'; exit $status",
        quote(directory)
    );
    let name = Path::new(terminal)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let mut out = vec![terminal.to_owned()];
    out.extend(
        match name {
            "konsole" => vec!["--separate", "-e"],
            "gnome-terminal" | "kgx" => vec!["--"],
            "kitty" | "foot" => vec![],
            "wezterm" => vec!["start", "--"],
            _ => vec!["-e"],
        }
        .into_iter()
        .map(str::to_owned),
    );
    out.extend(["bash".into(), "-c".into(), script]);
    out
}
fn terminal(chosen: &str) -> Result<String> {
    if !chosen.is_empty() {
        return platform::files::program(chosen)
            .map(|p| p.to_string_lossy().into_owned())
            .ok_or_else(|| Fault::failed(format!("the terminal chosen in the assistant's settings ({chosen}) is not installed; tell the user to choose another under Behaviour in the assistant's settings")));
    }
    platform::Native
        .terminals()
        .into_iter()
        .find_map(platform::files::program)
        .map(|p| p.to_string_lossy().into_owned())
        .ok_or_else(|| Fault::failed("no supported terminal program is installed"))
}
/// Run `command` in a terminal and wait for it; Ok when it exited 0.
pub(super) async fn run(command: &str, chosen: &str) -> Result<()> {
    let program = terminal(chosen)?;
    let token = store::random_id()?;
    let work = platform::runtime_root();
    store::mkdir(&work).map_err(|_| store::storage())?;
    let log = work.join(format!("terminal-{}.log", &token[..12]));
    let status = work.join(format!("terminal-{}.status", &token[..12]));
    let args = terminal_command(
        &program,
        command,
        &platform::home().to_string_lossy(),
        &log.to_string_lossy(),
        &status.to_string_lossy(),
    );
    let mut window = tokio::process::Command::new(&args[0])
        .args(&args[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|_| Fault::failed("could not open a terminal"))?;
    let end = Instant::now() + WAIT;
    let outcome = loop {
        if status.exists() {
            tokio::time::sleep(Duration::from_millis(200)).await;
            let code = std::fs::read_to_string(&status).unwrap_or_else(|_| "?".into());
            break (
                code.trim() == "0",
                format!("finished with exit status {}", code.trim()),
            );
        }
        if window.try_wait().ok().flatten().is_some() && !status.exists() {
            break (
                false,
                "the terminal window was closed before the command finished".into(),
            );
        }
        if Instant::now() > end {
            break (
                false,
                "stopped waiting after the time limit; the terminal is still open".into(),
            );
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    };
    let output = std::fs::read_to_string(&log).unwrap_or_default();
    for path in [&log, &status] {
        let _ = std::fs::remove_file(path);
    }
    if window.try_wait().ok().flatten().is_none() {
        tokio::spawn(async move {
            let _ = window.wait().await;
        });
    }
    if outcome.0 {
        return Ok(());
    }
    let text = format!(
        "[{}]\n{}",
        outcome.1,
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn terminal_arguments_follow_the_reference() {
        let a = terminal_command(
            "/usr/bin/konsole",
            "flatpak install x",
            "/home/me",
            "/r/l",
            "/r/s",
        );
        assert_eq!(
            &a[..5],
            ["/usr/bin/konsole", "--separate", "-e", "bash", "-c"]
        );
        assert!(a[5].starts_with("cd '/home/me' || exit 1; SHELL=\"$BASH\" script --quiet --flush --return --log-out '/r/l' --command 'flatpak install x'; status=$?; echo $status > '/r/s'"));
        assert_eq!(terminal_command("/bin/foot", "x", "/", "l", "s")[1], "bash");
    }
}
