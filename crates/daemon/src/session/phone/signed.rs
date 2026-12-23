//! Dangerous actions outside a chat, such as shutting down or unlocking a door.
//!
//! A phone may do one of them only with the right to approve dangerous actions and after
//! a fingerprint, face or PIN check, exactly as in a chat (`confirm`). The first call
//! changes nothing and answers with `confirm`: the text to show and a challenge. The same
//! call with the challenge and the signature does it. A challenge belongs to one phone
//! and one exact action, works once and expires after two minutes. It lives in memory.
use super::{
    super::api::{Fault, Result},
    confirm,
    routes::{Call, not_allowed},
    store::{Phone, Pin},
};
use serde_json::{Value, json};
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

const VALID: Duration = Duration::from_secs(120);
/// More open questions than a person could mean.
const MAX_OPEN: usize = 16;

struct Open {
    phone: String,
    pin: Pin,
    action: Value,
    event: Value,
    until: Instant,
}
static OPEN: Mutex<Vec<Open>> = Mutex::new(vec![]);

/// Answers with a question for the phone, or with nothing once this exact action was
/// confirmed on it. `action` says what will be done, `summary` and `detail` what the
/// person reads.
pub(super) fn needed(
    phone: &Phone,
    call: &Call,
    action: Value,
    summary: &str,
    detail: &str,
) -> Result<Option<Value>> {
    if !phone.permissions.danger {
        return Err(not_allowed("Approve dangerous actions"));
    }
    let challenge = call.arg("challenge");
    let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    open.retain(|o| o.until > Instant::now());
    if challenge.is_empty() {
        let event = json!({"summary":summary,"detail":detail,
            "challenge":super::files::random_id()?,"expires":super::files::now() + VALID.as_secs_f64()});
        while open.len() >= MAX_OPEN {
            open.remove(0);
        }
        open.push(Open {
            phone: phone.id.clone(),
            pin: phone.pin,
            action,
            event: event.clone(),
            until: Instant::now() + VALID,
        });
        return Ok(Some(json!({"ok":true,"confirm":event})));
    }
    // Used up by the first try, right or wrong.
    let asked = open
        .iter()
        .position(|o| {
            o.phone == phone.id && o.pin == phone.pin && o.event["challenge"] == challenge
        })
        .map(|place| open.remove(place))
        .filter(|o| o.action == action)
        .ok_or_else(|| {
            Fault::new(
                "not_confirmed",
                "That question is no longer open. Try again.",
            )
        })?;
    confirm::check(
        phone,
        challenge,
        "allow",
        &confirm::shown(&asked.event),
        call.arg("signature"),
    )?;
    Ok(None)
}
