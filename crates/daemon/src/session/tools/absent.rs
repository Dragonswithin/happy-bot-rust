//! The assistant's tools that Windows does not have yet, in one place.
//!
//! Each module here stands in for the Linux module of the same name. Its
//! `NAMES` list is empty, so `registry` never offers these tools to a model and
//! the dispatcher never reaches `run`. When a tool is ported, its stand-in goes
//! away. See `session::absent` for the features around the assistant.
use super::{Result, Turn, Value, gate::Assessment};
use crate::session::{Session, absent::later};

/// Tools that work on files, from the chat's project folder.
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
file_tools! { archives conversions git inspect listing }

/// File tools that `gate` judges before a person is asked.
macro_rules! judged_tools {
    ($($name:ident)*) => {$(
        pub(super) mod $name {
            use super::*;
            pub(in crate::session) const NAMES: &[&str] = &[];
            pub(in crate::session) fn assess(_: &str, _: &str, _: &Value) -> Result<Assessment> {
                later()
            }
            pub(in crate::session) async fn run(_: &str, _: &str, _: &Value) -> Result<String> {
                later()
            }
        }
    )*};
}
judged_tools! { files }

pub(super) mod moves {
    use super::*;
    pub(in crate::session) const NAMES: &[&str] = &[];
    pub(in crate::session) fn assess(_: &str, _: &str, _: &Value, _: usize) -> Result<Assessment> {
        later()
    }
    pub(in crate::session) async fn run(_: &str, _: &str, _: &Value) -> Result<String> {
        later()
    }
}
pub(super) mod renames {
    use super::*;
    pub(in crate::session) const NAMES: &[&str] = &[];
    pub(in crate::session) fn assess(_: &str, _: &Value) -> Result<Assessment> {
        later()
    }
    pub(in crate::session) async fn run(_: &str, _: &Value) -> Result<String> {
        later()
    }
}
pub(super) mod trash {
    use super::*;
    pub(in crate::session) const NAMES: &[&str] = &[];
    pub(in crate::session) fn assess(_: &str, _: &Value) -> Result<Assessment> {
        later()
    }
    pub(in crate::session) async fn run(_: &str, _: &str, _: &Value) -> Result<String> {
        later()
    }
}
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
desktop_tools! { defaults phone services updates }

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
pub(super) mod apps {
    use super::*;
    pub(in crate::session) const NAMES: &[&str] = &[];
    pub(in crate::session) async fn run(_: &str, _: &Value, _: &str) -> Result<String> {
        later()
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
pub(super) mod observe {
    use super::{super::Answer, *};
    pub(in crate::session) const NAMES: &[&str] = &[];
    pub(in crate::session) async fn run(_: &str, _: &str, _: &Value) -> Result<Answer> {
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

pub(super) mod shell {
    use super::*;
    pub(in crate::session) const NAMES: &[&str] = &[];
    pub(in crate::session) fn assess(_: &str, _: &str, _: &Value) -> Result<Assessment> {
        later()
    }
    pub(in crate::session) async fn run(_: &mut Turn, _: &str, _: &Value) -> Result<String> {
        later()
    }
}
