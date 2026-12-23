//! Quick Settings and typed commands for a paired phone.
//!
//! `phone` calls these after it has checked who asks. They use the same tools,
//! switches and audit as the computer's own page (`direct`), with the phone as the
//! client. `for_phone` refuses everything that is `danger`; `confirmed_for_phone`
//! is for a caller that holds the person's signature. A phone can lock the screen
//! and never unlock it.
use super::{
    Client, Duration, Fault, Input, Result, Session, Value, always_on, command, danger, direct,
    json, read, setting, system, tools,
};

/// The controls as they are now, with `locked` for the screen.
pub(in crate::session) async fn view() -> Value {
    let (mut all, locked) = tokio::join!(read(), system::locked());
    all["locked"] = json!(locked);
    all
}
/// One control changed from a phone, answered with the state read back. A phone can lock
/// the screen and never unlock it.
pub(in crate::session) async fn set_for_phone(s: &Session, client: &Client, r: &Input) -> Result {
    let key = r.arg("setting");
    let lock = key == "lock";
    let (name, args) = if lock {
        if r.body["value"] != true {
            return Err(Fault::invalid("Unlock the screen at the computer."));
        }
        ("session_action", json!({"action":"lock"}))
    } else {
        setting(key, &r.body["value"])?
    };
    let message = for_phone(s, client, name, args).await?;
    // The lock screen needs a moment to come up.
    for _ in 0..if lock { 12 } else { 0 } {
        if system::locked().await != Some(false) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let mut result = view().await;
    result["message"] = message.into();
    Ok(result)
}
pub(in crate::session) async fn for_phone(
    s: &Session,
    client: &Client,
    name: &str,
    args: Value,
) -> Result<String> {
    if danger(name, &args) {
        return Err(Fault::denied("Do this at the computer."));
    }
    direct(s, name, args, "the phone", client).await
}
/// A tool that may be `danger`. The caller has the person's signature for it.
pub(in crate::session) async fn confirmed_for_phone(
    s: &Session,
    client: &Client,
    name: &str,
    args: Value,
) -> Result<String> {
    direct(s, name, args, "the phone", client).await
}
/// What a typed command would do, when it is one that a phone may run.
pub(in crate::session) fn command_title(s: &Session, text: &str) -> Option<String> {
    let c = command(text)?;
    let possible = !(always_on::on() && tools::needs_desktop(c.tool));
    (possible && !danger(c.tool, &c.args) && tools::enabled(&s.settings().value, c.tool))
        .then_some(c.title)
}
/// Runs a typed command for a phone. The words are read again here.
pub(in crate::session) async fn command_for_phone(
    s: &Session,
    client: &Client,
    text: &str,
) -> Result {
    let c =
        command(text).ok_or_else(|| Fault::invalid("That is not a command Happy Bot knows."))?;
    let message = for_phone(s, client, c.tool, c.args).await?;
    Ok(json!({"ok":true,"title":c.title,"message":message}))
}
