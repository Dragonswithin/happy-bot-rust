//! Explicit local chat installation. No model files, system packages or
//! service definitions are changed while listing choices.
use super::super::{
    downloads, engine,
    jobs::Work,
    managed::{self, CHAT},
    process, store,
};
use super::{Fault, Input, Result, Session, catalog, installed, network, platform};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    net::TcpListener,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

const VERSION: &str = "0.40.21";
type Package = (&'static str, u64, &'static str);
const X86: Package = (
    "amd64",
    1678084821,
    "cd138f8e33433ad7d5c227859e7dc04f6333e69fb1ad1729da5d972602064d7b",
);
const ARM: Package = (
    "arm64",
    1736527046,
    "3c1ea88ea926ff2996ded5d2062a4fca3cccde198b2b3997603b10d121a8be67",
);
const ROCM: Package = (
    "amd64-rocm",
    1065522926,
    "84e990b5d562ae4dee488353e5fa3de92e8a4e7ab9da92380b3211598e83c304",
);
pub(super) fn packages(amd: bool) -> Vec<Package> {
    match std::env::consts::ARCH {
        "x86_64" if amd => vec![X86, ROCM],
        "x86_64" => vec![X86],
        "aarch64" => vec![ARM],
        _ => vec![],
    }
}
fn runtime(root: &Path, amd: bool) -> PathBuf {
    let suffix = if amd && cfg!(target_arch = "x86_64") {
        "-rocm"
    } else {
        ""
    };
    root.join(format!("ollama-{VERSION}{suffix}"))
}
fn runnable(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}
pub(super) fn binary(root: &Path, amd: bool) -> Option<PathBuf> {
    let exe = runtime(root, amd).join("bin/ollama");
    runnable(&exe)
        .then_some(exe)
        .or_else(|| platform::files::program("ollama"))
}
async fn prepare(s: &Session, work: &Work, root: &Path, amd: bool) -> Result<()> {
    if binary(root, amd).is_some() || managed::chat().is_some() {
        return Ok(());
    }
    let target = runtime(root, amd);
    let dir = tempfile::tempdir_in(root).map_err(|_| store::storage())?;
    let stage = dir.path().join("runtime");
    store::mkdir(&stage).map_err(|_| store::storage())?;
    for (arch, bytes, checksum) in packages(amd) {
        let name = format!("ollama-linux-{arch}.tar.zst");
        let archive = dir.path().join(&name);
        let url = format!("https://github.com/ollama/ollama/releases/download/v{VERSION}/{name}");
        downloads::asset(
            s,
            work,
            &url,
            &archive,
            bytes,
            checksum,
            "Downloading the chat engine",
        )
        .await?;
        work.progress("Unpacking the verified chat engine", 0, 0)?;
        let dest = stage.clone();
        tokio::task::spawn_blocking(move || -> std::io::Result<()> {
            let file = fs::File::open(&archive)?;
            let decoder = zstd::Decoder::new(file)?;
            tar::Archive::new(decoder).unpack(dest)?;
            fs::remove_file(archive)
        })
        .await
        .map_err(|_| store::storage())?
        .map_err(|_| {
            Fault::failed(
                "The verified engine could not be unpacked. Check the available disk space.",
            )
        })?;
    }
    work.check()?;
    if !runnable(&stage.join("bin/ollama")) {
        return Err(Fault::failed(
            "The verified package has no executable for this computer.",
        ));
    }
    if target.exists() || target.is_symlink() {
        return Err(Fault::new(
            "conflict",
            "There is already an installation at this location.",
        ));
    }
    fs::rename(stage, target).map_err(|_| store::storage())
}

fn unit(root: &Path, exe: &Path, port: u16) -> Result<String> {
    let bin = managed::quoted(exe, true)?;
    let home = managed::quoted(&root.join("home"), false)?;
    let models = managed::quoted(&root.join("models"), false)?;
    Ok(format!(
        "[Unit]\nDescription=Happy Bot local chat\nX-HappyBot=yes\nX-HappyBotRust=yes\nPartOf=app-io.github.dragonswithin.happybot.rust.service\n[Service]\nEnvironment=OLLAMA_HOST=127.0.0.1:{port}\nEnvironment=OLLAMA_NO_CLOUD=1\nEnvironment=OLLAMA_CONTEXT_LENGTH=24576\nEnvironment=OLLAMA_KEEP_ALIVE=5m\nEnvironment=OLLAMA_NUM_PARALLEL=1\nEnvironment=OLLAMA_MAX_LOADED_MODELS=1\nEnvironment=\"HOME={home}\"\nEnvironment=\"OLLAMA_MODELS={models}\"\nExecStart=\"{bin}\" serve\nRestart=on-failure\nRestartSec=3\nUMask=0077\n"
    ))
}
pub(super) async fn configure(root: &Path, amd: bool) -> Result<(String, bool)> {
    let _lock = managed::CHAT_LOCK.lock().await;
    if let Some((addr, existing)) = managed::chat() {
        let expected = managed::quoted(&root.join("models"), false)?;
        if managed::variable(&existing, "OLLAMA_MODELS").is_some_and(|v| v != expected) {
            return Err(Fault::new(
                "conflict",
                "The local engine is using a different model folder. Review Storage before continuing.",
            ));
        }
        return Ok((addr, false));
    }
    let exe = binary(root, amd)
        .or_else(|| binary(root, !amd))
        .ok_or_else(|| Fault::missing("Install Ollama or set up the local chat engine first."))?;
    let socket = TcpListener::bind(("127.0.0.1", 0))
        .map_err(|_| Fault::failed("Could not reserve a local port."))?;
    let config = unit(
        root,
        &exe,
        socket.local_addr().map_err(|_| store::storage())?.port(),
    )?;
    let address = managed::address(&config)
        .ok_or_else(|| Fault::invalid("Install Ollama in a bin directory."))?;
    for path in [root.join("home"), root.join("models"), managed::dir()] {
        store::mkdir(&path).map_err(|_| store::storage())?;
    }
    let mut temp = tempfile::NamedTempFile::new_in(managed::dir()).map_err(|_| store::storage())?;
    temp.write_all(config.as_bytes())
        .and_then(|_| temp.as_file().sync_all())
        .map_err(|_| store::storage())?;
    let dest = managed::dir().join(CHAT);
    temp.persist_noclobber(&dest).map_err(|_| {
        Fault::new(
            "conflict",
            "A different local chat service exists. Its settings have been kept.",
        )
    })?;
    drop(socket);
    if let Err(e) = process::text("systemctl", &["--user", "daemon-reload"]).await {
        if managed::unit(CHAT).as_ref() == Some(&config) {
            let _ = fs::remove_file(dest);
        }
        return Err(e);
    }
    Ok((address, true))
}

fn status(job: &Work, line: &[u8]) -> Result<bool> {
    let v: Value = serde_json::from_slice(line)
        .map_err(|_| Fault::failed("The model service sent invalid progress."))?;
    if let Some(e) = v["error"].as_str() {
        return Err(Fault::failed(format!(
            "Model download failed. {}",
            e.chars().take(250).collect::<String>()
        )));
    }
    let message = v["status"].as_str().unwrap_or("Downloading the model");
    job.progress(
        message,
        v["completed"].as_u64().unwrap_or(0),
        v["total"].as_u64().unwrap_or(0),
    )?;
    Ok(message == "success")
}
async fn pull(s: &Session, job: &Work, addr: &str, model: &str) -> Result<()> {
    let url = network::endpoint(&format!("{addr}/api/pull"))?;
    let http = network::client(&url, Duration::from_secs(12 * 3600))?;
    let mut reply = http
        .post(url)
        .json(&json!({"model":model,"stream":true}))
        .send()
        .await
        .map_err(network::unreachable)?;
    if !reply.status().is_success() {
        return Err(network::status(reply.status()));
    }
    let mut pending = Vec::new();
    while let Some(chunk) = reply.chunk().await.map_err(network::unreachable)? {
        if s.settings().value.agent.local_only {
            return Err(Fault::denied("Downloads were disabled. Setup stopped."));
        }
        for piece in chunk.split_inclusive(|&b| b == b'\n') {
            if pending.len() + piece.len() > 65536 {
                return Err(Fault::failed("The model service sent too much data."));
            }
            pending.extend_from_slice(piece);
            if pending.ends_with(b"\n") {
                if !pending.trim_ascii().is_empty() && status(job, &pending)? {
                    return Ok(());
                }
                pending.clear()
            }
        }
    }
    if !pending.is_empty() && status(job, &pending)? {
        return Ok(());
    }
    Err(Fault::failed(
        "The model download ended early. Try again to resume.",
    ))
}

async fn install(s: &Session, job: &Work, model: &str, role: &str, amd: bool) -> Result {
    let root = installed::root(&s.settings().value);
    if root.is_symlink() {
        return Err(store::storage());
    }
    store::mkdir(&root).map_err(|_| store::storage())?;
    prepare(s, job, &root, amd).await?;
    job.progress("Starting the local chat engine", 0, 0)?;
    let (addr, fresh) = configure(&root, amd).await?;
    let was_running = network::local(&addr, "/api/version", None).await.is_ok();
    let result = set_up_model(s, job, &root, &addr, model, role, fresh).await;
    if result.is_err() && !was_running && !s.archive.busy() {
        let _ = managed::control("stop", CHAT).await;
    }
    result
}
async fn set_up_model(
    s: &Session,
    job: &Work,
    root: &Path,
    addr: &str,
    model: &str,
    role: &str,
    fresh: bool,
) -> Result {
    managed::ensure(CHAT, addr).await?;
    if !installed::downloaded(root, model) {
        if s.settings().value.agent.local_only {
            return Err(Fault::denied("The model is not available offline."));
        }
        job.until_stop(pull(s, job, addr, model)).await?;
    }
    job.progress("Checking the available context size", 0, 0)?;
    let plan = engine::estimate(addr, model).await?;
    let window = configure_context(s, &plan, role, fresh).await?;
    job.progress("Testing answers and desktop tools", 0, 0)?;
    let request = Input {
        method: axum::http::Method::POST,
        path: "/models/use".into(),
        query: Default::default(),
        body: json!({
            "model": model,
            "base_url": format!("{addr}/v1"),
            "job": role,
        }),
    };
    let test = job
        .until_stop(super::add(s, &request, Some(window)))
        .await?;
    let message = test["message"].as_str().unwrap_or("Local chat is ready.");
    Ok(json!({
        "ok": true,
        "model": model,
        "message": format!("{message} The context size is {window} tokens."),
    }))
}

/// Adding an unused model must not retune an existing engine. A fresh
/// installation also takes the recommended keep-alive value.
async fn configure_context(s: &Session, plan: &Value, role: &str, fresh: bool) -> Result<u64> {
    let current = plan["current"].as_u64().unwrap_or(24576);
    if role == "none" && !fresh {
        return Ok(current);
    }
    let Some(recommended) = plan["recommended"].as_u64() else {
        return Ok(current);
    };
    let adjust_keep_alive = fresh && plan["suggested_keep_alive"] != plan["keep_alive"];
    if recommended == current && !adjust_keep_alive {
        return Ok(current);
    }
    let mut patch = json!({"context": recommended});
    if fresh {
        patch["keep_alive"] = plan["suggested_keep_alive"].clone();
    }
    engine::apply(s, &patch).await?;
    Ok(recommended)
}

pub(super) async fn route(s: Arc<Session>, r: &Input) -> Result {
    match (r.method.as_str(), r.path.as_str()) {
        ("GET", "/models/starter") => Ok(s.jobs.status("starter")),
        ("POST", "/models/starter/stop") => Ok(s.jobs.cancel("starter")),
        _ => {
            let role = match (r.flag("router"), r.flag("specialist")) {
                (true, true) => return Err(Fault::invalid("Choose one role for this model.")),
                (true, false) => "router",
                (false, true) => "none",
                _ => "main",
            };
            let model = r.arg("model").to_owned();
            let options = catalog::options(&s, false, false).await?;
            let choice=options["fitting_models"].as_array().and_then(|rows|rows.iter().find(|v|v["model"]==model)).ok_or_else(||Fault::invalid("Refresh suggestions and choose a model that fits the available memory and disk space."))?;
            if s.settings().value.agent.local_only
                && (choice["downloaded"] != true || options["ollama"] != true)
            {
                return Err(Fault::denied(
                    "Choose an installed model or allow downloads in Privacy.",
                ));
            }
            let job = s.jobs.start(
                "starter",
                &["tune", "storage", "delete-model", "engine"],
                json!({"model":model,"message":"Preparing local chat","completed":0,"total":0}),
            )?;
            let initial = s.jobs.status("starter");
            tokio::spawn(async move {
                let result = install(&s, &job, &model, role, options["amd_engine"] == true).await;
                let tune = result.is_ok() && role != "none";
                job.finish(result);
                if tune {
                    let _ = engine::tuning::start(s);
                }
            });
            Ok(initial)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unit_paths_preserve_spaces_and_never_inject_directives() {
        let u = unit(
            Path::new("/tmp/100% $fine"),
            Path::new("/opt/Local Area/bin/ollama"),
            11434,
        )
        .unwrap();
        assert_eq!(managed::address(&u).unwrap(), "http://127.0.0.1:11434");
        assert_eq!(
            managed::variable(&u, "OLLAMA_MODELS"),
            Some("/tmp/100%% $fine/models")
        );
        assert!(
            unit(
                Path::new("/tmp/dir\nExecStart=no"),
                Path::new("/bin/ollama"),
                11434
            )
            .is_err()
        );
    }
}
