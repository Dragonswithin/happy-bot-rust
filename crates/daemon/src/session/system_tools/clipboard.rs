//! The clipboard and its history, ported from Happy Bot KDE
//! `tools/system.py` (`set_clipboard`), `tools/observe.py`
//! (`clipboard_text`), `tools/screen.py` (`clipboard_history`) and
//! `desktop_context.py`.
//!
//! Klipper on the shared session bus is tried first. When it does not
//! answer in a Wayland session (`WAYLAND_DISPLAY` set), `wl-paste` reads and
//! `wl-copy` writes, as the reference falls back. `wl-copy` forks a server
//! that keeps the selection, so it runs with closed output pipes. A change
//! reads the clipboard back and fails unless it holds the new text; the
//! previous text is journalled as undo kind `clipboard`, which `restore`
//! puts back. Clipboard text is truncated to 12,000 characters for the
//! model; history entries to 500.
use super::{Fault, Result, Value, text};
use crate::session::{bus, platform, undo};
use std::{process::Stdio, time::Duration};
use tokio::io::AsyncWriteExt;

pub(super) const NAMES: &[&str] = &["set_clipboard", "clipboard_text", "clipboard_history"];
const MAX_CHARS: usize = 12000;
const MAX_HISTORY: i64 = 20;

async fn klipper() -> Result<zbus::Proxy<'static>> {
    bus::proxy("org.kde.klipper", "/klipper", "org.kde.klipper.klipper").await
}
fn wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
}
async fn wl_paste() -> Option<String> {
    let out = crate::session::process::run(
        crate::session::process::command("wl-paste").ok()?.args([
            "--no-newline",
            "--type",
            "text/plain",
        ]),
        &[],
        16 * 1024 * 1024,
        3,
    )
    .await
    .ok()?;
    out.success
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}
async fn wl_copy(text: &str) -> Result<()> {
    let binary = platform::files::program("wl-copy").ok_or_else(|| {
        Fault::new(
            "unavailable",
            "wl-copy (from wl-clipboard) is needed to set the clipboard.",
        )
    })?;
    let failed = || Fault::failed("The clipboard could not be set.");
    let mut child = tokio::process::Command::new(binary)
        .args(["--type", "text/plain;charset=utf-8"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| failed())?;
    tokio::time::timeout(Duration::from_secs(5), async {
        let mut input = child.stdin.take().ok_or_else(failed)?;
        input
            .write_all(text.as_bytes())
            .await
            .map_err(|_| failed())?;
        drop(input);
        let status = child.wait().await.map_err(|_| failed())?;
        status.success().then_some(()).ok_or_else(failed)
    })
    .await
    .map_err(|_| failed())?
}
/// The clipboard's text from Klipper, else from `wl-paste` in Wayland.
/// The text on the clipboard as it is, empty when it holds none.
pub(in crate::session) async fn current() -> Result<String> {
    let reply: Result<String> = match klipper().await {
        Ok(k) => k
            .call("getClipboardContents", &())
            .await
            .map_err(bus::unavailable),
        Err(e) => Err(e),
    };
    match reply {
        Ok(text) => Ok(text),
        Err(_) if wayland() => wl_paste()
            .await
            .ok_or_else(|| Fault::new("unavailable", "The clipboard could not be read.")),
        Err(_) => Err(Fault::new("unavailable", "Klipper DBus call failed.")),
    }
}
async fn write(text: &str) -> Result<()> {
    let sent = match klipper().await {
        Ok(k) => k
            .call::<_, _, ()>("setClipboardContents", &(text,))
            .await
            .map_err(bus::unavailable),
        Err(e) => Err(e),
    };
    match sent {
        Ok(()) => Ok(()),
        Err(_) if wayland() => wl_copy(text).await,
        Err(e) => Err(e),
    }
}
/// Write `text` and confirm the clipboard now holds it.
async fn replace(text: &str) -> Result<()> {
    write(text).await?;
    let now = current().await?;
    if now.trim_end_matches('\n') != text.trim_end_matches('\n') {
        return Err(Fault::failed("The clipboard did not take the new text."));
    }
    Ok(())
}
fn short(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.into();
    }
    let kept: String = text.chars().take(limit - 80).collect();
    format!("{}\n[truncated by Happy Bot]", kept.trim_end())
}
async fn history(args: &Value) -> Result<String> {
    let limit = match &args["limit"] {
        Value::Null => 10,
        v => v
            .as_i64()
            .filter(|n| (1..=MAX_HISTORY).contains(n))
            .ok_or_else(|| {
                Fault::invalid(format!(
                    "'limit' must be a whole number from 1 to {MAX_HISTORY}."
                ))
            })?,
    };
    let unavailable = |_| Fault::new("unavailable", "The clipboard history is not available.");
    let k = klipper().await.map_err(unavailable)?;
    let mut items = vec![];
    for index in 0..limit as i32 {
        let item: String = k
            .call("getClipboardHistoryItem", &(index,))
            .await
            .map_err(|e| unavailable(bus::unavailable(e)))?;
        if item.is_empty() {
            break;
        }
        items.push(format!(
            "{}. {}",
            index + 1,
            item.chars().take(500).collect::<String>()
        ))
    }
    Ok(if items.is_empty() {
        "The clipboard history is empty.".into()
    } else {
        items.join("\n")
    })
}
async fn set(args: &Value) -> Result<String> {
    let new = text(args, "text")?;
    let previous = current().await.ok();
    replace(new).await?;
    let mut note = "";
    if let Some(p) = previous
        && undo::record(
            "clipboard",
            "Replaced the clipboard",
            serde_json::json!({"text":p}),
        )
        .is_err()
    {
        note = " Undo could not be saved."
    }
    Ok(format!(
        "Clipboard set ({} characters).{note}",
        new.chars().count()
    ))
}

pub(in crate::session) async fn run(name: &str, args: &Value) -> Result<String> {
    match name {
        "clipboard_text" => {
            let text = current().await?;
            let text = text.trim();
            Ok(if text.is_empty() {
                "(the clipboard is empty or does not hold text)".into()
            } else {
                short(text, MAX_CHARS)
            })
        }
        "clipboard_history" => history(args).await,
        _ => set(args).await,
    }
}
pub(super) async fn restore(data: &Value) -> Result<String> {
    let previous = data["text"]
        .as_str()
        .ok_or_else(|| Fault::invalid("Unknown change."))?;
    replace(previous).await?;
    Ok("Put the previous clipboard contents back.".into())
}

#[cfg(test)]
mod tests {
    #[test]
    fn long_text_is_marked() {
        let long = "é".repeat(200);
        let cut = super::short(&long, 100);
        assert!(cut.starts_with(&"é".repeat(20)) && cut.ends_with("[truncated by Happy Bot]"));
        assert_eq!(super::short("abc", 100), "abc");
    }
}
