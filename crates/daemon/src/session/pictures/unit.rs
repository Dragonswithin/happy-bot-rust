//! The text of Happy Bot's own picture generator unit,
//! `happy-bot-pictures.service`: writing it and recognizing it again.
//!
//! The reference `picture_setup.py` writes `ExecStart=` with every argument
//! quoted: `"<folder>/sd-<release>-<build>/sd-server" "--listen-ip"
//! "127.0.0.1" "--listen-port" "<port>" "--api-key-file" "<folder>/api-key"
//! ...`. Installs made by the Python app must keep working, so `server` parses
//! `ExecStart=` the way systemd does (double and single quotes, backslash
//! escapes, `%%` and `$$`) and accepts a unit only when its program is an
//! absolute `sd-server` that listens on `127.0.0.1` at a port of at least 1024.
//! The key file named there is what requests must send as a bearer token.
//!
//! `text` writes the same arguments for the Rust daemon. Its unit is part of
//! the Rust app service and has no `[Install]` section: like the local chat
//! engine it starts on demand (`managed::ensure`). Paths are escaped by
//! `managed::quoted`, which refuses relative paths and control characters, so
//! a folder name can never add a directive. Everything here is pure.
use super::super::{
    api::{Fault, Result},
    managed,
};
use serde_json::Value;
use std::path::{Path, PathBuf};

pub(super) const IDLE_SECONDS: u64 = 300;
const APP_UNIT: &str = "app-io.github.dragonswithin.happybot.rust.service";

/// The arguments of the last `ExecStart=` line, unquoted as systemd does.
pub(in crate::session) fn exec_args(text: &str) -> Vec<String> {
    let Some(line) = managed::setting_raw(text, "ExecStart") else {
        return vec![];
    };
    let mut args = vec![];
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (None, c) if c.is_whitespace() => {
                if started {
                    args.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            (None, '"' | '\'') => {
                quote = Some(c);
                started = true;
            }
            (Some(q), c) if c == q => quote = None,
            (_, '\\') => {
                started = true;
                match chars.next() {
                    Some('n') => current.push('\n'),
                    Some(other) => current.push(other),
                    None => {}
                }
            }
            (_, '%') if chars.peek() == Some(&'%') => {
                chars.next();
                current.push('%');
                started = true;
            }
            (_, '$') if chars.peek() == Some(&'$') => {
                chars.next();
                current.push('$');
                started = true;
            }
            (_, c) => {
                current.push(c);
                started = true;
            }
        }
    }
    if started {
        args.push(current);
    }
    args
}
fn option<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}
/// What a recognized generator unit says about its server.
pub(in crate::session) struct Server {
    pub port: u16,
    pub key_file: Option<PathBuf>,
}
/// The server a picture unit runs, when it is an `sd-server` on loopback.
pub(in crate::session) fn server(text: &str) -> Option<Server> {
    let args = exec_args(text);
    let program = Path::new(args.first()?);
    let port = option(&args, "--listen-port")?.parse::<u16>().ok()?;
    (program.is_absolute()
        && program.file_name()? == "sd-server"
        && option(&args, "--listen-ip") == Some("127.0.0.1")
        && port >= 1024)
        .then(|| Server {
            port,
            key_file: option(&args, "--api-key-file")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute()),
        })
}
/// Where one model file is kept: `<folder>/models/<owner>__<repo>/<name>`.
pub(super) fn model_path(location: &Path, item: &Value) -> PathBuf {
    let repo = item["repo"].as_str().unwrap_or_default().replace('/', "__");
    let name = Path::new(item["path"].as_str().unwrap_or_default())
        .file_name()
        .map(PathBuf::from)
        .unwrap_or_default();
    location.join("models").join(repo).join(name)
}
pub(super) fn binary(location: &Path, release: &str, kind: &str) -> PathBuf {
    location
        .join(format!("sd-{release}-{kind}"))
        .join("sd-server")
}
fn arg(text: &str) -> Result<String> {
    if text.chars().any(char::is_control) {
        return Err(Fault::invalid(
            "The picture generator's folder has an unusable name. Choose another large-downloads folder.",
        ));
    }
    Ok(format!(
        "\"{}\"",
        text.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('%', "%%")
            .replace('$', "$$")
    ))
}
fn path_arg(path: &Path) -> Result<String> {
    Ok(format!("\"{}\"", managed::quoted(path, true)?))
}
/// The unit for `entry` served by `program` at `port`.
pub(super) fn text(
    port: u16,
    program: &Path,
    location: &Path,
    entry: &Value,
    offload: bool,
) -> Result<String> {
    let mut parts = vec![
        path_arg(program)?,
        arg("--listen-ip")?,
        arg("127.0.0.1")?,
        arg("--listen-port")?,
        arg(&port.to_string())?,
        arg("--api-key-file")?,
        path_arg(&location.join("api-key"))?,
        arg("--model-dir")?,
        path_arg(&location.join("models"))?,
    ];
    for item in entry["files"].as_array().into_iter().flatten() {
        parts.push(arg(&format!(
            "--{}",
            item["role"].as_str().unwrap_or("model")
        ))?);
        parts.push(path_arg(&model_path(location, item))?);
    }
    for (name, value) in [
        ("--steps", entry["steps"].to_string()),
        (
            "--cfg-scale",
            entry["cfg"].as_f64().unwrap_or(1.).to_string(),
        ),
        ("--sampling-method", "euler".into()),
        ("--weight-residency-ttl", IDLE_SECONDS.to_string()),
    ] {
        parts.push(arg(name)?);
        parts.push(arg(&value)?);
    }
    if offload {
        parts.push(arg("--offload-to-cpu")?);
    }
    if entry["vae_tiling"] == true {
        parts.push(arg("--vae-tiling")?);
    }
    let title = entry["title"]
        .as_str()
        .unwrap_or_default()
        .replace(['\n', '\r', '%'], " ");
    let id = entry["id"].as_str().unwrap_or_default();
    // `WorkingDirectory=` takes the path unquoted; only `%` needs doubling.
    let dir = program
        .parent()
        .and_then(Path::to_str)
        .filter(|d| d.starts_with('/') && !d.chars().any(char::is_control))
        .ok_or_else(|| Fault::invalid("Choose an absolute path without control characters."))?
        .replace('%', "%%");
    Ok(format!(
        "[Unit]\nDescription=Happy Bot pictures ({title})\nX-HappyBot=yes\nX-HappyBotRust=yes\nX-HappyBot-Model={id}\nPartOf={APP_UNIT}\n[Service]\nWorkingDirectory={dir}\nExecStart={}\nRestart=on-failure\nRestartSec=3\nUMask=0077\n",
        parts.join(" ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn entry() -> Value {
        json!({"id":"sdxs-512","title":"SDXS-512","steps":1,"cfg":1.0,"vae_tiling":true,
            "files":[{"role":"model","repo":"akleine/sdxs-512","path":"sdxs.safetensors"}]})
    }
    #[test]
    fn the_reference_unit_is_recognized() {
        // Written by the Python reference's `_unit_text` and `quote_exec`.
        let python = "[Unit]\nDescription=Happy Bot pictures (SDXS-512)\nX-HappyBot=yes\nX-HappyBot-Model=sdxs-512\nPartOf=happy-bot.service\n[Service]\nWorkingDirectory=/data/100%% pics/sd-r1-vulkan\nExecStart=\"/data/100%% pics/sd-r1-vulkan/sd-server\" \"--listen-ip\" \"127.0.0.1\" \"--listen-port\" \"28123\" \"--api-key-file\" \"/data/100%% pics/api-key\" \"--steps\" \"1\"\nRestart=on-failure\n[Install]\nWantedBy=happy-bot.service\n";
        let found = server(python).unwrap();
        assert_eq!(found.port, 28123);
        assert_eq!(
            found.key_file.unwrap(),
            PathBuf::from("/data/100% pics/api-key")
        );
        for bad in [
            python.replace("127.0.0.1", "0.0.0.0"),
            python.replace("28123", "80"),
            python.replace("/sd-server", "/other"),
            python.replace("\"/data/100%% pics/sd-r1-vulkan/sd-server\"", "sd-server"),
        ] {
            assert!(server(&bad).is_none(), "{bad}");
        }
    }
    #[test]
    fn written_units_round_trip_and_never_inject_directives() {
        let location = Path::new("/srv/My $Pics 100%");
        let program = binary(location, "r1", "cpu");
        let text = text(28124, &program, location, &entry(), true).unwrap();
        assert!(text.contains("X-HappyBot=yes\n"));
        assert!(!text.contains("[Install]"));
        let args = exec_args(&text);
        assert_eq!(args[0], "/srv/My $Pics 100%/sd-r1-cpu/sd-server");
        assert!(
            args.contains(
                &"/srv/My $Pics 100%/models/akleine__sdxs-512/sdxs.safetensors".to_owned()
            )
        );
        assert!(args.ends_with(&["--offload-to-cpu".into(), "--vae-tiling".into()]));
        let found = server(&text).unwrap();
        assert_eq!(found.port, 28124);
        assert_eq!(found.key_file.unwrap(), location.join("api-key"));
        let evil = Path::new("/srv/a\nExecStartPre=/bin/false");
        assert!(super::text(28124, &binary(evil, "r1", "cpu"), evil, &entry(), false).is_err());
    }
}
