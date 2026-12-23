//! Home Assistant's devices and Happy Bot's routines for a phone.
//!
//! `home` and `routines` own both. A phone gets the devices as values instead of the
//! sentences that a model reads, and presses one device at a time by its exact id. What
//! `home` calls `danger`, such as a lock or a garage door, needs a fingerprint each time
//! (`signed`). A routine that is run from a phone is an ordinary question of that phone:
//! it keeps to the phone's permissions and asks before changes, unlike a scheduled run.
use super::{
    super::{
        Session,
        api::{Fault, Result},
        home, routines,
    },
    chat, direct, ledger,
    routes::Call,
    signed,
    store::Phone,
};
use serde_json::{Value, json};
use std::sync::Arc;

/// `GET /v1/home`: the devices worth a tile, by room.
pub(super) async fn devices(session: &Session) -> Result {
    let settings = session.settings();
    let config = &settings.value;
    if !home::offered(config, "home_devices") {
        return Ok(json!({"ok":true,"set_up":false,"devices":[]}));
    }
    Ok(json!({"ok":true,"set_up":true,"devices":home::tiles(config).await?}))
}
/// `POST /v1/home` `{id, action, value?}`, answered with the devices as they are then.
pub(super) async fn press(session: &Arc<Session>, phone: &Phone, call: &Call) -> Result {
    let id = call.arg("id");
    // Only a full id: words could match more than the tile that was touched.
    if !id.contains('.') || id.contains(char::is_whitespace) {
        return Err(Fault::invalid("Choose a device from the list."));
    }
    let args = json!({"name":id,"action":call.arg("action"),"value":call.body["value"]});
    let settings = session.settings();
    if !home::offered(&settings.value, "home_control") {
        return Err(Fault::new(
            "not_set_up",
            "Home Assistant is not set up in Happy Bot.",
        ));
    }
    let risk = if home::danger(&settings.value, "home_control", &args).await {
        let name = home::name(&settings.value, id).await?;
        let asked = signed::needed(
            phone,
            call,
            json!({"home":args}),
            &format!("{name}: {}", call.arg("action")),
            "This changes who can get into your home.",
        )?;
        if let Some(asked) = asked {
            return Ok(asked);
        }
        "danger"
    } else {
        "change"
    };
    direct::by_tool(session, phone, "home_control", &args, risk).await?;
    devices(session).await
}

/// `GET /v1/routines`.
pub(super) fn list(session: &Session) -> Value {
    let settings = session.settings();
    let list: Vec<_> = settings
        .value
        .routines
        .iter()
        .map(|(name, r)| {
            json!({"name":name,"request":r.request,"schedule":r.schedule,
                "when":routines::timing(r),"enabled":r.enabled})
        })
        .collect();
    json!({"ok":true,"routines":list,"briefing":routines::is_briefing(&settings.value)})
}
/// `POST /v1/routines` `{request_id, action, name, …}`: `save`, `pause`, `resume` or
/// `delete`. Saving takes a `request` and an optional `schedule`, and never replaces a
/// routine of the same name unless `replace` says so.
pub(super) async fn change(session: &Arc<Session>, phone: &Phone, call: &Call) -> Result {
    let name = call.arg("name").trim();
    let known = session.settings().value.routines.contains_key(name);
    let action = call.arg("action");
    if action != "save" && !known {
        return Err(Fault::missing("That routine is no longer there."));
    }
    let (tool, args) = match action {
        "pause" | "resume" => (
            "save_routine",
            json!({"name":name,"enabled":action == "resume"}),
        ),
        "delete" => ("delete_routine", json!({"name":name})),
        "save" => {
            if known && !call.flag("replace") {
                return Err(Fault::new(
                    "conflict",
                    "A routine with that name exists already. Choose another name.",
                ));
            }
            if call.arg("request").trim().is_empty() {
                return Err(Fault::invalid("Say what the routine should do."));
            }
            (
                "save_routine",
                json!({"name":name,"request":call.arg("request"),"schedule":call.arg("schedule")}),
            )
        }
        _ => return Err(Fault::invalid("Choose what to do with the routine.")),
    };
    direct::once(session, phone, call, async {
        let message = direct::by_tool(session, phone, tool, &args, "change").await?;
        let mut reply = list(session);
        reply["message"] = message.into();
        Ok(reply)
    })
    .await
}
/// `POST /v1/routines/run` `{request_id, name, dry_run?}`: a new chat with the routine's
/// request, like `POST /v1/ask`.
pub(super) async fn run(session: &Arc<Session>, phone: &Phone, call: &Call) -> Result {
    let name = call.arg("name").trim();
    let request = session
        .settings()
        .value
        .routines
        .get(name)
        .map(|r| r.request.clone())
        .ok_or_else(|| Fault::missing("That routine is no longer there."))?;
    let dry = call.flag("dry_run");
    let question =
        Call::post(json!({"request_id":call.arg("request_id"),"message":request,"dry_run":dry}));
    let known = ledger::find(&phone.id, call.arg("request_id"))?.is_some();
    let reply = chat::ask(session, phone, &question).await?;
    if !dry && !known {
        let mut done = json!({"name":name});
        // What set it off on the phone, such as a place or a charger, in its own words.
        let because = call.arg("because").trim();
        if !because.is_empty() {
            done["because"] = because.chars().take(80).collect::<String>().into();
        }
        direct::noted(phone, "run_routine", &done)?;
    }
    Ok(reply)
}
