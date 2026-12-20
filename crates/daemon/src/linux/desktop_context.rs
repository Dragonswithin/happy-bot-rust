//! Read-only capture of what the user is looking at: `GET /context`,
//! `GET /context/app` and the clipboard and selection readers shared with
//! selection Fix and Help.
//!
//! The active window comes from the KWin bridge (`kwin`), its name and icon
//! from its desktop entry (`platform::apps`). The clipboard is read from
//! Klipper over the session bus, falling back to `wl-paste` in a Wayland
//! session; the primary selection only through `wl-paste --primary`. Nothing
//! here changes desktop state except `set_clipboard`, which the paste-back of
//! Fix uses. A missing service or tool is reported in the returned JSON
//! (`available`, `error`) and never fails the request, so other desktops get
//! empty context instead of an error. Child programs run through `process`
//! with short timeouts; callers await them on the async runtime.
//!
//! `/context/app` answers with empty strings when the user's
//! `agent.app_context` setting is off, so nothing is noted at all.
use super::{
    Session,
    api::{Input, Result},
    bus, kwin, platform, process, screenshots,
};
use happy_bot_core::schema::ContextPolicy;
use serde_json::{Value, json};

const SCHEMA: &str = "happy_bot_context.v1";
const MAX_CLIPBOARD_CHARS: usize = 12000;
pub(super) const MAX_SELECTION_CHARS: usize = 20000;

fn short_text(value: &str, limit: usize) -> String {
    if value.chars().count() <= limit {
        return value.to_owned();
    }
    let head: String = value.chars().take(limit - 80).collect();
    format!("{}\n[truncated by Happy Bot]", head.trim_end())
}
async fn paste(args: &[&str]) -> Option<String> {
    let mut cmd = process::command("wl-paste").ok()?;
    let out = process::run(cmd.args(args), &[], 8 * 1024 * 1024, 5)
        .await
        .ok()?;
    out.success
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}
/// The clipboard's text from `wl-paste`, or `None` when it cannot be read.
pub(super) async fn clipboard_text() -> Option<String> {
    paste(&["--no-newline", "--type", "text/plain"]).await
}
/// The highlighted text (the primary selection), at most 20,000 characters,
/// or "" when nothing is selected or it cannot be read.
pub(super) async fn selected_text() -> String {
    let text = paste(&["--primary", "--no-newline"])
        .await
        .unwrap_or_default();
    if text.trim().is_empty() {
        return String::new();
    }
    text.chars().take(MAX_SELECTION_CHARS).collect()
}
/// Put `text` on the clipboard with `wl-copy`.
pub(super) async fn set_clipboard(text: &str) -> std::result::Result<(), String> {
    let mut cmd = process::command("wl-copy")
        .map_err(|_| "wl-copy (from wl-clipboard) is needed to set the clipboard".to_owned())?;
    let out = process::run(
        cmd.args(["--type", "text/plain;charset=utf-8"]),
        text.as_bytes(),
        64 * 1024,
        5,
    )
    .await
    .map_err(|e| format!("the clipboard could not be set ({})", e.message))?;
    if out.success {
        Ok(())
    } else {
        Err("the clipboard could not be set".into())
    }
}
async fn clipboard_context() -> Value {
    let klipper = async {
        let proxy = bus::proxy("org.kde.klipper", "/klipper", "org.kde.klipper.klipper").await?;
        proxy
            .call::<_, _, String>("getClipboardContents", &())
            .await
            .map_err(bus::unavailable)
    }
    .await;
    if klipper.is_err()
        && std::env::var_os("WAYLAND_DISPLAY").is_some()
        && let Some(pasted) = clipboard_text().await
    {
        let text = pasted.trim();
        return json!({"available":!text.is_empty(),"source":"wl-paste","text":short_text(text,MAX_CLIPBOARD_CHARS),"error":""});
    }
    let text = klipper.as_deref().map(str::trim).unwrap_or_default();
    json!({
        "available": !text.is_empty(),
        "source": "klipper",
        "text": short_text(text, MAX_CLIPBOARD_CHARS),
        "error": klipper.err().map_or(String::new(), |_| "Klipper DBus call failed".into()),
    })
}
async fn active_window_context() -> Value {
    match kwin::current_window().await {
        Ok(Value::Null) => {
            json!({"available":false,"source":"kwin","error":"no window is focused"})
        }
        Ok(window) => json!({"available":true,"source":"kwin","window":window,"error":""}),
        Err(e) => json!({"available":false,"source":"kwin","error":e.message}),
    }
}
fn session_context() -> Value {
    let home = platform::home();
    json!({
        "user": platform::username(),
        "uid": platform::uid(),
        "gid": nix::unistd::getgid().as_raw(),
        "home": home,
        "desktop": std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default(),
        "session_type": std::env::var("XDG_SESSION_TYPE").unwrap_or_default(),
    })
}
/// The requested sources: `combined`, `clipboard` or `window`.
pub(super) async fn combined(kind: &str) -> Value {
    let clipboard = if matches!(kind, "combined" | "clipboard") {
        clipboard_context().await
    } else {
        json!({"available":false})
    };
    let window = if matches!(kind, "combined" | "window" | "active-window") {
        active_window_context().await
    } else {
        json!({"available":false})
    };
    json!({
        "schema": SCHEMA,
        "generated_at": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, false),
        "kind": kind,
        "session": session_context(),
        "clipboard": clipboard,
        "active_window": window,
    })
}
/// `{app, class, title, icon, window}` of the window the user is working in,
/// or empty strings when KWin cannot say.
pub(super) async fn current_application() -> Value {
    let window = kwin::current_window().await.unwrap_or(Value::Null);
    let class = window["app"].as_str().unwrap_or_default().to_owned();
    let (name, icon) = tokio::task::spawn_blocking({
        let class = class.clone();
        move || {
            (
                platform::apps::application_name(&class),
                platform::apps::application_entry(&class)
                    .map(|(_, icon)| icon)
                    .unwrap_or_default(),
            )
        }
    })
    .await
    .unwrap_or_default();
    json!({
        "app": name,
        "class": class,
        "title": window["title"].as_str().unwrap_or_default().chars().take(200).collect::<String>(),
        "icon": icon,
        "window": window["id"].as_str().unwrap_or_default(),
    })
}
pub(super) async fn route(s: &Session, r: &Input) -> Result {
    if r.path == "/context" {
        let kind = r.query.get("kind").map_or("combined", String::as_str);
        let context = combined(kind).await;
        s.context_activity(kind);
        return Ok(json!({"ok":true,"context":context}));
    }
    let config = &s.settings().value;
    if config.agent.app_context == ContextPolicy::Off {
        return Ok(json!({"ok":true,"app":"","class":"","title":"","icon":"","window":""}));
    }
    let mut found = current_application().await;
    let shots = screenshots::wanted(config) && found["window"] != "";
    found["ok"] = true.into();
    found["screenshots"] = shots.into();
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn long_text_is_marked() {
        let long = "a".repeat(200);
        let short = short_text(&long, 100);
        assert!(short.ends_with("\n[truncated by Happy Bot]"));
        assert_eq!(short.chars().count(), 20 + 25);
        assert_eq!(short_text("abc", 100), "abc");
    }
}
