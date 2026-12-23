//! What Happy Bot cannot do on Windows yet, in one place.
//!
//! Each module here stands in for the Linux module of the same name, so shared
//! code calls the same functions on both systems. A request a person made gets
//! `later()`, which says so in plain words. A lookup that only adds something
//! to an answer finds nothing. No tool of these modules is offered to a model.
//!
//! `services` holds the programs that Happy Bot would run in the background.
//!
//! When a feature is ported, its stand-in goes away: either the original
//! becomes shared or it gets a Windows module of its own.
mod services;
use super::api::{Fault, Input, Result};
use serde_json::Value;
pub(super) use services::*;

/// What the app leaves out, by id: setup steps (FirstRunSetup.qml), start tiles
/// (AssistantWelcome.qml) and groups of tools (SetupBehavior.qml). The last six
/// are parts of pages: the terminal, tool programs, plugins, text in PDF files and
/// pictures, and servers that Happy Bot runs itself. `/health` reports `missing`.
const MISSING: &[&str] = &[
    "storage",
    "voice",
    "speech",
    "library",
    "photos",
    "pictures",
    "office",
    "quick",
    "system",
    "help",
    "fix",
    "phone",
    "windows",
    "gui",
    "notifications",
    "browser",
    "shell",
    "terminal",
    "programs",
    "plugins",
    "scans",
    "own_home",
    "own_calendar",
];

/// `MISSING` without what this build and this Windows do offer.
pub(super) fn missing() -> Vec<&'static str> {
    // Both need the isolation that `commands_offered` asks for.
    let commands = super::tools::commands_offered();
    MISSING
        .iter()
        .copied()
        .filter(|id| !(commands && matches!(*id, "shell" | "programs")))
        .collect()
}

pub(super) fn later<T>() -> Result<T> {
    Err(Fault::new(
        "unavailable",
        "This is not available on Windows yet.",
    ))
}

/// Volume, brightness, media, radios and the color scheme. Notifications can be
/// shown and changes to files undone. Nothing else is recorded here.
pub(super) mod controls {
    use super::{
        super::{Session, notify, tools, undo},
        *,
    };
    pub(in crate::session) const NAMES: &[&str] = &["send_notification", "undo_change"];
    /// Asked for every tool. None of those that this module would judge exist.
    pub(in crate::session) fn danger(_: &str, _: &Value) -> bool {
        false
    }
    pub(in crate::session) fn row(_: &str) -> Option<Value> {
        None
    }
    pub(in crate::session) async fn activate(_: &Session, _: &str) -> Option<Result> {
        None
    }
    pub(in crate::session) async fn route(_: &Session, _: &Input) -> Result {
        later()
    }
    pub(in crate::session) async fn run(s: &Session, name: &str, a: &Value) -> Result<String> {
        if name == "send_notification" {
            let title = a["title"]
                .as_str()
                .ok_or_else(|| Fault::invalid("Enter a title."))?;
            notify::show(title, a["body"].as_str().unwrap_or(""), false).await?;
            return Ok("Notification shown.".into());
        }
        let entry = undo::target(a["id"].as_str().unwrap_or(""))?;
        match tools::reversal::undo(s, &entry).await {
            Some(result) => result,
            None => Err(Fault::invalid("That change cannot be undone here.")),
        }
    }
}

/// Actions of other applications, and the tool programs they bring along.
pub(super) mod app_actions {
    use super::{super::Session, *};
    pub(in crate::session) async fn route(_: &Session, _: &Input) -> Result {
        later()
    }
}
/// Paired phones. Nothing listens for them on Windows.
pub(super) mod phone {
    use super::{
        super::{
            Session,
            attachments::Files,
            turns::{Client, Running},
        },
        *,
    };
    use std::sync::Arc;
    #[derive(Default)]
    pub(in crate::session) struct Hub;
    impl Hub {
        pub fn check(&self) -> Option<(bool, String, String)> {
            None
        }
        pub fn check_relay(&self) -> Option<(bool, String, String)> {
            None
        }
        pub fn may(&self, _: &str, _: &str) -> bool {
            false
        }
        pub fn withdraw(&self, _: &str, _: Option<&str>) {}
    }
    pub(in crate::session) fn ask_here(
        _: &Arc<Session>,
        _: &Value,
        _: &Client,
        _: bool,
    ) -> Option<()> {
        None
    }
    /// Only a paired phone sends files along with a question.
    pub(in crate::session) async fn attached(_: &Session, _: &Client, _: &Value) -> Result<Files> {
        Ok(Files::default())
    }
    pub(in crate::session) fn tell_approval(_: &Session, _: &Value, _: &Running) {}
    pub(in crate::session) fn tell_reminder(_: &Session, _: &str, _: &str, _: &str) {}
    pub(in crate::session) fn tell_result(_: &Session, _: &Running, _: &str, _: &str, _: &Value) {}
    /// What a phone lends to the assistant.
    pub(in crate::session) mod provider {
        use super::*;
        pub(in crate::session) fn stands_in(_: &str) -> bool {
            false
        }
        pub(in crate::session) async fn stand_in(
            _: &Session,
            _: &str,
            _: &Value,
        ) -> Option<Result<Value>> {
            None
        }
    }
    pub(in crate::session) mod desk {
        use super::*;
        pub(in crate::session) async fn route(_: &Session, _: &Input) -> Result {
            later()
        }
    }
}
/// Bookmarks and visited pages of the browsers.
pub(super) mod browsers {
    use super::{super::Session, *};
    pub(in crate::session) fn find(_: &Session, _: &str, _: f64) -> Vec<Value> {
        Vec::new()
    }
    pub(in crate::session) fn frequent(_: &Session, _: f64) -> Vec<Value> {
        Vec::new()
    }
    pub(in crate::session) fn icons(_: &mut [Value]) {}
    pub(in crate::session) fn forget() {}
    pub(in crate::session) fn snapshot<T>(
        _: &std::path::Path,
        _: impl FnOnce(&rusqlite::Connection) -> rusqlite::Result<T>,
    ) -> Option<T> {
        None
    }
    pub(in crate::session) fn marked() -> Vec<(String, String, &'static str)> {
        Vec::new()
    }
}

/// The current window and the text selected in it.
pub(super) mod desktop_context {
    use super::{super::Session, *};
    pub(in crate::session) async fn route(_: &Session, _: &Input) -> Result {
        later()
    }
    pub(in crate::session) async fn selected_text() -> String {
        String::new()
    }
}
pub(super) mod selection {
    use super::{super::Session, *};
    pub(in crate::session) async fn capture() {}
    pub(in crate::session) async fn route(_: &Session, _: &Input) -> Result {
        later()
    }
}
pub(super) mod typing {
    use super::*;
    pub(in crate::session) async fn route(_: &Input) -> Result {
        later()
    }
}
pub(super) mod screenshots {
    use super::{super::Session, *};
    use happy_bot_core::schema::Config;
    use std::path::PathBuf;
    pub(in crate::session) fn context_models(_: &Config, _: bool) -> Vec<String> {
        Vec::new()
    }
    pub(in crate::session) fn preview_path(_: &str) -> Option<PathBuf> {
        None
    }
    pub(in crate::session) fn take_pending(_: &str) -> Option<PathBuf> {
        None
    }
    pub(in crate::session) async fn route(_: &Session, _: &Input) -> Result {
        later()
    }
}

/// The chat engine on this computer and its tuning.
pub(super) mod engine {
    use super::{super::Session, *};
    /// No local model fits, because none can be installed here yet.
    pub(in crate::session) fn available() -> f64 {
        0.
    }
    pub(in crate::session) async fn route(_: &Session, _: &Input) -> Result {
        later()
    }
    pub(in crate::session) mod tuning {
        use super::*;
        use std::sync::Arc;
        pub(in crate::session) fn route(_: Arc<Session>, _: &Input) -> Result {
            later()
        }
    }
}

/// The offline library.
pub(super) mod library {
    use super::{super::Session, *};
    use happy_bot_core::schema::{Config, Library};
    use std::sync::Arc;
    pub(in crate::session) fn prompt_archives(_: &Library) -> Vec<(String, String)> {
        Vec::new()
    }
    pub(in crate::session) fn saved(_: &Config) -> std::result::Result<(), String> {
        Ok(())
    }
    pub(in crate::session) async fn route(_: Arc<Session>, _: &Input) -> Result {
        later()
    }
}

pub(super) mod photos {
    use super::{super::Session, *};
    use happy_bot_core::schema::{Config, Model};
    use std::sync::Arc;
    pub(in crate::session) const NAMES: &[&str] = &[];
    pub(in crate::session) fn offered(_: &Config, _: &Model, _: &str) -> bool {
        false
    }
    pub(in crate::session) fn describe(_: &Config, _: &mut String, _: &mut Value) {}
    pub(in crate::session) fn follow(_: &Session, _: bool) {}
    pub(in crate::session) fn remembered(_: &str) -> Option<Value> {
        None
    }
    pub(in crate::session) async fn preview(_: &Config, _: &str) -> Result<Vec<u8>> {
        later()
    }
    pub(in crate::session) async fn route(_: Arc<Session>, _: &Input) -> Result {
        later()
    }
    pub(in crate::session) async fn command(_: &Input) -> Result {
        later()
    }
    pub(in crate::session) async fn run(_: &Session, _: &Value) -> Result<(String, Option<Value>)> {
        later()
    }
}

/// Pictures a model makes.
pub(super) mod pictures {
    /// Saved pictures, which the conversation list shows too.
    pub(in crate::session) mod sessions {
        use super::*;
        pub(in crate::session) fn summaries() -> Vec<Value> {
            Vec::new()
        }
        pub(in crate::session) fn delete(_: &str) -> Result<bool> {
            Ok(false)
        }
        pub(in crate::session) fn set_pinned(_: &str, _: bool) -> bool {
            false
        }
        pub(in crate::session) fn delete_all() -> Result<usize> {
            Ok(0)
        }
        pub(in crate::session) fn prune(_: u64) -> Result<()> {
            Ok(())
        }
    }
    use super::{super::Session, *};
    use happy_bot_core::schema::Config;
    use std::sync::Arc;
    pub(in crate::session) fn offered(_: &Config) -> bool {
        false
    }
    pub(in crate::session) fn description(_: &Config) -> String {
        String::new()
    }
    pub(in crate::session) fn working() -> bool {
        false
    }
    pub(in crate::session) async fn tool(
        _: &Session,
        _: &Value,
        _: bool,
    ) -> Result<(String, Value)> {
        later()
    }
    pub(in crate::session) async fn route(_: Arc<Session>, _: &Input) -> Result {
        later()
    }
}
pub(super) mod wallpapers {
    use super::{super::Session, *};
    pub(in crate::session) async fn choices(
        _: &Session,
        _: &Value,
    ) -> Result<(String, Option<Value>)> {
        later()
    }
    pub(in crate::session) async fn set(_: &Value) -> Result<String> {
        later()
    }
    pub(in crate::session) async fn route(_: &Session, _: &Input) -> Result {
        later()
    }
}

/// Reading aloud, dictation and the wake word.
pub(super) mod speech {
    use super::{super::Session, *};
    use axum::{body::Body, http::Response};
    use std::sync::Arc;
    pub(in crate::session) fn close() {}
    pub(in crate::session) fn local_dictation() -> bool {
        false
    }
    pub(in crate::session) fn settings_saved() {}
    pub(in crate::session) async fn route(_: Arc<Session>, _: Input) -> Response<Body> {
        later::<()>().unwrap_err().response()
    }
}

/// Another program's window, for the note about where the user was.
pub(super) mod kwin {
    use super::*;
    pub(in crate::session) async fn describe_window(_: &str) -> Result {
        later()
    }
}
/// Sensors, programs and the mascot's reactions to them.
pub(super) mod system {
    use super::{super::Session, *};
    use std::sync::Arc;
    #[derive(Default)]
    pub(in crate::session) struct Monitor {
        pub(in crate::session) icon: super::super::icon::Activity,
        pub(in crate::session) nudges: tokio::sync::Notify,
    }
    pub(in crate::session) async fn route(_: Arc<Session>, _: Input) -> Result {
        later()
    }
    pub(in crate::session) mod readings {
        use super::*;
        pub(in crate::session) async fn graphics() -> Vec<Value> {
            Vec::new()
        }
    }
}

/// Displays, sound devices, network, printers and desktop settings.
pub(super) mod system_tools {
    use super::{super::assistant::Turn, *};
    pub(in crate::session) const NAMES: &[&str] = &[];
    pub(in crate::session) async fn run(_: &mut Turn, _: &str, _: &Value) -> Result<String> {
        later()
    }
}
