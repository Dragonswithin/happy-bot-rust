//! Actions on other applications chosen from a result: an application
//! result's menu (`GET`/`POST /quick/app`), a project search match opened at
//! its line (`POST /project/open`) and the browser focus hand-off after a
//! clicked link (`POST /open/browser-focus`).
//!
//! Application menu: an entry under a Flatpak `exports` folder is that
//! Flatpak; any other is looked up with `pacman -Qqo`, and a package pacman
//! lists as foreign (`pacman -Qqm`) came from the AUR. Updating and
//! uninstalling never run silently: the package manager's command opens in a
//! visible terminal (the one chosen under Behaviour, else the first supported
//! one installed), where the user confirms it, and the window stays open when
//! it ends. Starting at login copies the menu entry into
//! `$XDG_CONFIG_HOME/autostart`, or overrides a system entry with
//! `Hidden=true`. Every menu action is written to the action log.
//!
//! The browser hand-off asks KWin to raise the default browser's existing
//! window only when Happy Bot still has the focus; it answers `focused: false`
//! whenever `xdg-mime` or KWin is unavailable. Package names come from the
//! system, not the request, and are shell-quoted. Programs run through
//! `process` with short deadlines; nothing waits for a launched window.
use super::{
    Session, actions,
    api::{Fault, Input, Result},
    kwin, permissions, platform, process,
};
use happy_bot_platform::apps;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const SYSTEM_AUTOSTART: &str = "/etc/xdg/autostart";

fn autostart_dir() -> PathBuf {
    platform::config_root().join("autostart")
}
async fn output(program: &str, args: &[&str]) -> Option<(bool, String)> {
    let mut cmd = process::command(program).ok()?;
    let out = process::run(cmd.args(args), &[], 256 * 1024, 10)
        .await
        .ok()?;
    Some((
        out.success,
        String::from_utf8_lossy(&out.stdout).trim().to_owned(),
    ))
}
fn flatpak_id(path: &str) -> Option<&str> {
    let id = path
        .strip_suffix(".desktop")?
        .rsplit_once("/flatpak/exports/share/applications/")?
        .1;
    (!id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b)))
    .then_some(id)
}
/// (source, name): "flatpak", "standard", "aur" or "" when no package owns it.
async fn package_of(path: &str) -> (&'static str, String) {
    if let Some(id) = flatpak_id(path) {
        return ("flatpak", id.into());
    }
    let Some((true, owner)) = output("pacman", &["-Qqo", path]).await else {
        return ("", String::new());
    };
    let Some(name) = owner.lines().next().filter(|n| !n.is_empty()) else {
        return ("", String::new());
    };
    let foreign = matches!(output("pacman", &["-Qqm", name]).await, Some((true, _)));
    (if foreign { "aur" } else { "standard" }, name.into())
}
fn commands(source: &str, name: &str) -> (String, String) {
    let q = apps::shell_quote(name);
    let have = |p: &str| platform::files::program(p).is_some();
    match source {
        "" => (String::new(), String::new()),
        s if have("shelly") => (
            format!("shelly update {s} {q}"),
            format!("shelly remove {s} {q}"),
        ),
        "flatpak" => (
            format!("flatpak update {q}"),
            format!("flatpak uninstall {q}"),
        ),
        "aur" => (
            if have("yay") {
                format!("yay -S {q}")
            } else {
                String::new()
            },
            format!("sudo pacman -Rs {q}"),
        ),
        _ => ("sudo pacman -Syu".into(), format!("sudo pacman -Rs {q}")),
    }
}
fn entry_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}
fn hidden(entry: &Path) -> bool {
    fs::read_to_string(entry).is_ok_and(|t| {
        t.lines().any(|l| {
            l.split_once('=')
                .is_some_and(|(k, v)| k.trim() == "Hidden" && v.trim().eq_ignore_ascii_case("true"))
        })
    })
}
fn starts_at_login(path: &str) -> bool {
    let user = autostart_dir().join(entry_name(path));
    if user.is_file() {
        return !hidden(&user);
    }
    Path::new(SYSTEM_AUTOSTART).join(entry_name(path)).is_file()
}
fn set_login(path: &str, enabled: bool) -> Result<()> {
    let name = entry_name(path);
    let (user, system) = (
        autostart_dir().join(&name),
        Path::new(SYSTEM_AUTOSTART).join(&name),
    );
    let change = || -> std::io::Result<()> {
        if enabled {
            let _ = fs::remove_file(&user);
            if !system.is_file() {
                fs::create_dir_all(autostart_dir())?;
                fs::write(&user, fs::read_to_string(path)?)?;
            }
        } else if system.is_file() {
            fs::create_dir_all(autostart_dir())?;
            let text = fs::read_to_string(&system)?;
            fs::write(
                &user,
                format!("{}\nHidden=true\n", text.trim_end_matches('\n')),
            )?;
        } else if user.exists() {
            fs::remove_file(&user)?;
        }
        Ok(())
    };
    change().map_err(|e| Fault::invalid(format!("the login entry could not be changed ({e})")))
}
fn check(path: &str) -> Result<()> {
    if !path.ends_with(".desktop")
        || !Path::new(path).is_file()
        || entry_name(path).starts_with('.')
    {
        return Err(Fault::invalid("that application is no longer installed"));
    }
    Ok(())
}
async fn describe(path: &str) -> Result {
    check(path).map_err(|e| Fault::missing(e.message))?;
    let (source, name) = package_of(path).await;
    let (update, uninstall) = commands(source, &name);
    Ok(
        json!({"ok":true,"package":name,"source":source,"update":update,"uninstall":uninstall,"autostart":starts_at_login(path)}),
    )
}
fn terminal(preferred: &str) -> Result<PathBuf> {
    if !preferred.is_empty() {
        return apps::find_terminal(preferred).ok_or_else(|| {
            Fault::invalid(format!(
                "no terminal window could be opened (the terminal chosen in the assistant's settings ({preferred}) is not installed)"
            ))
        });
    }
    apps::TERMINALS
        .iter()
        .find_map(|n| apps::find_terminal(n))
        .ok_or_else(|| {
            Fault::invalid(
                "no terminal window could be opened (no supported terminal program is installed)",
            )
        })
}
async fn carry_out(s: &Session, path: &str, action: &str) -> Result<String> {
    if !matches!(
        action,
        "update" | "uninstall" | "autostart_on" | "autostart_off"
    ) {
        return Err(Fault::invalid(format!("unknown action '{action}'")));
    }
    check(path)?;
    if action.starts_with("autostart") {
        let on = action == "autostart_on";
        set_login(path, on)?;
        let stem = Path::new(path)
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy();
        return Ok(format!(
            "{stem} {} at login",
            if on { "starts" } else { "no longer starts" }
        ));
    }
    let (source, name) = package_of(path).await;
    let (update, uninstall) = commands(source, &name);
    let command = if action == "update" {
        update
    } else {
        uninstall
    };
    if command.is_empty() {
        return Err(Fault::invalid(format!(
            "Happy Bot does not know how to {action} this application"
        )));
    }
    let program = terminal(&s.settings().value.agent.terminal)?;
    let args = apps::terminal_command(&program, &command, &platform::home().to_string_lossy());
    let mut cmd = Command::new(&args[0]);
    cmd.args(&args[1..]);
    actions::launch(cmd)
        .await
        .map_err(|_| Fault::invalid("no terminal window could be opened"))?;
    Ok(format!("Opened a terminal: {command}"))
}
async fn open_line(body: &Value) -> Result<()> {
    let path = body["path"].as_str().map(Path::new);
    let Some(path) = path.filter(|p| p.is_absolute() && p.is_file()) else {
        return Err(Fault::new(
            "open_failed",
            "The matched file is no longer available.",
        ));
    };
    let line = body["line"]
        .as_u64()
        .filter(|n| *n >= 1 && body["line"].is_u64())
        .ok_or_else(|| Fault::new("open_failed", "Choose a valid line."))?;
    let editor = platform::files::program("kate")
        .or_else(|| platform::files::program("kwrite"))
        .ok_or_else(|| {
            Fault::new(
                "open_failed",
                "Install Kate or KWrite to open a match at its line.",
            )
        })?;
    let mut cmd = Command::new(editor);
    cmd.arg("--line").arg(line.to_string()).arg("--").arg(path);
    actions::launch(cmd)
        .await
        .map_err(|_| Fault::new("open_failed", "The editor could not be started."))
}
async fn focus_browser(scheme: &str) -> bool {
    let Some((true, entry)) = output(
        "xdg-mime",
        &["query", "default", &format!("x-scheme-handler/{scheme}")],
    )
    .await
    else {
        return false;
    };
    let Some(app_id) = entry.strip_suffix(".desktop").map(str::to_lowercase) else {
        return false;
    };
    let alias = app_id.rsplit('.').next().unwrap_or_default().to_owned();
    let script = format!(
        r#"const appId = {};
const alias = {};
function isBrowser(w) {{
    if (!w || !w.normalWindow) return false;
    const desktop = String(w.desktopFileName || "").toLowerCase().replace(/\.desktop$/, "");
    const resource = String(w.resourceClass || "").toLowerCase();
    return desktop === appId || resource === appId || ((!desktop || desktop === alias) && resource === alias);
}}
if (isBrowser(workspace.activeWindow)) return true;
const browsers = workspace.stackingOrder.filter(isBrowser).reverse();
const window = browsers.find(w => w.onAllDesktops || w.desktops.includes(workspace.currentDesktop)) || browsers[0];
if (!window) return false;
window.minimized = false;
workspace.activeWindow = window;
return true;"#,
        json!(app_id),
        json!(alias)
    );
    kwin::run_for(&script, 1.0).await.is_ok_and(|v| v == true)
}
pub(super) async fn route(s: &Session, r: &Input) -> Result {
    match (r.method.as_str(), r.path.as_str()) {
        ("GET", "/quick/app") => describe(r.arg("path")).await,
        ("POST", "/quick/app") => {
            let (path, action) = (r.arg("path"), r.arg("action"));
            let message = carry_out(s, path, action).await?;
            let _ = permissions::audit(
                &json!({"name":format!("app_{action}"),"arguments":path.chars().take(2000).collect::<String>()}),
                if action == "uninstall" {
                    "danger"
                } else {
                    "change"
                },
                "chosen from the search bar's menu",
            );
            Ok(json!({"ok":true,"message":message}))
        }
        ("POST", "/project/open") => open_line(&r.body).await.map(|()| json!({"ok":true})),
        _ => {
            let scheme = r.arg("scheme");
            if !matches!(scheme, "http" | "https") {
                return Err(Fault::invalid("Only web browsers can be focused here."));
            }
            Ok(json!({"ok":true,"focused":focus_browser(scheme).await}))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn flatpak_entries_and_commands() {
        assert_eq!(
            flatpak_id("/var/lib/flatpak/exports/share/applications/org.kde.kate.desktop"),
            Some("org.kde.kate")
        );
        assert_eq!(
            flatpak_id("/usr/share/applications/org.kde.kate.desktop"),
            None
        );
        assert_eq!(commands("", "x"), (String::new(), String::new()));
        let (_, remove) = commands("standard", "it's");
        assert!(remove.ends_with("'it'\"'\"'s'"));
    }
}
