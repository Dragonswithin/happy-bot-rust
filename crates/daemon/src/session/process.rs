//! Run desktop utilities without a shell. Drain both pipes concurrently, bound
//! output and end the whole process tree on cancellation, timeout or overflow.
use super::api::{Fault, Result};
#[cfg(target_os = "linux")]
use super::platform::files;
use happy_bot_platform::process::{Tree, prepare};
use std::{ffi::OsStr, io, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    process::{Child, Command},
};

/// A program of the desktop, by name. Windows has none of those that Happy Bot
/// uses, and nothing there may run without its protection (docs/WINDOWS.md).
#[cfg(windows)]
pub(super) fn command(_: &str) -> Result<Command> {
    super::absent::later()
}
#[cfg(target_os = "linux")]
pub(super) fn command(name: &str) -> Result<Command> {
    let binary = files::program(name).ok_or_else(|| {
        Fault::new(
            "unavailable",
            format!("Install {name} to use this feature."),
        )
    })?;
    Ok(Command::new(binary))
}
/// Start `cmd` as the head of a tree of its own. Dropping the tree ends every
/// process in it, so keep it for as long as the program may run.
pub(super) fn start(cmd: &mut Command) -> io::Result<(Child, Tree)> {
    prepare(cmd.as_std_mut());
    let child = cmd.kill_on_drop(true).spawn()?;
    let id = child
        .id()
        .ok_or_else(|| io::Error::other("the program ended before it could be owned"))?;
    Ok((child, Tree::adopt(id)?))
}
pub(super) struct Output {
    pub success: bool,
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}
async fn read(pipe: impl AsyncRead + Unpin, limit: usize) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    pipe.take(limit as u64 + 1)
        .read_to_end(&mut buf)
        .await
        .map_err(|_| Fault::failed("Could not read the program's response."))?;
    if buf.len() > limit {
        return Err(Fault::failed(
            "The response was too large. Try a narrower request.",
        ));
    }
    Ok(buf)
}
pub(super) async fn run(
    cmd: &mut Command,
    input: &[u8],
    limit: usize,
    seconds: u64,
) -> Result<Output> {
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let (mut child, tree) =
        start(cmd).map_err(|_| Fault::failed("Could not start the program."))?;
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    tokio::time::timeout(Duration::from_secs(seconds), async {
        let writer = async move {
            let written = stdin.write_all(input).await;
            drop(stdin);
            written.map_err(|_| Fault::failed("Could not deliver the input."))
        };
        let (_, stdout, stderr) =
            tokio::try_join!(writer, read(stdout, limit), read(stderr, 128 * 1024))?;
        let status = child
            .wait()
            .await
            .map_err(|_| Fault::failed("Could not wait for the program."))?;
        tree.release();
        Ok(Output {
            success: status.success(),
            code: status.code(),
            stdout,
            stderr,
        })
    })
    .await
    .map_err(|_| Fault::new("timeout", "The program took too long to respond."))?
}
pub(super) async fn text(name: &str, args: &[impl AsRef<OsStr>]) -> Result<String> {
    let out = run(command(name)?.args(args), &[], 1024 * 1024, 20).await?;
    if !out.success && out.stderr.is_empty() {
        return Err(Fault::failed(format!("{name} stopped without a response.")));
    }
    if !out.success {
        return Err(Fault::failed(format!(
            "{name} could not complete this request."
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}
