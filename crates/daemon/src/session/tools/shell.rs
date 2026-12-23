//! Shell tools: run a command as the user, or in a terminal window the user watches.
//!
//! Port of Happy Bot KDE `tools/shell.py` (run_command and the shared checks)
//! and `tools/terminal_text.py`. `system` is what differs: Bash on Linux
//! (`shell/bash.rs`), PowerShell on Windows (`shell/powershell.rs`). It names the
//! tools, judges a call before the approval (`assess`) and starts a command in
//! its isolation (`start`).
//!
//! `run_command` runs in the working folder (the chat's project, else home),
//! without a terminal or input, stdout and stderr merged. The latest output line
//! is sent as a `tool_progress` event at most once a second. A timeout (the user's
//! `command_timeout_seconds`, at most 1800) or cancellation ends the whole
//! process tree. Output is cleaned of terminal control sequences and carriage-return
//! redraws (`clean`) and shortened to its start and end. A non-zero exit, a
//! timeout or a stop is a failed step carrying the same text. `terminal` owns
//! `run_in_terminal`, which only Linux has.
#[cfg(target_os = "linux")]
#[path = "shell/bash.rs"]
mod system;
#[cfg(windows)]
#[path = "shell/powershell.rs"]
mod system;
use super::{Fault, Result, Turn, Value, gate, paths};
use crate::session::platform;
use happy_bot_platform::process::Tree;
use regex::Regex;
use serde_json::json;
use std::{
    path::PathBuf,
    sync::LazyLock,
    time::{Duration, Instant},
};
pub(super) use system::{NAMES, assess};
use tokio::io::AsyncReadExt;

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
            Ok(platform::disk::canonicalize(&path).unwrap_or(path))
        }
    }
}
fn command(args: &Value) -> Result<&str> {
    args["command"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| Fault::invalid("'command' is required"))
}

/// A command that `system::start` started, with its merged output.
struct Running<O> {
    /// The command's own temporary folder. It goes last, when nothing uses it.
    #[cfg(windows)]
    kept: super::sandbox::Temporary,
    child: tokio::process::Child,
    /// Kept until the end, so nothing the command left in the background stays.
    tree: Tree,
    output: O,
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
    let Running {
        #[cfg(windows)]
            kept: _kept,
        mut child,
        tree,
        output: mut pipe,
    } = system::start(&line, &dir, config.agent.local_only)?;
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
    if !stopped.is_empty() {
        tree.kill();
    }
    let status = child
        .wait()
        .await
        .map_err(|_| Fault::failed("could not wait for the command"))?;
    #[cfg(unix)]
    let code = status
        .code()
        .or_else(|| std::os::unix::process::ExitStatusExt::signal(&status).map(|s| -s));
    #[cfg(windows)]
    let code = status.code();
    let output = keep_head_and_tail(clean(&capture.text()).trim(), 2500, 4500);
    #[cfg(windows)]
    if code == Some(platform::protection::REFUSED) {
        return Err(Fault::new("unavailable", format!("Not run. {output}")));
    }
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
    #[cfg(target_os = "linux")]
    if name == "run_in_terminal" {
        return super::terminal::run(turn, args, command(args)?).await;
    }
    debug_assert_eq!(name, "run_command");
    run_command(turn, args).await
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
}
