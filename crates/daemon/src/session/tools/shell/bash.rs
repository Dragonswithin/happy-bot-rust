//! What `run_command` and `run_in_terminal` mean on Linux: Bash, judged by its own rules.
//!
//! `assess` classifies each command with `shell_risk::danger` (approval needed)
//! and `shell_reads::reads` (a `read`, so the "changes" policy does not ask);
//! everything else is `change`. Before approval a command that would ask for a
//! password is refused for `run_command` and pointed at `run_in_terminal`; an
//! administrator command that cannot work from here (privilege raising blocked,
//! or a package command missing `sudo`) is refused for both with the corrected
//! command. `start` runs `bash -c` inside `sandbox::shell`, without a terminal or
//! input, in its own process group, stdout and stderr merged.
use super::{
    super::{
        Fault, Result, Value, gate::Assessment, sandbox, shell_reads, shell_risk, shell_words,
    },
    Running,
};
use crate::session::{platform, process};
use regex::Regex;
use std::{os::fd::OwnedFd, path::Path, process::Stdio, sync::LazyLock};
use tokio::net::unix::pipe::Receiver;

pub(in crate::session::tools) const NAMES: &[&str] = &["run_command", "run_in_terminal"];

fn privilege_blocked() -> Option<&'static str> {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    status
        .lines()
        .any(|l| l.starts_with("NoNewPrivs:") && l.split_whitespace().nth(1) == Some("1"))
        .then_some("Happy Bot itself runs with privilege raising blocked (NoNewPrivileges), so sudo cannot work from it")
}
/// A separate interactive call for a direct native install or removal with plain package names.
fn with_sudo(command: &str) -> Option<String> {
    if command.contains(['\n', '\r']) {
        return None;
    }
    let words = shell_words::words(command)?;
    let program = words.first()?;
    let (folder, manager) = program.rsplit_once('/').unwrap_or(("", program));
    if words.len() < 3 || !["", "/bin", "/usr/bin", "/sbin", "/usr/sbin"].contains(&folder) {
        return None;
    }
    let operations: &[&str] = match manager {
        "pacman" => &["-S", "--sync", "-R", "-Rs", "-Rns", "--remove"],
        "apt" | "apt-get" | "dnf" | "dnf5" | "zypper" => &["install", "remove"],
        _ => return None,
    };
    if !operations.contains(&words[1].as_str()) {
        return None;
    }
    static NAME: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^[a-zA-Z0-9_+][a-zA-Z0-9._+:@-]*(?:/[a-zA-Z0-9_+][a-zA-Z0-9._+@-]*)?$")
            .expect("package name")
    });
    let (mut names, mut options) = (vec![], vec![]);
    for word in &words[2..] {
        if matches!(
            word.as_str(),
            "--" | "--noconfirm" | "-y" | "--assumeyes" | "--assume-yes"
        ) {
            continue;
        }
        if word == "--needed" && manager == "pacman" && matches!(words[1].as_str(), "-S" | "--sync")
        {
            options.push(word.clone());
        } else if NAME.is_match(word) {
            names.push(word.clone());
        } else {
            return None;
        }
    }
    (!names.is_empty()).then(|| {
        let mut all = vec!["sudo".to_owned(), program.clone(), words[1].clone()];
        all.extend(options);
        all.extend(names);
        all.join(" ")
    })
}
fn terminal_privileges(command: &str) -> Result<()> {
    if !shell_risk::raises_privileges(command) {
        return Ok(());
    }
    if let Some(reason) = privilege_blocked() {
        return Err(Fault::denied(format!(
            "Not run: {reason}. Stop and report this restriction."
        )));
    }
    if rustix::process::geteuid().is_root() {
        return Ok(());
    }
    if let Some(corrected) = with_sudo(command) {
        if platform::files::program("sudo").is_none() {
            return Err(Fault::new(
                "unavailable",
                "This package operation requires an administrator. sudo is unavailable on this computer. No package command ran.",
            ));
        }
        return Err(Fault::invalid(format!(
            "Nothing ran or requested approval. This package command requires administrator rights and was missing sudo. For the requested operation with this package manager, call run_in_terminal with command: {corrected}\nHappy Bot will request approval for that command and open the terminal."
        )));
    }
    Ok(())
}
pub(in crate::session::tools) fn assess(ws: &str, name: &str, args: &Value) -> Result<Assessment> {
    let dir = super::directory(ws, args)?;
    let line = super::command(args)?;
    if name == "run_command"
        && let Some(reason) = shell_risk::needs_password(line)
    {
        terminal_privileges(line)?;
        return Err(Fault::invalid(format!(
            "Not run: {reason}, and this command has no terminal to type it into. Use run_in_terminal so the user can watch it and enter their password."
        )));
    }
    if name == "run_in_terminal" {
        terminal_privileges(line)?;
        crate::session::terminal::check_helpers()?;
    }
    let cwd = dir.to_string_lossy();
    Ok(if let Some(reason) = shell_risk::danger(line, &cwd) {
        Assessment::danger(reason)
    } else if shell_reads::reads(line) {
        Assessment::new("read")
    } else {
        Assessment::new("change")
    })
}

/// Start `line` in `directory`, which exists.
pub(super) fn start(line: &str, directory: &Path, local_only: bool) -> Result<Running<Receiver>> {
    let argv = sandbox::shell(line, directory, local_only)?;
    let (reader, writer): (OwnedFd, OwnedFd) =
        nix::unistd::pipe().map_err(|_| Fault::failed("could not start the command"))?;
    let mut spawn = tokio::process::Command::new(&argv[0]);
    spawn
        .args(&argv[1..])
        .current_dir(directory)
        .stdin(Stdio::null())
        .stdout(Stdio::from(
            writer
                .try_clone()
                .map_err(|_| Fault::failed("could not start the command"))?,
        ))
        .stderr(Stdio::from(writer));
    let (child, tree) = process::start(&mut spawn)
        .map_err(|e| Fault::failed(format!("could not start the command: {e}")))?;
    drop(spawn);
    let output = Receiver::from_owned_fd(reader)
        .map_err(|_| Fault::failed("could not read the command's output"))?;
    Ok(Running {
        child,
        tree,
        output,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_commands_gain_sudo_only_when_plain() {
        assert_eq!(
            with_sudo("pacman -S --noconfirm vim").unwrap(),
            "sudo pacman -S vim"
        );
        assert_eq!(
            with_sudo("apt install -y curl").unwrap(),
            "sudo apt install curl"
        );
        assert!(with_sudo("pacman -S vim; rm x").is_none());
        assert!(with_sudo("yay -S thing").is_none());
    }
}
