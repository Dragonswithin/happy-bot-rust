//! User-session app activation and typed access to this build's Plasma field.
//! The XDG login entry runs the installed launcher by absolute path
//! (`~/.local/bin/happy-bot`, the same stable link the user unit runs): systemd's
//! autostart generator resolves `Exec=` with the manager's default `PATH`, which
//! lacks `~/.local/bin`, and skips the entry otherwise. `repair_login` rewrites
//! the earlier bare-name entry at daemon start.
//! `POST /app/show` with `fix` notes the selection (`selection::capture`)
//! before the app is woken, because the app may take the focus.
use super::{
    Session, actions,
    api::{self, Fault, Input, Result},
    platform, process, store,
};
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};
use tokio::sync::watch;

const APP: &str = "io.github.dragonswithin.happybot.rust";
/// The login entry earlier builds wrote, which systemd skipped at login.
const LEGACY_LOGIN: &str = "[Desktop Entry]\nType=Application\nName=Happy Bot\nExec=happy-bot app start\nIcon=io.github.dragonswithin.happybot.rust\nTerminal=false\nX-HappyBotRust=true\n";
#[derive(Default, Clone)]
struct Event {
    count: u64,
    presses: u64,
    action: String,
    at: Option<Instant>,
}
#[derive(Default)]
pub(super) struct Windows {
    events: watch::Sender<Event>,
}

fn running() -> bool {
    let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    else {
        return false;
    };
    let Ok(data) = store::bytes(&runtime.join("happy-bot-rust-ui.lock"), 16384) else {
        return false;
    };
    let Some(pid) = data.and_then(|b| {
        std::str::from_utf8(&b)
            .ok()?
            .lines()
            .next()?
            .parse::<u32>()
            .ok()
    }) else {
        return false;
    };
    let task = Path::new("/proc").join(pid.to_string());
    task.metadata().is_ok_and(|m| m.uid() == platform::uid())
        && fs::read_link(task.join("exe"))
            .is_ok_and(|p| p.file_name().is_some_and(|v| v == "happy-bot-ui"))
}
fn autostart() -> PathBuf {
    platform::config_root()
        .join("autostart")
        .join(format!("{APP}.desktop"))
}
/// Quotes one `Exec=` argument under the Desktop Entry rules: reserved characters
/// need double quotes, inside which `"`, `` ` ``, `$` and `\` take a backslash; the
/// string value then escapes every backslash again, and `%` doubles.
fn exec_argument(arg: &str) -> Option<String> {
    if arg.chars().any(char::is_control) {
        return None;
    }
    let reserved = arg.chars().any(|c| " \t\"'\\><~|&;$*?#()`".contains(c));
    let mut quoted = String::new();
    for c in arg.chars() {
        match c {
            '"' | '`' | '$' if reserved => quoted.push_str(&format!("\\\\{c}")),
            '\\' if reserved => quoted.push_str("\\\\\\\\"),
            '%' => quoted.push_str("%%"),
            _ => quoted.push(c),
        }
    }
    Some(if reserved {
        format!("\"{quoted}\"")
    } else {
        quoted
    })
}
/// This build's login entry, or `None` when the home path cannot be written into one.
fn login_entry() -> Option<String> {
    let launcher = platform::home().join(".local/bin/happy-bot");
    let exec = exec_argument(launcher.to_str()?)?;
    Some(format!(
        "[Desktop Entry]\nType=Application\nName=Happy Bot\nExec={exec} app start\nIcon={APP}\nTerminal=false\nX-HappyBotRust=true\n"
    ))
}
fn login(enable: bool) -> Result<()> {
    let entry = autostart();
    if entry.is_symlink() {
        return Err(Fault::denied("The login entry is a link."));
    }
    let current = login_entry()
        .ok_or_else(|| Fault::failed("The home folder path cannot start at login."))?;
    let contents = store::bytes(&entry, 65536).map_err(|_| store::storage())?;
    if contents
        .as_deref()
        .is_some_and(|v| v != current.as_bytes() && v != LEGACY_LOGIN.as_bytes())
    {
        return Err(Fault::new(
            "conflict",
            "A different login entry already uses this name.",
        ));
    }
    if enable {
        store::replace(&entry, current.as_bytes())
    } else if contents.is_some() {
        fs::remove_file(entry).map_err(|_| store::storage())
    } else {
        Ok(())
    }
}
/// Rewrites the earlier bare-name login entry so the next login starts the app.
/// Any other entry, including one the user edited, stays untouched.
pub(super) fn repair_login() {
    let entry = autostart();
    if !entry.is_symlink()
        && store::bytes(&entry, 65536).is_ok_and(|v| v.as_deref() == Some(LEGACY_LOGIN.as_bytes()))
        && login(true).is_err()
    {
        eprintln!("The Happy Bot login entry could not be updated.");
    }
}
fn status() -> Value {
    json!({"ok":true,"running":running(),"autostart":autostart().is_file()})
}
async fn wait(s: &Session, r: &Input) -> Result {
    let read = |name: &str| {
        r.query.get(name).map_or(Ok(-1), |v| {
            v.parse::<i64>()
                .map_err(|_| Fault::invalid("Use a numeric app request counter."))
        })
    };
    let (seen, panel) = (read("seen")?, read("panel_seen")?);
    let mut rx = s.windows.events.subscribe();
    let current = rx.borrow_and_update().clone();
    if seen >= 0 && seen as u64 == current.count && (panel < 0 || panel as u64 == current.presses) {
        let _ = tokio::time::timeout(Duration::from_secs(24), rx.changed()).await;
    }
    let event = rx.borrow_and_update().clone();
    let action = if event.action.is_empty() {
        "open"
    } else {
        &event.action
    };
    Ok(
        json!({"ok":true,"count":event.count,"action":action,"age":event.at.map_or(-1.,|t|t.elapsed().as_secs_f64()),"panel_presses":event.presses}),
    )
}
pub(super) async fn route(s: &Session, r: &Input) -> Result {
    match r.path.as_str() {
        "/app" => {
            if r.method == "POST" {
                if let Some(value) = r.body.get("autostart") {
                    login(
                        value
                            .as_bool()
                            .ok_or_else(|| Fault::invalid("Select whether to start at login."))?,
                    )?
                }
                if r.flag("start") && !running() {
                    let bin = std::env::current_exe()
                        .map_err(|_| Fault::failed("Could not locate the app."))?
                        .with_file_name("happy-bot");
                    let mut cmd = Command::new(bin);
                    cmd.args(["app", "start"]);
                    actions::launch(cmd).await?;
                }
            }
            Ok(status())
        }
        "/app/show" => {
            let action = r.arg("action");
            let action = if action.is_empty() { "open" } else { action };
            if !happy_bot_core::app_action(action) {
                return Err(Fault::invalid("Choose an application view."));
            }
            if action == "fix" {
                // Note the selection now, before the app opens and may take the focus.
                super::selection::capture().await;
            }
            let mut count = 0;
            s.windows.events.send_modify(|v| {
                v.action = action.into();
                v.at = Some(Instant::now());
                v.count += 1;
                count = v.count;
            });
            Ok(json!({"ok":true,"count":count,"running":running()}))
        }
        "/app/panel-press" => {
            s.windows.events.send_modify(|v| v.presses += 1);
            Ok(api::ok())
        }
        "/app/wait" => wait(s, r).await,
        "/panel" => panel(r).await,
        "/shortcuts" => shortcuts(r).await,
        _ => Err(Fault::invalid("Choose a desktop request.")),
    }
}

pub(super) async fn plasma(change: &str) -> Result<Vec<Value>> {
    let script = format!(
        r#"var out=[];
panels().forEach(function(p){{p.widgets().forEach(function(w){{
  if(w.type!="{APP}")return;
  w.currentConfigGroup=["General"];
  {change}
  out.push({{id:w.id,search_bar:w.readConfig("inputInPanel",true)===true,
     bar_width:Number(w.readConfig("barWidth",11)),vertical:p.formFactor==="vertical",shortcut:w.globalShortcut}});
}});}});
print(JSON.stringify(out));"#
    );
    let text = process::text(
        "qdbus6",
        &[
            "org.kde.plasmashell",
            "/PlasmaShell",
            "org.kde.PlasmaShell.evaluateScript",
            &script,
        ],
    )
    .await
    .map_err(|_| Fault::new("unavailable", "The Plasma panel did not answer."))?;
    serde_json::from_str(&text).map_err(|_| Fault::failed("Could not read the Plasma panel."))
}
async fn panel(r: &Input) -> Result {
    if r.method == "GET" {
        return Ok(json!({"ok":true,"widgets":plasma("").await?}));
    }
    let mut writes = String::new();
    let bar = r.body.get("search_bar").filter(|v| !v.is_null());
    let width = r.body.get("bar_width").filter(|v| !v.is_null());
    if let Some(v) = bar {
        let on = v
            .as_bool()
            .ok_or_else(|| Fault::invalid("Choose a search bar or icon."))?;
        writes += &format!("w.writeConfig('inputInPanel',{on});")
    }
    if let Some(v) = width {
        let n = v.as_i64().filter(|v| (8..=60).contains(v)).ok_or_else(|| {
            Fault::invalid("The search bar width must be a whole number from 8 to 60.")
        })?;
        writes += &format!("w.writeConfig('barWidth',{n});")
    }
    if writes.is_empty() {
        return Err(Fault::invalid("Choose a panel change."));
    }
    writes += "w.reloadConfig();";
    plasma(&writes).await?;
    let items = plasma("").await?;
    if items.is_empty() {
        return Err(Fault::missing("Add Happy Bot to a Plasma panel first."));
    }
    if items.iter().any(|w| {
        bar.is_some_and(|v| *v != w["search_bar"]) || width.is_some_and(|v| *v != w["bar_width"])
    }) {
        return Err(Fault::failed("The panel did not keep that change."));
    }
    Ok(json!({"ok":true,"widgets":items}))
}
fn key_valid(key: &str) -> bool {
    if key.is_empty() {
        return true;
    }
    let mut parts = key.split('+').collect::<Vec<_>>();
    let Some(last) = parts.pop() else {
        return false;
    };
    let function = last
        .strip_prefix('F')
        .and_then(|v| v.parse::<u8>().ok())
        .is_some_and(|n| (1..=35).contains(&n));
    let keyname = last.len() == 1 && last.as_bytes()[0].is_ascii_alphanumeric()
        || function
        || matches!(
            last,
            "Space"
                | "Tab"
                | "Return"
                | "Enter"
                | "Insert"
                | "Home"
                | "End"
                | "Left"
                | "Right"
                | "Up"
                | "Down"
                | "PgUp"
                | "PgDown"
                | "Pause"
                | "Menu"
                | "Print"
        );
    keyname
        && key.len() <= 64
        && (function || parts.iter().any(|v| matches!(*v, "Ctrl" | "Alt" | "Meta")))
        && parts
            .iter()
            .all(|v| matches!(*v, "Ctrl" | "Alt" | "Shift" | "Meta"))
}
async fn shortcuts(r: &Input) -> Result {
    if r.method == "POST" && r.flag("configure") {
        let desktop = std::env::var("XDG_CURRENT_DESKTOP")
            .unwrap_or_default()
            .to_uppercase();
        let (name, page) = if desktop.contains("GNOME") {
            ("gnome-control-center", "keyboard")
        } else if desktop.contains("COSMIC") {
            ("cosmic-settings", "input-keyboard")
        } else {
            ("systemsettings", "kcm_keys")
        };
        let tool = platform::files::program(name).ok_or_else(|| {
            Fault::new(
                "unavailable",
                "Set your desktop shortcut to launch happy-bot app fix.",
            )
        })?;
        let mut cmd = Command::new(tool);
        cmd.arg(page);
        actions::launch(cmd).await?;
        return Ok(api::ok());
    }
    if r.method == "POST" {
        let key = r.body["shortcut"]
            .as_str()
            .filter(|v| key_valid(v))
            .ok_or_else(|| {
                Fault::invalid("Choose a key combination such as Meta+H, or clear the field.")
            })?;
        let arg = Value::String(key.to_owned()).to_string();
        plasma(&format!("if(out.length===0)w.globalShortcut={arg};")).await?;
        let widgets = plasma("").await?;
        let Some(item) = widgets.first() else {
            return Err(Fault::failed(
                "Choose an application shortcut in desktop settings or add the panel widget.",
            ));
        };
        let effective = item["shortcut"].as_str().unwrap_or_default();
        let parts = |v: &str| {
            let mut p = v
                .split('+')
                .map(str::to_ascii_lowercase)
                .collect::<Vec<_>>();
            p.sort();
            p
        };
        if parts(effective) != parts(key) {
            return Err(Fault::failed(
                "The desktop could not assign that shortcut. Check for a conflict.",
            ));
        }
        return Ok(json!({"ok":true,"shortcut":effective}));
    }
    let items = plasma("").await.unwrap_or_default();
    Ok(
        json!({"ok":true,"shortcut":items.first().and_then(|v|v["shortcut"].as_str()).unwrap_or_default(),"panel":!items.is_empty()}),
    )
}

#[cfg(test)]
mod tests {
    use super::exec_argument;

    #[test]
    fn exec_argument_quotes_reserved_characters_for_desktop_entries() {
        assert_eq!(
            exec_argument("/home/user/.local/bin/happy-bot").unwrap(),
            "/home/user/.local/bin/happy-bot"
        );
        assert_eq!(exec_argument("/home/a b/x").unwrap(), "\"/home/a b/x\"");
        assert_eq!(exec_argument("/h/$a\"b").unwrap(), r#""/h/\\$a\\"b""#);
        assert_eq!(exec_argument("/h/a\\b c").unwrap(), r#""/h/a\\\\b c""#);
        assert_eq!(exec_argument("/h/100%").unwrap(), "/h/100%%");
        assert_eq!(exec_argument("/h/a\nb"), None);
    }
}
