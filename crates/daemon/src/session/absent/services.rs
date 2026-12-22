//! Programs that Happy Bot would install or run in the background.
//!
//! On Linux these are systemd user units, containers and sandboxed tool
//! programs. Windows has none of them yet, so a lookup finds no service and a
//! request to set one up says that it is not available. `stdio` never starts a
//! tool program: without protection nothing may run.
use super::{super::Session, Fault, Input, Result, Value, later};
use serde_json::json;
use std::{path::PathBuf, sync::Arc};

/// The background services Happy Bot manages itself.
pub(in crate::session) mod managed {
    use super::*;
    use tokio::sync::Mutex;
    pub(in crate::session) const CHAT: &str = "chat";
    pub(in crate::session) const WEB: &str = "web";
    pub(in crate::session) static CHAT_LOCK: Mutex<()> = Mutex::const_new(());
    pub(in crate::session) fn chat() -> Option<(String, String)> {
        None
    }
    pub(in crate::session) async fn control(_: &str, _: &str) -> Result<()> {
        later()
    }
    pub(in crate::session) async fn wait(_: &str, _: &str) -> Result<()> {
        later()
    }
    /// No address belongs to a service of ours, so there is nothing to start.
    pub(in crate::session) async fn ensure(_: &str, _: &str) -> Result<()> {
        Ok(())
    }
}

/// Setting up a chat engine and downloading models for it.
pub(in crate::session) mod starter {
    use super::*;
    use std::path::Path;
    pub(in crate::session) fn packages(_: bool) -> Vec<(&'static str, u64, &'static str)> {
        Vec::new()
    }
    pub(in crate::session) fn binary(_: &Path, _: bool) -> Option<PathBuf> {
        None
    }
    pub(in crate::session) async fn configure(_: &Path, _: bool) -> Result<(String, bool)> {
        later()
    }
    pub(in crate::session) async fn route(s: Arc<Session>, r: &Input) -> Result {
        if r.method == "GET" {
            return Ok(s.jobs.status("starter"));
        }
        later()
    }
}

/// Happy Bot's own web search.
pub(in crate::session) mod searxng {
    use super::*;
    pub(in crate::session) fn state() -> Value {
        json!({})
    }
    pub(in crate::session) fn installed() -> bool {
        false
    }
    /// An empty text means that it cannot be set up here.
    pub(in crate::session) async fn describe_download() -> &'static str {
        ""
    }
    pub(in crate::session) async fn set_up(_: &Arc<Session>, _: Option<&str>) -> Result<String> {
        later()
    }
    pub(in crate::session) async fn route(_: &Arc<Session>, _: &str) -> Result {
        later()
    }
}

/// Home Assistant on this computer. One elsewhere can still be connected.
pub(in crate::session) mod home_setup {
    use super::*;
    pub(in crate::session) const MIN_PASSWORD: usize = 8;
    pub(in crate::session) fn folder() -> PathBuf {
        PathBuf::new()
    }
    pub(in crate::session) fn state() -> Value {
        json!({})
    }
    pub(in crate::session) fn port(_: &Value) -> Option<u64> {
        None
    }
    pub(in crate::session) fn url(_: &Value) -> String {
        String::new()
    }
    pub(in crate::session) async fn set_up(_: String, _: impl Fn(&str)) -> Result {
        later()
    }
    pub(in crate::session) async fn update() -> Result<String> {
        later()
    }
    pub(in crate::session) async fn status() -> Value {
        json!({"set_up":false,"running":false})
    }
    pub(in crate::session) async fn remove(_: bool) -> Result<()> {
        later()
    }
}

/// Happy Bot's own calendar server. One elsewhere can still be connected.
pub(in crate::session) mod radicale {
    use super::*;
    use happy_bot_core::schema::Dav;
    pub(in crate::session) fn folder() -> PathBuf {
        PathBuf::new()
    }
    pub(in crate::session) fn state() -> Value {
        json!({})
    }
    pub(in crate::session) fn set_up(_: &Value) -> bool {
        false
    }
    pub(in crate::session) fn own_url(_: &Value) -> String {
        String::new()
    }
    pub(in crate::session) async fn device_addresses(_: &Value) -> Vec<String> {
        Vec::new()
    }
    pub(in crate::session) async fn install(_: bool, _: impl Fn(&str)) -> Result<Dav> {
        later()
    }
    pub(in crate::session) async fn share(_: bool, _: &str) -> Result<Dav> {
        later()
    }
    pub(in crate::session) async fn remove() -> Result<()> {
        later()
    }
    pub(in crate::session) async fn status() -> Value {
        json!({"set_up":false,"running":false})
    }
}

/// Tool programs that talk over their standard input and output.
pub(in crate::session) mod stdio {
    use super::Value;
    use happy_bot_core::search::{Outcome, Problem, Source};
    pub(in crate::session) async fn call(_: &Source<'_>, _: Value) -> Outcome<Value> {
        Err(Problem::new(
            "unavailable",
            "Tool programs cannot run on Windows yet. Use a tool server with a web address.",
        ))
    }
}

/// The command lines that installed applications offer as tool servers.
pub(in crate::session) mod app_servers {
    use super::*;
    use happy_bot_core::schema::{Config, ToolServer};
    use serde_json::Map;
    use std::time::Duration;
    pub(in crate::session) struct App;
    pub(in crate::session) struct Found;
    pub(in crate::session) async fn find() -> Vec<Found> {
        Vec::new()
    }
    pub(in crate::session) fn offer(_: &Found) -> (Map<String, Value>, Value) {
        (Map::new(), Value::Null)
    }
    pub(in crate::session) async fn of(_: &ToolServer) -> Option<App> {
        None
    }
    pub(in crate::session) fn needs_approval(_: &ToolServer, _: &str, _: &Value) -> Option<bool> {
        None
    }
    pub(in crate::session) async fn call(
        _: &ToolServer,
        _: &App,
        _: bool,
        _: Value,
        _: Duration,
    ) -> Result {
        later()
    }
    pub(in crate::session) async fn list(_: &ToolServer, _: &App, _: bool) -> Result {
        later()
    }
    pub(in crate::session) fn guide(_: &ToolServer, _: bool) -> String {
        String::new()
    }
    pub(in crate::session) fn retain(_: &Config) {}
    pub(in crate::session) fn entry(_: &str, _: &[String], _: &str) -> Value {
        Value::Null
    }
}

/// Starting routines by time, folder, drive or event.
pub(in crate::session) mod schedule {
    use super::Value;
    use happy_bot_core::schema::Config;
    const WHY: &str = "Routines do not start by themselves on Windows yet. Run them by name.";
    fn waiting(c: &Config) -> bool {
        c.routines.values().any(|r| {
            let v = serde_json::to_value(r).unwrap_or(Value::Null);
            let set = |key: &str| v[key].as_str().is_some_and(|s| !s.is_empty());
            r.enabled
                && (["schedule", "watch_folder", "drive_label", "on_network"]
                    .iter()
                    .chain(&["on_device", "on_display"])
                    .any(|key| set(key))
                    || r.battery_below > 0
                    || r.on_battery_power
                    || r.at_login)
        })
    }
    pub(in crate::session) fn check(c: &Config) -> Option<std::result::Result<String, String>> {
        waiting(c).then(|| Err(WHY.into()))
    }
    pub(in crate::session) fn sync(c: &Config) -> Vec<String> {
        waiting(c).then(|| WHY.into()).into_iter().collect()
    }
}

/// Choosing another place for stored data. The places themselves are shown.
pub(in crate::session) mod storage {
    use super::*;
    use happy_bot_platform::{disk, locations};
    use std::path::Path;
    pub(in crate::session) mod drives {
        use super::*;
        pub(in crate::session) struct Mount {
            pub dir: PathBuf,
            pub kind: String,
        }
        impl Mount {
            pub fn removable(&self) -> bool {
                false
            }
        }
        pub(in crate::session) fn mount(dir: &Path) -> Mount {
            Mount {
                dir: dir.into(),
                kind: String::new(),
            }
        }
        pub(in crate::session) fn writable(dir: &Path) -> bool {
            dir.metadata().is_ok_and(|m| !m.permissions().readonly())
        }
        /// Not known, which counts as slow.
        pub(in crate::session) fn solid_state(_: &Path) -> bool {
            false
        }
        pub(in crate::session) async fn test(_: Arc<Session>) -> Result {
            later()
        }
    }
    pub(in crate::session) mod features {
        use super::*;
        use happy_bot_core::schema::Config;
        pub(in crate::session) fn describe(kind: &str) -> Result {
            let paths = locations::anchors(kind);
            let base = happy_bot_platform::data_root();
            let free = disk::space(&base).map_or(0, |v| v.free);
            Ok(
                json!({"ok":true,"readonly":true,"folder":"","default_folder":base,
                "paths":paths,"recommended_paths":paths,"free":free,
                "used_bytes":paths.iter().map(|p| moving::size(p)).sum::<u64>(),
                "on_startup":false,"scheduled":null,"error":"","move":{"state":"idle"}}),
            )
        }
        pub(in crate::session) fn schedule(_: &str, _: &str) -> Result {
            later()
        }
        pub(in crate::session) fn apply(_: &Config) -> Result<()> {
            Ok(())
        }
    }
    pub(in crate::session) mod moving {
        use super::*;
        /// Apparent size of a file or tree in bytes, without following links.
        pub(in crate::session) fn size(p: &Path) -> u64 {
            match p.symlink_metadata() {
                Ok(m) if m.is_dir() => std::fs::read_dir(p)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|e| size(&e.path()))
                    .sum(),
                Ok(m) if m.is_file() => m.len(),
                _ => 0,
            }
        }
    }
    pub(in crate::session) mod relocate {
        use super::*;
        pub(in crate::session) fn start(_: Arc<Session>, _: String, _: String) -> Result {
            later()
        }
    }
}

/// Installing an office suite in a terminal window.
pub(in crate::session) mod terminal {
    use super::*;
    pub(in crate::session) fn check_helpers() -> Result<()> {
        later()
    }
}
pub(in crate::session) mod office_install {
    use super::*;
    pub(in crate::session) async fn run(_: &str, _: &str) -> Result<()> {
        Err(Fault::failed("Use the suite's download page."))
    }
}
