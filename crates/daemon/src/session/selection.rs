//! The desktop side of "Fix selected text": noting the selection
//! (`GET /selection`) and pasting the rewrite back over it
//! (`POST /selection/replace`). `rewrite` owns `POST /selection/rewrite`.
//!
//! Noting: the "Fix selected text" shortcut reaches the daemon as
//! `POST /app/show` with `fix`, and `capture` then reads the primary selection
//! and the window the user is in at once, before the app opens and may take
//! the focus. The note lives in memory only, one at a time, replaced by the
//! next capture. `?fresh=1` (Home's button) captures again.
//!
//! Putting back pastes the way a person would: the clipboard's current text
//! is kept, the new text goes on the clipboard, the noted window is brought
//! forward through KWin, Ctrl+V is pressed through the RemoteDesktop portal
//! (`typing`, which asks for the user's consent when none is saved), and one
//! second later the earlier clipboard text is restored. Terminals are refused,
//! because pasted text can run there as a command. A window that has closed
//! (a stale reference) or missing consent leaves only the clipboard changed,
//! holding the text to paste by hand. Each successful paste is written to the
//! action log. `replace` awaits roughly 0.3 s plus the portal round trips.
use super::{
    Session,
    api::{Fault, Input, Result},
    desktop_context, kwin, permissions, platform, typing,
};
use serde_json::{Value, json};
use std::{sync::Mutex, time::Duration};

const MAX_TEXT_CHARS: usize = 20000;
static NOTE: Mutex<Option<Value>> = Mutex::new(None);

/// Read the selection and the window the user is in now, keep it and return it.
pub(super) async fn capture() -> Value {
    let text = desktop_context::selected_text().await;
    let found = desktop_context::current_application().await;
    let note = json!({
        "text": text,
        "window": found["window"],
        "app": found["app"],
        "title": found["title"],
        "terminal": platform::apps::is_terminal(found["class"].as_str().unwrap_or_default()),
    });
    if let Ok(mut kept) = NOTE.lock() {
        *kept = Some(note.clone());
    }
    note
}
async fn current() -> Value {
    let kept = NOTE.lock().ok().and_then(|n| n.clone());
    match kept {
        Some(note) => note,
        None => capture().await,
    }
}
fn refused(message: &str) -> Fault {
    let mut chars = message.chars();
    let message = chars.next().map_or_else(String::new, |c| {
        c.to_uppercase().collect::<String>() + chars.as_str()
    });
    Fault::invalid(message)
}
/// Paste `text` over the selection in `window`; the message says what was done.
async fn replace(window: &str, text: &str) -> Result<String> {
    if text.is_empty() {
        return Err(refused("there is no text to put back"));
    }
    if text.chars().count() > MAX_TEXT_CHARS {
        return Err(refused(
            "that is too much text to put back; copy it instead",
        ));
    }
    if window.is_empty() {
        return Err(refused(
            "Happy Bot does not know which window the text came from; copy it instead",
        ));
    }
    let described = kwin::describe_window(window)
        .await
        .map_err(|_| refused("the window the text came from is closed; copy it instead"))?;
    if platform::apps::is_terminal(described["app"].as_str().unwrap_or_default()) {
        return Err(refused(
            "Happy Bot does not paste into terminals, where text can run as a command; copy it instead",
        ));
    }
    let previous = desktop_context::clipboard_text().await.unwrap_or_default();
    desktop_context::set_clipboard(text)
        .await
        .map_err(|e| refused(&e))?;
    kwin::focus_window(window).await.map_err(|e| {
        refused(&format!(
            "the window could not be brought forward ({}); the text is on the clipboard",
            e.message
        ))
    })?;
    tokio::time::sleep(Duration::from_millis(300)).await;
    typing::press_keys("ctrl+v").await.map_err(|e| {
        refused(&format!(
            "Happy Bot may not type into other apps yet: press \"Allow typing…\" on the Behaviour page. The text is on the clipboard to paste by hand. ({})",
            e.message
        ))
    })?;
    if !previous.is_empty() {
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let _ = desktop_context::set_clipboard(&previous).await;
        });
    }
    Ok(format!(
        "Replaced the selected text in \"{}\".",
        described["title"].as_str().unwrap_or_default()
    ))
}
pub(super) async fn route(s: &Session, r: &Input) -> Result {
    match r.path.as_str() {
        "/selection" => {
            let mut note = if r.query.get("fresh").is_some_and(|v| v == "1") {
                capture().await
            } else {
                current().await
            };
            note["ok"] = true.into();
            Ok(note)
        }
        "/selection/rewrite" => super::rewrite::route(s, r).await,
        _ => {
            let window = match &r.body["window"] {
                Value::String(v) => v.clone(),
                Value::Null => String::new(),
                other => other.to_string(),
            };
            let text = r.arg("text").to_owned();
            let message = replace(&window, &text).await?;
            let _ = permissions::audit(
                &json!({"name":"replace_selection","arguments":{"window":window,"characters":text.chars().count()}}),
                "change",
                "chosen in Fix selected text",
            );
            Ok(json!({"ok":true,"message":message}))
        }
    }
}
