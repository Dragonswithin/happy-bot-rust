//! Asks at the computer when a phone's request needs an approval that the phone may
//! not give.
//!
//! Shows a desktop notification with the exact action and two buttons. It is taken away
//! when the approval was answered elsewhere, ran out or its turn ended. Without a
//! notification service nothing is shown, and the approval runs out as usual.
use super::super::{Session, bus, turns::Client};
use futures_util::StreamExt;
use serde_json::Value;
use std::{collections::HashMap, sync::Arc};
use tokio::sync::oneshot;
use zbus::zvariant::Value as Variant;

const SERVER: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
/// Notifications are cut off by the desktop. Say so instead of hiding part of an action.
const MAX_DETAIL: usize = 900;

/// The open question. Dropping it takes the notification away.
pub(in crate::session) struct Asking(#[expect(dead_code)] oneshot::Sender<()>);

pub(in crate::session) fn ask_here(
    session: &Arc<Session>,
    event: &Value,
    client: &Client,
    allowed: bool,
) -> Option<Asking> {
    let name = client.phone().filter(|_| !allowed)?.to_owned();
    let (keep, gone) = oneshot::channel();
    let (session, event) = (session.clone(), event.clone());
    tokio::spawn(async move {
        let _ = show(&session, &event, &name, gone).await;
    });
    Some(Asking(keep))
}
fn plain(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
fn body(event: &Value) -> String {
    let text = |key: &str| event[key].as_str().unwrap_or_default();
    let detail = text("detail");
    let mut shown: String = detail.chars().take(MAX_DETAIL).collect();
    if shown.len() < detail.len() {
        shown.push_str("…\n(The phone shows the complete text.)");
    }
    plain(&format!("{}\n{shown}", text("summary")))
}
async fn show(
    session: &Session,
    event: &Value,
    name: &str,
    gone: oneshot::Receiver<()>,
) -> super::super::api::Result<()> {
    let server = bus::running(SERVER, PATH, SERVER).await?;
    let mut pressed = server
        .receive_signal("ActionInvoked")
        .await
        .map_err(bus::unavailable)?;
    let hints = HashMap::from([
        ("urgency", Variant::U8(2)),
        ("desktop-entry", Variant::from("happy-bot")),
    ]);
    let id: u32 = server
        .call(
            "Notify",
            &(
                "Happy Bot",
                0u32,
                "happy-bot",
                format!("{name} asks for your approval"),
                body(event),
                ["allow", "Approve", "deny", "Decline"],
                hints,
                0i32,
            ),
        )
        .await
        .map_err(bus::unavailable)?;
    let answer = async {
        while let Some(signal) = pressed.next().await {
            if let Ok((shown, key)) = signal.body().deserialize::<(u32, String)>()
                && shown == id
                && matches!(key.as_str(), "allow" | "deny")
            {
                return key;
            }
        }
        std::future::pending().await
    };
    tokio::select! {
        key = answer => {
            let approval = event["id"].as_str().unwrap_or_default();
            session.gate.answer(approval, key == "allow", false, Client::Computer)?;
        }
        _ = gone => {}
    }
    let _: Result<(), _> = server.call("CloseNotification", &(id,)).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_long_action_says_that_it_is_cut() {
        let short = body(&json!({"summary":"Delete <a>","detail":"rm & more"}));
        assert_eq!(short, "Delete &lt;a&gt;\nrm &amp; more");
        let long = body(&json!({"summary":"Run","detail":"x".repeat(2000)}));
        assert!(long.ends_with("(The phone shows the complete text.)"));
    }
}
