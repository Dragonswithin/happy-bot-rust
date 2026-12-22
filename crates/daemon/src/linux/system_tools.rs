//! Assistant tools for the desktop's devices and settings: sound devices,
//! media players, Wi-Fi and VPN, Bluetooth, displays, themes and input
//! devices, KDE settings, the clipboard, printers, removable drives,
//! temperatures and generic D-Bus calls. Ported from Happy Bot KDE
//! `tools/system.py`, `devices.py`, `media.py`, `appearance.py`,
//! `desktop_settings.py` and the clipboard readers of `observe.py` and
//! `screen.py`.
//!
//! `tools::registry` offers the names in `NAMES` and `tools::invoke` calls
//! `run` with the running turn, whose event channel carries `download_media`'s
//! progress lines (`tools::tool_progress`); `tools::dispatch` asks for approval from each catalog entry's risk
//! before `run` starts. `danger` raises `dbus_call` and `write_kde_setting`
//! to danger exactly where the reference's classifiers do, and
//! `controls::danger` consults it so chat, lent tools and audit agree.
//! Quick Settings (`controls`) keeps volume, brightness, radios and colour
//! schemes; `controls::reverse` hands the undo kinds written here to
//! `reverse`.
//!
//! Each owner runs the program its desktop ships for the job (`pactl`,
//! `wpctl`, `nmcli`, `bluetoothctl`, `kscreen-doctor`, `kwriteconfig6`,
//! `lpstat`, `udisksctl`, `yt-dlp`, `sensors`, `qdbus6`) through
//! `process::run` with a deadline, or uses the shared session bus. A missing
//! program or service fails only its own tool with an "unavailable" fault
//! that names it. Changes read the new state back before reporting success.
//! Parsing of utility output lives in `happy_bot_platform::devices`.
mod appearance;
mod audio;
mod bluetooth;
mod clipboard;
mod dbus;
mod displays;
mod drives;
mod input;
pub(super) mod kde;
mod media;
mod network;
mod printers;
mod schemas;
use super::{
    api::{Fault, Result},
    assistant::Turn,
    process,
};
use serde_json::Value;

pub(super) const NAMES: &[&str] = &[
    "bluetooth_action",
    "bluetooth_devices",
    "change_desktop_setting",
    "clipboard_history",
    "clipboard_text",
    "configure_displays",
    "connect_wifi",
    "dbus_call",
    "download_media",
    "drive_action",
    "find_desktop_setting",
    "input_devices",
    "list_audio_devices",
    "list_displays",
    "list_drives",
    "list_themes",
    "list_wifi_networks",
    "make_playlist",
    "now_playing",
    "open_settings_page",
    "play_music",
    "printer_action",
    "printers",
    "seek_media",
    "set_accent_color",
    "set_app_volume",
    "set_clipboard",
    "set_default_audio_device",
    "set_display_mode",
    "set_input_device",
    "set_key_repeat",
    "set_microphone_mute",
    "set_theme",
    "set_vpn",
    "temperatures",
    "vpn_connections",
    "write_kde_setting",
];
/// Locations outside the user's control (reference `shell_risk.SYSTEM_PATHS`).
const SYSTEM_PATHS: &[&str] = &[
    "/boot",
    "/etc",
    "/usr",
    "/lib",
    "/lib64",
    "/bin",
    "/sbin",
    "/efi",
    "/sys",
    "/proc",
    "/dev",
    "/var/lib/pacman",
];
/// The reference's `classify_dbus` and `classify_kde_setting`.
pub(super) fn danger(name: &str, args: &Value) -> bool {
    match name {
        "dbus_call" => {
            let target = (
                args["bus"].as_str().unwrap_or("session"),
                args["service"].as_str().unwrap_or_default(),
                args["method"].as_str().unwrap_or_default(),
            );
            !matches!(
                target,
                ("session", "org.kde.KWin", "org.kde.KWin.showDesktop")
                    | (
                        "system",
                        "org.freedesktop.login1",
                        "org.freedesktop.login1.Manager.ListSessions"
                    )
            )
        }
        "write_kde_setting" => {
            let file = args["file"].as_str().unwrap_or_default();
            file.starts_with('/')
                && SYSTEM_PATHS
                    .iter()
                    .any(|r| file == *r || file.starts_with(&format!("{r}/")))
        }
        _ => false,
    }
}

/// A required text argument, as the reference's `_text` checks it.
fn text<'a>(args: &'a Value, key: &str) -> Result<&'a str> {
    args[key]
        .as_str()
        .filter(|s| !s.trim().is_empty() && !s.contains('\0'))
        .ok_or_else(|| Fault::invalid(format!("'{key}' is required and must be text.")))
}
/// An optional trimmed text argument.
fn optional<'a>(args: &'a Value, key: &str) -> &'a str {
    args[key].as_str().unwrap_or_default().trim()
}
/// A number that is not a boolean, within `lo..=hi`.
fn number(args: &Value, key: &str, lo: f64, hi: f64) -> Result<Option<f64>> {
    match &args[key] {
        Value::Null => Ok(None),
        Value::Number(n) => n
            .as_f64()
            .filter(|v| (lo..=hi).contains(v))
            .map(Some)
            .ok_or_else(|| range(key, lo, hi)),
        _ => Err(range(key, lo, hi)),
    }
}
fn range(key: &str, lo: f64, hi: f64) -> Fault {
    Fault::invalid(format!("'{key}' must be a number from {lo} to {hi}."))
}
fn sentence(text: &str) -> String {
    let text = text.trim();
    let mut it = text.chars();
    let mut s = it
        .next()
        .map_or_else(String::new, |c| c.to_uppercase().chain(it).collect());
    if !s.ends_with(['.', '!', '?']) {
        s.push('.')
    }
    s
}

/// What a finished program printed, with a bounded copy of its complaint.
struct Ran {
    ok: bool,
    stdout: String,
    stderr: String,
}
async fn launch(name: &str, args: &[&str], input: &[u8], seconds: u64) -> Result<Ran> {
    let out = process::run(
        process::command(name)?.env("LC_ALL", "C").args(args),
        input,
        4 * 1024 * 1024,
        seconds,
    )
    .await?;
    Ok(Ran {
        ok: out.success,
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    })
}
/// Run a program and return its trimmed output, or fail with what it said
/// (the reference's `_run` and `run_checked`).
async fn checked(name: &str, args: &[&str], seconds: u64) -> Result<String> {
    let ran = launch(name, args, &[], seconds).await?;
    if !ran.ok {
        return Err(complaint(name, &ran));
    }
    Ok(ran.stdout.trim().to_owned())
}
fn complaint(name: &str, ran: &Ran) -> Fault {
    let said = if ran.stderr.trim().is_empty() {
        ran.stdout.trim()
    } else {
        ran.stderr.trim()
    };
    let tail: String = said
        .chars()
        .rev()
        .take(300)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    Fault::failed(if tail.is_empty() {
        format!("{name} failed.")
    } else {
        sentence(&tail)
    })
}
/// Output of a program that may be missing or fail, as the reference's
/// `run_command` probes use it.
async fn probe(name: &str, args: &[&str], seconds: u64) -> Option<String> {
    launch(name, args, &[], seconds)
        .await
        .ok()
        .filter(|r| r.ok)
        .map(|r| r.stdout)
}

/// Run a long program and hand each line of its combined output to `line`.
/// Dropping the future or passing the deadline kills its whole process
/// group, so helpers such as ffmpeg stop with it. Returns whether it succeeded.
async fn stream(
    mut cmd: tokio::process::Command,
    seconds: u64,
    mut line: impl FnMut(String),
) -> Result<bool> {
    use tokio::io::{AsyncBufReadExt, BufReader};
    struct Group(Option<i32>);
    impl Drop for Group {
        fn drop(&mut self) {
            if let Some(id) = self.0 {
                let _ = nix::sys::signal::killpg(
                    nix::unistd::Pid::from_raw(id),
                    nix::sys::signal::Signal::SIGKILL,
                );
            }
        }
    }
    let mut child = cmd
        .env("LC_ALL", "C")
        .kill_on_drop(true)
        .process_group(0)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|_| Fault::failed("Could not start the program."))?;
    let mut group = Group(child.id().map(|v| v as i32));
    let mut out = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut err = BufReader::new(child.stderr.take().unwrap()).lines();
    let work = async {
        let (mut out_done, mut err_done) = (false, false);
        while !(out_done && err_done) {
            tokio::select! {
                v = out.next_line(), if !out_done => match v {
                    Ok(Some(v)) => line(v),
                    _ => out_done = true,
                },
                v = err.next_line(), if !err_done => match v {
                    Ok(Some(v)) => line(v),
                    _ => err_done = true,
                },
            }
        }
        child
            .wait()
            .await
            .map_err(|_| Fault::failed("Could not wait for the program."))
    };
    let status = tokio::time::timeout(std::time::Duration::from_secs(seconds), work)
        .await
        .map_err(|_| Fault::new("timeout", "The program took too long to respond."))??;
    group.0 = None;
    Ok(status.success())
}
/// A D-Bus value as JSON: numbers, strings, booleans, arrays and string-keyed
/// dictionaries. Other types become null.
fn variant(v: &zbus::zvariant::Value) -> Value {
    use zbus::zvariant::Value as V;
    match v {
        V::Bool(b) => (*b).into(),
        V::U8(n) => (*n).into(),
        V::I16(n) => (*n).into(),
        V::U16(n) => (*n).into(),
        V::I32(n) => (*n).into(),
        V::U32(n) => (*n).into(),
        V::I64(n) => (*n).into(),
        V::U64(n) => (*n).into(),
        V::F64(n) => (*n).into(),
        V::Str(s) => s.as_str().into(),
        V::ObjectPath(p) => p.as_str().into(),
        V::Value(inner) => variant(inner),
        V::Array(a) => Value::Array(a.iter().map(variant).collect()),
        V::Dict(d) => Value::Object(
            d.iter()
                .filter_map(|(k, v)| Some((variant(k).as_str()?.to_owned(), variant(v))))
                .collect(),
        ),
        _ => Value::Null,
    }
}

pub(super) async fn run(turn: &mut Turn, name: &str, args: &Value) -> Result<String> {
    match name {
        "download_media" => media::download(turn, args).await,
        n if audio::NAMES.contains(&n) => audio::run(n, args).await,
        n if media::NAMES.contains(&n) => media::run(n, args).await,
        n if network::NAMES.contains(&n) => network::run(n, args).await,
        n if bluetooth::NAMES.contains(&n) => bluetooth::run(n, args).await,
        n if displays::NAMES.contains(&n) => displays::run(n, args).await,
        n if appearance::NAMES.contains(&n) => appearance::run(n, args).await,
        n if input::NAMES.contains(&n) => input::run(n, args).await,
        n if kde::NAMES.contains(&n) => kde::run(n, args).await,
        "dbus_call" => dbus::dbus_call(args).await,
        n if clipboard::NAMES.contains(&n) => clipboard::run(n, args).await,
        n if printers::NAMES.contains(&n) => printers::run(n, args).await,
        n if drives::NAMES.contains(&n) => drives::run(&turn.session, n, args).await,
        _ => Err(Fault::invalid("That tool is unavailable.")),
    }
}
/// Reverse a change recorded by these tools. `None` leaves the kind to
/// another owner.
pub(super) async fn reverse(kind: &str, data: &Value) -> Option<Result<String>> {
    Some(match kind {
        "kde_setting" => kde::restore(data).await,
        "clipboard" => clipboard::restore(data).await,
        "default_device" => audio::restore(data).await,
        "display_mode" => displays::restore(data).await,
        "theme" => appearance::restore(data).await,
        _ => return None,
    })
}
/// The tool whose group must be enabled to reverse `kind`.
pub(super) fn owner(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "kde_setting" => "write_kde_setting",
        "clipboard" => "set_clipboard",
        "default_device" => "set_default_audio_device",
        "display_mode" => "set_display_mode",
        "theme" => "set_theme",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn risk_follows_the_reference_classifiers() {
        assert!(!danger(
            "dbus_call",
            &json!({"service":"org.kde.KWin","method":"org.kde.KWin.showDesktop"})
        ));
        assert!(danger(
            "dbus_call",
            &json!({"bus":"system","service":"org.kde.KWin","method":"org.kde.KWin.showDesktop"})
        ));
        assert!(!danger(
            "dbus_call",
            &json!({"bus":"system","service":"org.freedesktop.login1","method":"org.freedesktop.login1.Manager.ListSessions"})
        ));
        assert!(danger(
            "dbus_call",
            &json!({"service":"org.x","method":"Reboot"})
        ));
        assert!(danger(
            "write_kde_setting",
            &json!({"file":"/etc/xdg/kdeglobals"})
        ));
        assert!(danger("write_kde_setting", &json!({"file":"/usr"})));
        assert!(!danger(
            "write_kde_setting",
            &json!({"file":"/usrx/kwinrc"})
        ));
        assert!(!danger("write_kde_setting", &json!({"file":"kwinrc"})));
        assert!(!danger("set_theme", &json!({})));
    }
    #[test]
    fn arguments_and_messages() {
        let a = json!({"x":" ","n":true,"m":3});
        assert!(text(&a, "x").is_err());
        assert!(number(&a, "n", 0., 5.).is_err());
        assert_eq!(number(&a, "m", 0., 5.).unwrap(), Some(3.));
        assert_eq!(number(&a, "none", 0., 5.).unwrap(), None);
        assert_eq!(sentence("no such ssid"), "No such ssid.");
        assert_eq!(sentence("Done!"), "Done!");
        assert!(NAMES.windows(2).all(|w| w[0] < w[1]));
    }
}
