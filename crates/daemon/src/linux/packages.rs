//! Private Python environments for the reviewed optional features, ported
//! from the reference `feature_runtime.py`.
//!
//! Each allowed package (`ALLOWED`) gets its own virtual environment under
//! `<data root>/features/environments/<package>`, created by `uv` with a
//! private interpreter store (`features/python`) and cache (`features/cache`).
//! These anchors are the relocatable `software` feature store in
//! `happy_bot_platform::locations`, and the layout is identical to the
//! reference, so environments the Python app installed are reused as they are.
//! An environment counts only once its `.ready` marker exists.
//!
//! `uv` comes from `PATH`, otherwise from the pinned manylinux wheel
//! (`UV_WHEELS`, SHA-256 and size checked) unpacked into `features/uv-<version>`.
//! `download` publishes any fixed-size, digest-checked file only when complete.
//!
//! Everything here blocks: callers run it on a blocking thread. A per-package
//! `flock` serializes concurrent installs across threads and processes. Local
//! Only refuses every download and install before contacting the network.
//! Failures map to `Fault`s whose messages match the reference wording; a
//! failed install leaves no `.ready` marker, so the next attempt starts again.
use super::{
    api::{Fault, Result},
    platform, store,
};
use nix::fcntl::{Flock, FlockArg};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const UV_VERSION: &str = "0.13.10";
/// Astral's manylinux2014 wheels from the pinned PyPI release: path, SHA-256, size.
const UV_WHEELS: &[(&str, &str, &str, u64)] = &[
    (
        "x86_64",
        "8b/99/fad906311e48fce22e4db71ee4c3df29bdb17b29eb36878f52b8dcd79237/uv-0.13.10-py3-none-manylinux_2_17_x86_64.manylinux2014_x86_64.whl",
        "7cc9c41b43d583e34c781fd3446405b06e9c5fa2db468ce2a534d353db6429e5",
        17653768,
    ),
    (
        "aarch64",
        "97/4b/12a9e73be39829da3ece358385c3c019ecdea91a5fc704381d584ad9a387/uv-0.13.10-py3-none-manylinux_2_17_aarch64.manylinux2014_aarch64.musllinux_1_1_aarch64.whl",
        "e89dd26ea831dde70639ba0a798fa04a4c7c0226fd2b241da86218bfa370e495",
        18137926,
    ),
];
/// The only packages a feature may install, exactly as the reference allows.
pub(super) const ALLOWED: &[&str] = &[
    "pywhispercpp==1.5.1",
    "piper-tts==1.8.0",
    "duckduckgo-mcp-server==0.7.0",
    "openzim-mcp==3.5.2",
    "model2vec==0.11.0",
    "radicale==3.9.2",
    "vosk==0.3.45",
];
const INSTALL_FAILED: &str =
    "Could not install this feature. Check free space and internet access, then try again.";

pub(super) fn folder() -> PathBuf {
    platform::data_root().join("features")
}
pub(super) fn python(package: &str) -> PathBuf {
    folder()
        .join("environments")
        .join(package)
        .join("bin/python")
}
/// Whether `package`'s environment finished installing.
pub(super) fn ready(package: &str) -> bool {
    let python = python(package);
    python.is_file() && environment(&python).join(".ready").is_file()
}
fn environment(python: &Path) -> PathBuf {
    python
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or_default()
}
fn private_dir(dir: &Path) -> Result<()> {
    store::mkdir(dir).map_err(|_| store::storage())
}
fn lock(path: &Path) -> Result<Flock<fs::File>> {
    let file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|_| store::storage())?;
    Flock::lock(file, FlockArg::LockExclusive).map_err(|_| store::storage())
}
fn agent(seconds: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .proxy(None)
        .https_only(true)
        .max_redirects(6)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_global(Some(Duration::from_secs(seconds)))
        .build()
        .into()
}

/// Fetch `url` into `target` only when it has exactly `size` bytes and the
/// given SHA-256. The partial file lives in a private temporary directory
/// beside the target and is removed on failure.
pub(super) fn download(
    url: &str,
    target: &Path,
    size: u64,
    sha256: &str,
    local_only: bool,
) -> Result<()> {
    if local_only {
        return Err(Fault::denied("Downloads are disabled by Local Only."));
    }
    let parent = target.parent().ok_or_else(store::storage)?;
    private_dir(parent)?;
    let free = nix::sys::statvfs::statvfs(parent)
        .map(|v| v.blocks_available().saturating_mul(v.fragment_size()))
        .unwrap_or(u64::MAX);
    if free < size + 16 * 1024 * 1024 {
        return Err(Fault::failed(
            "There is not enough free space. Free some space or choose a smaller download.",
        ));
    }
    let staging = tempfile::Builder::new()
        .prefix(".download")
        .tempdir_in(parent)
        .map_err(|_| store::storage())?;
    let pending = staging.path().join("download");
    let unreachable = |_| {
        Fault::new(
            "unreachable",
            "The download could not be reached. Check the internet connection and try again.",
        )
    };
    let mut reply = agent(90 * 60).get(url).call().map_err(unreachable)?;
    if !reply.status().is_success() {
        return Err(Fault::new(
            "unreachable",
            format!(
                "The download was refused (HTTP {}).",
                reply.status().as_u16()
            ),
        ));
    }
    let mut body = reply.body_mut().with_config().limit(size + 1).reader();
    let mut out = fs::File::create(&pending).map_err(|_| store::storage())?;
    let mut digest = Sha256::new();
    let mut received = 0u64;
    let mut chunk = vec![0; 256 * 1024];
    loop {
        let n = body.read(&mut chunk).map_err(|_| {
            Fault::new(
                "unreachable",
                "The download was interrupted. Try the download again.",
            )
        })?;
        if n == 0 {
            break;
        }
        received += n as u64;
        if received > size {
            return Err(Fault::failed(
                "The download was larger than expected. Check for an updated Happy Bot release.",
            ));
        }
        out.write_all(&chunk[..n]).map_err(|_| store::storage())?;
        digest.update(&chunk[..n]);
    }
    out.sync_all().map_err(|_| store::storage())?;
    if received != size || store::hex(&digest.finalize()) != sha256 {
        return Err(Fault::failed(
            "The download failed its integrity check. Try the download again.",
        ));
    }
    fs::rename(&pending, target).map_err(|_| store::storage())
}

fn uv(local_only: bool) -> Result<PathBuf> {
    if let Some(found) = platform::files::program("uv") {
        return Ok(found);
    }
    let arch = std::env::consts::ARCH;
    let Some(&(_, wheel_path, digest, size)) = UV_WHEELS.iter().find(|w| w.0 == arch) else {
        return Err(Fault::failed(
            "Install uv from your distribution’s software manager, then try again.",
        ));
    };
    let root = folder().join(format!("uv-{UV_VERSION}"));
    private_dir(&root)?;
    let executable = root.join("uv");
    let _guard = lock(&root.join("install.lock"))?;
    if executable.is_file() {
        return Ok(executable);
    }
    let staging = tempfile::tempdir_in(&root).map_err(|_| store::storage())?;
    let wheel = staging.path().join("uv.whl");
    download(
        &format!("https://files.pythonhosted.org/packages/{wheel_path}"),
        &wheel,
        size,
        digest,
        local_only,
    )?;
    let file = fs::File::open(&wheel).map_err(|_| store::storage())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|_| Fault::failed(INSTALL_FAILED))?;
    let mut entry = archive
        .by_name(&format!("uv-{UV_VERSION}.data/scripts/uv"))
        .map_err(|_| Fault::failed(INSTALL_FAILED))?;
    let pending = staging.path().join("uv");
    let mut out = fs::File::create(&pending).map_err(|_| store::storage())?;
    std::io::copy(&mut entry.by_ref().take(256 * 1024 * 1024), &mut out)
        .map_err(|_| store::storage())?;
    drop(out);
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&pending, fs::Permissions::from_mode(0o700))
        .map_err(|_| store::storage())?;
    fs::rename(&pending, &executable).map_err(|_| store::storage())?;
    Ok(executable)
}

/// A system interpreter in the supported range, else the version uv provides.
fn interpreter(minimum: u32) -> String {
    let found = platform::files::program("python3").and_then(|python| {
        let out = Command::new(&python)
            .args(["-I", "-c", "import sys;print(sys.version_info[1])"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        let minor: u32 = String::from_utf8_lossy(&out.stdout).trim().parse().ok()?;
        ((minimum..=13).contains(&minor) && out.status.success()).then_some(python)
    });
    found.map_or_else(|| "3.13".into(), |p| p.to_string_lossy().into_owned())
}

/// Run one installer step with a deadline; the child is killed when late.
fn run(cmd: &mut Command, seconds: u64) -> Result<()> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| Fault::failed(INSTALL_FAILED))?;
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(_)) | Err(_) => return Err(Fault::failed(INSTALL_FAILED)),
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Fault::failed(INSTALL_FAILED));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

/// Install `package` into its private environment and return its Python.
pub(super) fn install(package: &str, local_only: bool) -> Result<PathBuf> {
    if !ALLOWED.contains(&package) {
        return Err(Fault::invalid("Unknown optional feature package."));
    }
    let python = python(package);
    let env = environment(&python);
    let parent = env.parent().ok_or_else(store::storage)?;
    private_dir(parent)?;
    let _guard = lock(&parent.join(format!("{package}.lock")))?;
    if ready(package) {
        return Ok(python);
    }
    if local_only {
        return Err(Fault::denied(
            "Local only is on. Enable downloads to install this feature.",
        ));
    }
    let installer = uv(local_only)?;
    let minimum = if package.starts_with("openzim-mcp==") {
        12
    } else {
        11
    };
    let mut extra: Vec<&str> = Vec::new();
    if package == "model2vec==0.11.0" {
        extra.push("llm==0.38");
    }
    if package == "vosk==0.3.45" {
        // Vosk's other requirements serve only its download helpers; the
        // wake worker stands in for them, and its C library needs just cffi.
        extra.extend(["--no-deps", "cffi==2.1.1", "pycparser==3.12"]);
    }
    let base = folder();
    let configure = |cmd: &mut Command| {
        cmd.env("UV_PYTHON_INSTALL_DIR", base.join("python"))
            .env("UV_CACHE_DIR", base.join("cache"))
            .env("UV_NO_PROGRESS", "1");
    };
    let mut venv = Command::new(&installer);
    venv.args(["--no-config", "venv", "--allow-existing", "--python"])
        .arg(interpreter(minimum))
        .arg(&env);
    configure(&mut venv);
    run(&mut venv, 300)?;
    let mut pip = Command::new(&installer);
    pip.args(["--no-config", "pip", "install", "--python"])
        .arg(&python)
        .args([
            "--only-binary",
            ":all:",
            "--default-index",
            "https://pypi.org/simple",
            package,
        ])
        .args(extra);
    configure(&mut pip);
    run(&mut pip, 300)?;
    fs::write(env.join(".ready"), b"").map_err(|_| store::storage())?;
    Ok(python)
}

/// `program` from `PATH`, else from `package`'s finished environment, else
/// (with `install`) after installing it; `None` when absent and not installed.
pub(super) fn executable(
    package: &str,
    program: &str,
    install_missing: bool,
    local_only: bool,
) -> Result<Option<PathBuf>> {
    if let Some(found) = platform::files::program(program) {
        return Ok(Some(found));
    }
    let entry = python(package).with_file_name(program);
    if entry.is_file() && ready(package) {
        return Ok(Some(entry));
    }
    if !install_missing {
        return Ok(None);
    }
    install(package, local_only)?;
    if !entry.is_file() {
        return Err(Fault::failed(format!(
            "The installed package did not provide {program}. Choose another option."
        )));
    }
    Ok(Some(entry))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unknown_packages_and_local_only_are_refused_first() {
        assert_eq!(install("evil==1", false).unwrap_err().code, "invalid");
        let dir = tempfile::tempdir().unwrap();
        let err = download(
            "https://example.invalid/x",
            &dir.path().join("x"),
            1,
            &"0".repeat(64),
            true,
        )
        .unwrap_err();
        assert_eq!(err.code, "denied");
        assert!(!dir.path().join("x").exists());
    }
    #[test]
    fn wheels_are_pinned() {
        for (_, path, digest, size) in UV_WHEELS {
            assert!(path.contains(UV_VERSION));
            assert_eq!(digest.len(), 64);
            assert!(*size > 1_000_000);
        }
        assert!(python("vosk==0.3.45").ends_with("environments/vosk==0.3.45/bin/python"));
    }
}
