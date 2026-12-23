//! The assistant's tools that Windows does not have yet, in one place.
//!
//! Each module here stands in for the Linux module of the same name. Its
//! `NAMES` list is empty, so `registry` never offers these tools to a model and
//! the dispatcher never reaches `run`. When a tool is ported, its stand-in goes
//! away. See `session::absent` for the features around the assistant.
use super::{Result, Turn, Value};
use crate::session::{Session, absent::later};

/// Tools that work on files, from the chat's project folder.
#[cfg(not(feature = "commands"))]
macro_rules! file_tools {
    ($($name:ident)*) => {$(
        pub(super) mod $name {
            use super::*;
            pub(in crate::session) const NAMES: &[&str] = &[];
            pub(in crate::session) async fn run(_: &str, _: &str, _: &Value) -> Result<String> {
                later()
            }
        }
    )*};
}
// It comes together with the protection, like the commands below.
#[cfg(not(feature = "commands"))]
file_tools! { git }

/// Tools that act on the desktop or ask it something.
macro_rules! desktop_tools {
    ($($name:ident)*) => {$(
        pub(super) mod $name {
            use super::*;
            pub(in crate::session) const NAMES: &[&str] = &[];
            pub(in crate::session) async fn run(_: &str, _: &Value) -> Result<String> {
                later()
            }
        }
    )*};
}
desktop_tools! { defaults services updates }

/// The user's phone, through its own app or KDE Connect.
pub(super) mod phone {
    use super::*;
    pub(in crate::session) fn owns(_: &str) -> bool {
        false
    }
    pub(in crate::session) fn offered(_: &str) -> bool {
        false
    }
    pub(in crate::session) fn app_only(_: &str) -> bool {
        false
    }
    pub(in crate::session) fn only_looks(_: &str, _: &Value) -> bool {
        false
    }
    pub(in crate::session) fn ready(_: &Session, _: &str, _: &str, _: &Value) -> Result<()> {
        Ok(())
    }
    pub(in crate::session) async fn run(
        _: &Session,
        _: &str,
        _: &str,
        _: &Value,
    ) -> Result<String> {
        later()
    }
}

pub(super) mod visibility {
    use super::*;
    pub(in crate::session) const NAMES: &[&str] = &[];
    pub(in crate::session) async fn run(_: &str, _: &Value) -> Result<String> {
        later()
    }
    pub(in crate::session) fn after_turn() -> bool {
        false
    }
}
pub(super) mod software {
    use super::*;
    pub(in crate::session) const NAMES: &[&str] = &[];
    pub(in crate::session) struct Reply {
        pub text: String,
        pub shown: String,
    }
    pub(in crate::session) async fn search(_: &Value) -> Result<Reply> {
        later()
    }
}
/// The tools of other programs' windows.
pub(super) mod gui {
    pub(in crate::session) async fn window_controls(_: &str) -> String {
        String::new()
    }
}
pub(super) mod desktop {
    use super::*;
    pub(in crate::session) fn owns(_: &str) -> bool {
        false
    }
    pub(in crate::session) fn offered(_: &str) -> bool {
        false
    }
    pub(in crate::session) async fn classify(_: &str, _: &Value) -> Option<&'static str> {
        None
    }
    pub(in crate::session) async fn run(_: &Session, _: &str, _: &Value) -> Result<String> {
        later()
    }
}

/// Commands and programs. They come only together with their protection.
macro_rules! programs {
    ($($name:ident)*) => {$(
        pub(super) mod $name {
            use super::*;
            pub(in crate::session) const NAMES: &[&str] = &[];
            pub(in crate::session) async fn run(_: &Turn, _: &str, _: &Value) -> Result<String> {
                later()
            }
        }
    )*};
}
programs! { developer }

/// Until the protection has passed on the test machine (docs/WINDOWS.md).
#[cfg(not(feature = "commands"))]
pub(super) mod shell {
    use super::{super::gate::Assessment, *};
    pub(in crate::session) const NAMES: &[&str] = &[];
    pub(in crate::session) fn assess(_: &str, _: &str, _: &Value) -> Result<Assessment> {
        later()
    }
    pub(in crate::session) async fn run(_: &mut Turn, _: &str, _: &Value) -> Result<String> {
        later()
    }
}
