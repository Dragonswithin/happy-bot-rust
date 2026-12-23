//! The always-on mode: Happy Bot for one user on a computer that has no desktop.
//!
//! `happy-bot-daemon --foreground --always-on` runs from the computer's start as that
//! user's own service (`scripts/always-on.service`, for a user with lingering). Nobody
//! sits at such a computer and it has no screen, so the session knows the mode and each
//! owner asks `on` where a desktop would be needed:
//!
//! - nothing is started that watches or serves a desktop (`session::serve`);
//! - a paired phone reads `desktop: false` in its status, and a call that needs a screen
//!   or a desktop's services answers `no_desktop` with a sentence (`phone::no_desktop`,
//!   `refuses` for the computer's own clients);
//! - the assistant is not offered the tools that need a desktop (`tools::desktop_only`);
//! - an approval that the asking phone may not give is declined at once, because nobody
//!   can be asked at the computer (`permissions`);
//! - notifications and sounds of this computer are left out, and paired phones are told
//!   instead (`notify`, `sounds`).
//!
//! The mode is chosen once, before the session starts, and never changes while it runs.
//! Without it nothing here has any effect.
use super::api::Fault;
use std::sync::atomic::{AtomicBool, Ordering};

static ON: AtomicBool = AtomicBool::new(false);

/// Chooses the mode for this process. Called once by `session::serve`.
pub(super) fn choose(on: bool) {
    ON.store(on, Ordering::Relaxed);
}
/// Whether this Happy Bot runs without a desktop.
pub(super) fn on() -> bool {
    ON.load(Ordering::Relaxed)
}
/// What something that needs a desktop answers. `so` ends the sentence that begins
/// "This Happy Bot runs without a desktop, so".
pub(super) fn no_desktop(so: &str) -> Fault {
    Fault::new(
        "no_desktop",
        format!("This Happy Bot runs without a desktop, so {so}"),
    )
}
/// The refusal for a call of the computer's own clients that needs a desktop, or nothing
/// for one that works without. Only the always-on mode refuses.
pub(super) fn refuses(path: &str) -> Option<Fault> {
    if !on() {
        return None;
    }
    let so = match path {
        "/open" | "/open/web" | "/project/open" | "/open/browser-focus" => {
            "nothing can be opened on a screen."
        }
        "/app" | "/app/wait" | "/app/show" | "/app/panel-press" | "/panel" | "/shortcuts" => {
            "it has no window and no panel."
        }
        "/context"
        | "/context/app"
        | "/context/screenshot"
        | "/context/screenshot/edit"
        | "/screenshot"
        | "/selection"
        | "/selection/rewrite"
        | "/selection/replace" => "there is no window to look at.",
        "/typing" | "/typing/allow" => "there is no application to type into.",
        "/quick-settings" | "/quick-settings/session" => "it has no quick controls.",
        "/wallpapers/set" | "/pictures/wallpaper" | "/pictures/copy" => {
            "it has no wallpaper and no clipboard."
        }
        "/sound/preview" | "/sound/play" | "/speech/read" | "/speech/sample" | "/voice/listen"
        | "/voice/hands-free" => "it neither plays sound nor listens at this computer.",
        _ => return None,
    };
    Some(no_desktop(so))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_refusal_is_one_plain_sentence() {
        let fault = no_desktop("it has no clipboard.");
        assert_eq!(fault.code, "no_desktop");
        assert_eq!(
            fault.message,
            "This Happy Bot runs without a desktop, so it has no clipboard."
        );
        // Without the mode nothing is refused.
        assert!(!on());
        assert!(refuses("/open").is_none());
    }
}
