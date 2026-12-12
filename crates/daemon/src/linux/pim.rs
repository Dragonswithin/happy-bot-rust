//! Calendar, contact and mail accounts used by Settings and the assistant.
mod dav;
mod format;
use super::{
    Session,
    api::{Fault, Input, Result},
    platform, store,
};
use chrono::{Days, Local, NaiveDate, TimeZone, Utc};
use happy_bot_core::{
    Settings,
    schema::{Config, Dav, Mail},
};
use serde_json::{Value, json};
use tokio::sync::Semaphore;

static REQUESTS: Semaphore = Semaphore::const_new(4);
pub(super) const NAMES: &[&str] = &[
    "agenda",
    "find_contact",
    "add_event",
    "change_event",
    "delete_event",
];
fn ready(d: &Dav) -> bool {
    !d.url.is_empty() && !d.user.is_empty()
}
pub(super) fn offered(c: &Config, name: &str) -> bool {
    NAMES.contains(&name)
        && ready(&c.pim.dav)
        && (!c.agent.local_only || happy_bot_core::loopback(&c.pim.dav.url))
}
fn view(c: &Config) -> Value {
    let mut dav = json!(c.pim.dav);
    let mut mail = json!(c.pim.mail);
    dav.as_object_mut().unwrap().remove("password");
    mail.as_object_mut().unwrap().remove("password");
    dav["has_password"] = json!(!c.pim.dav.password.is_empty());
    dav["ready"] = json!(ready(&c.pim.dav));
    mail["has_password"] = json!(!c.pim.mail.password.is_empty());
    mail["ready"] = json!(!c.pim.mail.imap_host.is_empty() && !c.pim.mail.user.is_empty());
    let state = store::json(
        &platform::data_root().join("radicale/state.json"),
        json!({}),
    )
    .unwrap_or_default();
    let shared = state["shared"] == true;
    let port = state["port"].as_u64().unwrap_or_default();
    let url = format!(
        "{}://127.0.0.1:{port}/",
        if shared { "https" } else { "http" }
    );
    json!({"ok":true,"dav":dav,"mail":mail,"radicale":{"set_up":port>0,"in_use":port>0 && url==c.pim.dav.url,"user":state["user"].as_str().unwrap_or(""),"shared":shared,"addresses":[],"job":{"state":"idle"}}})
}
fn account(old: &Dav, r: &Input) -> Result<Dav> {
    let mut dav = Dav {
        url: r.arg("url").trim().into(),
        user: r.arg("user").trim().into(),
        ..Default::default()
    };
    if old.url == dav.url {
        dav.certificate = old.certificate.clone()
    }
    dav.password = if r.arg("password").is_empty() && old.url == dav.url && old.user == dav.user {
        old.password.clone()
    } else {
        r.arg("password").to_owned()
    };
    let mut raw = json!({"pim":{"dav":dav}});
    let body = &mut raw["pim"]["dav"];
    body["password"] = dav.password.into();
    for key in ["calendars", "address_books", "default_calendar"] {
        if let Some(v) = r.body.get(key) {
            body[key] = v.clone()
        }
    }
    let parsed =
        Settings::parse(raw.to_string().as_bytes(), &platform::home()).map_err(Fault::invalid)?;
    Ok(parsed.value.pim.dav)
}
async fn events(c: &Config, start: &str, days: u64) -> Result {
    if !(1..=62).contains(&days) {
        return Err(Fault::invalid("Choose from 1 to 62 days."));
    }
    let bad = || Fault::invalid("Choose a start date in YYYY-MM-DD format.");
    let date = if start.is_empty() {
        Local::now().date_naive()
    } else {
        NaiveDate::parse_from_str(start, "%Y-%m-%d").map_err(|_| bad())?
    };
    if !ready(&c.pim.dav) {
        return Ok(json!({"ok":true,"set_up":false,"events":[]}));
    }
    let midnight = |d: NaiveDate| {
        Local
            .from_local_datetime(&d.and_hms_opt(0, 0, 0)?)
            .earliest()
            .map(|dt| dt.with_timezone(&Utc))
    };
    let from = midnight(date).ok_or_else(bad)?;
    let to = midnight(date.checked_add_days(Days::new(days)).ok_or_else(bad)?).ok_or_else(bad)?;
    let data = dav::Server::new(&c.pim.dav, c.agent.local_only)?
        .events(from, to)
        .await?;
    Ok(json!({"ok":true,"set_up":true,"events":data}))
}
pub(super) async fn route(s: &Session, r: &Input) -> Result {
    let settings = s.settings();
    let c = &settings.value;
    let _permit = REQUESTS
        .try_acquire()
        .map_err(|_| Fault::new("busy", "Calendar requests are busy."))?;
    match r.path.as_str() {
        "/pim" => return Ok(view(c)),
        "/calendar/events" => {
            let days = r
                .query
                .get("days")
                .map(|v| v.parse())
                .transpose()
                .map_err(|_| Fault::invalid("Choose a whole number of days."))?
                .unwrap_or(1);
            return events(c, r.arg("start"), days).await;
        }
        "/pim/dav/remove" | "/pim/mail/remove" => {
            s.profile().change(|v| {
                if r.path.contains("mail") {
                    v["pim"]["mail"] = json!(Mail::default())
                } else {
                    v["pim"]["dav"] = json!(Dav::default())
                }
                Ok(())
            })?;
        }
        "/pim/dav" | "/pim/dav/discover" => {
            let account = account(&c.pim.dav, r)?;
            let data = dav::Server::new(&account, c.agent.local_only)?
                .discover()
                .await?;
            if r.path.ends_with("/discover") {
                return Ok(data);
            }
            for (key, chosen) in [
                ("calendars", &account.calendars),
                ("address_books", &account.address_books),
            ] {
                if !chosen.iter().all(|u| {
                    data[key]
                        .as_array()
                        .is_some_and(|v| v.iter().any(|e| e["url"] == *u))
                }) {
                    return Err(Fault::invalid(
                        "A chosen calendar or address book is no longer on this server.",
                    ));
                }
            }
            s.profile().change(|v| {
                if v["pim"]["dav"] != json!(c.pim.dav) {
                    return Err(Fault::new(
                        "conflict",
                        "The connected account changed. Check it again.",
                    ));
                }
                v["pim"]["dav"] = json!(account);
                v["pim"]["dav"]["password"] = account.password.into();
                Ok(())
            })?;
        }
        _ => return Err(Fault::invalid("Unknown account choice.")),
    }
    Ok(view(&s.settings().value))
}
pub(super) async fn run(c: &Config, name: &str, a: &Value) -> Result<String> {
    let _permit = REQUESTS
        .try_acquire()
        .map_err(|_| Fault::new("busy", "Calendar requests are busy."))?;
    if name == "agenda" {
        let days = a
            .get("days")
            .map_or(Some(1), Value::as_u64)
            .ok_or_else(|| Fault::invalid("Choose a whole number of days."))?;
        let list = events(c, a["start"].as_str().unwrap_or_default(), days).await?;
        return Ok(list["events"].to_string());
    }
    let conn = dav::Server::new(&c.pim.dav, c.agent.local_only)?;
    if name == "find_contact" {
        return Ok(json!(
            conn.contacts(a["words"].as_str().unwrap_or_default())
                .await?
        )
        .to_string());
    }
    conn.modify(name, a).await
}
