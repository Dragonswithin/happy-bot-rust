//! Run desktop utilities without a shell. Drain both pipes concurrently, bound
//! output and terminate the process group on cancellation, timeout or overflow.
use super::{
    api::{Fault, Result},
    platform::files,
};
use nix::{
    sys::signal::{Signal, killpg},
    unistd::Pid,
};
use std::{ffi::OsStr, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    process::Command,
};

pub(super) fn command(name: &str) -> Result<Command> {
    let binary = files::program(name).ok_or_else(|| {
        Fault::new(
            "unavailable",
            format!("Install {name} to use this feature."),
        )
    })?;
    Ok(Command::new(binary))
}
struct Kill(Option<Pid>);
impl Drop for Kill {
    fn drop(&mut self) {
        if let Some(id) = self.0 {
            let _ = killpg(id, Signal::SIGKILL);
        }
    }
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
    let mut child = cmd
        .kill_on_drop(true)
        .process_group(0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| Fault::failed("Could not start the program."))?;
    let mut guard = Kill(child.id().map(|id| Pid::from_raw(id as i32)));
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
        guard.0 = None;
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
