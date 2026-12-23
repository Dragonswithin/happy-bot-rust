//! What a paired phone is told by a Happy Bot that runs without a desktop.
//!
//! The phone app's link contract ("Without a desktop") names what needs a screen or a
//! desktop's services: opening something on the computer, the picture of a window, the
//! clipboard, the quick controls, media, the lock and the notifications that were
//! missed. In the always-on mode (`session::always_on`) `refuse` answers each of these
//! calls with `no_desktop` and a sentence before its owner is asked, so that none fails
//! in a way that nobody understands. The status then says `desktop: false`
//! (`routes::status`). Every other call works as always. A typed command is judged by
//! its tool (`controls`, `tools::desktop_only`).
use super::super::{always_on, api::Result};

/// How the sentence ends for a call that needs a desktop, after "This Happy Bot runs
/// without a desktop, so". Nothing for a call that works without one.
fn so(method: &str, parts: &[&str]) -> Option<&'static str> {
    Some(match (method, parts) {
        ("POST", ["open"]) | ("POST", ["conversations", _, "show"]) => {
            "nothing can be opened on its screen."
        }
        (_, ["window"]) => "there is no window to take a picture of.",
        (_, ["clipboard"]) => "it has no clipboard.",
        (_, ["quick"]) => "it has no quick controls.",
        (_, ["media"]) => "it has no players to control.",
        ("GET", ["missed"]) => "it sees no notifications.",
        // The lock, and the buttons that end a desktop session.
        ("POST", ["power"]) => "it has no screen to lock and no desktop session to end.",
        ("POST", ["drawing", "wallpaper"]) => "it has no wallpaper.",
        _ => return None,
    })
}
/// Refuses a call that needs a desktop while there is none.
pub(super) fn refuse(method: &str, parts: &[&str]) -> Result<()> {
    match so(method, parts).filter(|_| always_on::on()) {
        Some(so) => Err(always_on::no_desktop(so)),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_contract_names_needs_a_desktop_and_the_rest_does_not() {
        for (method, path) in [
            ("POST", "open"),
            ("POST", "conversations/abcd1234/show"),
            ("GET", "window"),
            ("POST", "window"),
            ("GET", "clipboard"),
            ("POST", "clipboard"),
            ("GET", "quick"),
            ("POST", "quick"),
            ("GET", "media"),
            ("POST", "media"),
            ("GET", "missed"),
            ("POST", "power"),
            ("POST", "drawing/wallpaper"),
        ] {
            let parts: Vec<&str> = path.split('/').collect();
            assert!(so(method, &parts).is_some(), "{method} {path}");
        }
        for (method, path) in [
            ("GET", "status"),
            ("GET", "search"),
            ("POST", "ask"),
            ("GET", "conversations"),
            ("GET", "conversations/abcd1234"),
            ("POST", "conversations/handover"),
            ("POST", "conversations/abcd1234/pin"),
            ("POST", "uploads/file-1/save"),
            ("GET", "files"),
            ("POST", "downloads"),
            ("GET", "tasks"),
            ("POST", "notes"),
            ("POST", "reminders"),
            ("POST", "commands"),
            ("GET", "routines"),
            ("POST", "routines/run"),
            ("POST", "drawing"),
            ("POST", "drawing/save"),
            ("GET", "pictures/abcd"),
            ("POST", "tools"),
            ("GET", "calls"),
            ("POST", "notify"),
            ("GET", "system"),
            ("GET", "history"),
            ("POST", "history/undo"),
        ] {
            let parts: Vec<&str> = path.split('/').collect();
            assert!(so(method, &parts).is_none(), "{method} {path}");
        }
        // Without the mode nothing is refused.
        assert!(refuse("POST", &["open"]).is_ok());
    }
}
