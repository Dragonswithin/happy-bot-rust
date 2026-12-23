//! Phone access as the computer's own clients see it: Settings and `happy-bot phone`.
//!
//! These routes sit behind the session token on loopback. `GET /phones` describes the
//! switch, the listener, the paired phones and an open pairing. Its `revision` feeds
//! `GET /phones/wait`, a long poll, so that a page shows a phone's request at once. The
//! daemon never changes a firewall; `firewall` holds commands for the person to run.
//! `GET /phones/chat` is the code that continues a chat on a phone.
//! `POST /phones/relay` and `/phones/address` answer with `test`, the steps they tried.
use super::{
    super::{
        Session,
        api::{self, Fault, Input, Result},
        store as files,
    },
    Hub, Stage, Status, addresses, away, computer_name, lock,
    pairing::Pairing,
    store,
};
use qrcodegen::{QrCode, QrCodeEcc};
use serde_json::{Value, json};
use std::time::Duration;

fn uri(hub: &Hub, code: &str, port: u16, hosts: &[String]) -> Result<String> {
    let pin = hub.identity()?.pin.text();
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    query
        .append_pair("v", "1")
        .append_pair("k", &pin)
        .append_pair("c", code)
        .append_pair("p", &port.to_string());
    for host in hosts {
        query.append_pair("a", host);
    }
    query.append_pair("n", &computer_name());
    // The contract uses %20, which every URI parser reads the same way.
    Ok(format!(
        "happybot://pair?{}",
        query.finish().replace('+', "%20")
    ))
}
/// One string of `0` and `1` per row, without the quiet border.
fn picture(text: &str) -> Result<Vec<String>> {
    let code = QrCode::encode_text(text, QrCodeEcc::Medium)
        .map_err(|_| Fault::failed("Could not draw the pairing code."))?;
    Ok((0..code.size())
        .map(|y| {
            (0..code.size())
                .map(|x| if code.get_module(x, y) { '1' } else { '0' })
                .collect()
        })
        .collect())
}
fn pairing_view(hub: &Hub, port: u16, hosts: &[String]) -> Result {
    let held = lock(&hub.pairing);
    let Some(pairing) = held.as_ref() else {
        return Ok(Value::Null);
    };
    if pairing.expired() {
        return Ok(json!({"state":"expired"}));
    }
    let left = pairing.left();
    Ok(match &pairing.stage {
        Stage::Open => {
            let uri = uri(hub, &pairing.code, port, hosts)?;
            let code = format!("{}-{}", &pairing.code[..4], &pairing.code[4..]);
            json!({"state":"open","code":code,"qr":picture(&uri)?,"uri":uri,"seconds":left})
        }
        Stage::Waiting(c) => {
            json!({"state":"waiting","name":c.name,"model":c.model,"words":c.words,"seconds":left})
        }
        Stage::Trial(c, _) => json!({"state":"testing","name":c.name,"seconds":left}),
        Stage::Declined(_) => json!({"state":"declined"}),
        Stage::Done(pin) => json!({"state":"done","id":pin.short()}),
    })
}
/// Commands that let phones in, for the firewall this computer runs.
fn firewall(port: u16) -> Value {
    let on = |name: &str| {
        std::fs::read_to_string(format!(
            "/sys/fs/cgroup/system.slice/{name}.service/cgroup.events"
        ))
        .is_ok_and(|t| t.contains("populated 1"))
    };
    let ufw = std::fs::read_to_string("/etc/ufw/ufw.conf")
        .is_ok_and(|t| t.lines().any(|l| l.trim() == "ENABLED=yes"));
    if ufw {
        json!({"name":"UFW","command":format!("sudo ufw allow {port}/tcp comment 'Happy Bot phones'")})
    } else if on("firewalld") {
        json!({"name":"firewalld","command":format!("sudo firewall-cmd --permanent --add-port={port}/tcp && sudo firewall-cmd --reload")})
    } else {
        Value::Null
    }
}
async fn view(s: &Session) -> Result {
    let hub = &s.phones;
    let revision = *hub.changes.borrow();
    let book = hub.book()?;
    let hosts = if book.enabled {
        addresses().await
    } else {
        vec![]
    };
    let status = lock(&hub.status).clone();
    let (state, problem) = match &status {
        Status::Off => ("off", ""),
        Status::Paused => ("paused", ""),
        Status::Listening(_) => ("on", ""),
        Status::Failed(why) => ("failed", why.as_str()),
    };
    let port = match status {
        Status::Listening(port) => port,
        _ => book.port,
    };
    let connected = lock(&hub.connected).clone();
    let phones: Vec<_> = book
        .phones
        .iter()
        .map(|p| {
            json!({"id":p.id,"name":p.name,"model":p.model,"added":p.added,"seen":p.seen,"app":p.app,
                "connected":connected.contains_key(&p.pin),"permissions":p.permissions,
                "read_folders":p.read_folders,"write_folders":p.write_folders})
        })
        .collect();
    Ok(
        json!({"ok":true,"revision":revision.to_string(),"enabled":book.enabled,"state":state,
        "problem":problem,"paused_until":book.paused_until,"port":port,"addresses":hosts,
        "computer":computer_name(),"away":away::view(hub),"firewall":firewall(port),"phones":phones,
        "pairing":pairing_view(hub, port, &hosts)?}),
    )
}
async fn wait(s: &Session, seen: &str) -> Result {
    let mut changes = s.phones.changes();
    if changes.borrow_and_update().to_string() == seen {
        let _ = tokio::time::timeout(Duration::from_secs(24), changes.changed()).await;
    }
    view(s).await
}
/// Checks the folders someone chose. One that is already `kept` stays allowed while its
/// drive is away, so that the others can still be changed.
fn folders(value: &Value, kept: &[String]) -> Result<Vec<String>> {
    let list = value
        .as_array()
        .filter(|l| l.len() <= 32)
        .ok_or_else(|| Fault::invalid("Choose up to 32 folders."))?;
    list.iter()
        .map(|item| {
            if let Some(same) = kept.iter().find(|k| item == k.as_str()) {
                return Ok(same.clone());
            }
            let path = super::super::attachments::checked_path(item.as_str().unwrap_or_default())?;
            if !path.is_dir() || path.parent().is_none() {
                return Err(Fault::invalid("Choose a folder, not the whole computer."));
            }
            path.to_str()
                .map(str::to_owned)
                .ok_or_else(|| Fault::invalid("That folder's name cannot be shared."))
        })
        .collect()
}
fn switch(hub: &Hub, r: &Input) -> Result<()> {
    let enabled = r.body.get("enabled").map(|v| {
        v.as_bool()
            .ok_or_else(|| Fault::invalid("Phone access is on or off."))
    });
    let pause = r.body.get("pause_minutes").map(|v| {
        v.as_i64()
            .filter(|n| (-1..=10080).contains(n))
            .ok_or_else(|| Fault::invalid("Pause for up to a week, or -1 until you resume."))
    });
    let port = r.body.get("port").map(|v| {
        v.as_u64()
            .and_then(|n| u16::try_from(n).ok())
            .filter(|n| *n >= 1024)
            .ok_or_else(|| Fault::invalid("Choose a port from 1024 to 65535."))
    });
    let (enabled, pause, port) = (enabled.transpose()?, pause.transpose()?, port.transpose()?);
    if enabled.is_none() && pause.is_none() && port.is_none() {
        return Err(Fault::invalid("Choose what to change."));
    }
    if enabled == Some(false) || pause.is_some_and(|n| n != 0) {
        *lock(&hub.pairing) = None;
    }
    hub.edit(|book| {
        if let Some(on) = enabled {
            book.enabled = on;
            book.paused_until = 0.;
        }
        if let Some(minutes) = pause {
            book.paused_until = match minutes {
                -1 => -1.,
                0 => 0.,
                n => files::now() + n as f64 * 60.,
            };
        }
        if let Some(port) = port {
            book.port = port;
        }
        Ok(())
    })
}
/// `GET /phones/chat?id=`: a code with which a paired phone opens this chat. It holds the
/// computer's fingerprint and the chat's id, and is of no use to any other phone.
async fn carry(s: &Session, id: &str) -> Result {
    if s.phones.book()?.phones.is_empty() {
        return Err(Fault::new(
            "not_configured",
            "Pair a phone first, in Settings under Phones.",
        ));
    }
    let (archive, wanted) = (s.archive.clone(), id.to_owned());
    let chat = api::blocking(move || archive.get(&wanted)).await?;
    if chat.temporary || chat.private_to.is_some() {
        return Err(Fault::invalid(
            "A temporary chat stays on the device that began it.",
        ));
    }
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("v", "1")
        .append_pair("k", &s.phones.identity()?.pin.text())
        .append_pair("i", &chat.id)
        .finish();
    let uri = format!("happybot://chat?{query}");
    Ok(json!({"ok":true,"title":chat.title,"qr":picture(&uri)?,"uri":uri}))
}
pub(in crate::session) async fn route(s: &Session, r: &Input) -> Result {
    let hub = &s.phones;
    match (r.method.as_str(), r.path.as_str()) {
        ("GET", "/phones") => return view(s).await,
        ("GET", "/phones/wait") => return wait(s, r.arg("seen")).await,
        ("GET", "/phones/chat") => return carry(s, r.arg("id")).await,
        ("POST", "/phones") => switch(hub, r)?,
        ("POST", "/phones/relay" | "/phones/address") => {
            // The page shows the steps beside the view, whether or not it was kept.
            let test = if r.path == "/phones/relay" {
                away::set_relay(hub, r.body["code"].as_str()).await?
            } else {
                let anyway = r.body["anyway"] == true;
                away::set_address(hub, r.arg("address"), anyway).await?
            };
            let mut now = view(s).await?;
            now["test"] = test;
            return Ok(now);
        }
        ("POST", "/phones/relay/remove") => away::remove_relay(hub)?,
        ("POST", "/phones/pair") => {
            if !matches!(*lock(&hub.status), Status::Listening(_)) {
                return Err(Fault::new(
                    "disabled",
                    "Turn on phone access before pairing a phone.",
                ));
            }
            *lock(&hub.pairing) = Some(Pairing::open()?);
            hub.changed();
        }
        ("POST", "/phones/pair/answer") => {
            let accept = r.body["accept"]
                .as_bool()
                .ok_or_else(|| Fault::invalid("Accept or decline the phone."))?;
            let mut permissions = store::Permissions::default();
            if let Some(change) = r.body.get("permissions") {
                permissions = permissions.changed(change)?;
            }
            lock(&hub.pairing)
                .as_mut()
                .ok_or_else(|| Fault::missing("No phone is waiting for an answer."))?
                .answer(accept, permissions)?;
            hub.changed();
        }
        ("POST", "/phones/pair/cancel") => {
            *lock(&hub.pairing) = None;
            hub.changed();
        }
        ("POST", "/phones/update") => {
            let name = match r.body.get("name") {
                Some(name) => Some(store::clean_name(name.as_str().unwrap_or_default())?),
                None => None,
            };
            let now = hub.book()?.by_id(r.arg("id"))?.clone();
            let chosen =
                |key: &str, kept: &[String]| r.body.get(key).map(|v| folders(v, kept)).transpose();
            let read = chosen("read_folders", &now.read_folders)?;
            let write = chosen("write_folders", &now.write_folders)?;
            hub.edit(|book| {
                let phone = book.by_id(r.arg("id"))?;
                if let Some(change) = r.body.get("permissions") {
                    phone.permissions = phone.permissions.changed(change)?;
                }
                if let Some(name) = name {
                    phone.name = name;
                }
                if let Some(read) = read {
                    phone.read_folders = read;
                }
                if let Some(write) = write {
                    phone.write_folders = write;
                }
                Ok(())
            })?;
        }
        ("POST", "/phones/remove") => {
            super::remove(s, r.arg("id"))?;
            return Ok(api::ok());
        }
        _ => return Err(Fault::new("unknown", "unknown endpoint")),
    }
    view(s).await
}
