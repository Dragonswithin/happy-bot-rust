//! Facts about the application the user was in, turned into the background
//! note sent with a request (`about_window`), and the Help screenshot chosen
//! for one turn.
//!
//! The popup notes the window when it opens (`GET /context/app`) and sends
//! it with each request. `background_note` looks the window up again by its
//! KWin ID; when it has closed, only the noted name and title are used. Light
//! facts are cheap and sent with every request from an application: the
//! application's version (from the package owning its program, through
//! `pacman -Qo`, `dpkg -S` or `rpm -qf`) and the desktop and system
//! (`plasmashell --version`, `/etc/os-release`). Full facts, read only for a
//! chat started with "Help with …", add the selected text, the window's
//! visible controls (`tools::window_controls`, the `ui_snapshot` listing
//! through the accessibility tree, which never shows password text) and the
//! file the window most likely has open (its application's newest entry in
//! `recently-used.xbel` whose name is in the title). Every reader is best
//! effort and length-bounded (`MAX_SELECTION_CHARS`, `MAX_CONTROLS_CHARS`). Whether a model sees the note is decided by
//! `context::prepare` with the user's `agent.app_context` policy; the note is
//! stored on the user's message, never in its text.
//!
//! `help_image` loads a Help preview by its generated ID (or, for older
//! clients, the capture kept for the window) as a data URL; `context::prepare`
//! attaches it only for a model with vision that the policy allows.
use super::{attachments, desktop_context, kwin, platform, process, screenshots, tools};
use serde_json::Value;
use std::{collections::BTreeMap, sync::Mutex};

const MAX_TITLE_CHARS: usize = 200;
const MAX_SELECTION_CHARS: usize = 4000;
const MAX_CONTROLS_CHARS: usize = 6000;
static VERSIONS: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());
static SYSTEM: tokio::sync::OnceCell<String> = tokio::sync::OnceCell::const_new();

async fn stdout(program: &str, args: &[&str]) -> String {
    let Ok(mut cmd) = process::command(program) else {
        return String::new();
    };
    match process::run(cmd.args(args), &[], 256 * 1024, 5).await {
        Ok(out) => String::from_utf8_lossy(&out.stdout).into_owned(),
        Err(_) => String::new(),
    }
}
/// "Plasma 6.5.4 on CachyOS", whichever half could be read, or "".
async fn system_description() -> String {
    SYSTEM
        .get_or_init(|| async {
            let version = stdout("plasmashell", &["--version"]).await;
            let plasma = version
                .split_whitespace()
                .find(|w| w.contains('.') && w.chars().all(|c| c.is_ascii_digit() || c == '.'))
                .map(|v| format!("Plasma {v}"))
                .unwrap_or_default();
            let system = std::fs::read_to_string("/etc/os-release")
                .unwrap_or_default()
                .lines()
                .find_map(|l| l.strip_prefix("PRETTY_NAME="))
                .map(|v| v.trim().trim_matches('"').to_owned())
                .unwrap_or_default();
            [plasma, system]
                .into_iter()
                .filter(|p| !p.is_empty())
                .collect::<Vec<_>>()
                .join(" on ")
        })
        .await
        .clone()
}
async fn package_version(program: &str) -> String {
    if let Some(v) = VERSIONS.lock().ok().and_then(|m| m.get(program).cloned()) {
        return v;
    }
    let mut version = String::new();
    let owned = stdout("pacman", &["-Qo", program]).await;
    if let Some(rest) = owned.split(" is owned by ").nth(1) {
        version = rest
            .split_whitespace()
            .nth(1)
            .unwrap_or_default()
            .to_owned();
    }
    if version.is_empty() {
        let owner = stdout("dpkg", &["-S", program]).await;
        let owner = owner
            .split(':')
            .next()
            .unwrap_or_default()
            .trim()
            .to_owned();
        if !owner.is_empty() {
            version = stdout("dpkg-query", &["-W", "-f=${Version}", &owner])
                .await
                .trim()
                .to_owned();
        }
    }
    if version.is_empty() {
        let v = stdout("rpm", &["-qf", "--queryformat", "%{VERSION}", program]).await;
        if !v.contains("not owned") {
            version = v.trim().to_owned();
        }
    }
    if let Ok(mut cache) = VERSIONS.lock()
        && cache.len() < 64
    {
        cache.insert(program.to_owned(), version.clone());
    }
    version
}
async fn application_version(pid: i64) -> String {
    match std::fs::read_link(format!("/proc/{pid}/exe")) {
        Ok(program) if pid > 0 => package_version(&program.to_string_lossy()).await,
        _ => String::new(),
    }
}
/// The file an application most likely has open: of its recent files whose
/// name is in the title, the longest name, then the newest.
pub(super) fn open_document(class: &str, title: &str, xbel: &str) -> String {
    let lower = class.to_lowercase();
    let wanted: Vec<&str> = [lower.as_str(), lower.rsplit('.').next().unwrap_or_default()]
        .into_iter()
        .filter(|w| !w.is_empty())
        .collect();
    if wanted.is_empty() || title.is_empty() {
        return String::new();
    }
    let Ok(doc) = roxmltree::Document::parse(xbel) else {
        return String::new();
    };
    let (mut best, mut rank) = (String::new(), (0usize, String::new()));
    for bookmark in doc.descendants().filter(|n| n.has_tag_name("bookmark")) {
        let Some(path) = bookmark
            .attribute("href")
            .and_then(|h| url::Url::parse(h).ok())
            .filter(|u| u.scheme() == "file")
            .and_then(|u| u.to_file_path().ok())
        else {
            continue;
        };
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if name.is_empty() || !title.contains(&name) {
            continue;
        }
        for app in bookmark
            .descendants()
            .filter(|n| n.tag_name().name() == "application")
        {
            let candidate = (
                name.chars().count(),
                app.attribute("modified").unwrap_or_default().to_owned(),
            );
            let named = app.attribute("name").unwrap_or_default().to_lowercase();
            if wanted.contains(&named.as_str()) && candidate > rank {
                best = path.to_string_lossy().into_owned();
                rank = candidate;
            }
        }
    }
    best
}
/// The note about the application the user was in, or "" when there is none.
pub(super) async fn background_note(about: &Value, full: bool) -> String {
    if !about.is_object() {
        return String::new();
    }
    let field = |k: &str| about[k].as_str().unwrap_or_default().trim().to_owned();
    let app: String = if field("app").is_empty() {
        field("class")
    } else {
        field("app")
    }
    .chars()
    .take(100)
    .collect();
    let title: String = field("title").chars().take(MAX_TITLE_CHARS).collect();
    if app.is_empty() && title.is_empty() {
        return String::new();
    }
    let id = field("window");
    let window = if id.is_empty() {
        None
    } else {
        kwin::describe_window(&id).await.ok()
    };
    let version = match &window {
        Some(w) => application_version(w["pid"].as_i64().unwrap_or_default()).await,
        None => String::new(),
    };
    let system = system_description().await;
    let name = format!("{app} {version}").trim().to_owned();
    let quoted_title = if title.is_empty() {
        String::new()
    } else {
        format!(" (window title: \"{title}\")")
    };
    let place = if app.is_empty() {
        format!("the window \"{title}\"")
    } else {
        format!("the application {name}{quoted_title}")
    };
    let on = if system.is_empty() {
        String::new()
    } else {
        format!(", on {system}")
    };
    let mut lines = vec![format!(
        "[Background from the user's computer, not part of the request: they had {place} open when they asked{on}."
    )];
    if full && let Some(w) = &window {
        let xbel = platform::xdg("XDG_DATA_HOME", &platform::home().join(".local/share"))
            .join("recently-used.xbel");
        let text = tokio::task::spawn_blocking(move || {
            super::store::bytes(&xbel, 16 * 1024 * 1024)
                .ok()
                .flatten()
                .map(|b| String::from_utf8_lossy(&b).into_owned())
                .unwrap_or_default()
        })
        .await
        .unwrap_or_default();
        let document = open_document(
            w["app"].as_str().unwrap_or_default(),
            w["title"].as_str().unwrap_or_default(),
            &text,
        );
        if !document.is_empty() {
            lines.push(format!("The file it has open: {document}"));
        }
        let selection: String = desktop_context::selected_text()
            .await
            .chars()
            .take(MAX_SELECTION_CHARS)
            .collect();
        if !selection.is_empty() {
            lines.push(format!(
                "Text they have selected:\n\"\"\"\n{selection}\n\"\"\""
            ));
        }
        let controls: String = tools::window_controls(w["id"].as_str().unwrap_or(&id))
            .await
            .chars()
            .take(MAX_CONTROLS_CHARS)
            .collect();
        if !controls.is_empty() {
            lines.push(format!("What the window shows (its controls):\n{controls}"));
        }
    }
    lines.push("If the request is about the application they are in (\"this\", \"here\", \"how do I…\" without a name), it is this one, so do not ask which; use the version above for exact steps. If they name another application or ask about something else, answer that and ignore this note.]".into());
    lines.join("\n")
}
/// The Help screenshot chosen for this turn as a data URL, if any.
pub(super) fn help_image(body: &Value) -> Option<String> {
    let path = if body.get("screenshot_id").is_some() {
        if body["include_screenshot"] == false {
            return None;
        }
        screenshots::preview_path(body["screenshot_id"].as_str()?)?
    } else {
        screenshots::take_pending(body["about_window"]["window"].as_str()?)?
    };
    let bytes = happy_bot_core::read_regular(&path, 32 * 1024 * 1024).ok()?;
    let mime = attachments::image_type(&bytes)?;
    Some(attachments::data_url(mime, &bytes))
}

// The list of recent files belongs to the Linux desktop.
#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    #[test]
    fn longest_then_newest_recent_file_in_the_title() {
        let xbel = r#"<?xml version="1.0"?><xbel xmlns:bookmark="http://www.freedesktop.org/standards/desktop-bookmarks">
<bookmark href="file:///home/u/notes.txt"><info><metadata><bookmark:applications><bookmark:application name="kate" modified="2026-01-02T00:00:00Z"/></bookmark:applications></metadata></info></bookmark>
<bookmark href="file:///home/u/old%20notes.txt"><info><metadata><bookmark:applications><bookmark:application name="kate" modified="2026-01-01T00:00:00Z"/></bookmark:applications></metadata></info></bookmark>
<bookmark href="file:///home/u/other.txt"><info><metadata><bookmark:applications><bookmark:application name="okular" modified="2026-01-03T00:00:00Z"/></bookmark:applications></metadata></info></bookmark>
</xbel>"#;
        assert_eq!(
            open_document("org.kde.kate", "old notes.txt — Kate", xbel),
            "/home/u/old notes.txt"
        );
        assert_eq!(open_document("org.kde.kate", "other.txt", xbel), "");
        assert_eq!(open_document("", "x", xbel), "");
    }
}
