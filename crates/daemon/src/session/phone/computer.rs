//! The calls with which a phone sees and controls the computer itself, each with the
//! permission it needs. `routes` hands over what is not about chats, files or voice.
//!
//! `look` covers what the computer is doing. What people wrote or are told (notifications,
//! mail, calendar, contacts, facts, the clipboard, the history) needs `chat`, like conversations.
//! Changes need `approve`, and `danger` ones a signature as well (`signed`).
use super::{
    super::{
        Session,
        api::{self, Fault, Result},
    },
    direct, drawing, finds, glance, house, people, remote,
    routes::{Call, allowed},
    store::Phone,
    window,
};
use serde_json::json;
use std::sync::Arc;

pub(super) async fn answer(
    session: &Arc<Session>,
    phone: &Phone,
    method: &str,
    parts: &[&str],
    call: &Call,
) -> Result {
    let may = phone.permissions;
    let personal = || allowed(may.chat, "Chat");
    let change = || allowed(may.approve, "Approve changes");
    match (method, parts) {
        ("GET", ["find", kind]) => finds::find(session, phone, kind, call).await,
        ("GET", ["library"]) => finds::article(session, call).await,
        ("GET", ["drawing"]) => {
            personal()?;
            Ok(drawing::state(session, phone))
        }
        ("GET", ["drawing", "sessions", id]) => {
            personal()?;
            drawing::session(phone, id).await
        }
        // One text each time, because the person tapped. Nothing is kept in step.
        ("GET", ["clipboard"]) => {
            personal()?;
            let text = direct::clipboard(session, phone).await?;
            Ok(json!({"ok":true,"text":text}))
        }
        ("POST", ["clipboard"]) => {
            change()?;
            direct::once(session, phone, call, async {
                direct::fill_clipboard(session, phone, call.arg("text")).await?;
                Ok(api::ok())
            })
            .await
        }
        ("GET", ["window"]) => {
            personal()?;
            window::front(session).await
        }
        ("POST", ["window"]) => {
            personal()?;
            change()?;
            window::take(session, phone, call).await
        }
        ("POST", ["drawing"]) => {
            change()?;
            drawing::start(session, phone, call).await
        }
        ("POST", ["drawing", action]) => {
            change()?;
            drawing::act(session, phone, action, call).await
        }
        ("GET", ["system"]) => glance::system(session).await,
        ("GET", ["programs"]) => glance::programs(session, call).await,
        ("GET", ["work"]) => glance::work(session).await,
        ("GET", ["check"]) => glance::check(session).await,
        ("GET", ["spending"]) => glance::spending(session).await,
        ("GET", ["media"]) => remote::playing(phone).await,
        ("GET", ["home"]) => house::devices(session).await,
        ("GET", ["missed"]) => {
            personal()?;
            Ok(glance::missed(call))
        }
        ("GET", ["history"]) => {
            personal()?;
            glance::history().await
        }
        ("GET", ["calendar"]) => {
            personal()?;
            people::agenda(session, call).await
        }
        ("GET", ["contacts"]) => {
            personal()?;
            people::contacts(session, call).await
        }
        ("GET", ["mail"]) => {
            personal()?;
            people::unread(session).await
        }
        ("GET", ["facts"]) => {
            personal()?;
            Ok(people::facts(session))
        }
        ("GET", ["routines"]) => {
            personal()?;
            Ok(house::list(session))
        }
        ("POST", ["routines", "run"]) => {
            personal()?;
            house::run(session, phone, call).await
        }
        ("POST", ["find", "recent", "remove"]) => {
            personal()?;
            change()?;
            finds::forget(session, call).await
        }
        ("POST", ["programs", "stop"]) => {
            change()?;
            glance::stop(phone, call).await
        }
        ("POST", ["history", "undo"]) => {
            change()?;
            glance::take_back(session, phone, call).await
        }
        ("POST", ["media"]) => {
            change()?;
            remote::press(session, phone, call).await
        }
        ("POST", ["power"]) => {
            change()?;
            remote::power(session, phone, call).await
        }
        ("POST", ["home"]) => {
            change()?;
            house::press(session, phone, call).await
        }
        ("POST", ["routines"]) => {
            change()?;
            house::change(session, phone, call).await
        }
        ("POST", ["calendar"]) => {
            change()?;
            people::change_event(session, phone, call).await
        }
        ("POST", ["facts"]) => {
            change()?;
            people::change_fact(session, phone, call).await
        }
        _ => Err(Fault::new("unknown", "unknown endpoint")),
    }
}
