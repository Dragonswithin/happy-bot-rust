//! Launch one short-lived MCP stdio session. The search text is only sent in
//! a JSON frame. Never launch an unisolated server if the sandbox is missing.
//!
//! This file holds the conversation. `system::start` starts the program under
//! the protection of its system: `bubblewrap` on Linux, `windows` on Windows. In
//! both it reads the user's files, sees none of Happy Bot's own, changes
//! nothing that stays, and has no network under Local Only.
//!
//! An installed application's own server never comes here: it needs to keep
//! its documents open and save files, so `app_servers` runs it.
#[cfg(target_os = "linux")]
#[path = "stdio/bubblewrap.rs"]
mod system;
#[cfg(windows)]
#[path = "stdio/windows.rs"]
mod system;
use super::{MAX_REPLY, Outcome, Problem, initialize, initialized, request, result};
use happy_bot_core::search::Source;
use serde_json::Value;
#[cfg(target_os = "linux")]
pub(in crate::session) use system::environment;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout},
};

#[cfg(target_os = "linux")]
const FAILED: Problem = Problem::failed(
    "The isolated file index could not be started. Check bubblewrap and the configured command.",
);
#[cfg(windows)]
const FAILED: Problem = Problem::failed(
    "The tool program did not start or ended early. Check its command, and install it first if it is one that npx or uvx would download.",
);
const INVALID: Problem =
    Problem::failed("The file index returned an invalid or oversized MCP reply.");

/// A started program. It ends when this goes away.
struct Running {
    child: Child,
    /// Ends the whole tree of programs, then deletes its temporary folder.
    #[cfg(windows)]
    _kept: system::Kept,
}

async fn send(to: &mut ChildStdin, message: Value) -> Outcome<()> {
    let mut bytes = serde_json::to_vec(&message).map_err(|_| INVALID)?;
    bytes.push(b'\n');
    if bytes.len() > MAX_REPLY {
        return Err(Problem::invalid("Search arguments are too large."));
    }
    to.write_all(&bytes).await.map_err(|_| FAILED)
}
async fn response(from: &mut BufReader<ChildStdout>, id: u32) -> Outcome<Value> {
    let mut stream = from.take(MAX_REPLY as u64 + 1);
    let mut line = Vec::new();
    for _ in 0..32 {
        line.clear();
        if stream
            .read_until(b'\n', &mut line)
            .await
            .map_err(|_| INVALID)?
            == 0
            || stream.limit() == 0
        {
            return Err(INVALID);
        }
        let value: Value = serde_json::from_slice(&line).map_err(|_| INVALID)?;
        if value["id"] == id && value.get("method").is_none() {
            return result(value, id);
        }
    }
    Err(INVALID)
}

pub(super) async fn call(source: &Source<'_>, params: Value) -> Outcome<Value> {
    let mut running = system::start(source).await?;
    let child = &mut running.child;
    let mut input = child.stdin.take().ok_or(FAILED)?;
    let mut output = BufReader::new(child.stdout.take().ok_or(FAILED)?);
    send(&mut input, initialize()).await?;
    response(&mut output, 1).await?;
    send(&mut input, initialized()).await?;
    send(&mut input, request(params)).await?;
    let reply = response(&mut output, 2).await;
    drop(input);
    let _ = child.kill().await;
    reply
}
