//! Bubblewrap command lines that keep Happy Bot's private stores out of shell and Git commands.
//!
//! Port of `shell_command`, `repository_command`, `desktop_access` and
//! `_private_mounts` from Happy Bot KDE `tool_storage.py`. `shell` runs shell
//! code with the root filesystem read-only, the working folder and `/tmp`
//! writable, a separate PID, IPC and UTS namespace, no capabilities, a cleared
//! environment (HOME, `PATH=/usr/bin:/bin`, `LANG=C.UTF-8` and the desktop
//! session variables) and `/run` replaced by an empty tmpfs into which only the
//! session and system buses, PipeWire, PulseAudio, the Wayland socket and
//! systemd's booted marker are bound back, so settings commands still reach the
//! desktop while Happy Bot's runtime folder (its token) stays hidden. Every
//! private store (`platform::files::private_roots`, relocated stores included)
//! is covered by a read-only tmpfs after the working folder is bound, and with
//! Local Only the network is unshared. `repository` runs Git with everything
//! unshared and only the system folders, the worktree and its metadata mounted
//! read-only. A private file with another hard link makes isolation unavailable,
//! because the link could expose it. A missing bubblewrap is unavailable; no
//! command ever runs unisolated as a fallback.
//!
//! `application` runs an installed application's own command line
//! (`app_servers`) with the access the application has when the user opens it:
//! the user's files, devices and desktop session. Only the private stores stay
//! covered, and Local Only unshares the network. It shares the process
//! namespace, because an application's tool server finds its open window by the
//! process ID the window publishes. `Access::Look` keeps every file read-only
//! and offline, for asking a command line what it can do.
use super::{Fault, Result, paths};
use crate::session::platform;
use std::{
    env,
    ffi::OsString,
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

const DESKTOP_VARIABLES: &[&str] = &[
    "WAYLAND_DISPLAY",
    "DISPLAY",
    "XAUTHORITY",
    "XDG_CURRENT_DESKTOP",
    "XDG_SESSION_TYPE",
    "XDG_SESSION_DESKTOP",
    "KDE_FULL_SESSION",
    "KDE_SESSION_VERSION",
    "XDG_DATA_DIRS",
    "XDG_CONFIG_DIRS",
    "USER",
    "LOGNAME",
];

/// What an application needs besides `DESKTOP_VARIABLES` to find its settings,
/// language and session.
const APPLICATION_VARIABLES: &[&str] = &[
    "PATH",
    "LANG",
    "LC_ALL",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "XDG_STATE_HOME",
    "XDG_RUNTIME_DIR",
    "DBUS_SESSION_BUS_ADDRESS",
];

/// The bubblewrap program, from a fixed system location only.
pub(super) fn bwrap() -> Result<PathBuf> {
    ["/usr/bin/bwrap", "/bin/bwrap"]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.is_file())
        .ok_or_else(|| {
            Fault::new(
                "unavailable",
                "Install bubblewrap to run isolated commands.",
            )
        })
}
fn args(list: &[&str]) -> Vec<OsString> {
    list.iter().map(OsString::from).collect()
}
fn linked(root: &Path, budget: &mut usize) -> bool {
    let Ok(meta) = root.symlink_metadata() else {
        return false;
    };
    if meta.is_file() {
        return meta.nlink() > 1;
    }
    if !meta.is_dir() {
        return false;
    }
    fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .any(|item| {
            *budget = budget.saturating_sub(1);
            *budget > 0 && linked(&item.path(), budget)
        })
}
/// Read-only covers over every private store, outermost only.
fn private_mounts(hidden_run: bool) -> Result<Vec<OsString>> {
    let mut roots: Vec<PathBuf> = platform::files::private_roots()
        .into_iter()
        .filter_map(|p| p.canonicalize().ok())
        .collect();
    roots.sort();
    roots.dedup();
    let outer: Vec<PathBuf> = roots
        .iter()
        .filter(|r| !roots.iter().any(|o| o != *r && r.starts_with(o)))
        .cloned()
        .collect();
    let mut out = vec![];
    for target in outer {
        let mut budget = 200_000;
        if linked(&target, &mut budget) {
            return Err(Fault::new(
                "unavailable",
                "A private Happy Bot file has another hard link. Shell isolation is unavailable.",
            ));
        }
        if hidden_run && target.starts_with("/run") {
            continue;
        }
        if target.is_dir() {
            out.extend([
                "--tmpfs".into(),
                target.clone().into_os_string(),
                "--remount-ro".into(),
                target.into_os_string(),
            ]);
        } else {
            out.extend([
                "--ro-bind".into(),
                "/dev/null".into(),
                target.into_os_string(),
            ]);
        }
    }
    Ok(out)
}
/// The desktop's buses, display and sound, without the rest of the runtime folder.
fn desktop_access() -> Vec<OsString> {
    let runtime =
        env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| format!("/run/user/{}", platform::uid()));
    let mut out = args(&[
        "--setenv",
        "XDG_RUNTIME_DIR",
        &runtime,
        "--setenv",
        "DBUS_SESSION_BUS_ADDRESS",
        &format!("unix:path={runtime}/bus"),
    ]);
    for name in DESKTOP_VARIABLES {
        if let Some(value) = env::var_os(name).filter(|v| !v.is_empty()) {
            out.extend(["--setenv".into(), (*name).into(), value]);
        }
    }
    let mut sockets = vec![
        format!("{runtime}/bus"),
        format!("{runtime}/pipewire-0"),
        format!("{runtime}/pulse/native"),
        "/run/dbus/system_bus_socket".into(),
    ];
    if let Ok(display) = env::var("WAYLAND_DISPLAY") {
        sockets.push(
            Path::new(&runtime)
                .join(display)
                .to_string_lossy()
                .into_owned(),
        );
    }
    for socket in sockets {
        out.extend(args(&["--bind-try", &socket, &socket]));
    }
    if let Some(auth) = env::var_os("XAUTHORITY") {
        out.extend(["--ro-bind-try".into(), auth.clone(), auth]);
    }
    out.extend(args(&[
        "--ro-bind-try",
        "/run/systemd/system",
        "/run/systemd/system",
    ]));
    out
}
/// Run `command` with bash in the isolated shell, working in `directory`.
pub(super) fn shell(command: &str, directory: &Path, local_only: bool) -> Result<Vec<OsString>> {
    paths::checked(directory, false)?;
    let directory = directory.canonicalize().map_err(|_| {
        Fault::invalid(format!(
            "the working directory {} does not exist",
            directory.display()
        ))
    })?;
    if directory == Path::new("/")
        || ["/proc", "/sys", "/dev", "/run"]
            .iter()
            .any(|r| directory.starts_with(r))
    {
        return Err(Fault::denied("Choose a working folder for this command."));
    }
    let home = platform::home();
    let mut line = vec![bwrap()?.into_os_string()];
    line.extend(args(&[
        "--die-with-parent",
        "--unshare-pid",
        "--unshare-ipc",
        "--unshare-uts",
        "--new-session",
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
        "--bind",
        "/tmp",
        "/tmp",
        "--clearenv",
        "--setenv",
        "HOME",
    ]));
    line.push(home.into_os_string());
    line.extend(args(&[
        "--setenv",
        "PATH",
        "/usr/bin:/bin",
        "--setenv",
        "LANG",
        "C.UTF-8",
    ]));
    line.extend(desktop_access());
    if local_only {
        line.push("--unshare-net".into());
    }
    line.extend([
        "--bind".into(),
        directory.clone().into_os_string(),
        directory.clone().into_os_string(),
    ]);
    line.extend(private_mounts(true)?);
    line.extend(["--chdir".into(), directory.into_os_string()]);
    line.extend(args(&[
        "--",
        "/bin/bash",
        "--noprofile",
        "--norc",
        "-c",
        command,
    ]));
    Ok(line)
}
/// What an application's command line may change.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::session) enum Access {
    /// Read files, change nothing, no network.
    Look,
    /// Work on the user's files; the network unless Local Only is on.
    Work { local_only: bool },
}
/// Run an installed application's own `command` from the home folder.
pub(in crate::session) fn application(command: &[String], access: Access) -> Result<Vec<OsString>> {
    let home = platform::home().into_os_string();
    let mut line = vec![bwrap()?.into_os_string()];
    line.extend(args(&[
        "--die-with-parent",
        "--new-session",
        "--cap-drop",
        "ALL",
        if access == Access::Look {
            "--ro-bind"
        } else {
            "--bind"
        },
        "/",
        "/",
        "--dev-bind",
        "/dev",
        "/dev",
        "--clearenv",
        "--setenv",
        "HOME",
    ]));
    line.push(home.clone());
    for name in APPLICATION_VARIABLES.iter().chain(DESKTOP_VARIABLES) {
        if let Some(value) = env::var_os(name).filter(|v| !v.is_empty()) {
            line.extend(["--setenv".into(), (*name).into(), value]);
        }
    }
    if access != (Access::Work { local_only: false }) {
        line.push("--unshare-net".into());
    }
    line.extend(private_mounts(false)?);
    line.extend(["--chdir".into(), home, "--".into()]);
    line.extend(command.iter().map(OsString::from));
    Ok(line)
}
/// Run Git with only its programs and the selected worktree and metadata, read-only.
pub(super) fn repository(
    command: &[&str],
    directory: &Path,
    git_dirs: &[PathBuf],
) -> Result<Vec<OsString>> {
    let mut mounts = vec![];
    for path in std::iter::once(directory).chain(git_dirs.iter().map(PathBuf::as_path)) {
        paths::checked(path, true)?;
        mounts.push(
            path.canonicalize()
                .map_err(|_| Fault::invalid("The repository is no longer available."))?,
        );
    }
    mounts.sort();
    mounts.dedup();
    let mut line = vec![bwrap()?.into_os_string()];
    line.extend(args(&[
        "--unshare-all",
        "--die-with-parent",
        "--new-session",
        "--cap-drop",
        "ALL",
        "--clearenv",
        "--setenv",
        "PATH",
        "/usr/bin:/bin",
        "--setenv",
        "LANG",
        "C.UTF-8",
        "--dev",
        "/dev",
    ]));
    for system in ["/usr", "/bin", "/lib", "/lib64"] {
        line.extend(args(&["--ro-bind-try", system, system]));
    }
    for mount in &mounts {
        if !mounts.iter().any(|m| m != mount && mount.starts_with(m)) {
            line.extend([
                "--ro-bind".into(),
                mount.clone().into_os_string(),
                mount.clone().into_os_string(),
            ]);
        }
    }
    line.extend(private_mounts(true)?);
    line.extend([
        "--chdir".into(),
        directory.as_os_str().to_owned(),
        "--".into(),
    ]);
    line.extend(command.iter().map(OsString::from));
    Ok(line)
}
