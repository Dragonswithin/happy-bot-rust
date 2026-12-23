//! The bubblewrap sandbox of a tool program on Linux.
//!
//! The sandbox sees the file system read-only with Happy Bot's private roots
//! replaced by empty read-only directories. The one exception is Happy Bot's
//! own offline library folder (`<data>/library`, or the legacy `wikipedia`),
//! which holds only downloaded archives: when a server names it as an
//! argument, it is bound back read-only so the library reader can open them.
//! A server whose program is installed in Happy Bot's private feature runtime
//! (`<data>/features/environments/<package>`, such as the library reader) gets
//! that one environment and the private interpreter store (`features/python`)
//! bound back read-only, so it can run without seeing any other private data.
use super::{
    super::{Outcome, Problem},
    FAILED, Running,
};
use happy_bot_core::search::Source;
use happy_bot_platform::{self as platform, files};
use nix::sys::memfd::{MFdFlags, memfd_create};
use std::{
    collections::BTreeMap,
    env,
    fs::File,
    io::{self, Seek, Write},
    os::fd::AsRawFd,
    path::Path,
    process::Stdio,
};
use tokio::process::Command;

/// Private folders bound back read-only for one server: archive folders it
/// names as arguments, and its own feature environment with the interpreter
/// store when its program was installed there.
fn shared(command: &str, args: &[String]) -> Vec<std::path::PathBuf> {
    let data = platform::data_root();
    let own: Vec<_> = ["library", "wikipedia"]
        .iter()
        .filter_map(|name| data.join(name).canonicalize().ok())
        .collect();
    let mut found: Vec<_> = args
        .iter()
        .filter(|arg| arg.starts_with('/'))
        .filter_map(|arg| Path::new(arg).canonicalize().ok())
        .filter(|dir| dir.is_dir() && own.contains(dir))
        .collect();
    let runtime = data.join("features/environments");
    if let (Ok(environments), Some(name)) = (
        runtime.canonicalize(),
        Path::new(command)
            .strip_prefix(&runtime)
            .ok()
            .and_then(|rest| rest.components().next()),
    ) && let Ok(environment) = environments.join(name).canonicalize()
        && environment.starts_with(&environments)
        && environment.is_dir()
    {
        found.push(environment);
        if let Ok(python) = data.join("features/python").canonicalize() {
            found.push(python)
        }
    }
    found
}
fn sandbox(local_only: bool, shared: &[std::path::PathBuf]) -> Outcome<Command> {
    let executable = ["/usr/bin/bwrap", "/bin/bwrap"]
        .into_iter()
        .find(|path| Path::new(path).is_file())
        .ok_or(FAILED)?;
    let mut command = Command::new(executable);
    command
        .env_clear()
        .env("PATH", env::var_os("PATH").unwrap_or_default())
        .env("HOME", platform::home())
        .env("LANG", "C.UTF-8");
    for key in [
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_CACHE_HOME",
        "XDG_STATE_HOME",
    ] {
        if let Some(path) = env::var_os(key).filter(|p| Path::new(p).is_absolute()) {
            command.env(key, path);
        }
    }
    command.args([
        "--die-with-parent",
        "--new-session",
        "--unshare-all",
        "--cap-drop",
        "ALL",
        "--ro-bind",
        "/",
        "/",
        "--proc",
        "/proc",
        "--dev",
        "/dev",
        "--tmpfs",
        "/run",
    ]);
    if !local_only {
        command.arg("--share-net");
    }
    let mut covered: Vec<std::path::PathBuf> = vec!["/run".into()];
    for path in files::private_roots() {
        let path = match path.canonicalize() {
            Ok(path) => path,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(_) => return Err(FAILED),
        };
        if covered.iter().any(|p| path.starts_with(p)) {
            continue;
        }
        command.arg("--tmpfs").arg(&path);
        for dir in shared.iter().filter(|dir| dir.starts_with(&path)) {
            command.arg("--ro-bind").arg(dir).arg(dir);
        }
        command.arg("--remount-ro").arg(&path);
        covered.push(path);
    }
    command.arg("--chdir").arg(platform::home());
    Ok(command)
}

// Keep secrets out of argv, the launcher's environment and concurrent children.
// The descriptor lives until the spawn finishes. Only the child clears CLOEXEC.
pub(in crate::session) fn environment(
    command: &mut Command,
    variables: &BTreeMap<String, String>,
) -> Outcome<Option<File>> {
    if variables.is_empty() {
        return Ok(None);
    }
    let mut file =
        File::from(memfd_create("index-environment", MFdFlags::MFD_CLOEXEC).map_err(|_| FAILED)?);
    for (key, value) in variables {
        if key.is_empty() || key.contains(['=', '\0']) || value.contains('\0') {
            return Err(Problem::invalid("Invalid index server environment."));
        }
        write!(file, "--setenv\0{key}\0{value}\0").map_err(|_| FAILED)?;
    }
    file.rewind().map_err(|_| FAILED)?;
    let fd = file.as_raw_fd();
    command.arg("--args").arg(fd.to_string());
    // SAFETY: fcntl only changes the inherited descriptor in the child, is
    // async-signal-safe and performs no allocation between fork and exec.
    unsafe {
        command.pre_exec(move || {
            if nix::libc::fcntl(fd, nix::libc::F_SETFD, 0) == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    Ok(Some(file))
}

/// Start the program of `source` with its input and output connected.
pub(super) async fn start(source: &Source<'_>) -> Outcome<Running> {
    let local_only = source.local_only;
    let args = source.server.args.clone();
    let program = source.server.command.clone();
    let mut command = super::super::bounded(&super::super::READS, super::super::LIMIT, move || {
        sandbox(local_only, &shared(&program, &args))
    })
    .await
    .map_err(|_| super::super::TIMEOUT)??;
    let env_file = environment(&mut command, &source.server.env)?;
    let child = command
        .arg("--")
        .arg(&source.server.command)
        .args(&source.server.args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| FAILED)?;
    drop(env_file);
    Ok(Running { child })
}
