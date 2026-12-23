//! Making and changing pictures from a phone, with the generator set up in Happy Bot.
//!
//! The picture owner (`session::pictures`) does everything that counts: the one job at a
//! time, family-safe pictures, Local Only, the monthly limit and the bill. This file adds
//! the permission, takes a photo that the phone sent as the picture to change, and names
//! pictures by reference (`shown`) in place of their path. Making one costs time or money
//! and starts a job, so it needs `approve` like other changes. Looking needs `chat`.
use super::{
    super::{
        Session,
        api::{self, Fault, Result},
        pictures as owner,
    },
    direct,
    routes::Call,
    shown::{self, Why},
    store::Phone,
    uploads,
};
use serde_json::{Value, json};
use std::{path::Path, sync::Arc};

/// One made picture as a phone gets it.
fn seen(record: &Value, phone: &Phone) -> Value {
    let file = record["file"].as_str().unwrap_or_default();
    json!({"id":record["id"],"asked":record["asked"],"prompt":record["prompt"],"size":record["size"],
        "edited":record["edited"],"cost":record["cost"],"created":record["created"],
        "picture":shown::issue(Path::new(file), &phone.id, Why::Shown)})
}
fn all(list: &Value, phone: &Phone) -> Vec<Value> {
    list.as_array()
        .into_iter()
        .flatten()
        .map(|record| seen(record, phone))
        .collect()
}
/// `GET /v1/drawing`: whether pictures can be made, what they cost and the running job.
pub(super) fn state(session: &Session, phone: &Phone) -> Value {
    let settings = session.settings();
    let c = &settings.value;
    let p = &c.pictures;
    let mut job = owner::making::status();
    job["pictures"] = json!(all(&job["pictures"], phone));
    json!({"ok":true,"enabled":p.enabled,"offered":owner::offered(c),"own_server":p.own_server,
        "price":p.price,"cap":p.monthly_cap,"family_safe":p.family_safe,
        "spent":if p.enabled { owner::making::month_cost(p) } else { Some(0.) },"job":job})
}
/// `POST /v1/drawing` `{request_id, prompt, size, session?, edit?, uploads?, as_written?}`.
pub(super) async fn start(session: &Arc<Session>, phone: &Phone, call: &Call) -> Result {
    let words = |key: &str| -> Vec<String> {
        let list = call.body[key].as_array().into_iter().flatten();
        list.filter_map(Value::as_str).map(str::to_owned).collect()
    };
    let mut edit = words("edit");
    let sent = words("uploads");
    if edit.len() + sent.len() > owner::MAX_EDIT_INPUTS {
        return Err(Fault::invalid("Choose fewer pictures to change."));
    }
    // Only pictures that were made here. A path would let a phone read any picture.
    if !edit.iter().all(|id| owner::kept::valid(id)) {
        return Err(Fault::invalid("Choose a picture that Happy Bot made."));
    }
    if !owner::offered(&session.settings().value) {
        return Err(Fault::new(
            "not_configured",
            "Picture making is not set up on the computer, or Local only is on.",
        ));
    }
    let size = match call.arg("size") {
        "" => "square",
        size => size,
    };
    direct::once(session, phone, call, async {
        for id in &sent {
            let bytes = uploads::taken(phone, id).await?;
            edit.push(keep(session, bytes).await?);
        }
        owner::making::start(
            session.clone(),
            call.arg("prompt").to_owned(),
            size.to_owned(),
            edit,
            call.arg("session").to_owned(),
            call.flag("as_written"),
        )?;
        direct::noted(phone, "make_picture", &json!({"size":size}))?;
        Ok(state(session, phone))
    })
    .await
}
/// A photo from the phone becomes a picture that can be changed again later. It expires
/// with the history like the ones that were made.
async fn keep(session: &Session, bytes: Vec<u8>) -> Result<String> {
    let temporary = session.settings().value.history_days <= 0;
    api::blocking(move || {
        let details = json!({"prompt":"","service":"phone","size":"","edited":false,"cost":0.});
        let record = owner::kept::keep(&bytes, details, temporary)
            .map_err(|_| Fault::invalid("Send a PNG, JPEG or WebP picture."))?;
        Ok(record["id"].as_str().unwrap_or_default().to_owned())
    })
    .await
}
/// `GET /v1/drawing/sessions/ID`: the pictures of one visit, oldest first.
pub(super) async fn session(phone: &Phone, id: &str) -> Result {
    let id = id.to_owned();
    let found = api::blocking(move || {
        owner::sessions::shown(&id)
            .ok_or_else(|| Fault::missing("Those pictures are no longer kept."))
    })
    .await?;
    Ok(
        json!({"ok":true,"id":found["id"],"title":found["title"],"created":found["created"],
        "pinned":found["pinned"],"pictures":all(&found["pictures"], phone)}),
    )
}
/// `POST /v1/drawing/save`, `wallpaper` or `delete` `{id, session?}`, on the computer.
pub(super) async fn act(
    session: &Arc<Session>,
    phone: &Phone,
    action: &str,
    call: &Call,
) -> Result {
    let body = json!({"id":call.arg("id"),"session":call.arg("session")});
    let path = match action {
        "save" => "/pictures/save",
        "wallpaper" => "/pictures/wallpaper",
        "delete" => "/pictures/delete",
        _ => return Err(Fault::new("unknown", "unknown endpoint")),
    };
    let reply = owner::route(session.clone(), &super::input(path, body)).await?;
    direct::noted(
        phone,
        &format!("{action}_picture"),
        &json!({"id":call.arg("id")}),
    )?;
    let name = reply["path"]
        .as_str()
        .and_then(|p| Path::new(p).file_name());
    Ok(json!({"ok":true,"name":name.map(|n| n.to_string_lossy())}))
}
