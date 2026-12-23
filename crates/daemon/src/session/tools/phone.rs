//! The assistant's phone tools, whichever way the phone is reached.
//!
//! Two providers do the work: Happy Bot Mobile on a paired phone (`session::phone::provider`)
//! and KDE Connect (`kde`). A phone whose pairing allows tools is served by its app, and any
//! other device by KDE Connect where that is set up. A phone that both know is listed and
//! used once, through the app. A tool that is switched off on the phone is refused, and the
//! other provider is not tried instead.
//!
//! The tools of `kde::NAMES` are always offered, as KDE Connect has no cheap way to say
//! whether it is there. `APP` has what only the app can do, offered while a paired phone has
//! it. Risk comes from the catalogue and does not depend on the provider. The one tool
//! that can also just look is a `read` then (`only_looks`).
use super::super::{Session, api::Result, phone::provider};
use super::{Fault, Value};

mod kde;

/// What needs Happy Bot's own app on the phone.
const APP: &[&str] = &[
    "dial_on_phone",
    "open_on_phone",
    "phone_location",
    "take_phone_photo",
    "set_phone_alarm",
    "phone_media",
    "phone_do_not_disturb",
];

pub(super) fn owns(name: &str) -> bool {
    kde::NAMES.contains(&name) || APP.contains(&name)
}
/// Whether only a phone with Happy Bot's app can do this.
pub(super) fn app_only(name: &str) -> bool {
    APP.contains(&name)
}
/// Whether this call changes nothing on the phone, although the tool can.
pub(super) fn only_looks(name: &str, args: &Value) -> bool {
    name == "phone_media" && args["action"] == "now"
}
pub(super) fn offered(name: &str) -> bool {
    kde::NAMES.contains(&name) || APP.contains(&name) && provider::offered(name)
}
/// Refuses a call that the phone has switched off, so that nobody is asked to approve it.
pub(super) fn ready(session: &Session, asker: &str, name: &str, args: &Value) -> Result<()> {
    provider::ready(session, asker, name, args)
}
/// Runs one tool. `asker` is the id of the phone that the request came from, or empty.
pub(super) async fn run(
    session: &Session,
    asker: &str,
    name: &str,
    args: &Value,
) -> Result<String> {
    if name == "list_phone_devices" {
        return devices(session).await;
    }
    if let Some(done) = provider::run(session, asker, name, args).await {
        return done;
    }
    let known = provider::names(session);
    if APP.contains(&name) {
        return Err(Fault::failed(if known.is_empty() {
            "No paired phone lets the assistant use it. That is set in Happy Bot's settings under Phone access.".to_owned()
        } else {
            format!("No phone by that name. Paired: {}.", known.join(", "))
        }));
    }
    let done = kde::run(name, args).await;
    done.map_err(|mut e| {
        if !known.is_empty() {
            e.message = format!("{} Phones with Happy Bot: {}.", e.message, known.join(", "));
        }
        e
    })
}
async fn devices(session: &Session) -> Result<String> {
    let known = provider::names(session);
    if known.is_empty() {
        return kde::list(&known).await;
    }
    let (own, others) = tokio::join!(provider::devices(session), kde::list(&known));
    let mut lines = own;
    // KDE Connect is an extra here: one that is missing or has nothing to add is no news.
    lines.extend(others.ok().filter(|l| l.contains("KDE Connect ID")));
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_looking_at_the_player_is_a_read() {
        assert!(only_looks("phone_media", &json!({"action":"now"})));
        assert!(!only_looks("phone_media", &json!({"action":"next"})));
        assert!(!only_looks("send_sms", &json!({"action":"now"})));
    }
}
