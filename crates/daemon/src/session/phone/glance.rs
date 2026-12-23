//! The computer at a glance for a phone: its load, programs, notifications, history,
//! spending, self-check and what it is working on.
//!
//! Every answer comes from the owner that the desktop's own pages ask, cut to what a
//! phone shows. Readings are rounded and thinned, because a phone may ask for them every
//! few seconds over mobile data. `computer` names the permission of each call.
use super::{
    super::{
        Session, accounting, api,
        api::{Fault, Result},
        controls, doctor, icon, library, meaning, notices, permissions, system, tools, undo,
    },
    chat, direct, input,
    routes::Call,
    signed,
    store::Phone,
};
use axum::http::Method;
use serde_json::{Value, json};
use std::{collections::HashMap, sync::Arc};

/// The points of one graph.
const POINTS: usize = 60;
const NOTICES: usize = 300;
const ACTIONS: usize = 200;
/// Jobs that a person would want to follow, and what they are called.
const JOBS: [(&str, &str); 9] = [
    ("starter", "Setting up a model"),
    ("engine", "Setting up a model"),
    ("tune", "Tuning the model"),
    ("photos", "Reading photos"),
    ("home", "Setting up Home Assistant"),
    ("radicale", "Setting up the calendar"),
    ("office", "Setting up documents"),
    ("storage", "Checking storage"),
    ("suite", "Setting up craft programs"),
];

fn get(path: &str, query: &[(&str, &str)]) -> api::Input {
    let mut request = input(path, json!({}));
    request.method = Method::GET;
    for (key, value) in query {
        request.query.insert((*key).into(), (*value).into());
    }
    request
}
/// The last points of a series, with one decimal.
fn thin(series: &Value) -> Value {
    let all = series.as_array().map(Vec::as_slice).unwrap_or_default();
    all[all.len().saturating_sub(POINTS)..]
        .iter()
        .map(|v| v.as_f64().map(|n| (n * 10.).round() / 10.))
        .collect()
}
/// `GET /v1/system`: load, memory, network, disks and temperatures.
pub(super) async fn system(session: &Arc<Session>) -> Result {
    let mut all = system::route(session.clone(), get("/system/overview", &[])).await?;
    let history = all["history"].take();
    let graphs: serde_json::Map<_, _> = ["cpu", "temp", "memory", "receive", "send", "disk"]
        .iter()
        .map(|k| ((*k).to_owned(), thin(&history[*k])))
        .collect();
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    // A person looks for what has a name and a value, and for what is too hot.
    let sensors: Vec<_> = list(&all["health"]["sensors"])
        .iter()
        .filter(|s| s["value"].is_number())
        .map(|s| {
            json!({"name":s["display_name"],"value":s["value"],"unit":s["unit"],
                "high":s["high"],"alarm":s["alarm"]})
        })
        .collect();
    let drives: Vec<_> = list(&all["health"]["drives"])
        .iter()
        .map(|d| {
            json!({"name":d["label"],"temp":d["temp"],"high":d["high"],
                "known":d["known"],"issues":d["issues"]})
        })
        .collect();
    let mut reply = json!({"ok":true,"graphs":graphs,"sensors":sensors,"drives":drives});
    for key in [
        "battery",
        "cpu",
        "disks",
        "gpus",
        "memory",
        "network",
        "os",
        "uptime_seconds",
    ] {
        reply[key] = all[key].take();
    }
    Ok(reply)
}
/// `GET /v1/programs?sort=cpu|memory`.
pub(super) async fn programs(session: &Arc<Session>, call: &Call) -> Result {
    let request = get("/system/programs", &[("sort", call.arg("sort"))]);
    system::route(session.clone(), request).await
}
/// `POST /v1/programs/stop` `{pid, started}`: asks one program to quit.
pub(super) async fn stop(phone: &Phone, call: &Call) -> Result {
    if !call.body["started"].is_number() {
        return Err(Fault::invalid("Choose a program from the list."));
    }
    let request = input("/system/stop", call.body.clone());
    let client = chat::client(phone);
    api::blocking(move || system::stop(&request, &client)).await
}

/// `GET /v1/missed?since=`: the desktop's notifications, the newest first. Without
/// `since` it is what came while the screen was locked last.
pub(super) fn missed(call: &Call) -> Value {
    let away = notices::away_period();
    let since = call
        .arg("since")
        .parse()
        .ok()
        .or(away.map(|a| a.0))
        .unwrap_or_else(|| notices::now() - 24. * 3600.);
    let mut list: Vec<_> = notices::entries(since)
        .iter()
        .map(|e| {
            json!({"id":e["id"],"app":e["app"],"title":e["summary"],"text":e["body"],"at":e["time"]})
        })
        .collect();
    list.reverse();
    list.truncate(NOTICES);
    json!({"ok":true,"ready":notices::ready(),"since":since,
        "until":away.and_then(|a| a.1),"notices":list})
}

/// `GET /v1/history`: what was done on this computer, the newest first, and which
/// changes can still be undone.
pub(super) async fn history() -> Result {
    api::blocking(|| {
        let done: Vec<_> = permissions::activity()?
            .iter()
            .rev()
            .take(ACTIONS)
            .map(|row| {
                let arguments = row["arguments"].as_str().unwrap_or_default();
                let arguments = serde_json::from_str(arguments).unwrap_or_default();
                let tool = row["tool"].as_str().unwrap_or_default();
                json!({"at":row["time"],"what":tools::summary(tool, &arguments),"risk":row["risk"],
                    "outcome":row["outcome"],"phone":row["phone"],"answered_on":row["answered_on"]})
            })
            .collect();
        let undo: Vec<_> = undo::recent(20)?
            .iter()
            .map(|e| json!({"id":e["id"],"at":e["time"],"what":e["summary"]}))
            .collect();
        Ok(json!({"ok":true,"actions":done,"undo":undo}))
    })
    .await
}
/// `POST /v1/history/undo` `{request_id, id}`. Where undoing removes a file, the phone
/// confirms it with a fingerprint, as in a chat.
pub(super) async fn take_back(session: &Arc<Session>, phone: &Phone, call: &Call) -> Result {
    let id = call.arg("id").to_owned();
    let entry = {
        let id = id.clone();
        api::blocking(move || undo::target(&id)).await?
    };
    if id.is_empty() {
        return Err(Fault::invalid("Choose the change to undo."));
    }
    if undo::removes(&entry) {
        let what = entry["summary"].as_str().unwrap_or("change");
        let effect = match entry["kind"].as_str() {
            Some("phone_saves") => {
                "Every file of it that is still as it was saved goes to the trash."
            }
            _ => "The file goes away or gets back what it said before.",
        };
        let asked = signed::needed(
            phone,
            call,
            json!({"undo":id}),
            &format!("Undo {what}"),
            effect,
        )?;
        if let Some(asked) = asked {
            return Ok(asked);
        }
    }
    direct::once(session, phone, call, async {
        let message = controls::confirmed_for_phone(
            session,
            &chat::client(phone),
            "undo_change",
            json!({"id":id}),
        )
        .await?;
        Ok(json!({"ok":true,"message":message}))
    })
    .await
}

/// `GET /v1/spending`: this month's cost, model by model, and the limits.
pub(super) async fn spending(session: &Arc<Session>) -> Result {
    let used = api::blocking(accounting::summary).await?;
    let settings = session.settings();
    let models: Vec<_> = settings
        .value
        .ranked()
        .iter()
        .filter_map(|name| settings.value.models.get(*name).map(|m| (name, m)))
        .map(|(name, m)| {
            let m = json!(m);
            let own = &used["models"][*name];
            json!({"name":name,"model":m["model"],"cost":own["cost"],"known_cost":own["known_cost"],
                "requests":own["requests"],"limit":m["monthly_cost_limit"]})
        })
        .collect();
    Ok(json!({"ok":true,"month":used["month"],"total":used["total_cost"],"models":models}))
}
/// `GET /v1/check`: the setup check, as on the desktop.
pub(super) async fn check(session: &Session) -> Result {
    doctor::run(session).await
}
/// `GET /v1/work`: how the computer is doing, for the mascot, and its long jobs.
pub(super) async fn work(session: &Arc<Session>) -> Result {
    let mood = session.monitor.icon.now();
    let mut jobs = vec![];
    let mut add = |title: &str, state: &Value| {
        let count = |keys: [&str; 2]| keys.iter().find_map(|k| state[*k].as_f64());
        jobs.push(json!({"title":title,"message":state["message"].as_str().or(state["step"].as_str()),
            "done":count(["done", "done_bytes"]),"total":count(["total", "total_bytes"]).filter(|n| *n > 0.)}));
    };
    for (name, title) in JOBS {
        let state = session.jobs.status(name);
        if state["state"] == "working" {
            add(title, &state);
        }
    }
    if let Ok(status) = library::route(session.clone(), &get("/library", &[])).await {
        let download = &status["download"];
        if !matches!(download["state"].as_str(), None | Some("idle" | "done")) {
            add("Offline library", download);
        }
    }
    let request = get("/search/meaning/setup", &[]);
    if let Ok(status) = meaning::route(session.clone(), &request).await
        && !matches!(status["phase"].as_str(), None | Some("idle" | "done"))
    {
        let state =
            json!({"message":status["message"],"done":status["indexed"],"total":status["total"]});
        add("Reading documents for search", &state);
    }
    let shown: HashMap<_, _> = icon::MOODS.iter().map(|k| (*k, mood[*k].clone())).collect();
    Ok(json!({"ok":true,"mood":shown,"nudges":mood["nudges"],"jobs":jobs}))
}
