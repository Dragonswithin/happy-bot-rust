//! Show a notification on the user's desktop.
//!
//! Linux uses the `notify-send` program, Windows `happy_bot_platform::notice`.
//! Sounds are not part of it: `sounds` plays the chosen cue. The record of
//! what other programs show is in `notices`. Without a desktop (`always_on`)
//! nothing is shown and nothing fails: the callers tell paired phones themselves.
#[cfg(windows)]
use super::api::Fault;
use super::api::Result;

/// Fails when a notification could not be shown now, so that nothing is
/// promised which will not arrive.
#[cfg(target_os = "linux")]
pub(super) fn ready() -> Result<()> {
    if super::always_on::on() {
        return Ok(());
    }
    super::process::command("notify-send").map(drop)
}
#[cfg(windows)]
pub(super) fn ready() -> Result<()> {
    if happy_bot_platform::notice::allowed() {
        return Ok(());
    }
    Err(Fault::new(
        "unavailable",
        "Notifications are turned off. Allow them for Happy Bot in the Windows settings, under System > Notifications.",
    ))
}
/// One that `stays` is shown until the user closes it, as a reminder needs.
#[cfg(target_os = "linux")]
pub(super) async fn show(title: &str, text: &str, stays: bool) -> Result<()> {
    if super::always_on::on() {
        return Ok(());
    }
    let mut args = vec!["--app-name=Happy Bot"];
    if stays {
        args.extend(["--hint=boolean:suppress-sound:true", "--urgency=critical"]);
    }
    args.extend(["--", title, text]);
    super::process::text("notify-send", &args).await.map(drop)
}
#[cfg(windows)]
pub(super) async fn show(title: &str, text: &str, stays: bool) -> Result<()> {
    let (title, text) = (title.to_owned(), text.to_owned());
    super::api::blocking(move || {
        happy_bot_platform::notice::show(&title, &text, stays)
            .map_err(|e| Fault::failed(format!("The notification was not shown. {e}")))
    })
    .await
}
