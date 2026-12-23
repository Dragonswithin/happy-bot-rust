//! What `run_command` means on Windows: PowerShell, with a question before nearly every command.
//!
//! The rules that judge a Bash command do not understand PowerShell, so a
//! command counts as `danger` and asks under every approval setting. The
//! exception is the short list of `powershell_reads`, and such a command runs
//! without network and without a folder it could change. A command that needs
//! administrator rights is refused before anyone is asked, because nothing in
//! the isolation can get them. `start` hands the command to `sandbox::shell`.
//! Windows has no `run_in_terminal`.
use super::{
    super::{
        Fault, Result, Value,
        gate::Assessment,
        powershell_reads,
        sandbox::{self, Access},
    },
    Running,
};
use crate::session::process;
use regex::Regex;
use std::{path::Path, process::Stdio, sync::LazyLock};
use tokio::process::ChildStdout;

pub(in crate::session::tools) const NAMES: &[&str] = &["run_command"];

static ADMINISTRATOR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)(?:^|[;&|{(\r\n])\s*(?:sudo|gsudo|runas)(?:\.exe)?\s|-verb(?:\s+|:)['"]?runas\b"#,
    )
    .expect("administrator pattern")
});

pub(in crate::session::tools) fn assess(ws: &str, _: &str, args: &Value) -> Result<Assessment> {
    super::directory(ws, args)?;
    let line = super::command(args)?;
    if ADMINISTRATOR.is_match(line) {
        return Err(Fault::invalid(
            "Not run: this needs administrator rights, which commands never have here. Explain to the user how to do it themselves.",
        ));
    }
    Ok(if powershell_reads::reads(line) {
        Assessment::new("read")
    } else {
        Assessment::danger("Happy Bot cannot judge PowerShell commands, so it asks first")
    })
}

/// Start `line` in `directory`, which exists.
pub(super) fn start(
    line: &str,
    directory: &Path,
    local_only: bool,
) -> Result<Running<ChildStdout>> {
    let access = if powershell_reads::reads(line) {
        Access::Look
    } else {
        Access::Work { local_only }
    };
    let (mut command, kept) = sandbox::shell(line, directory, access)?;
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let (mut child, tree) = process::start(&mut command)
        .map_err(|e| Fault::failed(format!("could not start the command: {e}")))?;
    let output = child
        .stdout
        .take()
        .ok_or_else(|| Fault::failed("could not read the command's output"))?;
    Ok(Running {
        kept,
        child,
        tree,
        output,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_command_asks_unless_it_only_looks_and_never_becomes_administrator() {
        let risk = |line: &str| {
            assess("", "run_command", &json!({"command":line})).map(|judged| judged.risk)
        };
        assert_eq!(risk("Get-ChildItem").ok(), Some("read"));
        for line in ["Remove-Item a.txt", "git status", "echo sudo", "$x = 1"] {
            assert_eq!(risk(line).ok(), Some("danger"), "{line}");
        }
        for line in [
            "sudo winget install x",
            "cd C:\\; sudo x",
            "Start-Process cmd -Verb RunAs",
            "saps cmd -verb:'runas'",
            "",
        ] {
            assert!(risk(line).is_err(), "{line}");
        }
    }
}
