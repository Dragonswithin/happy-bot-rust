//! The setup check behind `GET /check`, `happy-bot doctor` and the Setup page.
//!
//! Each row names one thing Happy Bot needs, whether it works, what was found
//! and how to fix it. Rows cover the chosen model, every enabled tool server,
//! the two search tools, permission to type into other apps, helper programs,
//! the panel widget (KDE only), the offline library, scheduled routines, phone
//! access while it is switched on and the daemon itself. A Happy Bot without a desktop
//! (`always_on`) says so in a row of its own and leaves out what only a desktop has.
//! Models and tools are listed without sending a prompt, invoking
//! a tool, probing an unconfigured hosted endpoint or buying tokens. Nothing is
//! repaired here, except that a local model service Happy Bot manages is started
//! so that it can answer.
//!
//! KDE's file index keeps answering from its last state while it is switched
//! off, so a listed search tool is not enough: the File search row also asks
//! `system_tools::kde` whether the index is on when that index is the source.
use super::{Session, api::Result, managed, provider, search};
#[cfg(target_os = "linux")]
use super::{bus, desktop, platform, store, system_tools};
use happy_bot_core::schema::Config;
#[cfg(target_os = "linux")]
use happy_bot_core::search::{Backend, Source};
use serde_json::{Value, json};

fn check(name: &str, ok: bool, detail: &str, fix: &str) -> Value {
    json!({"name":name,"ok":ok,"detail":detail,"fix":if ok{""}else{fix}})
}
/// What the Linux desktop needs for typing and the panel field. Returns the
/// programs that its features call.
#[cfg(target_os = "linux")]
async fn integrations(rows: &mut Vec<Value>) -> Vec<&'static str> {
    if super::always_on::on() {
        rows.push(check(
            "Desktop",
            true,
            "Happy Bot runs without a desktop here. What needs a screen says so, and paired phones are told what a desktop would show.",
            "",
        ));
        // What the trash and reading text in pictures call.
        return vec!["gio", "tesseract"];
    }
    let allowed = store::bytes(
        &platform::settings_dir().join("keyboard-portal-token"),
        16384,
    )
    .is_ok_and(|b| b.is_some_and(|t| !t.trim_ascii().is_empty()));
    rows.push(check(
        "Typing into other apps",
        allowed,
        if allowed {
            "Permission saved."
        } else {
            "Permission has not been saved."
        },
        "In Behaviour, allow typing and confirm the desktop prompt.",
    ));
    let mut helpers = vec![
        "gio",
        "wpctl",
        "nmcli",
        "notify-send",
        "tesseract",
        "pactl",
        "pw-record",
    ];
    if bus::desktop("KDE") {
        helpers.extend(["qdbus6", "kreadconfig6", "spectacle", "kdeconnect-cli"]);
        let widgets = desktop::plasma("").await.unwrap_or_default();
        rows.push(check(
            "Panel applet",
            !widgets.is_empty(),
            if widgets.is_empty() {
                "No Happy Bot field was found."
            } else {
                "The Happy Bot widget is present."
            },
            "Add Happy Bot from the panel widget picker.",
        ));
    }
    helpers
}
#[cfg(target_os = "linux")]
fn installed(helpers: &[&str]) -> Value {
    let missing = helpers
        .iter()
        .copied()
        .filter(|p| platform::files::program(p).is_none())
        .collect::<Vec<_>>();
    check(
        "Helper programs",
        missing.is_empty(),
        &if missing.is_empty() {
            "All installed.".to_owned()
        } else {
            format!("Missing {}", missing.join(", "))
        },
        "Install the programs needed for the features you use.",
    )
}
/// Reminders and routines are of no use when Windows hides what they show.
#[cfg(windows)]
fn notifications() -> Value {
    let allowed = super::notify::ready();
    check(
        "Notifications",
        allowed.is_ok(),
        if allowed.is_ok() {
            "Windows shows them."
        } else {
            "They are turned off."
        },
        "Allow them for Happy Bot in the Windows settings, under System > Notifications.",
    )
}
/// KDE keeps answering from a file index that is switched off.
async fn index_off(c: &Config) -> bool {
    #[cfg(target_os = "linux")]
    return Source::files(c).is_ok_and(|source| source.backend == Backend::Baloo)
        && system_tools::kde::file_index_off().await;
    #[cfg(windows)]
    {
        let _ = c;
        false
    }
}
pub(super) async fn run(s: &Session) -> Result {
    let config = s.settings();
    let c = &config.value;
    let mut rows = vec![];
    let test = async {
        let Some(model) = c.ranked().first().and_then(|n| c.models.get(*n)) else {
            return Err("No model is chosen.".to_owned());
        };
        if c.agent.local_only && !model.private() {
            return Err("Local Only blocks the chosen service.".to_owned());
        }
        managed::ensure(managed::CHAT, &model.base_url)
            .await
            .map_err(|e| e.message)?;
        let result = provider::list(model).await.map_err(|e| e.message)?;
        let offered = result["models"].as_array();
        Ok(
            if offered.is_some_and(|items| {
                !items.is_empty() && !items.iter().any(|entry| entry["id"] == model.model)
            }) {
                "The service answered but did not list the configured model."
            } else {
                "The configured model service answered."
            },
        )
    }
    .await;
    rows.push(check(
        "AI model",
        test.is_ok(),
        &test.map(str::to_owned).unwrap_or_else(|e| e),
        "Choose a model in Chat or check the service address and key.",
    ));
    let list = search::mcp::servers(s, "").await?;
    let servers = list["servers"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    for entry in servers.iter().filter(|v| v["enabled"] == true) {
        let error = entry["error"].as_str().unwrap_or_default();
        let desc = format!("{} tools", entry["tools"].as_array().map_or(0, Vec::len));
        rows.push(check(
            &format!("Tool server {}", entry["name"].as_str().unwrap_or_default()),
            error.is_empty(),
            if error.is_empty() { &desc } else { error },
            "Review this connection in Tools.",
        ));
    }
    let index_off = index_off(c).await;
    for (key, title) in [("file_search", "File search"), ("web_search", "Web search")] {
        let configured = c.roles.get(key);
        let found = configured.is_some_and(|role| {
            servers.iter().any(|item| {
                item["name"] == role.server
                    && item["tools"]
                        .as_array()
                        .is_some_and(|tools| tools.iter().any(|v| v["name"] == role.tool))
            })
        });
        if found && index_off && key == "file_search" {
            rows.push(check(
                title,
                false,
                "KDE's file index is switched off, so new and changed files are not found.",
                "In System Settings → File Search, set “Data to index” to “File names and contents”, or run balooctl6 enable.",
            ));
            continue;
        }
        rows.push(check(
            title,
            found,
            if found {
                "The search tool is available."
            } else if configured.is_none() {
                "No search tool is set up."
            } else {
                "The selected search tool is unavailable."
            },
            "Choose a working source in the setup wizard.",
        ));
    }
    #[cfg(target_os = "linux")]
    let helpers = integrations(&mut rows).await;
    #[cfg(windows)]
    rows.push(notifications());
    if let Some(lib) = &c.library
        && !lib.server.is_empty()
    {
        let count = lib
            .folders
            .iter()
            .filter_map(|dir| std::fs::read_dir(dir).ok())
            .flatten()
            .flatten()
            .filter(|f| f.path().extension().is_some_and(|ext| ext == "zim"))
            .count();
        rows.push(check(
            "Offline library",
            count > 0,
            &format!("{count} archives available."),
            "Choose the archive folder again in Offline library.",
        ));
    }
    #[cfg(target_os = "linux")]
    rows.push(installed(&helpers));
    let snapshot = config.clone();
    let routines = tokio::task::spawn_blocking(move || super::routines::check(&snapshot.value));
    let report = match tokio::time::timeout(std::time::Duration::from_secs(5), routines).await {
        Ok(Ok(report)) => report,
        _ => Some(Err("Could not check scheduled triggers.".to_owned())),
    };
    if let Some(result) = report {
        rows.push(check(
            "Routines",
            result.is_ok(),
            &result.unwrap_or_else(|e| e),
            if cfg!(windows) {
                "Correct this in the routine, or switch on starting at login in Settings."
            } else {
                "Restart the Happy Bot user service, which sets up its routines again."
            },
        ));
    }
    if let Some((ok, detail, fix)) = s.phones.check() {
        rows.push(check("Phone access", ok, &detail, &fix));
    }
    if let Some((ok, detail, fix)) = s.phones.check_relay() {
        rows.push(check("Relay for phones", ok, &detail, &fix));
    }
    let mut status = s.state.clone();
    s.runtime_status(&mut status);
    let error = &status.last_error;
    let pending = s.applying_settings();
    rows.push(check(
        "Background service",
        error.is_empty() && !pending,
        if pending {
            "Settings saved. Background services are still updating."
        } else if error.is_empty() {
            "No errors recorded."
        } else {
            error
        },
        if pending {
            "Check again after the update finishes."
        } else if cfg!(windows) {
            "Run \"happy-bot quit\" in a terminal, then open Happy Bot again."
        } else {
            "Restart the Happy Bot user service."
        },
    ));
    Ok(json!({"ok":true,"healthy":rows.iter().all(|v|v["ok"]==true),"checks":rows}))
}
