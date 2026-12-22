//! What the model reads about connected apps (`mcp_bridge.on_demand_tools`):
//! the `list_app_tools` and `use_app_tool` specs, the connections listing
//! and one app's operations, with the reference wording, key order and
//! search matching. `Connected` owns the state; this file only formats it.
use crate::session::context::python_json;
use serde_json::{Value, json};

/// A listing longer than this asks for a narrower search
/// (`registry.MAX_RESULT_CHARS`).
const LIST_LIMIT_CHARS: usize = 8000;

/// Built-in account operations that count as connections, with the label
/// shown for each (`mcp_bridge.NATIVE_CONNECTIONS`).
pub(super) const NATIVE: [(&str, &str, &[&str]); 6] = [
    (
        "account:mail",
        "Email",
        &["list_mail", "read_mail", "draft_mail", "send_mail"],
    ),
    (
        "account:calendar",
        "Calendar",
        &["agenda", "add_event", "change_event", "delete_event"],
    ),
    ("account:contacts", "Address book", &["find_contact"]),
    (
        "account:home",
        "Home Assistant",
        &["home_devices", "home_state", "home_control"],
    ),
    ("account:photos", "Photo library", &["search_photos"]),
    ("account:pictures", "Image generation", &["make_picture"]),
];

/// `{…}` with keys in the given order, spaced as Python's `json.dumps`.
pub(super) fn ordered(pairs: &[(&str, Value)]) -> String {
    let body = pairs
        .iter()
        .map(|(k, v)| format!("{}: {}", json!(k), python_json(v)))
        .collect::<Vec<_>>()
        .join(", ");
    format!("{{{body}}}")
}

/// Whether every content word of `search` appears in `fields`, a plural
/// matching its singular (`mcp_bridge._matches_search`).
pub(super) fn matches(search: &str, fields: &[&str]) -> bool {
    if search.is_empty() {
        return true;
    }
    let text = fields.join(" ").to_lowercase();
    let stop = ["a", "an", "the", "in", "of", "to", "from"];
    search
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty() && !stop.contains(t))
        .all(|term| {
            let term = if term.chars().count() > 3 && term.ends_with('s') {
                &term[..term.len() - 1]
            } else {
                term
            };
            text.contains(term)
        })
}

/// "server: description; …" for the on-demand servers, bounded to about
/// 600 characters.
pub(super) fn named(servers: &[(String, String)]) -> String {
    let named = servers
        .iter()
        .map(|(server, description)| {
            if description.is_empty() {
                server.clone()
            } else {
                format!("{server}: {description}")
            }
        })
        .collect::<Vec<_>>()
        .join("; ");
    if named.chars().count() <= 600 {
        return named;
    }
    let cut = named.chars().take(600).collect::<String>();
    let kept = cut.rsplit_once("; ").map_or(cut.as_str(), |(head, _)| head);
    format!("{kept}; more in list_app_tools")
}

/// The two discovery tools; `use_app_tool` only when on-demand servers exist.
pub(super) fn specs(servers: &[String], named: &str) -> Vec<Value> {
    let mut description = "Discover the operations of connected apps and accounts. For data or actions in an app, pass its ID to list its tools and required arguments. Omit app to list connections.".to_owned();
    if !named.is_empty() {
        description.push_str(&format!(" On demand: {named}."));
    }
    let mut out = vec![json!({"name":"list_app_tools","description":description,
        "parameters":{"type":"object","properties":{"app":{"type":"string","description":"App id; omit to list connections"},"search":{"type":"string","description":"Filter connections or the selected app's tools by a word."}},"required":[]}})];
    if !servers.is_empty() {
        out.push(json!({"name":"use_app_tool","description":"Run an operation in a connected app. Discover its exact name and inputs with list_app_tools first.",
            "parameters":{"type":"object","properties":{"app":{"type":"string","enum":servers,"description":named},"tool":{"type":"string"},"arguments":{"type":"object","description":"The tool's own arguments"}},"required":["app","tool"]}}));
    }
    out
}

/// One row of the connections listing.
pub(super) struct Connection<'a> {
    pub app: &'a str,
    pub description: &'a str,
    /// `Some(tools)` for an account, `None` for a server.
    pub account: Option<Vec<&'a str>>,
    pub on_demand: bool,
    pub tool_count: usize,
}
/// `{"connections": […]}` for `list_app_tools` without an app.
pub(super) fn connections(rows: &[Connection], search: &str) -> String {
    let items = rows
        .iter()
        .map(|row| {
            let mut pairs = vec![
                ("app", json!(row.app)),
                ("description", json!(row.description)),
            ];
            if let Some(tools) = &row.account {
                pairs.push(("status", json!("account configured")));
                pairs.push(("tools", json!(tools)));
            } else if row.on_demand {
                pairs.push((
                    "status",
                    json!("configured on demand; list this app to check its tools"),
                ));
            } else {
                pairs.push(("status", json!("tools discovered")));
                pairs.push(("tool_count", json!(row.tool_count)));
            }
            ordered(&pairs)
        })
        .collect::<Vec<_>>();
    let mut text = format!("{{\"connections\": [{}]", items.join(", "));
    if !search.is_empty() && rows.is_empty() {
        text.push_str(", \"hint\": \"Omit search to see all connections, then pass an app ID to search its operations.\"");
    }
    text.push('}');
    text
}

/// One app's operations matching `search` (`list_app_tools` with an app).
/// `guide` is the app's own advice on using them, or "".
pub(super) fn operations(
    app: &str,
    on_demand: bool,
    guide: &str,
    found: &[Value],
    search: &str,
) -> String {
    let items = found
        .iter()
        .filter(|tool| {
            let schema = &tool["inputSchema"];
            let mut fields = vec![
                tool["name"].as_str().unwrap_or_default(),
                tool["description"].as_str().unwrap_or_default(),
            ];
            if let Some(props) = schema["properties"].as_object() {
                fields.extend(props.keys().map(String::as_str));
            }
            matches(search, &fields)
        })
        .collect::<Vec<_>>();
    if !search.is_empty() && items.is_empty() {
        return format!(
            "{{\"app\": {}, \"tools\": [], \"hint\": \"No operation matched the filter. Omit search to list this app's tools.\"}}",
            json!(app)
        );
    }
    let rows = items
        .iter()
        .map(|tool| {
            let schema = &tool["inputSchema"];
            ordered(&[
                ("name", tool["name"].clone()),
                (
                    "description",
                    json!(tool["description"].as_str().unwrap_or_default().trim()),
                ),
                (
                    "arguments",
                    schema
                        .get("properties")
                        .cloned()
                        .unwrap_or_else(|| json!({})),
                ),
                (
                    "required",
                    schema.get("required").cloned().unwrap_or_else(|| json!([])),
                ),
            ])
        })
        .collect::<Vec<_>>();
    let call = if on_demand { "use_app_tool" } else { "direct" };
    let advice = if guide.is_empty() {
        String::new()
    } else {
        format!(", \"guide\": {}", json!(guide))
    };
    let text = format!(
        "{{\"app\": {}, \"call\": {}{advice}, \"tools\": [{}]}}",
        json!(app),
        json!(call),
        rows.join(", ")
    );
    if text.chars().count() <= LIST_LIMIT_CHARS {
        return text;
    }
    let names = items
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "{app} has {} tools: {names}. The full listing is too long; call list_app_tools again with search set to a word from the tool you need.{}",
        items.len(),
        if guide.is_empty() {
            String::new()
        } else {
            format!(" The app's own advice: {guide}")
        }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_matches_content_words_and_plurals() {
        assert!(matches("read cells", &["read_range", "Read cell values"]));
        assert!(matches("the sheets", &["list_sheet"]));
        assert!(!matches("charts", &["read_range"]));
        assert!(matches("", &[]));
    }

    #[test]
    fn long_server_lists_are_bounded() {
        let servers = (0..40)
            .map(|i| (format!("server{i}"), "a fairly long description".to_owned()))
            .collect::<Vec<_>>();
        let named = named(&servers);
        assert!(named.ends_with("; more in list_app_tools"));
        assert!(named.chars().count() < 640);
    }

    #[test]
    fn an_apps_own_advice_precedes_its_tools() {
        let tool = json!({"name":"read_range","description":"Cells"});
        let short = operations("office", true, "Open a book first.", &[tool], "");
        assert!(
            short.contains(r#""call": "use_app_tool", "guide": "Open a book first.", "tools": ["#),
            "{short}"
        );
        let many = (0..200)
            .map(|i| json!({"name":format!("tool_{i}"),"description":"x".repeat(60)}))
            .collect::<Vec<_>>();
        let long = operations("office", true, "Open a book first.", &many, "");
        assert!(
            long.ends_with("The app's own advice: Open a book first."),
            "{long}"
        );
    }

    #[test]
    fn listings_keep_the_reference_key_order() {
        let tool = json!({"name":"read_range","description":" Cells ","inputSchema":{"type":"object","properties":{"range":{"type":"string"}},"required":["range"]}});
        assert_eq!(
            operations("office", true, "", std::slice::from_ref(&tool), ""),
            r#"{"app": "office", "call": "use_app_tool", "tools": [{"name": "read_range", "description": "Cells", "arguments": {"range": {"type": "string"}}, "required": ["range"]}]}"#
        );
    }
}
