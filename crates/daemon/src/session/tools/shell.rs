//! Shell tools: run a command as the user, or in a terminal window the user watches.
//!
//! Port of Happy Bot KDE `tools/shell.py` (run_command and the shared checks)
//! and `tools/terminal_text.py`. `assess` classifies each command with
//! `shell_risk::danger` (approval needed) and `shell_reads::reads` (a `read`,
//! so the "changes" policy does not ask); everything else is `change`. Before
//! approval a command that would ask for a password is refused for
//! `run_command` and pointed at `run_in_terminal`; an administrator command
//! that cannot work from here (privilege raising blocked, or a package command
//! missing `sudo`) is refused for both with the corrected command.
//!
//! `run_command` runs `bash -c` inside `sandbox::shell` in the working folder
//! (the chat's project, else home), without a terminal or input, in its own
//! process group, stdout and stderr merged. The latest output line is sent as a
//! `tool_progress` event at most once a second. A timeout (the user's
//! `command_timeout_seconds`, at most 1800) or cancellation kills the whole
//! group. Output is cleaned of terminal control sequences and carriage-return
//! redraws (`clean`) and shortened to its start and end. A non-zero exit, a
//! timeout or a stop is a failed step carrying the same text. `terminal` owns
//! `run_in_terminal`.
use super::{
    Fault, Result, Turn, Value,
    gate::{self, Assessment},
    paths, sandbox, shell_reads, shell_risk, shell_words,
};
use crate::session::platform;
use nix::sys::signal::{Signal, killpg};
use regex::Regex;
use serde_json::json;
use std::{
    os::fd::OwnedFd,
    path::PathBuf,
    process::Stdio,
    sync::LazyLock,
    time::{Duration, Instant},
};
use tokio::io::AsyncReadExt;

pub(super) const NAMES: &[&str] = &["run_command", "run_in_terminal"];
const MAX_TIMEOUT: u64 = 1800;
const KEEP_BYTES: usize = 256 * 1024;

static ESCAPES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b\[[0-9;?<=>]*[ -/]*[@-~]|\x1b[()][0-9A-Za-z]|\x1b[=>78DEHMc]")
        .expect("terminal escape pattern")
});
static CONTROL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\x00-\x08\x0b\x0c\x0e-\x1f\x7f]").expect("control pattern"));

/// The text as a terminal would finally show it, without control sequences.
pub(super) fn clean(text: &str) -> String {
    ESCAPES
        .replace_all(text, "")
        .split('\n')
        .map(|line| {
            line.split('\r')
                .rfind(|s| !s.trim().is_empty())
                .map(|s| CONTROL.replace_all(s, "").trim_end().to_owned())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join("\n")
}
/// The text if it fits in `head + tail` characters, else its start and end with a note of the cut.
pub(super) fn keep_head_and_tail(text: &str, head: usize, tail: usize) -> String {
    let count = text.chars().count();
    if count <= head + tail {
        return text.to_owned();
    }
    let start: String = text.chars().take(head).collect();
    let end: String = text.chars().skip(count - tail).collect();
    format!(
        "{start}\n[... {} characters cut ...]\n{end}",
        count - head - tail
    )
}

/// The folder a command runs in: the given one, else the chat's project, else home.
pub(super) fn directory(ws: &str, args: &Value) -> Result<PathBuf> {
    match args.get("working_directory").filter(|v| !v.is_null()) {
        None if !ws.is_empty() => Ok(PathBuf::from(ws)),
        None => Ok(platform::home()),
        Some(value) => {
            let raw = value
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| {
                    Fault::invalid("Give a working directory, or omit it to use your home folder.")
                })?;
            let path = paths::path(ws, raw)?;
            Ok(path.canonicalize().unwrap_or(path))
        }
    }
}
fn command(args: &Value) -> Result<&str> {
    args["command"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| Fault::invalid("'command' is required"))
}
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
pub(super) fn assess(ws: &str, name: &str, args: &Value) -> Result<Assessment> {
    let dir = directory(ws, args)?;
    let line = command(args)?;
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

struct Group(Option<nix::unistd::Pid>);
impl Drop for Group {
    fn drop(&mut self) {
        if let Some(id) = self.0 {
            let _ = killpg(id, Signal::SIGKILL);
        }
    }
}
/// Bounded capture: the start and the latest end of the output.
#[derive(Default)]
struct Capture {
    head: Vec<u8>,
    tail: Vec<u8>,
    skipped: bool,
}
impl Capture {
    fn push(&mut self, bytes: &[u8]) {
        let room = KEEP_BYTES.saturating_sub(self.head.len());
        self.head.extend_from_slice(&bytes[..room.min(bytes.len())]);
        self.tail.extend_from_slice(&bytes[room.min(bytes.len())..]);
        if self.tail.len() > KEEP_BYTES * 2 {
            self.tail.drain(..self.tail.len() - KEEP_BYTES);
            self.skipped = true;
        }
    }
    fn text(&self) -> String {
        let mut all = String::from_utf8_lossy(&self.head).into_owned();
        if self.skipped {
            all.push_str("\n[...]\n");
        }
        all + &String::from_utf8_lossy(&self.tail)
    }
}
fn latest(capture: &Capture) -> String {
    let text = String::from_utf8_lossy(if capture.tail.is_empty() {
        &capture.head
    } else {
        &capture.tail
    });
    let end: String = text
        .chars()
        .rev()
        .take(4000)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    clean(&end)
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
        .to_owned()
}
/// Show the latest line under the step. Calls from other programs have no
/// listener, so a closed event channel is not a failure of the command; a
/// cancelled chat stops the command by dropping this future instead.
pub(in super::super) async fn progress(turn: &mut Turn, text: &str) -> Result<()> {
    let text: String = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(300)
        .collect();
    let _ = turn
        .emit(json!({"type":"tool_progress","id":gate::call_id(),"text":text}))
        .await;
    Ok(())
}
async fn run_command(turn: &mut Turn, args: &Value) -> Result<String> {
    let line = command(args)?.to_owned();
    let dir = directory(&turn.chat.workspace, args)?;
    if !dir.is_dir() {
        return Err(Fault::invalid(format!(
            "the working directory {} does not exist",
            dir.display()
        )));
    }
    let config = turn.session.settings().value.clone();
    let default = config
        .agent
        .command_timeout_seconds
        .clamp(1, MAX_TIMEOUT as i64) as u64;
    let limit = match args.get("timeout_seconds").filter(|v| !v.is_null()) {
        None => default,
        Some(v) => v
            .as_f64()
            .ok_or_else(|| Fault::invalid("'timeout_seconds' must be a number"))?
            .clamp(1.0, MAX_TIMEOUT as f64) as u64,
    };
    let argv = sandbox::shell(&line, &dir, config.agent.local_only)?;
    let (reader, writer): (OwnedFd, OwnedFd) =
        nix::unistd::pipe().map_err(|_| Fault::failed("could not start the command"))?;
    let mut spawn = tokio::process::Command::new(&argv[0]);
    spawn
        .args(&argv[1..])
        .current_dir(&dir)
        .stdin(Stdio::null())
        .stdout(Stdio::from(
            writer
                .try_clone()
                .map_err(|_| Fault::failed("could not start the command"))?,
        ))
        .stderr(Stdio::from(writer))
        .process_group(0)
        .kill_on_drop(true);
    let mut child = spawn
        .spawn()
        .map_err(|e| Fault::failed(format!("could not start the command: {e}")))?;
    drop(spawn);
    let _group = Group(child.id().map(|id| nix::unistd::Pid::from_raw(id as i32)));
    let mut pipe = tokio::net::unix::pipe::Receiver::from_owned_fd(reader)
        .map_err(|_| Fault::failed("could not read the command's output"))?;
    let (started, mut shown) = (Instant::now(), Instant::now());
    let mut capture = Capture::default();
    let mut buffer = vec![0u8; 64 * 1024];
    let mut stopped = String::new();
    loop {
        let wait = Duration::from_millis(200);
        tokio::select! {
            read = pipe.read(&mut buffer) => match read {
                Ok(0) | Err(_) => break,
                Ok(n) => capture.push(&buffer[..n]),
            },
            _ = tokio::time::sleep(wait) => {}
        }
        if matches!(child.try_wait(), Ok(Some(_))) {
            // The command ended; collect what is still in the pipe, but not from a background child.
            let _ = tokio::time::timeout(Duration::from_secs(2), async {
                while let Ok(n @ 1..) = pipe.read(&mut buffer).await {
                    capture.push(&buffer[..n]);
                }
            })
            .await;
            break;
        }
        if started.elapsed() > Duration::from_secs(limit) {
            stopped = format!("timed out after {limit} s and was stopped");
            break;
        }
        if shown.elapsed() >= Duration::from_secs(1) {
            shown = Instant::now();
            let last = latest(&capture);
            let text = if last.is_empty() {
                format!(
                    "running for {} s, no output yet",
                    started.elapsed().as_secs()
                )
            } else {
                last
            };
            progress(turn, &text).await?;
        }
    }
    if !stopped.is_empty()
        && let Some(id) = child.id()
    {
        let _ = killpg(nix::unistd::Pid::from_raw(id as i32), Signal::SIGKILL);
    }
    let status = child
        .wait()
        .await
        .map_err(|_| Fault::failed("could not wait for the command"))?;
    let code = status
        .code()
        .or_else(|| std::os::unix::process::ExitStatusExt::signal(&status).map(|s| -s));
    let output = keep_head_and_tail(clean(&capture.text()).trim(), 2500, 4500);
    let state = if stopped.is_empty() {
        format!("exit status {}", code.unwrap_or(-1))
    } else {
        stopped.clone()
    };
    let result = format!(
        "[{state}]\n{}",
        if output.is_empty() {
            "(no output)"
        } else {
            &output
        }
    );
    if !stopped.is_empty() || code != Some(0) {
        return Err(Fault::failed(result));
    }
    Ok(result)
}
pub(super) async fn run(turn: &mut Turn, name: &str, args: &Value) -> Result<String> {
    if name == "run_command" {
        run_command(turn, args).await
    } else {
        super::terminal::run(turn, args, command(args)?).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_text_keeps_what_the_screen_showed() {
        assert_eq!(
            clean("10%\r50%\r100%\nok\x1b[31m red\x1b[0m\n"),
            "100%\nok red\n"
        );
        assert_eq!(clean("\x1b]3008;start=x\x07hello"), "hello");
        let long = "a".repeat(30);
        assert_eq!(
            keep_head_and_tail(&long, 5, 5),
            "aaaaa\n[... 20 characters cut ...]\naaaaa"
        );
    }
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
