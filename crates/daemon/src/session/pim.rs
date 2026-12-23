//! Calendar, contact and mail accounts used by Settings and the assistant:
//! the `/pim` routes for `PimSetup.qml` and `RadicaleSetup.qml`, and the
//! calendar, contact and mail tools.
//!
//! `dav` and `format` own CalDAV/CardDAV; `mail`, `imap`, `smtp`, `wire`,
//! `mime`, `compose`, `mailtools` and `mailfiles` (received files' text) own mail; `radicale` owns Happy Bot's own calendar
//! server, set up in the background as the job `radicale`. Passwords never
//! travel back to a page: views carry `has_password`.
mod compose;
mod dav;
mod format;
mod imap;
mod mail;
mod mailfiles;
mod mailtools;
mod mime;
#[cfg(target_os = "linux")]
mod radicale;
mod smtp;
mod wire;
#[cfg(windows)]
use super::absent::radicale;
use super::{
    Session,
    api::{Fault, Input, Result},
    platform,
};
use chrono::{Days, Local, NaiveDate, TimeZone, Utc};
use happy_bot_core::{
    Settings,
    schema::{Config, Dav, Mail},
};
use serde_json::{Value, json};
use std::sync::Arc;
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
pub(super) use mailtools::{NAMES as MAIL, PreparedMail, prepare_mail};
pub(super) fn offered(c: &Config, name: &str) -> bool {
    mailtools::offered(c, name)
        || NAMES.contains(&name)
            && ready(&c.pim.dav)
            && (!c.agent.local_only || happy_bot_core::loopback(&c.pim.dav.url))
}
/// `draft_mail` with attachments asks every time.
pub(super) fn danger(name: &str, a: &Value) -> bool {
    mailtools::danger(name, a)
}
/// The unread messages: sender, subject, date and reference, the newest first.
pub(super) async fn unread(c: &Config) -> Result<Vec<Value>> {
    mail::messages(&c.pim.mail, "", true, 25).await
}
pub(super) async fn mail_tool(c: &Config, name: &str, a: &Value) -> Result<String> {
    mailtools::run(c, name, a).await
}
async fn view(s: &Session) -> Value {
    let settings = s.settings();
    let c = &settings.value;
    let mut dav = json!(c.pim.dav);
    let mut mail = json!(c.pim.mail);
    dav.as_object_mut().unwrap().remove("password");
    mail.as_object_mut().unwrap().remove("password");
    dav["has_password"] = json!(!c.pim.dav.password.is_empty());
    dav["ready"] = json!(ready(&c.pim.dav));
    mail["has_password"] = json!(!c.pim.mail.password.is_empty());
    mail["ready"] = json!(mail::ready(&c.pim.mail));
    let current = radicale::state();
    let set_up = radicale::set_up(&current);
    let mut job = s.jobs.status("radicale");
    for key in ["step", "error"] {
        if !job[key].is_string() {
            job[key] = "".into();
        }
    }
    job.as_object_mut().map(|o| o.remove("ok"));
    let addresses = if set_up {
        radicale::device_addresses(&current).await
    } else {
        vec![]
    };
    json!({"ok":true,"dav":dav,"mail":mail,"radicale":{"set_up":set_up,
        "in_use":set_up && radicale::own_url(&current)==c.pim.dav.url,
        "user":current["user"].as_str().unwrap_or(""),"shared":current["shared"]==true,
        "addresses":addresses,"job":job}})
}
fn save_dav(s: &Session, account: &Dav) -> Result<()> {
    s.profile().change(|v| {
        v["pim"]["dav"] = json!(account);
        v["pim"]["dav"]["password"] = account.password.clone().into();
        Ok(())
    })?;
    Ok(())
}
fn bad(e: Fault) -> Fault {
    Fault::invalid(e.message)
}
async fn radicale_route(s: &Arc<Session>, r: &Input) -> Result {
    let settings = s.settings();
    let c = &settings.value;
    let current = radicale::state();
    let ours = radicale::set_up(&current) && c.pim.dav.url == radicale::own_url(&current);
    match r.path.as_str() {
        "/pim/radicale/setup" => {
            if !c.pim.dav.url.is_empty() && !ours {
                return Err(Fault::invalid(
                    "Disconnect your current calendar server first.",
                ));
            }
            let work = s
                .jobs
                .start("radicale", &[], json!({"step":"","error":""}))
                .map_err(|_| Fault::invalid("Your calendar server is already being set up."))?;
            let (session, local_only) = (s.clone(), c.agent.local_only);
            tokio::spawn(async move {
                let probe = work.probe();
                let result =
                    radicale::install(local_only, |step| probe.update(json!({"step":step})))
                        .await
                        .and_then(|account| save_dav(&session, &account))
                        .map(|()| json!({"step":"","error":""}));
                work.finish(result);
            });
        }
        "/pim/radicale/share" => {
            if !ours {
                return Err(Fault::invalid(
                    "Happy Bot's calendar server is not the one in use.",
                ));
            }
            let on = r.body["share"] == true;
            let password = if on {
                r.arg("password").to_owned()
            } else {
                c.pim.dav.password.clone()
            };
            let mut account = radicale::share(on, &password).await.map_err(bad)?;
            let dav = &c.pim.dav;
            if !dav.calendars.is_empty() {
                account.calendars = dav.calendars.clone();
            }
            if !dav.address_books.is_empty() {
                account.address_books = dav.address_books.clone();
            }
            if !dav.default_calendar.is_empty() {
                account.default_calendar = dav.default_calendar.clone();
            }
            save_dav(s, &account).map_err(bad)?;
        }
        _ => {
            radicale::remove().await.map_err(bad)?;
            if ours {
                save_dav(s, &Dav::default()).map_err(bad)?;
            }
        }
    }
    Ok(view(s).await)
}
/// `POST /services/radicale {action}` for `happy-bot radicale status|remove`.
pub(super) async fn command(r: &Input) -> Result {
    match r.arg("action") {
        "status" => Ok(json!({"ok":true,"status":radicale::status().await})),
        "remove" => {
            radicale::remove().await?;
            Ok(
                json!({"ok":true,"message":format!("Happy Bot's calendar server was removed; your calendars and contacts are kept in {}.", radicale::folder().display())}),
            )
        }
        _ => Err(Fault::invalid("Choose status or remove.")),
    }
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
pub(super) async fn route(s: Arc<Session>, r: &Input) -> Result {
    if r.path.starts_with("/pim/radicale/") {
        return radicale_route(&s, r).await;
    }
    if r.path.starts_with("/pim/mail") && r.path != "/pim/mail/remove" {
        return match mail::route(&s, r).await? {
            Some(reply) => Ok(reply),
            None => Ok(view(&s).await),
        };
    }
    let settings = s.settings();
    let c = &settings.value;
    let _permit = REQUESTS
        .try_acquire()
        .map_err(|_| Fault::new("busy", "Calendar requests are busy."))?;
    match r.path.as_str() {
        "/pim" => return Ok(view(&s).await),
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
    Ok(view(&s).await)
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
