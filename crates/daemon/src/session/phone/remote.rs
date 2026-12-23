//! The media remote and the power buttons of a phone.
//!
//! What a phone presses runs through the same tools as on the desktop, with their
//! switches in the tool settings, and is in the action history under the phone's name.
//! Locking and sleep need `approve`. Logging out, restarting and shutting down close
//! every program, so they need a fingerprint each time (`signed`).
use super::{
    super::{
        Session,
        api::{Fault, Result},
        controls, system_tools,
    },
    chat, computer_name, direct,
    routes::Call,
    shown::{self, Why},
    signed,
    store::Phone,
};
use serde_json::json;
use std::path::PathBuf;

/// `POST /v1/power` `{action}`: `lock`, `suspend`, `logout`, `restart` or `shutdown`.
pub(super) async fn power(session: &Session, phone: &Phone, call: &Call) -> Result {
    let action = call.arg("action");
    let computer = computer_name();
    let question = match action {
        "lock" | "suspend" => None,
        "logout" => Some(format!("Log out on {computer}")),
        "restart" => Some(format!("Restart {computer}")),
        "shutdown" => Some(format!("Shut down {computer}")),
        _ => return Err(Fault::invalid("Choose a power button.")),
    };
    let args = json!({"action":action});
    if let Some(question) = question {
        let detail = if action == "shutdown" {
            "Every program closes, and unsaved work may be lost. This phone cannot switch the computer on again."
        } else {
            "Every program closes, and unsaved work may be lost."
        };
        let asked = signed::needed(phone, call, json!({"power":action}), &question, detail)?;
        if let Some(asked) = asked {
            return Ok(asked);
        }
    }
    let message =
        controls::confirmed_for_phone(session, &chat::client(phone), "session_action", args)
            .await?;
    Ok(json!({"ok":true,"message":message}))
}

/// `GET /v1/media`: every player that runs, what it plays and the computer's volume.
pub(super) async fn playing(phone: &Phone) -> Result {
    let mut players = system_tools::media::players_now().await?;
    for player in &mut players {
        // A cover on this disk goes by reference. One on the web stays there: loading it
        // would tell a stranger's server that this phone exists.
        let cover = player["cover"].take();
        let file = cover
            .as_str()
            .and_then(|u| url::Url::parse(u).ok())
            .filter(|u| u.scheme() == "file")
            .and_then(|u| u.to_file_path().ok())
            .filter(|p: &PathBuf| {
                super::super::attachments::checked_path(&p.to_string_lossy()).is_ok()
            });
        player["picture"] = json!(file.and_then(|f| shown::issue(&f, &phone.id, Why::Shown)));
    }
    let volume = controls::view().await["volume"].take();
    Ok(json!({"ok":true,"players":players,"volume":volume}))
}
/// `POST /v1/media` `{player, action, position?}`. `action` is `play`, `pause`,
/// `play_pause`, `stop`, `next`, `previous` or `seek` with a position in seconds.
pub(super) async fn press(session: &Session, phone: &Phone, call: &Call) -> Result {
    let player = call.arg("player");
    let (tool, args) = match call.arg("action") {
        "seek" => (
            "seek_media",
            json!({"player":player,"position_seconds":call.body["position"]}),
        ),
        action => ("media_control", json!({"player":player,"action":action})),
    };
    direct::by_tool(session, phone, tool, &args, "change").await?;
    playing(phone).await
}
