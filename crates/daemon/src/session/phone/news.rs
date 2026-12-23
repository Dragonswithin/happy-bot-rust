//! What Happy Bot tells the phones, in words: finished turns, waiting approvals and
//! the mascot's nudges. `outbox` keeps and delivers it.
use super::{
    super::{Session, turns::Running},
    News,
};
use serde_json::{Value, json};

/// Someone at the computer usually answers sooner than this.
const AT_THE_COMPUTER: f64 = 30.;

/// The mascot's nudges, in the words of the desktop.
pub(in crate::session) fn nudge(kind: &str) -> News {
    let (title, text) = match kind {
        "battery" => ("Battery is low", "Plug the computer in soon."),
        "disk" => (
            "The disk is almost full",
            "Free some space on the computer.",
        ),
        "restart" => (
            "A restart is waiting",
            "Restart the computer to finish an update.",
        ),
        _ => (
            "Updates are ready",
            "Software updates are waiting on the computer.",
        ),
    };
    News {
        kind: "nudge",
        title: title.into(),
        text: text.into(),
        ..Default::default()
    }
}
/// A reminder or an alarm that is due.
pub(in crate::session) fn tell_reminder(session: &Session, kind: &str, title: &str, text: &str) {
    session.phones.tell(News {
        kind: if kind == "alarm" { "alarm" } else { "reminder" },
        title: title.into(),
        text: text.into(),
        ..Default::default()
    });
}
/// An approval that a phone may answer: at once to the phone that asked, and after a
/// while to the others, in case nobody is at the computer.
pub(in crate::session) fn tell_approval(session: &Session, event: &Value, turn: &Running) {
    let risk = event["risk"].as_str().unwrap_or_default();
    let Ok(book) = session.phones.book() else {
        return;
    };
    for phone in &book.phones {
        let own = turn.client.key() == phone.id;
        if !session.phones.may(&phone.id, risk) || !turn.visible_to(&super::chat::client(phone)) {
            continue;
        }
        session.phones.tell(News {
            kind: "approval",
            title: "Happy Bot asks for your approval".into(),
            text: event["summary"].as_str().unwrap_or_default().into(),
            data: json!({"approval":event["id"],"turn":turn.id,"risk":risk,"conversation_id":turn.conversation()}),
            delay: if own { 0. } else { AT_THE_COMPUTER },
            private: turn.temporary(),
            only: Some(phone.id.clone()),
        });
    }
}
/// The end of a phone's turn, or of a routine for every phone.
pub(in crate::session) fn tell_result(
    session: &Session,
    turn: &Running,
    request: &str,
    reply: &str,
    end: &Value,
) {
    let phone = turn.client.phone().map(|_| turn.client.key().to_owned());
    // Whoever pressed Stop knows, and a deleted chat stays deleted.
    let stopped = end["stop"] == "cancelled" && turn.stopped_by().as_ref() == Some(&turn.client);
    if stopped || turn.discarded() {
        return;
    }
    let failed = end["type"] == "error";
    let text = if failed || reply.is_empty() {
        end["message"]
            .as_str()
            .unwrap_or("The request ended without an answer.")
    } else {
        reply
    };
    let routine = session
        .settings()
        .value
        .routines
        .iter()
        .find(|(_, r)| r.request.trim() == request.trim())
        .map(|(name, _)| name.clone());
    let (kind, title) = match (&phone, routine) {
        // A question from the desktop's own launcher is answered there.
        (None, None) => return,
        (Some(_), _) if failed => ("answer", "Your request did not finish".into()),
        (Some(_), _) => ("answer", turn.title()),
        (None, Some(name)) if name.starts_with("Morning briefing") => ("briefing", name),
        (None, Some(name)) => ("routine", name),
    };
    session.phones.tell(News {
        kind,
        title: if turn.temporary() {
            "Your answer is ready".into()
        } else {
            title
        },
        text: text.into(),
        data: json!({"turn":turn.id,"conversation_id":turn.conversation()}),
        delay: 0.,
        private: turn.temporary(),
        only: phone,
    });
}
