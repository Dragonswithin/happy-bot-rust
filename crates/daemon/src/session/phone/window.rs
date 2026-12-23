//! A picture of the window that is open on the computer, for a question from a phone.
//!
//! The person looks at the picture on the phone before anything is asked about it, so two
//! presses lie between the window and a model: taking it (`POST /v1/window`, which needs
//! `approve` and is in the history) and sending it with a question (`about`). The same
//! rules as for Help on the desktop decide which models may see it
//! (`agent.app_context`). Nothing is taken while the screen is locked or that setting is
//! off. `screenshots` keeps the file privately and deletes it after a day.
use super::{
    super::{
        Session,
        api::{Fault, Result},
        controls, desktop_context, screenshots,
    },
    direct, lock,
    routes::Call,
    shown::{self, Why},
    store::Phone,
};
use happy_bot_core::schema::ContextPolicy;
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Mutex};

/// The last picture taken for each phone: its id and the window it shows.
static TAKEN: Mutex<BTreeMap<String, (String, Value)>> = Mutex::new(BTreeMap::new());

/// Why no picture can be taken now, or nothing.
async fn hindrance(session: &Session) -> Option<&'static str> {
    let settings = session.settings();
    if settings.value.agent.app_context == ContextPolicy::Off {
        Some("off")
    } else if !screenshots::wanted(&settings.value) {
        Some("no_model")
    } else if controls::locked().await == Some(true) {
        Some("locked")
    } else {
        None
    }
}
/// `GET /v1/window`: which window is in front, or `reason` when that stays private.
pub(super) async fn front(session: &Session) -> Result {
    if let Some(reason) = hindrance(session).await {
        return Ok(json!({"ok":true,"available":false,"reason":reason}));
    }
    let window = desktop_context::current_application().await;
    if window["window"] == "" {
        return Ok(json!({"ok":true,"available":false,"reason":"none"}));
    }
    Ok(
        json!({"ok":true,"available":true,"window":window["window"],"app":window["app"],
        "title":window["title"]}),
    )
}
/// `POST /v1/window` `{window}`: takes the picture of exactly the window that was named.
pub(super) async fn take(session: &Session, phone: &Phone, call: &Call) -> Result {
    let now = front(session).await?;
    if now["available"] != true {
        return Err(Fault::new(
            "unavailable",
            match now["reason"].as_str() {
                Some("off") => {
                    "Looking at open windows is turned off in Happy Bot's Behaviour settings."
                }
                Some("no_model") => "No model that may see your windows can look at pictures.",
                Some("locked") => "The computer's screen is locked.",
                _ => "No window is open on the computer.",
            },
        ));
    }
    if now["window"] != call.arg("window") {
        return Err(Fault::new(
            "conflict",
            "Another window is in front now. Look again.",
        ));
    }
    let body = json!({"window":now["window"],"preview":true});
    let shot = screenshots::route(session, &super::input("/context/screenshot", body)).await?;
    let failed = || Fault::failed("The computer could not take a picture of that window.");
    let id = shot["id"].as_str().filter(|_| shot["taken"] == true);
    let id = id.ok_or_else(failed)?.to_owned();
    let file = screenshots::preview_path(&id).ok_or_else(failed)?;
    let picture = shown::issue(&file, &phone.id, Why::Shown).ok_or_else(failed)?;
    // The title may say what someone reads or writes. The history does without it.
    direct::noted(phone, "picture_of_window", &json!({"app":now["app"]}))?;
    let about = json!({"window":now["window"],"title":now["title"],"app":now["app"]});
    lock(&TAKEN).insert(phone.id.clone(), (id.clone(), about));
    Ok(json!({"ok":true,"id":id,"picture":picture,"app":now["app"],"title":now["title"]}))
}
/// Adds the picture to a question of the phone that had it taken.
pub(super) fn about(phone: &Phone, id: &str, question: &mut Value) -> Result<()> {
    if id.is_empty() {
        return Ok(());
    }
    let window = lock(&TAKEN)
        .get(&phone.id)
        .filter(|(taken, _)| taken == id && screenshots::preview_path(id).is_some())
        .map(|(_, window)| window.clone())
        .ok_or_else(|| Fault::missing("That picture is gone. Take it again."))?;
    question["screenshot_id"] = id.into();
    question["about_window"] = window;
    Ok(())
}
