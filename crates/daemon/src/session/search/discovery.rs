//! Read a bounded list of common MCP launch files on an explicit request.
//! Never start a command found in those files during discovery. Recalculate the
//! digest including private environment values before accepting a user's
//! selection. The settings page also lists installed applications that serve
//! their own tools; `app_servers::find` asks those command lines for `--help`.
use crate::session::{
    Session,
    api::{Fault, Input, Result},
    app_servers, platform, store, tools,
};
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[cfg(target_os = "linux")]
const FILES: &[(&str, &str)] = &[
    ("Claude Code", ".claude.json"),
    (
        "Claude Desktop",
        ".config/Claude/claude_desktop_config.json",
    ),
    ("Codex", ".codex/config.toml"),
    ("Cursor", ".cursor/mcp.json"),
    ("Gemini CLI", ".gemini/settings.json"),
    ("OpenCode", ".config/opencode/opencode.json"),
    ("VS Code", ".config/Code/User/mcp.json"),
    ("Windsurf", ".codeium/windsurf/mcp_config.json"),
];
#[cfg(windows)]
const FILES: &[(&str, &str)] = &[
    ("Claude Code", ".claude.json"),
    (
        "Claude Desktop",
        "AppData\\Roaming\\Claude\\claude_desktop_config.json",
    ),
    ("Codex", ".codex\\config.toml"),
    ("Cursor", ".cursor\\mcp.json"),
    ("Gemini CLI", ".gemini\\settings.json"),
    ("OpenCode", ".config\\opencode\\opencode.json"),
    ("VS Code", "AppData\\Roaming\\Code\\User\\mcp.json"),
    ("Windsurf", ".codeium\\windsurf\\mcp_config.json"),
];

pub(in crate::session) struct Found {
    pub public: Value,
    pub entry: Value,
}
fn parse(label: &str, path: &str, name: &str, v: &Value) -> Option<Found> {
    if v["disabled"] == true || v["enabled"] == false || name.trim().is_empty() || name.len() > 128
    {
        return None;
    }
    let mut args = if v["args"].is_null() {
        vec![]
    } else {
        serde_json::from_value::<Vec<String>>(v["args"].clone()).ok()?
    };
    let cmd = match &v["command"] {
        Value::String(cmd) => cmd.trim().to_owned(),
        Value::Array(_) => {
            let mut full = serde_json::from_value::<Vec<String>>(v["command"].clone())
                .ok()?
                .into_iter();
            let cmd = full.next()?;
            args = full.chain(args).collect();
            cmd
        }
        _ => return None,
    };
    if cmd.is_empty() || cmd.len() > 4096 || args.len() > 256 || cmd.chars().any(char::is_control) {
        return None;
    }
    // Credentials in process arguments cannot be kept private. Do not copy
    // them to a setup screen or register such a launcher.
    if args.iter().any(|a| {
        let arg = a.to_ascii_lowercase();
        arg.contains('\0')
            || arg.len() > 8192
            || [
                "--token",
                "--password",
                "--secret",
                "--api-key",
                "--apikey",
                "authorization:",
                "bearer ",
                "--access-token",
                "api_key=",
                "?key=",
                "?token=",
            ]
            .iter()
            .any(|k| arg.contains(k))
            || url::Url::parse(a).is_ok_and(|u| u.password().is_some())
    }) {
        return None;
    }
    let mut env = serde_json::Map::new();
    for key in ["env", "environment"] {
        if let Some(vars) = v[key].as_object() {
            for (name, value) in vars {
                if value.is_string() || value.is_number() {
                    env.insert(
                        name.clone(),
                        if value.is_number() {
                            json!(value.to_string())
                        } else {
                            value.clone()
                        },
                    );
                }
            }
        }
    }
    let launch_id = store::hash(json!([path, name, cmd, args, env]).to_string().as_bytes());
    let public = json!({"name":name,"source":label,"source_path":path,"launch_id":launch_id,"command":cmd,"args":args,"env_names":env.keys().collect::<Vec<_>>()});
    Some(Found {
        public,
        entry: json!({"command":cmd,"args":args,"env":env,"enabled":true,"tools":null,"read_only":false,"approve_each_call":true}),
    })
}
pub(in crate::session) fn find() -> Vec<Found> {
    let mut result = vec![];
    // A computer that cannot protect a tool program has no use for a list of them.
    if !tools::commands_offered() {
        return result;
    }
    // The form of a path that `canonicalize` gives, to notice links below it.
    let home = platform::home();
    let home = platform::disk::canonicalize(&home).unwrap_or(home);
    let mut seen = BTreeSet::new();
    for &(label, rel) in FILES {
        let file = home.join(rel);
        if !platform::disk::canonicalize(&file).is_ok_and(|p| p == file) {
            continue;
        }
        let Ok(Some(raw)) = store::bytes(&file, 2 * 1024 * 1024) else {
            continue;
        };
        let doc: Option<Value> = if rel.ends_with(".toml") {
            std::str::from_utf8(&raw)
                .ok()
                .and_then(|x| toml::from_str(x).ok())
        } else {
            serde_json::from_slice(&raw).ok()
        };
        let Some(doc) = doc else { continue };
        let maps = ["mcpServers", "mcp_servers", "servers", "mcp"]
            .iter()
            .map(|&k| &doc[k])
            .chain(
                doc["projects"]
                    .as_object()
                    .into_iter()
                    .flat_map(|p| p.values())
                    .map(|p| &p["mcpServers"]),
            );
        for map in maps.filter_map(Value::as_object) {
            for (name, value) in map {
                if let Some(found) = parse(label, &file.to_string_lossy(), name, value)
                    && seen.insert(json!([found.entry["command"], found.entry["args"]]).to_string())
                {
                    result.push(found);
                    if result.len() >= 128 {
                        return result;
                    }
                }
            }
        }
    }
    result
}
fn installed(app: &app_servers::Found) -> Found {
    let (public, entry) = app_servers::offer(app);
    Found {
        public: Value::Object(public),
        entry,
    }
}
/// `apps` are the installed applications `app_servers::find` returned.
pub(in crate::session) fn route(s: &Session, r: &Input, apps: &[app_servers::Found]) -> Result {
    let mut servers = vec![];
    let settings = s.settings();
    for mut item in apps.iter().map(installed).chain(find()) {
        if r.path == "/tools/import" {
            if item.public["name"] != r.arg("name")
                || item.public["launch_id"] != r.arg("launch_id")
                || (!r.arg("source_path").is_empty()
                    && item.public["source_path"] != r.arg("source_path"))
            {
                continue;
            }
            let target = if r.arg("as").is_empty() {
                r.arg("name")
            } else {
                r.arg("as")
            };
            item.entry["read_only"] = r.flag("read_only").into();
            let saved = s.profile().change(|v| {
                if v["tool_servers"].get(target).is_some() {
                    return Err(Fault::invalid("Choose an unused server name."));
                }
                v["tool_servers"][target] = item.entry;
                Ok(())
            })?;
            return Ok(json!({"ok":true,"imported":target,"settings":saved.value}));
        }
        let configured = settings
            .value
            .tool_servers
            .iter()
            .find(|(_, e)| {
                item.entry["command"] == e.command && item.entry["args"] == json!(e.args)
            })
            .map(|(n, _)| n);
        if r.path == "/tools/discover" {
            item.public["configured_as"] = json!(configured);
        } else if configured.is_some() {
            continue;
        }
        servers.push(item.public);
    }
    if r.path == "/tools/import" {
        return Err(Fault::new(
            "changed",
            "The launch settings changed. Review the command again.",
        ));
    }
    Ok(json!({"ok":true,"servers":servers}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_environment_is_bound_to_import() {
        let mut server = json!({"command":["demo","serve"],"env":{"KEY":"before"}});
        let first = parse("Editor", "/test", "server", &server).unwrap();
        assert_eq!(first.entry["args"], json!(["serve"]));
        assert!(!first.public.to_string().contains("before"));
        server["env"]["KEY"] = json!("after");
        assert_ne!(
            first.public["launch_id"],
            parse("Editor", "/test", "server", &server).unwrap().public["launch_id"]
        );
        server["args"] = json!(["--token", "private"]);
        assert!(parse("Editor", "/test", "server", &server).is_none());
    }
}
