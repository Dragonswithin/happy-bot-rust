//! User units of the optional services Happy Bot sets up on request:
//! Immich (`photos::service`), Home Assistant (`home::setup`) and Radicale
//! (`pim::radicale`).
//!
//! A unit is Happy Bot's only when its file in the user's systemd folder
//! (`managed::dir`) is a regular file owned by this user, not writable by
//! others, and carries `X-HappyBot=yes`. That marker is what the reference
//! (`user_timers.py`) writes, so units created by Happy Bot KDE are
//! recognized and adopted unchanged. A file under the same name without the
//! marker belongs to someone else: `install` refuses to replace it and
//! `remove` leaves it alone. New units also carry `X-HappyBotRust=yes` and
//! follow the Rust session unit (`DAEMON`), like `models::starter`.
//!
//! `systemctl` reports failure as `(false, message)` instead of an error, as
//! the reference does, because removal must continue past a unit that is
//! already stopped. Every call runs `systemctl --user` through `process`
//! with its timeout; nothing here blocks a Tokio worker.
use super::{
    api::{Fault, Result},
    managed, platform, process, store,
};
use std::{fs, os::unix::fs::MetadataExt, path::PathBuf};

/// The Rust session service that optional services are part of.
pub(super) const DAEMON: &str = "app-io.github.dragonswithin.happybot.rust.service";

pub(super) fn path(name: &str) -> PathBuf {
    managed::dir().join(name)
}
/// The unit's text when it exists and is Happy Bot's own.
pub(super) fn owned(name: &str) -> Option<String> {
    let path = path(name);
    let meta = fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.uid() != platform::uid() || meta.mode() & 0o022 != 0 {
        return None;
    }
    let text = String::from_utf8(store::bytes(&path, 65536).ok()??).ok()?;
    (managed::setting(&text, "X-HappyBot") == Some("yes")).then_some(text)
}
/// One `ExecStart=` argument quoted so systemd passes it through unchanged
/// (reference `user_timers.quote_exec`).
pub(super) fn quote(argument: &str) -> String {
    let escaped = argument
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('%', "%%")
        .replace('$', "$$");
    format!("\"{escaped}\"")
}
/// `systemctl --user ARGS`: whether it succeeded, and its message.
pub(super) async fn systemctl(args: &[&str]) -> (bool, String) {
    let mut cmd = match process::command("systemctl") {
        Ok(cmd) => cmd,
        Err(_) => return (false, "systemctl is not installed".into()),
    };
    cmd.arg("--user").args(args);
    match process::run(&mut cmd, &[], 256 * 1024, 30).await {
        Ok(out) => {
            let text = if out.stderr.is_empty() {
                out.stdout
            } else {
                out.stderr
            };
            (
                out.success,
                String::from_utf8_lossy(&text)
                    .trim()
                    .chars()
                    .take(400)
                    .collect(),
            )
        }
        Err(e) => (false, e.message),
    }
}
pub(super) async fn active(name: &str) -> bool {
    systemctl(&["is-active", "--quiet", name]).await.0
}
/// Write (or rewrite) Happy Bot's unit and reload the manager. Refuses a
/// foreign file under the same name.
pub(super) async fn write(name: &str, text: &str, taken: &str) -> Result<()> {
    let path = path(name);
    if fs::symlink_metadata(&path).is_ok() && owned(name).is_none() {
        return Err(Fault::failed(taken));
    }
    store::replace(&path, text.as_bytes())?;
    systemctl(&["daemon-reload"]).await;
    Ok(())
}
/// Stop, disable and delete Happy Bot's unit. A foreign or missing unit is
/// left as it is.
pub(super) async fn remove(name: &str) {
    if owned(name).is_none() {
        return;
    }
    systemctl(&["disable", "--now", name]).await;
    let _ = fs::remove_file(path(name));
    systemctl(&["daemon-reload"]).await;
}
/// Podman, or Docker when this user may use it (reference
/// `searxng_setup.container_engine`); `None` when neither.
pub(super) async fn container_engine() -> Option<String> {
    if let Some(podman) = platform::files::program("podman") {
        return podman.to_str().map(str::to_owned);
    }
    let docker = platform::files::program("docker")?;
    let mut cmd = tokio::process::Command::new(&docker);
    cmd.arg("info");
    let ok = process::run(&mut cmd, &[], 1024 * 1024, 20)
        .await
        .is_ok_and(|o| o.success);
    ok.then(|| docker.to_str().map(str::to_owned)).flatten()
}
/// Delete a removed service's data folder (reference
/// `feature_locations.remove_service_data`). A folder the user relocated
/// keeps its recorded link and an empty private target, so the next setup
/// still uses the chosen location.
pub(super) fn remove_data(kind: &str, path: &std::path::Path) {
    if platform::locations::valid_link(kind, path)
        && let Ok(backing) = path.canonicalize()
    {
        let _ = fs::remove_dir_all(&backing);
        let _ = store::mkdir(&backing);
    } else if path.is_symlink() {
        let _ = fs::remove_file(path);
    } else {
        let _ = fs::remove_dir_all(path);
    }
}
/// A free TCP port on IPv4 loopback, trying `preferred` first.
pub(super) fn free_port(preferred: impl IntoIterator<Item = u16>) -> Result<u16> {
    for port in preferred.into_iter().chain([0]) {
        if let Ok(listener) = std::net::TcpListener::bind(("127.0.0.1", port))
            && let Ok(addr) = listener.local_addr()
        {
            return Ok(addr.port());
        }
    }
    Err(Fault::failed("No free port on this computer."))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quoting_matches_the_reference() {
        assert_eq!(quote("/a b/%x$y\"z"), "\"/a b/%%x$$y\\\"z\"");
    }
}
