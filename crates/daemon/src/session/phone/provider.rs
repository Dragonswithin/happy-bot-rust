//! The assistant's phone tools, carried out by Happy Bot Mobile on a paired phone.
//!
//! One of two providers. `tools::phone` asks here first and turns to KDE Connect for a
//! device that this one does not know. Which one serves a phone is its `tools` permission:
//! with it the app does the work, without it KDE Connect does, where that is set up.
//!
//! A phone is chosen by part of its name or model. Without a name it is the one that the
//! request came from, or the only one. A tool that is switched off on the phone is refused, and KDE Connect is not tried instead.
//! The approval has happened before any of this runs, from the risk in the catalogue: a
//! reply to a notification and an SMS are `danger`. The phone checks its own switch again
//! and may ask the person who holds it. `calls` delivers the call and waits.
use super::{
    super::{
        Session,
        api::{Fault, Result},
        attachments,
        tools::expand,
    },
    calls, saves,
    shown::{self, Why},
    store::Phone,
};
use chrono::{Local, TimeZone};
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;

/// Seconds to wait where an answer without the phone is still worth something.
const BRIEF: f64 = 12.;
const MAX_SENT: u64 = 4 * 1024 * 1024 * 1024;
static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\+?[0-9 ()*#-]{2,24}$").unwrap());

/// What the app calls the work of one assistant tool.
fn kind(tool: &str) -> Option<&'static str> {
    Some(match tool {
        "ring_phone" => "ring",
        "ping_device" => "notify",
        "send_to_device" => "receive",
        "phone_notifications" => "notifications",
        "reply_to_phone_notification" => "reply",
        "send_sms" => "sms",
        "dial_on_phone" => "dial",
        "open_on_phone" => "open",
        "phone_location" => "location",
        "take_phone_photo" => "photo",
        "set_phone_alarm" => "alarm",
        "phone_media" => "media",
        "phone_do_not_disturb" => "quiet",
        _ => return None,
    })
}
/// Whether a paired phone's app has what this tool needs.
pub(in crate::session) fn offered(tool: &str) -> bool {
    kind(tool).is_some_and(calls::offered)
}
fn said<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default().trim()
}
/// Text from the phone on one line and not endless.
fn line(value: &Value, key: &str) -> String {
    let words = said(value, key).split_whitespace().collect::<Vec<_>>();
    words.join(" ").chars().take(600).collect()
}
/// What the phone adds to a result, such as that it waits for a tap.
fn note(reply: &Value) -> String {
    let note = line(reply, "note");
    if note.is_empty() {
        note
    } else {
        format!(" {note}")
    }
}

/// What became of something that opens on the phone. With `waits` another app was in front
/// there: the phone shows a notification, and nothing has happened yet.
fn opened(name: &str, reply: &Value, done: String, then: &str) -> String {
    if reply["waits"] == true {
        format!(
            "Not done yet: {name} shows a notification, and {then} once the person taps it.{}",
            note(reply)
        )
    } else {
        format!("{done}{}", note(reply))
    }
}

/// The names of the phones that the app serves, for the KDE Connect side.
pub(in crate::session) fn names(session: &Session) -> Vec<String> {
    session
        .phones
        .helpers()
        .into_iter()
        .map(|p| p.name)
        .collect()
}
/// The phone that is meant, or `None` when it is not one of the app's.
fn choose(mut phones: Vec<Phone>, wanted: &str, asker: &str) -> Result<Option<Phone>> {
    let wanted = wanted.trim().to_lowercase();
    if wanted.is_empty() {
        if let Some(here) = phones.iter().position(|p| p.id == asker) {
            return Ok(Some(phones.swap_remove(here)));
        }
    } else {
        // A whole name wins over a part of another one.
        if let Some(exact) = phones.iter().position(|p| p.name.to_lowercase() == wanted) {
            return Ok(Some(phones.swap_remove(exact)));
        }
        phones.retain(|p| {
            p.name.to_lowercase().contains(&wanted) || p.model.to_lowercase().contains(&wanted)
        });
    }
    if phones.len() > 1 {
        let names: Vec<_> = phones.iter().map(|p| p.name.as_str()).collect();
        return Err(Fault::failed(format!(
            "{} phones fit: {}. Name one with 'device'.",
            names.len(),
            names.join(", ")
        )));
    }
    Ok(phones.pop())
}

/// Refuses what the phone that is meant would refuse anyway, before anybody is asked to
/// approve it. Whatever else is wrong with the call is left to `run`.
pub(in crate::session) fn ready(
    session: &Session,
    asker: &str,
    tool: &str,
    args: &Value,
) -> Result<()> {
    let Some(kind) = kind(tool) else {
        return Ok(());
    };
    match choose(session.phones.helpers(), said(args, "device"), asker) {
        Ok(Some(phone)) => calls::offered_by(&phone, kind),
        _ => Ok(()),
    }
}
/// Runs one tool on a paired phone. `None` leaves it to KDE Connect. `asker` is the id of
/// the phone that the request came from, or empty.
pub(in crate::session) async fn run(
    session: &Session,
    asker: &str,
    tool: &str,
    args: &Value,
) -> Option<Result<String>> {
    let kind = kind(tool)?;
    match choose(session.phones.helpers(), said(args, "device"), asker) {
        Err(e) => Some(Err(e)),
        Ok(None) => None,
        Ok(Some(phone)) => Some(act(session, &phone, kind, args).await),
    }
}
async fn act(session: &Session, phone: &Phone, kind: &'static str, args: &Value) -> Result<String> {
    let name = &phone.name;
    let ask = |args: Value| session.phones.ask(phone, kind, args);
    Ok(match kind {
        "ring" => {
            ask(json!({})).await?;
            format!("{name} is ringing until somebody presses Stop on it.")
        }
        "notify" => {
            ask(json!({"text":said(args, "message")})).await?;
            format!("Showed it on {name}.")
        }
        "receive" => {
            let (what, item) = parcel(phone, args)?;
            let reply = ask(item).await?;
            format!("Sent {what} to {name}.{}", note(&reply))
        }
        "notifications" => listed(name, &ask(json!({})).await?["notices"]),
        "reply" => {
            let text = said(args, "message");
            if text.is_empty() {
                return Err(Fault::failed("'message' is required"));
            }
            let reply = ask(json!({"id":said(args, "id"),"text":text})).await?;
            let (app, title) = (line(&reply, "app"), line(&reply, "title"));
            format!("Replied to {app} ({title}) through {name}.")
        }
        "sms" | "dial" => {
            let number = said(args, "phone_number");
            if !NUMBER.is_match(number) {
                return Err(Fault::failed("'phone_number' must be a phone number"));
            }
            if kind == "dial" {
                let reply = ask(json!({"number":number})).await?;
                opened(
                    name,
                    &reply,
                    format!(
                        "{name} has {number} ready in its dialer. The person presses the call button."
                    ),
                    &format!("the dialer opens with {number}"),
                )
            } else {
                let text = said(args, "message");
                if text.is_empty() {
                    return Err(Fault::failed("'message' is required"));
                }
                let reply = ask(json!({"number":number,"text":text})).await?;
                format!("Sent the SMS to {number} through {name}.{}", note(&reply))
            }
        }
        "open" => {
            let (url, app) = (said(args, "url"), said(args, "app"));
            if url.is_empty() == app.is_empty() {
                return Err(Fault::failed("give exactly one of 'url' or 'app'"));
            }
            if !url.is_empty() && !url.starts_with("https://") && !url.starts_with("http://") {
                return Err(Fault::failed("'url' must be a web address"));
            }
            let reply = ask(if app.is_empty() {
                json!({"url":url})
            } else {
                json!({"app":app})
            })
            .await?;
            let what = if app.is_empty() { url } else { app };
            opened(
                name,
                &reply,
                format!("Opened {what} on {name}."),
                &format!("{what} opens"),
            )
        }
        "location" => place(name, &ask(json!({"why":said(args, "reason")})).await?)?,
        "photo" => {
            let reply = ask(json!({"why":said(args, "reason")})).await?;
            let path =
                saves::received(session, phone, said(&reply, "upload"), "take_phone_photo").await?;
            format!(
                "Somebody took the photo on {name}. It is saved as {}.",
                path.display()
            )
        }
        "alarm" => alarm(name, args, session, phone).await?,
        "media" => {
            let reply = ask(json!({"action":said(args, "action")})).await?;
            let (title, artist) = (line(&reply, "title"), line(&reply, "artist"));
            let state = if reply["playing"] == true {
                "Playing"
            } else {
                "Paused"
            };
            match (title.is_empty(), artist.is_empty()) {
                (true, _) if said(args, "action") == "now" => {
                    let what = if reply["playing"] == true {
                        "Something"
                    } else {
                        "Nothing"
                    };
                    format!("{what} is playing on {name}.{}", note(&reply))
                }
                (true, _) => format!("Done on {name}.{}", note(&reply)),
                (_, true) => format!("{state} on {name}: {title}."),
                _ => format!("{state} on {name}: {title} by {artist}."),
            }
        }
        _ => {
            let on = args["on"].as_bool().unwrap_or(true);
            ask(json!({"on":on})).await?;
            format!(
                "Do Not Disturb is {} on {name}.",
                if on { "on" } else { "off" }
            )
        }
    })
}
/// What travels to the phone: the words for the assistant and the call's arguments. A file
/// goes by a reference, which lets this phone fetch that version of that file.
fn parcel(phone: &Phone, args: &Value) -> Result<(String, Value)> {
    let (text, location) = (
        args["text"].as_str().unwrap_or_default(),
        said(args, "file_or_url"),
    );
    if text.trim().is_empty() == location.is_empty() {
        return Err(Fault::failed("give exactly one of 'text' or 'file_or_url'"));
    }
    if location.is_empty() {
        return Ok(("the text".into(), json!({"text":text})));
    }
    static SCHEME: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[a-z][a-z0-9+.-]*://").unwrap());
    if SCHEME.is_match(location) {
        if !location.starts_with("https://") && !location.starts_with("http://") {
            return Err(Fault::failed("only web addresses and files can be sent"));
        }
        return Ok((location.into(), json!({"url":location})));
    }
    let path = expand(location);
    if !path.is_file() {
        return Err(Fault::failed(format!("{} is not a file", path.display())));
    }
    let path = attachments::checked_path(&path.to_string_lossy())?;
    let size = path.metadata().map_or(0, |m| m.len());
    if size > MAX_SENT {
        return Err(Fault::failed("a file can be up to 4 GB"));
    }
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let id = shown::issue(&path, &phone.id, Why::Shown)
        .ok_or_else(|| Fault::failed("the file cannot be read"))?;
    Ok((
        path.display().to_string(),
        json!({"file":{"id":id,"name":name,"size":size}}),
    ))
}
async fn alarm(name: &str, args: &Value, session: &Session, phone: &Phone) -> Result<String> {
    static TIME: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^([01]?\d|2[0-3]):[0-5]\d$").unwrap());
    let (time, minutes) = (said(args, "time"), args["minutes"].as_f64());
    let label = said(args, "label");
    let wish = match (time.is_empty(), minutes) {
        (false, None) if TIME.is_match(time) => json!({"time":format!("{time:0>5}"),"label":label}),
        (true, Some(m)) if m > 0. && m <= 24. * 60. => {
            json!({"seconds":(m * 60.).round() as u64,"label":label})
        }
        _ => {
            return Err(Fault::failed(
                "give 'time' as HH:MM for an alarm, or 'minutes' up to 1440 for a timer",
            ));
        }
    };
    let reply = session.phones.ask(phone, "alarm", wish).await?;
    Ok(if time.is_empty() {
        let minutes = &args["minutes"];
        opened(
            name,
            &reply,
            format!("Started a timer for {minutes} minutes on {name}."),
            &format!("the timer for {minutes} minutes starts"),
        )
    } else {
        opened(
            name,
            &reply,
            format!("Set an alarm for {time} on {name}."),
            &format!("the alarm for {time} is set"),
        )
    })
}
fn place(name: &str, reply: &Value) -> Result<String> {
    let number = |key: &str| reply[key].as_f64().filter(|n| n.is_finite());
    let (Some(lat), Some(lon)) = (number("latitude"), number("longitude")) else {
        return Err(Fault::failed(format!("{name} does not know where it is.")));
    };
    let near = number("accuracy").map_or(String::new(), |m| format!(", within {m:.0} m"));
    let when = number("at")
        .and_then(|t| Local.timestamp_opt(t as i64, 0).single())
        .map_or(String::new(), |t| {
            format!(", measured at {}", t.format("%H:%M"))
        });
    Ok(format!(
        "{name} is at latitude {lat:.5}, longitude {lon:.5}{near}{when}. Map: https://www.openstreetmap.org/?mlat={lat:.5}&mlon={lon:.5}#map=17/{lat:.5}/{lon:.5}"
    ))
}
fn listed(name: &str, notices: &Value) -> String {
    let rows: Vec<_> = notices
        .as_array()
        .into_iter()
        .flatten()
        .take(60)
        .map(|n| {
            let (title, text) = (line(n, "title"), line(n, "text"));
            let text = if text.is_empty() {
                text
            } else {
                format!(": {text}")
            };
            let answer = if n["can_reply"] == true {
                " (can reply)"
            } else {
                ""
            };
            format!(
                "[{}] {}: {title}{text}{answer}",
                line(n, "id"),
                line(n, "app")
            )
        })
        .collect();
    if rows.is_empty() {
        format!("{name} shows no notifications from the apps that were picked on it.")
    } else {
        rows.join("\n")
    }
}

/// One line for each phone that the app serves, with its battery when it answers in time.
pub(in crate::session) async fn devices(session: &Session) -> Vec<String> {
    let phones = session.phones.helpers();
    let asked = phones.iter().map(|phone| async move {
        let answer = session
            .phones
            .ask_within(phone, "status", json!({}), BRIEF)
            .await;
        let model = if phone.model.is_empty() {
            "phone"
        } else {
            &phone.model
        };
        match answer {
            Err(e) => format!("{} ({model}): {}", phone.name, e.message),
            Ok(now) => {
                let mut facts = vec!["reachable".to_owned()];
                if let Some(battery) = now["battery"].as_u64() {
                    let charging = if now["charging"] == true {
                        ", charging"
                    } else {
                        ""
                    };
                    facts.push(format!("battery {battery}%{charging}"));
                }
                for (key, what) in [("connection", "on "), ("sound", "ringer ")] {
                    if !said(&now, key).is_empty() {
                        facts.push(format!("{what}{}", line(&now, key)));
                    }
                }
                if now["quiet"] == true {
                    facts.push("Do Not Disturb is on".into());
                }
                format!("{} ({model}): {}", phone.name, facts.join(", "))
            }
        }
    });
    futures_util::future::join_all(asked).await
}

/// The phones that have this switched on, for work that nobody named a phone for.
fn willing(session: &Session, kind: &str) -> Option<Phone> {
    let phones = session.phones.helpers();
    phones
        .into_iter()
        .find(|p| p.offers.get(kind) == Some(&true))
}
/// What the phone's picked apps told since `since`, for "What did I miss?". `args` are
/// those of `recent_notifications`, whose filters count here too.
pub(in crate::session) async fn missed(
    session: &Session,
    since: f64,
    args: &Value,
) -> Option<String> {
    let phone = willing(session, "notifications")?;
    let reply = session
        .phones
        .ask_within(&phone, "notifications", json!({"since":since}), BRIEF)
        .await;
    let notices = match reply {
        Ok(mut reply) => reply["notices"].take(),
        Err(e) => return Some(format!("On {}: not known. {}", phone.name, e.message)),
    };
    let found = matching(&notices, said(args, "app"), said(args, "words"));
    Some(if found.is_empty() {
        format!(
            "On {}: nothing from the apps that were picked there.",
            phone.name
        )
    } else {
        format!("On {}:\n{}", phone.name, listed(&phone.name, &found.into()))
    })
}
fn matching(notices: &Value, app: &str, words: &str) -> Vec<Value> {
    let (app, words) = (app.to_lowercase(), words.to_lowercase());
    let fits = |n: &&Value| {
        let from = said(n, "app").to_lowercase();
        let all = format!("{from} {} {}", said(n, "title"), said(n, "text")).to_lowercase();
        from.contains(&app) && words.split_whitespace().all(|w| all.contains(w))
    };
    notices
        .as_array()
        .into_iter()
        .flatten()
        .filter(fits)
        .cloned()
        .collect()
}
/// What a phone has when this computer is not set up for it: the calendar and contacts.
fn source(tool: &str) -> Option<&'static str> {
    match tool {
        "agenda" => Some("calendar"),
        "find_contact" => Some("contacts"),
        _ => None,
    }
}
/// Whether a phone can stand in for one of the calendar's tools.
pub(in crate::session) fn stands_in(tool: &str) -> bool {
    source(tool).is_some_and(calls::offered)
}
/// Runs `agenda` or `find_contact` on a phone that allows it.
pub(in crate::session) async fn stand_in(
    session: &Session,
    tool: &str,
    args: &Value,
) -> Option<Result<Value>> {
    let kind = source(tool)?;
    let phone = willing(session, kind)?;
    let (wish, list) = if kind == "contacts" {
        (json!({"query":said(args, "words")}), "contacts")
    } else {
        let days = args["days"].as_u64().unwrap_or(1).clamp(1, 62);
        (json!({"start":said(args, "start"),"days":days}), "events")
    };
    let found = session.phones.ask(&phone, kind, wish).await;
    Some(found.map(|mut r| json!({"from":phone.name,list:r[list].take()})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_and_a_list_read_well() {
        let at = place(
            "Phone",
            &json!({"latitude":46.5,"longitude":7.25,"accuracy":12.4}),
        )
        .unwrap();
        assert!(at.starts_with(
            "Phone is at latitude 46.50000, longitude 7.25000, within 12 m. Map: https://"
        ));
        assert!(place("Phone", &json!({"latitude":"x"})).is_err());
        let list = listed(
            "Phone",
            &json!([
                {"id":"a1","app":"Chat","title":"Ana","text":"Lunch?\nToday","can_reply":true},
                {"id":"a2","app":"Mail","title":"News"},
            ]),
        );
        assert_eq!(
            list,
            "[a1] Chat: Ana: Lunch? Today (can reply)\n[a2] Mail: News"
        );
        assert!(listed("Phone", &Value::Null).contains("no notifications"));
    }

    #[test]
    fn what_waits_for_a_tap_is_not_called_done() {
        let told = |reply: Value| {
            opened(
                "Phone",
                &reply,
                "Set an alarm.".into(),
                "the alarm for 07:30 is set",
            )
        };
        assert_eq!(told(json!({"ok":true})), "Set an alarm.");
        let waits = told(json!({"ok":true,"waits":true,"note":"The phone is locked."}));
        assert!(waits.starts_with("Not done yet: Phone shows a notification, and the alarm"));
        assert!(waits.ends_with("The phone is locked."));
    }

    #[test]
    fn the_phone_that_asks_is_the_phone_that_is_meant() {
        let phone = |id: &str, name: &str| {
            let mut phone = Phone::pretend(id);
            phone.name = name.into();
            phone
        };
        let both = || vec![phone("a", "Phone"), phone("b", "Phone 2")];
        let id = |wanted: &str, asker: &str| {
            choose(both(), wanted, asker).map(|p| p.map(|p| p.id).unwrap_or_default())
        };
        assert_eq!(id("", "b").unwrap(), "b");
        assert_eq!(id("phone", "b").unwrap(), "a");
        assert_eq!(id("2", "").unwrap(), "b");
        assert_eq!(id("tablet", "a").unwrap(), "");
        assert!(id("", "").unwrap_err().message.contains("Phone, Phone 2"));
    }

    #[test]
    fn missed_notifications_follow_the_same_filters() {
        let all =
            json!([{"app":"Chat","title":"Ana","text":"Lunch"},{"app":"Mail","title":"Lunch"}]);
        assert_eq!(matching(&all, "", "").len(), 2);
        assert_eq!(matching(&all, "chat", "lunch ana").len(), 1);
        assert!(matching(&all, "chat", "news").is_empty());
    }

    #[test]
    fn only_files_and_web_addresses_travel() {
        let phone = Phone::pretend("parcel");
        let sent = |v: Value| parcel(&phone, &v).map(|p| p.1);
        assert_eq!(sent(json!({"text":"Hi"})).unwrap(), json!({"text":"Hi"}));
        let url = json!({"file_or_url":"https://example.org/a"});
        assert_eq!(sent(url).unwrap()["url"], "https://example.org/a");
        for bad in [
            json!({}),
            json!({"text":"a","file_or_url":"b"}),
            json!({"file_or_url":"intent://x"}),
            json!({"file_or_url":"/nowhere/at/all"}),
            json!({"file_or_url":"/usr"}),
        ] {
            assert!(sent(bad.clone()).is_err(), "{bad}");
        }
    }
}
