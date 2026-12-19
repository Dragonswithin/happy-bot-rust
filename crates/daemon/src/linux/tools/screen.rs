//! Screen tools: the selected text, a saved screenshot, the screen recorder
//! and KWin's colour picker.
//!
//! - `selected_text` reads the Wayland primary selection with `wl-paste
//!   --primary` (a private tool: its result reaches an online model only when
//!   the user's app-context setting allows it, enforced by `context.rs`).
//! - `take_screenshot` runs Spectacle in background mode into the user's
//!   Pictures/Screenshots folder and verifies that the file exists afterwards.
//!   The program is checked before the folder is created, so a missing
//!   Spectacle leaves nothing behind.
//! - `record_screen` starts Spectacle's own recorder detached; the user stops
//!   it from Spectacle's indicator, so nothing records unseen.
//! - `pick_color` calls `org.kde.KWin /ColorPicker`; the user clicks a point.
//!
//! Each tool reports its capability as unavailable on desktops that lack the
//! program or service. Calls are bounded by the process and bus timeouts.
use super::super::{
    Session,
    api::{Fault, Result},
    bus, process,
};
use super::windows::failure;
use happy_bot_platform::{self as platform, DesktopPlatform};
use serde_json::Value;
use std::{process::Stdio, time::Duration};

pub(super) const NAMES: &[&str] = &[
    "selected_text",
    "take_screenshot",
    "record_screen",
    "pick_color",
];

async fn selected_text() -> Result<String> {
    if platform::files::program("wl-paste").is_none() {
        return Err(failure("wl-paste is not installed"));
    }
    let out = process::run(
        process::command("wl-paste")?.args(["--primary", "--no-newline"]),
        &[],
        4 * 1024 * 1024,
        5,
    )
    .await;
    let text = out
        .ok()
        .filter(|o| o.success)
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    Ok(if text.trim().is_empty() {
        "No text is selected right now.".into()
    } else {
        text.chars().take(20000).collect()
    })
}
fn area(a: &Value, default: &str) -> Result<String> {
    let area = a["area"].as_str().unwrap_or(default);
    if !matches!(area, "screen" | "window" | "region") {
        return Err(failure("'area' must be screen, window or region"));
    }
    Ok(area.to_owned())
}
async fn take_screenshot(s: &Session, a: &Value) -> Result<String> {
    let area = area(a, "screen")?;
    let flag = match area.as_str() {
        "screen" => "-f",
        "window" => "-a",
        _ => "-r",
    };
    if platform::files::program("spectacle").is_none() {
        return Err(failure("the 'spectacle' command is not installed"));
    }
    let pictures = platform::Native
        .folders(&s.settings().value.folders)
        .get("Pictures")
        .cloned()
        .unwrap_or_else(|| platform::home().join("Pictures").display().to_string());
    let folder = std::path::Path::new(&pictures).join("Screenshots");
    std::fs::create_dir_all(&folder)
        .map_err(|_| failure("could not create the Screenshots folder"))?;
    let target = folder.join(format!(
        "Screenshot_{}.png",
        chrono::Local::now().format("%Y%m%d_%H%M%S")
    ));
    let out = process::run(
        process::command("spectacle")?
            .args(["-b", "-n", flag, "-o"])
            .arg(&target),
        &[],
        64 * 1024,
        120,
    )
    .await?;
    if !out.success {
        return Err(failure(format!(
            "spectacle failed: {}",
            String::from_utf8_lossy(&out.stderr)
                .trim()
                .chars()
                .take(300)
                .collect::<String>()
        )));
    }
    if !target.exists() {
        return Err(failure(
            "no screenshot was taken (the selection may have been cancelled)",
        ));
    }
    Ok(format!(
        "Saved the screenshot as {}. To read its text, use text_from_image.",
        target.display()
    ))
}
async fn record_screen(a: &Value) -> Result<String> {
    let area = area(a, "region")?;
    let program = platform::files::program("spectacle")
        .ok_or_else(|| failure("Spectacle is not installed"))?;
    let mut child = tokio::process::Command::new(program)
        .args(["--record", &area[..1]])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|_| failure("Spectacle could not be started"))?;
    tokio::spawn(async move {
        let _ = tokio::time::timeout(Duration::from_secs(24 * 3600), child.wait()).await;
    });
    Ok(format!(
        "Opened Spectacle's screen recorder{}. Stop it from Spectacle's indicator in the panel; it saves the video in Videos.",
        if area == "region" {
            " — drag the area to record"
        } else {
            ""
        }
    ))
}
async fn pick_color() -> Result<String> {
    let picker = bus::proxy("org.kde.KWin", "/ColorPicker", "org.kde.kwin.ColorPicker").await?;
    let reply = picker
        .call_method("pick", &())
        .await
        .map_err(|e| failure(format!("the colour picker did not return a colour ({e})")))?;
    // KWin marshals the QColor as a one-field structure; accept a bare value too.
    let body = reply.body();
    let value = body
        .deserialize::<(u32,)>()
        .map(|v| v.0)
        .or_else(|_| body.deserialize::<u32>())
        .map_err(|e| failure(format!("the colour picker did not return a colour ({e})")))?;
    Ok(format!("#{:06x}", value & 0xFF_FFFF))
}
pub(super) async fn run(s: &Session, name: &str, a: &Value) -> Result<String> {
    match name {
        "selected_text" => selected_text().await,
        "take_screenshot" => take_screenshot(s, a).await,
        "record_screen" => record_screen(a).await,
        "pick_color" => pick_color().await,
        _ => Err(Fault::invalid("That tool is unavailable.")),
    }
}
