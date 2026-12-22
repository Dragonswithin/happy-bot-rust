//! The two ways to run Happy Bot's SearXNG, as in the reference
//! `searxng_setup.py`.
//!
//! `container`: Podman, or Docker when this user may use it (`docker info`
//! succeeds). Images are pulled by reference and recorded by the digest the
//! engine resolved, so the unit always runs an exact image.
//!
//! `python`: SearXNG's source at a commit, unpacked without links or paths
//! outside its folder, and its pinned requirements installed as wheels only
//! into a private `uv` environment. The first setup uses the commit pinned
//! here, checked by size and SHA-256. GitHub publishes no checksum for later
//! commits, so updates rely on HTTPS and a 64 MiB size cap. Folders are named
//! after the commit and `.ready` marks a finished environment.
//!
//! Every command is bounded by a timeout. Failures return plain-language
//! faults and leave the running version untouched.
use super::{CONTAINER, IMAGE, Result, Session, Value, folder, setup_error};
use crate::session::{downloads, network, process};
use happy_bot_platform::files;
use std::{fs, io::Read, path::Path, sync::Arc, time::Duration};
use tokio::process::Command;

pub(super) const SOURCE_COMMIT: &str = "d96f0ec9bbb8555bd379334a4adcbd1dc06575d5";
const SOURCE_SIZE: usize = 6746474;
const SOURCE_SHA256: &str = "3e71f4d170a39216f9f4365a376b9ae2792875a546d890488857dbd41f010fda";
const MAX_SOURCE_BYTES: usize = 64 * 1024 * 1024;
const REPOSITORY: &str = "searxng/searxng";

async fn run(program: &str, args: &[&str], seconds: u64, problem: &str) -> Result<String> {
    let out = process::run(
        Command::new(program).args(args),
        &[],
        4 * 1024 * 1024,
        seconds,
    )
    .await
    .map_err(|_| setup_error(problem))?;
    if !out.success {
        return Err(setup_error(problem));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}
/// Podman, or Docker when this user may use it; "" when neither.
pub(super) async fn container_engine() -> String {
    if let Some(podman) = files::program("podman") {
        return podman.to_string_lossy().into_owned();
    }
    if let Some(docker) = files::program("docker") {
        let path = docker.to_string_lossy().into_owned();
        if run(&path, &["info"], 20, "").await.is_ok() {
            return path;
        }
    }
    String::new()
}
/// How a new setup would run SearXNG: `container`, `python` or "".
pub(super) async fn method() -> String {
    if !container_engine().await.is_empty() {
        "container".into()
    } else if files::program("uv").is_some() {
        "python".into()
    } else {
        String::new()
    }
}
/// Pull `reference` and return the digest it resolved to.
pub(super) async fn pull(engine: &str, reference: &str) -> Result<String> {
    run(
        engine,
        &["pull", reference],
        900,
        "The SearXNG image could not be downloaded. Check the internet connection and free space, then try again.",
    )
    .await?;
    let out = run(
        engine,
        &[
            "image",
            "inspect",
            reference,
            "--format",
            "{{range .RepoDigests}}{{println .}}{{end}}",
        ],
        60,
        "The SearXNG image could not be checked.",
    )
    .await?;
    out.split_whitespace()
        .find_map(|line| {
            line.split_once("@sha256:")
                .map(|(_, d)| format!("sha256:{d}"))
        })
        .ok_or_else(|| setup_error("The SearXNG image could not be checked."))
}
pub(super) async fn latest_commit() -> Result<String> {
    let address = format!("https://api.github.com/repos/{REPOSITORY}/commits/master");
    let client = downloads::public_client(Duration::from_secs(30))?;
    let reply = client
        .get(address)
        .header("User-Agent", "happy-bot")
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(network::unreachable)?;
    let body: Value =
        serde_json::from_slice(&network::read(reply, 1024 * 1024).await?).unwrap_or_default();
    let sha = body["sha"].as_str().unwrap_or_default();
    if sha.len() != 40
        || !sha
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(setup_error("GitHub did not name SearXNG's newest version."));
    }
    Ok(sha.into())
}
fn commit_name(commit: &str) -> Result<&str> {
    (commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit()))
        .then_some(commit)
        .ok_or_else(|| setup_error("The SearXNG version is not valid."))
}
/// Unpack a gzip tarball into `stage`, refusing links, devices and any path
/// that would leave the folder (the reference's `filter="data"`).
fn unpack(bytes: &[u8], stage: &Path) -> Result<()> {
    let bad = || setup_error("The SearXNG download was not what was expected.");
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(bytes));
    for entry in archive.entries().map_err(|_| bad())? {
        let mut entry = entry.map_err(|_| bad())?;
        let path = entry.path().map_err(|_| bad())?.into_owned();
        if path.is_absolute()
            || path
                .components()
                .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            return Err(bad());
        }
        let target = stage.join(&path);
        match entry.header().entry_type() {
            tar::EntryType::Directory => fs::create_dir_all(&target).map_err(|_| bad())?,
            tar::EntryType::Regular | tar::EntryType::Continuous => {
                fs::create_dir_all(target.parent().ok_or_else(bad)?).map_err(|_| bad())?;
                let mut data = Vec::new();
                entry.read_to_end(&mut data).map_err(|_| bad())?;
                fs::write(&target, data).map_err(|_| bad())?;
            }
            tar::EntryType::XGlobalHeader | tar::EntryType::XHeader => {}
            _ => return Err(bad()),
        }
    }
    Ok(())
}
async fn fetch(s: &Arc<Session>, commit: &str) -> Result<Vec<u8>> {
    let address = format!("https://codeload.github.com/{REPOSITORY}/tar.gz/{commit}");
    if commit == SOURCE_COMMIT {
        let archive = folder().join(format!("source-{commit}.tar.gz"));
        let bytes = downloads::verified(s, &address, &archive, SOURCE_SIZE, SOURCE_SHA256).await?;
        let _ = fs::remove_file(archive);
        return Ok(bytes);
    }
    let client = downloads::public_client(Duration::from_secs(300))?;
    let reply = client
        .get(address)
        .send()
        .await
        .map_err(network::unreachable)?;
    network::read(reply, MAX_SOURCE_BYTES)
        .await
        .map_err(|_| setup_error("The SearXNG download was larger than expected."))
}
/// SearXNG at `commit` with its requirements, in folders named after it.
pub(super) async fn source(s: &Arc<Session>, commit: &str) -> Result<()> {
    let commit = commit_name(commit)?.to_owned();
    let dir = folder();
    let (src, env) = (
        dir.join(format!("source-{commit}")),
        dir.join(format!("env-{commit}")),
    );
    if env.join(".ready").exists() {
        return Ok(());
    }
    let bytes = fetch(s, &commit).await?;
    let (stage_dir, target, tag) = (dir.clone(), src.clone(), commit.clone());
    tokio::task::spawn_blocking(move || -> Result<()> {
        let _ = fs::remove_dir_all(&target);
        let stage = tempfile::tempdir_in(&stage_dir).map_err(|_| crate::session::store::storage())?;
        unpack(&bytes, stage.path())?;
        let top: Vec<_> = fs::read_dir(stage.path())
            .map_err(|_| crate::session::store::storage())?
            .flatten()
            .collect();
        if top.len() != 1 || !top[0].path().join("searx").is_dir() {
            return Err(setup_error("The SearXNG download was not what was expected."));
        }
        fs::rename(top[0].path(), &target).map_err(|_| crate::session::store::storage())?;
        // The download has no git history; SearXNG reads its version from here.
        fs::write(
            target.join("searx/version_frozen.py"),
            format!(
                "VERSION_STRING = \"{0}\"\nVERSION_TAG = \"{0}\"\nDOCKER_TAG = \"\"\nGIT_URL = \"https://github.com/{REPOSITORY}\"\nGIT_BRANCH = \"master\"\n",
                &tag[..12]
            ),
        )
        .map_err(|_| crate::session::store::storage())
    })
    .await
    .map_err(|_| crate::session::store::storage())??;
    let uv = files::program("uv").ok_or_else(|| setup_error("Install uv to set up SearXNG."))?;
    let features = crate::session::platform::data_root().join("features");
    let python = env.join("bin/python");
    let failed = "SearXNG could not be installed. Check free space and the internet connection, then try again.";
    for args in [
        vec![
            "--no-config".into(),
            "venv".into(),
            "--allow-existing".into(),
            "--python".into(),
            "3.13".into(),
            env.to_string_lossy().into_owned(),
        ],
        vec![
            "--no-config".into(),
            "pip".into(),
            "install".into(),
            "--python".into(),
            python.to_string_lossy().into_owned(),
            "--only-binary".into(),
            ":all:".into(),
            "--default-index".into(),
            "https://pypi.org/simple".into(),
            "-r".into(),
            src.join("requirements.txt").to_string_lossy().into_owned(),
            "-r".into(),
            src.join("requirements-server.txt")
                .to_string_lossy()
                .into_owned(),
        ],
    ] {
        let out = process::run(
            Command::new(&uv)
                .args(&args)
                .env("UV_PYTHON_INSTALL_DIR", features.join("python"))
                .env("UV_CACHE_DIR", features.join("cache"))
                .env("UV_NO_PROGRESS", "1"),
            &[],
            1024 * 1024,
            600,
        )
        .await
        .map_err(|_| setup_error(failed))?;
        if !out.success {
            return Err(setup_error(failed));
        }
    }
    fs::write(env.join(".ready"), b"").map_err(|_| crate::session::store::storage())
}
/// Remove a superseded version: a Python route's folders. Container images
/// of the previous digest go too, unless `latest` still names them.
pub(super) async fn forget(current: &Value, version: &str) {
    if version.is_empty() || current["version"] == version {
        return;
    }
    if current["method"] == "python" {
        let _ = fs::remove_dir_all(folder().join(format!("source-{version}")));
        let _ = fs::remove_dir_all(folder().join(format!("env-{version}")));
    } else if let Some(engine) = current["engine"].as_str() {
        let _ = run(
            engine,
            &["image", "rm", &format!("{IMAGE}@{version}")],
            60,
            "",
        )
        .await;
    }
}
/// Remove the container and both image references when uninstalling.
pub(super) async fn discard(current: &Value) {
    let (Some("container"), Some(engine)) =
        (current["method"].as_str(), current["engine"].as_str())
    else {
        return;
    };
    let pinned = format!(
        "{IMAGE}@{}",
        current["version"].as_str().unwrap_or_default()
    );
    let latest = format!("{IMAGE}:latest");
    for args in [
        vec!["rm", "-f", CONTAINER],
        vec!["image", "rm", &pinned],
        vec!["image", "rm", &latest],
    ] {
        let _ = run(engine, &args, 60, "").await;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unpack_refuses_links_and_escapes() {
        let build = |name: &str, kind: tar::EntryType| {
            let mut out = tar::Builder::new(flate2::write::GzEncoder::new(
                Vec::new(),
                flate2::Compression::fast(),
            ));
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(kind);
            header.set_size(if kind == tar::EntryType::Regular {
                1
            } else {
                0
            });
            header.set_mode(0o644);
            if kind == tar::EntryType::Symlink {
                header.set_link_name("/etc").unwrap();
            }
            // Write the raw name so a hostile path reaches the reader unchanged.
            header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
            header.set_cksum();
            out.append(&header, &b"x"[..(kind == tar::EntryType::Regular) as usize])
                .unwrap();
            out.into_inner().unwrap().finish().unwrap()
        };
        let dir = tempfile::tempdir().unwrap();
        unpack(
            &build("top/searx/a.py", tar::EntryType::Regular),
            dir.path(),
        )
        .unwrap();
        assert!(dir.path().join("top/searx/a.py").is_file());
        assert!(unpack(&build("../escape", tar::EntryType::Regular), dir.path()).is_err());
        assert!(unpack(&build("top/link", tar::EntryType::Symlink), dir.path()).is_err());
    }
}
